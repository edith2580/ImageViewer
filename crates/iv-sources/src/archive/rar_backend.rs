//! RAR · CBR. libarchive 의 RAR 리더를 Rust 로 옮긴 `rar-reader`(BSD-2)로 읽는다.
//! (UnRAR 소스는 라이선스가 GPL 과 맞지 않아 쓰지 않는다. C# 판은 SharpCompress.)
//!
//! - RAR 4 · RAR 5, 여러 볼륨(`.partN.rar`, `.r00`), 자동 압축 풀기 실행 파일을 읽는다.
//! - 솔리드 RAR 5 는 앞으로 한 번만 풀며 지나가는 이미지를 캐시에 담는다 (7z 솔리드 블록과 같은 방식).
//!   요청한 항목이 이미 지나간 위치면 처음부터 다시 푼다.
//! - 읽지 못하는 것 (libarchive 와 같다): 암호, RAR 4 솔리드 스트림의 두 번째 이후 항목, RAR 7 의 새 압축 방식.
//!   이런 항목은 목록에 "지원하지 않음"으로 표시한다.

use iv_core::t;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use iv_core::{CancelToken, CivilDateTime, Timestamp};
use rar_reader::{Archive, Error as RarError, Format, Limits, Unsupported};

use super::{
    Backend, RawEntry, ReadContext, msg_entry_corrupt, msg_entry_encrypted, msg_entry_not_found,
    msg_open_failed, msg_too_large, normalize_key,
};
use crate::{Result, SourceError};

fn msg_rar4_solid() -> &'static str {
    t!("error.rar4_solid")
}
fn msg_unsupported_method() -> &'static str {
    t!("error.rar_unsupported_method")
}
fn msg_headers_encrypted() -> &'static str {
    t!("error.rar_encrypted_headers")
}
fn msg_missing_volume() -> &'static str {
    t!("error.rar_missing_volume")
}

pub(crate) struct RarBackend {
    archive: Archive<BufReader<File>>,
    /// 키 → 항목 번호.
    index: HashMap<String, usize>,
    /// 솔리드 RAR 5: 다음에 풀 항목 번호 (이보다 앞을 요청하면 처음부터 다시 푼다).
    next_solid: usize,
    restarts: usize,
}

fn limits() -> Limits {
    // 한 압축 파일을 오래 보면 누적 해제량이 커지므로 총량 제한은 두지 않는다 (항목 크기는 따로 제한).
    let mut limits = Limits::default();
    limits.max_total_size = u64::MAX;
    limits
}

fn open_error(e: RarError) -> SourceError {
    match e {
        RarError::Unsupported(Unsupported::EncryptedHeaders) => {
            SourceError::user(msg_headers_encrypted())
        }
        RarError::MissingVolume(_) | RarError::WrongVolume { .. } => {
            SourceError::user(msg_missing_volume())
        }
        RarError::NotFirstVolume => SourceError::user(t!("error.rar_not_first_volume")),
        other => SourceError::user_with(msg_open_failed(), io::Error::other(other.to_string())),
    }
}

fn read_error(e: RarError) -> SourceError {
    match e {
        RarError::Unsupported(Unsupported::EncryptedData) => {
            SourceError::user(msg_entry_encrypted())
        }
        RarError::Unsupported(Unsupported::Rar4Solid) => SourceError::user(msg_rar4_solid()),
        RarError::Unsupported(_) => SourceError::user(msg_unsupported_method()),
        RarError::Limit(_) => SourceError::user(msg_too_large()),
        RarError::MissingVolume(_) | RarError::WrongVolume { .. } => {
            SourceError::user(msg_missing_volume())
        }
        RarError::Output(e) if e.kind() == io::ErrorKind::Interrupted => SourceError::Cancelled,
        RarError::Output(e) if e.kind() == io::ErrorKind::FileTooLarge => {
            SourceError::user(msg_too_large())
        }
        other => SourceError::user_with(msg_entry_corrupt(), io::Error::other(other.to_string())),
    }
}

/// 항목을 읽기 전에 알 수 있는 "지원하지 않음" 이유.
fn unsupported_reason(format: Format, entry: &rar_reader::Entry) -> Option<&'static str> {
    if entry.encrypted {
        return Some(msg_entry_encrypted());
    }
    match format {
        // RAR 4: 솔리드 스트림을 잇는 항목, RAR 1.5 · 2.x 압축(unpack 15 ~ 26)
        Format::Rar4 if entry.solid => Some(msg_rar4_solid()),
        Format::Rar4 if entry.unpack_version < 29 && entry.method != rar_reader::Method::Store => {
            Some(msg_unsupported_method())
        }
        // RAR 5: 압축 알고리즘 버전 1 (RAR 7)
        Format::Rar5 if entry.unpack_version > 50 => Some(msg_unsupported_method()),
        _ => None,
    }
}

