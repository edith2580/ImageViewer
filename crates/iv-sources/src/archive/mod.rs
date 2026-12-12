//! 압축 파일(ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT) 안의 이미지 소스 (C# `ArchiveImageSource`).
//!
//! 압축을 풀어 두지 않고 항목을 읽는다. 형식은 확장자가 아니라 파일 내용(시그니처)으로 판별한다.
//! - 같은 이미지를 썸네일 · 미리 읽기 · 화면 표시로 여러 번 여므로 푼 이미지 파일을 크기 제한 LRU 캐시에 담는다
//!   (솔리드 [`SOLID_CACHE_BYTES`], 그 외 [`ARCHIVE_CACHE_BYTES`]).
//! - 캐시에 있는 이미지는 압축 파일 잠금을 기다리지 않고 바로 돌려준다 (썸네일을 만드는 중에도 지금 볼 이미지가 기다리지 않게).
//! - 솔리드 7z 는 블록을 한 번만 앞으로 읽으며 지나가는 이미지를 캐시에 담는다 ([`sevenz`]).
//! - RAR 은 libarchive 의 RAR 리더를 Rust 로 옮긴 `rar-reader` 로 읽는다 (UnRAR 라이선스는 GPL 과 맞지 않음, [`rar_backend`]).

mod rar_backend;
mod sevenz;
mod tar_backend;
mod zip_backend;

use iv_core::{t, tf};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use iv_core::lru::LruCache;
use iv_core::{
    CancelToken, ImageInfo, ImageSourceInfo, ImageSourceType, Timestamp, file_size, format,
    natural_sort,
};

use crate::{ImageData, ImageSource, Result, SourceError};

/// 항목 하나를 담을 수 있는 최대 크기 (C# `Array.MaxLength` 와 같은 값, 약 2 GB).
pub const MAX_ENTRY_BYTES_LIMIT: u64 = 0x7FFF_FFC7;

/// 버퍼를 미리 잡아 두는 최대 크기. 헤더의 크기 값은 압축 파일을 만든 쪽이 마음대로 적을 수 있으므로
/// 그만큼 한 번에 잡지 않고, 이보다 큰 항목은 읽으면서 늘린다.
pub const MAX_INITIAL_CAPACITY: usize = 16 * 1024 * 1024;

/// 솔리드 압축에서 지나간 이미지를 보관하는 캐시 크기 (압축된 이미지 파일 바이트 기준).
pub const SOLID_CACHE_BYTES: u64 = 256 * 1024 * 1024;

/// 솔리드가 아닌 압축 파일(ZIP · TAR 등)에서 푼 이미지 파일을 보관하는 캐시 크기.
pub const ARCHIVE_CACHE_BYTES: u64 = 128 * 1024 * 1024;

/// 파일 내용으로 판별한 압축 형식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    SevenZip,
    Rar,
    Tar,
}

fn msg_entry_not_found() -> &'static str {
    t!("error.archive_entry_not_found")
}
fn msg_entry_corrupt() -> &'static str {
    t!("error.archive_entry_corrupt")
}
fn msg_entry_encrypted() -> &'static str {
    t!("error.archive_entry_encrypted")
}
fn msg_open_failed() -> &'static str {
    t!("error.archive_unreadable")
}
fn msg_too_large() -> &'static str {
    t!("error.archive_entry_too_large")
}

/// 헤더에 적힌 크기로 정하는 버퍼 초기 크기 (최대 [`MAX_INITIAL_CAPACITY`]). 크기를 모르면(음수) 0.
pub fn initial_capacity(declared_size: i64, max_entry_bytes: u64) -> usize {
    let cap = max_entry_bytes.min(MAX_INITIAL_CAPACITY as u64) as i64;
    declared_size.clamp(0, cap) as usize
}

