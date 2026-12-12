//! 7z · CB7. 솔리드 블록을 처음부터 끝까지 한 번만 풀면서 파일을 차례로 꺼낸다 (C# `SevenZipBlockReader`).
//!
//! 솔리드 7z 는 여러 파일을 한 블록으로 압축하므로, 블록 중간의 파일을 읽으려면 그 앞을 모두 풀어야 한다.
//! 항목마다 블록을 처음부터 다시 풀면 앞으로 넘겨 보는 동안 해제량이 O(n²) 로 늘어난다.
//! 여기서는 블록마다 해제 스레드를 하나 두고, 그 스레드가 앞으로만 읽으며 요청을 기다린다:
//! 요청한 파일까지 가는 동안 지나가는 이미지는 캐시에 담고, 요청한 파일을 돌려준 뒤에는 그 자리에서 다음 요청을 기다린다.
//! 이미 지나간 파일을 요청하면(캐시에서 밀려난 경우) 그 블록을 처음부터 다시 연다.
//!
//! C# 판은 SharpCompress 의 공개하지 않는 구조를 리플렉션으로 썼지만,
//! sevenz-rust2 는 블록 단위 해제(`BlockDecoder`)를 공개 API 로 제공하므로 그런 해킹이 필요 없다.

use iv_core::t;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use iv_core::{CancelToken, Timestamp};
use sevenz_rust2::{Archive, ArchiveEntry, BlockDecoder, Password};

use super::{
    Backend, EntryCache, RawEntry, ReadContext, msg_entry_corrupt, msg_entry_encrypted,
    msg_entry_not_found, msg_open_failed, normalize_key, read_all,
};
use crate::{Result, SourceError};

pub(crate) struct SevenZipBackend {
    path: PathBuf,
    archive: Arc<Archive>,
    /// 압축 파일 안 경로 → 파일 번호.
    index_of: HashMap<String, usize>,
    worker: Option<BlockWorker>,
    restarts: usize,
}

impl SevenZipBackend {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        let archive =
            Archive::read(&mut BufReader::new(file), &Password::empty()).map_err(|e| match e {
                sevenz_rust2::Error::PasswordRequired => {
                    SourceError::user(t!("error.archive_encrypted"))
                }
                other => SourceError::user_with(msg_open_failed(), other),
            })?;
        Ok(Self {
            path: path.to_path_buf(),
            archive: Arc::new(archive),
            index_of: HashMap::new(),
            worker: None,
            restarts: 0,
        })
    }

    fn start_worker(&mut self, block: usize, ctx: &ReadContext<'_>) {
        if let Some(old) = self.worker.take() {
            old.stop();
        }
        // 지나가며 캐시에 담을 파일 번호 → 경로
        let wanted: HashMap<usize, String> = self
            .index_of
            .iter()
            .filter(|(k, _)| ctx.wanted.contains(*k))
            .map(|(k, &i)| (i, k.clone()))
            .collect();
        self.worker = Some(BlockWorker::spawn(
            self.path.clone(),
            self.archive.clone(),
            block,
            Arc::new(wanted),
            ctx.cache.clone(),
            ctx.max_entry_bytes,
        ));
        self.restarts += 1;
    }
}

fn to_timestamp(entry: &ArchiveEntry) -> Option<Timestamp> {
    entry
        .has_last_modified_date
        .then(|| Timestamp::System(SystemTime::from(entry.last_modified_date)))
}

impl Backend for SevenZipBackend {
    fn is_solid(&self) -> bool {
        self.archive.is_solid
    }

    fn restarts(&self) -> usize {
        self.restarts
    }