fn timestamp(t: &rar_reader::DateTime) -> Option<Timestamp> {
    if t.utc {
        let secs = t.unix_seconds();
        let secs = u64::try_from(secs).ok()?;
        Some(Timestamp::System(
            UNIX_EPOCH + Duration::new(secs, t.nanosecond.min(999_999_999)),
        ))
    } else {
        Some(Timestamp::Local(CivilDateTime {
            year: u16::try_from(t.year).ok()?,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
        }))
    }
}

/// 취소되면 쓰기를 멈추고, 한도를 넘으면 실패하는 출력.
struct LimitedSink<'a> {
    out: Vec<u8>,
    limit: u64,
    cancel: &'a CancelToken,
    discard: bool,
}

impl Write for LimitedSink<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        if !self.discard {
            if self.out.len() as u64 + buf.len() as u64 > self.limit {
                return Err(io::Error::from(io::ErrorKind::FileTooLarge));
            }
            self.out.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RarBackend {
    pub fn open(path: &Path) -> Result<Self> {
        let archive = Archive::open_path(path, limits()).map_err(open_error)?;
        Ok(Self {
            archive,
            index: HashMap::new(),
            next_solid: 0,
            restarts: 0,
        })
    }

    fn solid_rar5(&self) -> bool {
        self.archive.format() == Format::Rar5 && self.archive.is_solid()
    }

    fn extract(
        &mut self,
        index: usize,
        limit: u64,
        cancel: &CancelToken,
        discard: bool,
    ) -> Result<Vec<u8>> {
        let size = self.archive.entries()[index].size;
        if !discard && size > limit {
            return Err(SourceError::user(msg_too_large()));
        }
        let mut sink = LimitedSink {
            out: if discard {
                Vec::new()
            } else {
                Vec::with_capacity(super::initial_capacity(
                    i64::try_from(size).unwrap_or(i64::MAX),
                    limit,
                ))
            },
            limit,
            cancel,
            discard,
        };
        if cancel.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
        self.archive.extract(index, &mut sink).map_err(read_error)?;
        Ok(sink.out)
    }
}

impl Backend for RarBackend {
    fn is_solid(&self) -> bool {
        self.solid_rar5()
    }

    fn entries(&mut self, cancel: &CancelToken) -> Result<Vec<RawEntry>> {
        let format = self.archive.format();
        self.index.clear();
        let mut list = Vec::new();
        for (i, entry) in self.archive.entries().iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            if !entry.is_file() {
                continue;
            }
            // RAR 5 파일 버전 기록(`;N`)이 붙은 이전 버전은 건너뛴다 (최신 버전만 보여 준다).
            if entry.file_version.is_some() {
                continue;
            }
            let key = normalize_key(&entry.name);
            self.index.entry(key.clone()).or_insert(i);
            list.push(RawEntry {
                key,
                size: entry.size,
                modified: entry.modified.as_ref().and_then(timestamp),
                unsupported: unsupported_reason(format, entry),
            });
        }
        Ok(list)
    }

    fn read(&mut self, key: &str, ctx: &ReadContext<'_>) -> Result<Arc<[u8]>> {
        let target = *self
            .index
            .get(key)
            .ok_or_else(|| SourceError::user(msg_entry_not_found()))?;

        if !self.solid_rar5() {
            return Ok(self
                .extract(target, ctx.max_entry_bytes, ctx.cancel, false)?
                .into());
        }

        // 솔리드: 이미 지나간 항목이면 처음부터 다시 푼다 (rar-reader 가 스트림을 다시 시작한다).
        if target < self.next_solid {
            self.next_solid = 0;
        }
        if self.next_solid == 0 {
            self.restarts += 1; // 스트림을 처음부터 푼다 (첫 읽기 포함, 7z 와 같은 기준)
        }
        let keys: HashMap<usize, String> = self
            .index
            .iter()
            .filter(|&(_, &i)| i >= self.next_solid && i < target)
            .map(|(k, &i)| (i, k.clone()))
            .collect();
        for i in self.next_solid..target {
            let entry = &self.archive.entries()[i];
            if !entry.is_file() || entry.size == 0 {
                continue;
            }
            // 지나가는 항목도 순서대로 풀어야 다음 항목을 풀 수 있다. 목록의 이미지면 캐시에 담는다.
            let wanted = keys
                .get(&i)
                .filter(|k| ctx.wanted.contains(*k) && ctx.cache.get(k).is_none());
            match wanted {
                Some(k) => {
                    let data = self.extract(i, ctx.max_entry_bytes, ctx.cancel, false)?;
                    ctx.cache.add(k, data.into());
                }
                None => {
                    self.extract(i, u64::MAX, ctx.cancel, true)?;
                }
            }
            self.next_solid = i + 1;
        }
        let data = self.extract(target, ctx.max_entry_bytes, ctx.cancel, false);
        // 실패(취소 등)하면 스트림 위치를 알 수 없으므로 다음에는 처음부터 다시 푼다.
        self.next_solid = if data.is_ok() { target + 1 } else { usize::MAX };
        Ok(data?.into())
    }

    fn restarts(&self) -> usize {
        self.restarts
    }
}
