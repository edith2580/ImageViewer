//! TAR · CBT (압축하지 않은 tar). 목록을 읽을 때 각 항목 데이터의 위치를 기억해 두고, 읽을 때는 그 위치로 바로 이동한다.

use iv_core::t;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use iv_core::{CancelToken, Timestamp};

use super::{
    Backend, RawEntry, ReadContext, msg_entry_corrupt, msg_entry_not_found, msg_open_failed,
    normalize_key, read_all,
};
use crate::{Result, SourceError};

/// tar 헤더처럼 보이는지: POSIX/GNU 표시("ustar") 또는 올바른 헤더 체크섬.
pub(crate) fn looks_like_tar(header: &[u8]) -> bool {
    if header.len() < 512 {
        return false;
    }
    if &header[257..262] == b"ustar" {
        return true;
    }
    // 오래된 v7 tar: 체크섬 필드(148..156, 8진수)가 체크섬 필드를 공백으로 본 헤더 바이트 합과 같다.
    let field = &header[148..156];
    let text: String = field
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect();
    let Ok(stored) = u32::from_str_radix(text.trim(), 8) else {
        return false;
    };
    let sum: u32 = header[..512]
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                b' ' as u32
            } else {
                b as u32
            }
        })
        .sum();
    stored == sum && header[0] != 0
}

struct Location {
    offset: u64,
    size: u64,
}

pub(crate) struct TarBackend {
    file: BufReader<File>,
    locations: HashMap<String, Location>,
}

impl TarBackend {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        Ok(Self {
            file: BufReader::new(file),
            locations: HashMap::new(),
        })
    }
}

impl Backend for TarBackend {
    fn is_solid(&self) -> bool {
        false
    }

    fn entries(&mut self, cancel: &CancelToken) -> Result<Vec<RawEntry>> {
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        self.locations.clear();
        let mut list = Vec::new();
        let mut archive = tar::Archive::new(&mut self.file);
        let entries = archive
            .entries_with_seek()
            .map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        for entry in entries {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            let entry = entry.map_err(|e| {
                SourceError::user_with(t!("error.archive_damaged_or_unsupported"), e)
            })?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let Ok(path) = entry.path() else { continue };
            let key = normalize_key(&path.to_string_lossy());
            let size = entry.size();
            let modified = entry
                .header()
                .mtime()
                .ok()
                .map(|s| Timestamp::System(UNIX_EPOCH + Duration::from_secs(s)));
            self.locations.entry(key.clone()).or_insert(Location {
                offset: entry.raw_file_position(),
                size,
            });
            list.push(RawEntry {
                key,
                size,
                modified,
                unsupported: None,
            });
        }
        Ok(list)
    }

    fn read(&mut self, key: &str, ctx: &ReadContext<'_>) -> Result<Arc<[u8]>> {
        let loc = self
            .locations
            .get(key)
            .ok_or_else(|| SourceError::user(msg_entry_not_found()))?;
        self.file
            .seek(SeekFrom::Start(loc.offset))
            .map_err(|e| SourceError::user_with(msg_entry_corrupt(), e))?;
        let mut limited = (&mut self.file).take(loc.size);
        let cancel = ctx.cancel.clone();
        let data = read_all(&mut limited, loc.size, ctx.max_entry_bytes, &move || {
            cancel.is_cancelled()
        })?;
        if data.len() as u64 != loc.size {
            return Err(SourceError::user(t!("error.archive_truncated")));
        }
        Ok(data.into())
    }
}