    fn entries(&mut self, cancel: &CancelToken) -> Result<Vec<RawEntry>> {
        self.index_of.clear();
        let mut list = Vec::with_capacity(self.archive.files.len());
        for (i, entry) in self.archive.files.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            if entry.is_directory || entry.is_anti_item {
                continue;
            }
            let key = normalize_key(&entry.name);
            self.index_of.entry(key.clone()).or_insert(i);
            list.push(RawEntry {
                key,
                size: entry.size,
                modified: to_timestamp(entry),
                unsupported: self
                    .archive
                    .is_file_encrypted(i)
                    .then_some(msg_entry_encrypted()),
            });
        }
        Ok(list)
    }

    fn read(&mut self, key: &str, ctx: &ReadContext<'_>) -> Result<Arc<[u8]>> {
        if let Some(hit) = ctx.cache.get(key) {
            return Ok(hit);
        }
        let file_index = *self
            .index_of
            .get(key)
            .ok_or_else(|| SourceError::user(msg_entry_not_found()))?;
        if self.archive.is_file_encrypted(file_index) {
            return Err(SourceError::user(msg_entry_encrypted()));
        }
        let Some(block) = self
            .archive
            .stream_map
            .file_block_index
            .get(file_index)
            .copied()
            .flatten()
        else {
            // 데이터가 없는 (빈) 파일
            return Ok(Arc::from(Vec::new()));
        };

        let reuse = self
            .worker
            .as_ref()
            .is_some_and(|w| w.block == block && w.next_file <= file_index && !w.is_finished());
        if !reuse {
            self.start_worker(block, ctx);
        }

        let worker = self.worker.as_mut().expect("worker is running");
        let result = worker.request(file_index, ctx.cancel);
        match &result {
            Ok(_) => worker.next_file = file_index + 1,
            Err(_) => {
                if let Some(w) = self.worker.take() {
                    w.stop();
                }
            }
        }
        let data = result?;
        ctx.cache.add(key, data.clone());
        Ok(data)
    }
}

impl Drop for SevenZipBackend {
    fn drop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.stop();
        }
    }
}

type Response = std::result::Result<Arc<[u8]>, SourceError>;

/// 블록 하나를 앞으로만 풀어 가는 해제 스레드에 대한 손잡이.
struct BlockWorker {
    block: usize,
    /// 아직 지나가지 않은 가장 앞 파일 번호 (이보다 앞의 파일은 이 스레드로 읽을 수 없다).
    next_file: usize,
    requests: Sender<usize>,
    responses: Receiver<Response>,
    abort: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
}

impl BlockWorker {
    fn spawn(
        path: PathBuf,
        archive: Arc<Archive>,
        block: usize,
        wanted: Arc<HashMap<usize, String>>,
        cache: Arc<EntryCache>,
        max_entry_bytes: u64,
    ) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<usize>();
        let (resp_tx, resp_rx) = mpsc::channel::<Response>();
        let abort = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let next_file = archive
            .stream_map
            .block_first_file_index
            .get(block)
            .copied()
            .unwrap_or(0);

        let job = WorkerJob {
            path,
            archive,
            block,
            wanted,
            cache,
            max_entry_bytes,
            abort: abort.clone(),
            requests: req_rx,
            responses: resp_tx,
        };
        let done = finished.clone();
        thread::Builder::new()
            .name(format!("7z-block-{block}"))
            .spawn(move || {
                job.run();
                done.store(true, Ordering::Release);
            })
            .expect("spawn 7z block thread");

        Self {
            block,
            next_file,
            requests: req_tx,
            responses: resp_rx,
            abort,
            finished,
        }
    }

    fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// `file_index` 의 내용을 요청하고 기다린다. 취소되면 스레드를 멈추게 하고 `Cancelled`.
    fn request(&mut self, file_index: usize, cancel: &CancelToken) -> Response {
        if self.requests.send(file_index).is_err() {
            return Err(SourceError::user(msg_entry_corrupt()));
        }
        loop {
            if cancel.is_cancelled() {
                self.abort.store(true, Ordering::Release);
                return Err(SourceError::Cancelled);
            }
            match self.responses.recv_timeout(Duration::from_millis(50)) {
                Ok(response) => return response,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(SourceError::user(msg_entry_corrupt()));
                }
            }
        }
    }

    /// 스레드를 멈추게 한다 (기다리지 않는다: 요청 채널이 닫히거나 중단 표시를 보면 곧 끝난다).
    fn stop(self) {
        self.abort.store(true, Ordering::Release);
    }
}