/// 헤더의 크기 정보를 믿지 않고 실제 읽은 바이트 수로 상한을 확인하며 끝까지 읽는다.
pub(crate) fn read_all(
    source: &mut dyn Read,
    declared_size: u64,
    limit: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>> {
    let declared = i64::try_from(declared_size).unwrap_or(i64::MAX);
    let mut out = Vec::with_capacity(initial_capacity(declared, limit));
    let mut buf = vec![0u8; 81920];
    loop {
        if cancel() {
            return Err(SourceError::Cancelled);
        }
        let n = match source.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(SourceError::user_with(msg_entry_corrupt(), e)),
        };
        if out.len() as u64 + n as u64 > limit {
            return Err(SourceError::user(msg_too_large()));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// 푼 이미지 파일(압축된 이미지 바이트)의 크기 제한 LRU 캐시. 압축 파일 잠금 밖에서도 읽으므로 스스로 잠근다.
pub struct EntryCache {
    capacity: u64,
    items: LruCache<String, Arc<[u8]>>,
}

impl EntryCache {
    pub fn new(capacity_bytes: u64) -> Self {
        Self {
            capacity: capacity_bytes,
            items: LruCache::new(usize::MAX, capacity_bytes.max(1), |d: &Arc<[u8]>| {
                d.len() as u64
            }),
        }
    }

    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn bytes(&self) -> u64 {
        self.items.total_cost()
    }

    pub fn get(&self, key: &str) -> Option<Arc<[u8]>> {
        self.items.get(&key.to_owned())
    }

    /// 담는다. 혼자서 용량을 넘는 항목은 담지 않고, 넘치면 가장 오래 쓰지 않은 항목부터 버린다.
    pub fn add(&self, key: &str, data: Arc<[u8]>) {
        if data.len() as u64 > self.capacity {
            return;
        }
        self.items.insert(key.to_owned(), data);
    }

    pub fn clear(&self) {
        self.items.clear();
    }
}

/// 압축 형식별 구현이 돌려주는 항목 정보.
#[derive(Clone, Debug)]
pub(crate) struct RawEntry {
    /// '/' 로 맞춘 압축 파일 안 경로.
    pub key: String,
    pub size: u64,
    pub modified: Option<Timestamp>,
    /// 읽을 수 없는 항목이면 그 이유 (암호 · 지원하지 않는 압축 방식).
    pub unsupported: Option<&'static str>,
}

/// 항목을 읽을 때 형식별 구현에 넘기는 정보.
pub(crate) struct ReadContext<'a> {
    pub max_entry_bytes: u64,
    pub cache: &'a Arc<EntryCache>,
    /// 목록에 있고 읽을 수 있는 이미지 (솔리드 블록을 지나가며 캐시에 담을 대상).
    pub wanted: &'a Arc<HashSet<String>>,
    pub cancel: &'a CancelToken,
}

/// 압축 형식별 구현 (호출은 [`ArchiveSource`] 의 잠금 안에서만 한다).
pub(crate) trait Backend: Send {
    fn is_solid(&self) -> bool;
    fn entries(&mut self, cancel: &CancelToken) -> Result<Vec<RawEntry>>;
    /// 항목 내용을 읽는다. 솔리드 구현은 지나가는 `wanted` 항목을 `cache` 에 담는다.
    fn read(&mut self, key: &str, ctx: &ReadContext<'_>) -> Result<Arc<[u8]>>;
    /// 테스트용: 블록(또는 순차 리더)을 처음부터 다시 연 횟수.
    fn restarts(&self) -> usize {
        0
    }
}

struct State {
    backend: Box<dyn Backend>,
    kind: ArchiveKind,
    entries: Option<HashMap<String, RawEntry>>,
    wanted: Arc<HashSet<String>>,
}

pub struct ArchiveSource {
    path: PathBuf,
    info: ImageSourceInfo,
    max_entry_bytes: u64,
    solid_cache_bytes: u64,
    cache: OnceLock<Arc<EntryCache>>,
    state: Mutex<Option<State>>,
}

impl ArchiveSource {
    pub fn new(path: impl Into<PathBuf>, max_entry_bytes: u64) -> Self {
        Self::with_cache_size(path, max_entry_bytes, SOLID_CACHE_BYTES)
    }

    /// `solid_cache_bytes`: 솔리드 압축에서 푼 이미지 파일을 보관할 캐시 크기 (솔리드가 아니면 최대 [`ARCHIVE_CACHE_BYTES`]).
    pub fn with_cache_size(
        path: impl Into<PathBuf>,
        max_entry_bytes: u64,
        solid_cache_bytes: u64,
    ) -> Self {
        let path = path.into();
        Self {
            info: ImageSourceInfo::new(path.clone(), ImageSourceType::Archive),
            path,
            max_entry_bytes: max_entry_bytes.clamp(1, MAX_ENTRY_BYTES_LIMIT),
            solid_cache_bytes,
            cache: OnceLock::new(),
            state: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<State>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 테스트 · 진단용: 열린 압축 파일의 형식과 솔리드 여부.
    pub fn archive_kind(&self) -> Option<(ArchiveKind, bool)> {
        self.lock().as_ref().map(|s| (s.kind, s.backend.is_solid()))
    }

    /// 테스트용: 솔리드 블록을 처음부터 다시 푼 횟수.
    pub fn restarts(&self) -> usize {
        self.lock().as_ref().map_or(0, |s| s.backend.restarts())
    }

    /// 테스트용: 캐시에 담긴 이미지 수.
    pub fn cached_entries(&self) -> usize {
        self.cache.get().map_or(0, |c| c.len())
    }

    fn ensure_open<'a>(
        &self,
        guard: &'a mut MutexGuard<'_, Option<State>>,
    ) -> Result<&'a mut State> {
        if guard.is_none() {
            let (kind, backend) = open_backend(&self.path)?;
            let capacity = if backend.is_solid() {
                self.solid_cache_bytes
            } else {
                self.solid_cache_bytes.min(ARCHIVE_CACHE_BYTES)
            };
            let _ = self.cache.set(Arc::new(EntryCache::new(capacity)));
            **guard = Some(State {
                backend,
                kind,
                entries: None,
                wanted: Arc::new(HashSet::new()),
            });
        }
        Ok(guard.as_mut().expect("state is open"))
    }

    fn read_entries(&self, state: &mut State, cancel: &CancelToken) -> Result<Vec<ImageInfo>> {
        let raw = state.backend.entries(cancel)?;
        let mut entries = HashMap::new();
        let mut list = Vec::new();
        for entry in raw {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            if entry.key.is_empty() {
                continue;
            }
            let name = entry.key.rsplit('/').next().unwrap_or(&entry.key);
            // macOS 리소스 포크 등 숨김 항목 제외
            if name.starts_with("._")
                || starts_with_ignore_ascii_case(&entry.key, "__MACOSX/")
                || !format::is_supported_extension(name)
            {
                continue;
            }
            if entries.contains_key(&entry.key) {
                continue; // 중복 항목은 첫 번째만 쓴다
            }

            let mut info = ImageInfo::archive_entry(
                self.path.clone(),
                entry.key.clone(),
                entry.size,
                entry.modified,
            );
            if let Some(reason) = entry.unsupported {
                info = info.unsupported(reason);
            } else if entry.size > self.max_entry_bytes {
                info = info.unsupported(tf!(
                    "error.archive_entry_too_large_size",
                    size = file_size::format(entry.size as i64)
                ));
            }
            list.push(info);
            entries.insert(entry.key.clone(), entry);
        }

        state.wanted = Arc::new(
            entries
                .values()
                .filter(|e| e.unsupported.is_none() && e.size <= self.max_entry_bytes)
                .map(|e| e.key.clone())
                .collect(),
        );
        state.entries = Some(entries);

        // 폴더 구조를 유지하도록 안쪽 전체 경로 기준으로 정렬
        list.sort_by(|a, b| {
            natural_sort::compare_opt(a.entry_path.as_deref(), b.entry_path.as_deref())
        });
        Ok(list)
    }
}

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

impl ImageSource for ArchiveSource {
    fn info(&self) -> &ImageSourceInfo {
        &self.info
    }

    fn list_images(&self, cancel: &CancelToken) -> Result<Vec<ImageInfo>> {
        let mut guard = self.lock();
        let state = self.ensure_open(&mut guard)?;
        self.read_entries(state, cancel)
    }

    fn open_image(&self, image: &ImageInfo, cancel: &CancelToken) -> Result<ImageData> {
        let Some(key) = image.entry_path.as_deref() else {
            return Err(SourceError::user(t!("error.archive_entry_no_path")));
        };
        if !image.is_supported {
            return Err(SourceError::user(
                image
                    .unsupported_reason
                    .clone()
                    .unwrap_or_else(|| t!("error.unsupported_entry").into()),
            ));
        }

        // 이미 푼 이미지는 잠금을 기다리지 않고 바로 돌려준다.
        if let Some(hit) = self.cache.get().and_then(|c| c.get(key)) {
            return Ok(ImageData::from_bytes(hit));
        }

        let mut guard = self.lock();
        if cancel.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
        let state = self.ensure_open(&mut guard)?;
        if state.entries.is_none() {
            self.read_entries(state, cancel)?;
        }
        let entry = state
            .entries
            .as_ref()
            .and_then(|e| e.get(key))
            .cloned()
            .ok_or_else(|| SourceError::user(msg_entry_not_found()))?;
        if let Some(reason) = entry.unsupported {
            return Err(SourceError::user(reason));
        }

        let cache = self.cache.get().expect("cache is created on open").clone();
        if let Some(hit) = cache.get(key) {
            return Ok(ImageData::from_bytes(hit));
        }

        let wanted = state.wanted.clone();
        let ctx = ReadContext {
            max_entry_bytes: self.max_entry_bytes,
            cache: &cache,
            wanted: &wanted,
            cancel,
        };
        let data = state.backend.read(key, &ctx)?;
        if !state.backend.is_solid() {
            cache.add(key, data.clone()); // 캐시보다 큰 항목은 담지 않는다
        }
        Ok(ImageData::from_bytes(data))
    }
}

/// 파일 앞부분으로 압축 형식을 판별한다.
pub(crate) fn detect_kind(header: &[u8]) -> Option<ArchiveKind> {
    if header.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Some(ArchiveKind::SevenZip);
    }
    if header.starts_with(b"Rar!\x1A\x07") {
        return Some(ArchiveKind::Rar);
    }
    if header.starts_with(b"PK\x03\x04")
        || header.starts_with(b"PK\x05\x06")
        || header.starts_with(b"PK\x07\x08")
    {
        return Some(ArchiveKind::Zip);
    }
    if tar_backend::looks_like_tar(header) {
        return Some(ArchiveKind::Tar);
    }
    None
}

fn open_backend(path: &Path) -> Result<(ArchiveKind, Box<dyn Backend>)> {
    let mut file = File::open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => SourceError::user_with(t!("error.archive_not_found"), e),
        ErrorKind::PermissionDenied => SourceError::user_with(t!("error.archive_access_denied"), e),
        _ => SourceError::user_with(msg_open_failed(), e),
    })?;

    let mut header = [0u8; 512];
    let mut filled = 0;
    while filled < header.len() {
        match file.read(&mut header[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(SourceError::user_with(msg_open_failed(), e)),
        }
    }
    drop(file);

    // 시그니처가 없으면 ZIP(자동 압축 풀기 실행 파일 등 앞에 데이터가 붙은 ZIP)으로 한 번 더 시도한다.
    let kind = detect_kind(&header[..filled]).unwrap_or(ArchiveKind::Zip);
    let backend: Box<dyn Backend> = match kind {
        ArchiveKind::Zip => Box::new(zip_backend::ZipBackend::open(path)?),
        ArchiveKind::Tar => Box::new(tar_backend::TarBackend::open(path)?),
        ArchiveKind::SevenZip => Box::new(sevenz::SevenZipBackend::open(path)?),
        ArchiveKind::Rar => Box::new(rar_backend::RarBackend::open(path)?),
    };
    Ok((kind, backend))
}

/// 압축 파일 안의 경로를 '/' 구분자로 맞춘다.
pub(crate) fn normalize_key(key: &str) -> String {
    key.replace('\\', "/")
}

#[cfg(test)]
mod tests;
