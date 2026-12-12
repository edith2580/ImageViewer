//! ZIP · CBZ.
//!
//! 파일명 인코딩: UTF-8 표시가 없는 ZIP 은 OEM 코드 페이지(한국어 Windows 는 CP949)로 만든 경우가 많다.
//! 이름이 올바른 UTF-8 이면 그대로 쓰고(표시 없이 UTF-8 로 만든 ZIP 포함), 아니면 시스템 OEM 인코딩으로 읽는다.
//! OEM 인코딩을 알 수 없으면 ZIP 표준(CP437)으로 읽는다.

use iv_core::t;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use encoding_rs::Encoding;
use iv_core::{CivilDateTime, Timestamp};
use zip::ZipArchive;
use zip::result::ZipError;

use super::{
    Backend, RawEntry, ReadContext, msg_entry_corrupt, msg_entry_encrypted, msg_entry_not_found,
    msg_open_failed, normalize_key, read_all,
};
use crate::{Result, SourceError};
use iv_core::CancelToken;

pub(crate) struct ZipBackend {
    archive: ZipArchive<BufReader<File>>,
    index_of: HashMap<String, usize>,
}

impl ZipBackend {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        let archive = ZipArchive::new(BufReader::new(file))
            .map_err(|e| SourceError::user_with(msg_open_failed(), e))?;
        Ok(Self {
            archive,
            index_of: HashMap::new(),
        })
    }
}

impl Backend for ZipBackend {
    fn is_solid(&self) -> bool {
        false
    }

    fn entries(&mut self, cancel: &CancelToken) -> Result<Vec<RawEntry>> {
        let oem = oem_encoding();
        let mut list = Vec::with_capacity(self.archive.len());
        self.index_of.clear();
        for i in 0..self.archive.len() {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            let file = self.archive.by_index_raw(i).map_err(|e| {
                SourceError::user_with(t!("error.archive_damaged_or_unsupported"), e)
            })?;
            if file.is_dir() {
                continue;
            }
            let cp437 = file
                .name()
                .map(|n| n.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(file.name_raw()).into_owned());
            let key = normalize_key(&decode_name(file.name_raw(), &cp437, oem));
            let modified = file.last_modified().map(|t| {
                Timestamp::Local(CivilDateTime {
                    year: t.year(),
                    month: t.month(),
                    day: t.day(),
                    hour: t.hour(),
                    minute: t.minute(),
                    second: t.second(),
                })
            });
            self.index_of.entry(key.clone()).or_insert(i);
            list.push(RawEntry {
                key,
                size: file.size(),
                modified,
                unsupported: file.encrypted().then_some(msg_entry_encrypted()),
            });
        }
        Ok(list)
    }

    fn read(&mut self, key: &str, ctx: &ReadContext<'_>) -> Result<Arc<[u8]>> {
        let index = *self
            .index_of
            .get(key)
            .ok_or_else(|| SourceError::user(msg_entry_not_found()))?;
        let mut file = self.archive.by_index(index).map_err(|e| match e {
            ZipError::UnsupportedArchive(msg) if msg.to_ascii_lowercase().contains("password") => {
                SourceError::user(msg_entry_encrypted())
            }
            other => SourceError::user_with(msg_entry_corrupt(), other),
        })?;
        let size = file.size();
        let cancel = ctx.cancel.clone();
        read_all(&mut file, size, ctx.max_entry_bytes, &move || {
            cancel.is_cancelled()
        })
        .map(Arc::from)
    }
}

/// 이름 바이트를 읽는다: UTF-8 이면 그대로, 아니면 OEM 인코딩, 그것도 없으면 zip 이 CP437 로 읽은 값.
fn decode_name(raw: &[u8], cp437_name: &str, oem: Option<&'static Encoding>) -> String {
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.to_owned();
    }
    match oem {
        Some(encoding) => encoding.decode_without_bom_handling(raw).0.into_owned(),
        None => cp437_name.to_owned(),
    }
}

/// 시스템 OEM 코드 페이지에 맞는 인코딩 (encoding_rs 에 있는 것만).
fn oem_encoding() -> Option<&'static Encoding> {
    encoding_for_code_page(oem_code_page()?)
}

fn encoding_for_code_page(code_page: u32) -> Option<&'static Encoding> {
    match code_page {
        949 => Some(encoding_rs::EUC_KR), // WHATWG EUC-KR = CP949 (확장 완성형 포함)
        932 => Some(encoding_rs::SHIFT_JIS),
        936 => Some(encoding_rs::GBK),
        950 => Some(encoding_rs::BIG5),
        866 => Some(encoding_rs::IBM866),
        _ => None, // 437 등은 zip 크레이트의 CP437 해석을 쓴다
    }
}

#[cfg(windows)]
fn oem_code_page() -> Option<u32> {
    // SAFETY: 인수가 없는 단순 조회 함수.
    Some(unsafe { windows_sys::Win32::Globalization::GetOEMCP() })
}

/// Windows 가 아니면 로캘로 추정한다 (.NET 의 CultureInfo.TextInfo.OEMCodePage 와 같은 값).
#[cfg(not(windows))]
fn oem_code_page() -> Option<u32> {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))?;
    let l = locale.to_ascii_lowercase();
    Some(if l.starts_with("ko") {
        949
    } else if l.starts_with("ja") {
        932
    } else if l.starts_with("zh_tw")
        || l.starts_with("zh_hk")
        || l.starts_with("zh-tw")
        || l.starts_with("zh-hk")
    {
        950
    } else if l.starts_with("zh") {
        936
    } else if l.starts_with("ru") {
        866
    } else {
        437
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp949_names_are_decoded_with_oem_encoding() {
        let (raw, _, _) = encoding_rs::EUC_KR.encode("표지/사진 01.jpg");
        assert!(std::str::from_utf8(&raw).is_err());
        assert_eq!(
            decode_name(&raw, "garbled", encoding_for_code_page(949)),
            "표지/사진 01.jpg"
        );
        assert_eq!(decode_name(&raw, "cp437", None), "cp437");
        assert_eq!(
            decode_name("이미지.png".as_bytes(), "x", encoding_for_code_page(949)),
            "이미지.png"
        );
    }
}