struct WorkerJob {
    path: PathBuf,
    archive: Arc<Archive>,
    block: usize,
    wanted: Arc<HashMap<usize, String>>,
    cache: Arc<EntryCache>,
    max_entry_bytes: u64,
    abort: Arc<AtomicBool>,
    requests: Receiver<usize>,
    responses: Sender<Response>,
}

impl WorkerJob {
    fn run(self) {
        // 요청을 처음 받기 전에는 파일을 열지 않는다.
        let Ok(first) = self.requests.recv() else {
            return;
        };
        let mut file = match File::open(&self.path) {
            Ok(f) => BufReader::new(f),
            Err(e) => {
                let _ = self
                    .responses
                    .send(Err(SourceError::user_with(msg_entry_corrupt(), e)));
                return;
            }
        };

        let files_ptr = self.archive.files.as_ptr();
        let file_count = self.archive.files.len();
        let pending: Mutex<Option<usize>> = Mutex::new(Some(first));
        let abort = self.abort.clone();
        let aborted = move || abort.load(Ordering::Acquire);

        let password = Password::empty();
        let threads = thread::available_parallelism().map_or(1, |n| n.get().min(4)) as u32;
        let decoder = BlockDecoder::new(threads, self.block, &self.archive, &password, &mut file);

        let mut each = |entry: &ArchiveEntry,
                        reader: &mut dyn Read|
         -> std::result::Result<bool, sevenz_rust2::Error> {
            if aborted() {
                return Ok(false);
            }
            // 이 항목의 파일 번호 (블록 디코더는 archive.files 의 항목을 그대로 넘겨준다)
            // SAFETY: entry 는 self.archive.files 안의 원소를 가리킨다 (같은 슬라이스의 포인터끼리 계산).
            let index = unsafe { (entry as *const ArchiveEntry).offset_from(files_ptr) };
            if index < 0 || index as usize >= file_count || !entry.has_stream {
                return Ok(true);
            }
            let index = index as usize;

            // 이 파일 번호 이상을 원하는 요청이 올 때까지 기다린다.
            let mut target = pending.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match *target {
                    Some(t) if t >= index => break,
                    Some(_) => {
                        // 이미 지나간 파일을 원한다: 이 스레드로는 읽을 수 없다.
                        *target = None;
                        if self
                            .responses
                            .send(Err(SourceError::user(msg_entry_not_found())))
                            .is_err()
                        {
                            return Ok(false);
                        }
                    }
                    None => match self.requests.recv() {
                        Ok(t) => *target = Some(t),
                        Err(_) => return Ok(false), // 손잡이가 사라졌다: 멈춘다
                    },
                }
                if aborted() {
                    return Ok(false);
                }
            }

            let is_target = *target == Some(index);
            if !is_target && !self.wanted.contains_key(&index) {
                return Ok(true); // 디코더가 읽지 않은 부분을 풀며 건너뛴다
            }

            match read_all(reader, entry.size, self.max_entry_bytes, &aborted) {
                Ok(data) => {
                    let data: Arc<[u8]> = data.into();
                    if let Some(key) = self.wanted.get(&index) {
                        self.cache.add(key, data.clone());
                    }
                    if is_target {
                        *target = None;
                        if self.responses.send(Ok(data)).is_err() {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                Err(e) => {
                    if is_target {
                        *target = None;
                        let _ = self.responses.send(Err(e));
                    }
                    // 블록 위치가 어긋났으므로 더 읽지 않는다.
                    Ok(false)
                }
            }
        };

        let outcome = decoder.for_each_entries(&mut each);
        let still_pending = pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(_t) = still_pending {
            let error = match outcome {
                Err(sevenz_rust2::Error::PasswordRequired) => {
                    SourceError::user(msg_entry_encrypted())
                }
                Err(e) => SourceError::user_with(msg_entry_corrupt(), e),
                Ok(_) => SourceError::user(msg_entry_not_found()),
            };
            let _ = self.responses.send(Err(error));
        }
    }
}
