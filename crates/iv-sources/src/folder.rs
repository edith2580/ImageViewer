//! 일반 폴더의 이미지 파일 (하위 폴더 제외) (C# `FolderImageSource`).
//! 폴더 감시는 iv-app 이 `notify` 로 한다 (`watch.rs`).

use iv_core::t;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use iv_core::{
    CancelToken, ImageInfo, ImageSourceInfo, ImageSourceType, Timestamp, format, natural_sort,
};

use crate::{ImageData, ImageSource, Result, SourceError};

pub struct FolderSource {
    folder: PathBuf,
    info: ImageSourceInfo,
}

impl FolderSource {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        let info = ImageSourceInfo::new(folder.clone(), ImageSourceType::File);
        Self { folder, info }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

/// 숨김 · 시스템 파일은 목록에서 뺀다 (Windows 속성, 그 밖의 OS 는 '.' 으로 시작하는 이름 — .NET 과 같은 규칙).
fn is_hidden(name: &str, metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        const SYSTEM: u32 = 0x4;
        let _ = name;
        metadata.file_attributes() & (HIDDEN | SYSTEM) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        name.starts_with('.')
    }
}

impl ImageSource for FolderSource {
    fn info(&self) -> &ImageSourceInfo {
        &self.info
    }

    fn list_images(&self, cancel: &CancelToken) -> Result<Vec<ImageInfo>> {
        if !self.folder.is_dir() {
            return Err(SourceError::user(t!("error.folder_not_found")));
        }

        let entries = fs::read_dir(&self.folder).map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied => {
                SourceError::user_with(t!("error.folder_access_denied"), e)
            }
            _ => SourceError::user_with(t!("error.folder_read"), e),
        })?;

        let mut list = Vec::new();
        for entry in entries {
            if cancel.is_cancelled() {
                return Err(SourceError::Cancelled);
            }
            // 접근할 수 없는 항목은 건너뛴다 (C# IgnoreInaccessible)
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if !format::is_supported_extension(&name) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() || is_hidden(&name, &metadata) {
                continue;
            }
            let modified = metadata.modified().ok().map(Timestamp::System);
            list.push(ImageInfo::file(entry.path(), metadata.len(), modified));
        }

        list.sort_by(|a, b| natural_sort::compare(&a.name, &b.name));
        Ok(list)
    }

    fn open_image(&self, image: &ImageInfo, _cancel: &CancelToken) -> Result<ImageData> {
        File::open(&image.full_path)
            .map(ImageData::File)
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => SourceError::user_with(t!("error.file_not_found"), e),
                ErrorKind::PermissionDenied => {
                    SourceError::user_with(t!("error.file_access_denied"), e)
                }
                _ => SourceError::user_with(t!("error.file_open"), e),
            })
    }
}
