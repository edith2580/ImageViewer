//! 이미지 소스: 폴더와 압축 파일(ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT)을 같은 방식으로 다룬다
//! (C# `Services/ImageSources/*`).
//!
//! - [`FolderSource`]: 폴더 안의 이미지 파일 (하위 폴더 제외)
//! - [`ArchiveSource`]: 압축을 풀어 두지 않고 항목을 읽는다. 푼 이미지는 크기 제한 LRU 캐시에 담는다
//!   (솔리드 256 MB, 그 외 128 MB). 솔리드 7z 는 블록을 한 번만 앞으로 읽는다.
//! - [`open`]: 경로(폴더 · 압축 파일 · 이미지 파일)로 소스를 만든다.

mod archive;
mod error;
mod folder;

use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iv_core::format;
use iv_core::{CancelToken, ImageInfo, ImageSourceInfo};

pub use archive::{
    ARCHIVE_CACHE_BYTES, ArchiveKind, ArchiveSource, EntryCache, MAX_ENTRY_BYTES_LIMIT,
    MAX_INITIAL_CAPACITY, SOLID_CACHE_BYTES,
};
pub use error::SourceError;
pub use folder::FolderSource;

pub type Result<T> = std::result::Result<T, SourceError>;

/// 폴더와 압축 파일을 같은 방식으로 다루기 위한 이미지 소스.
/// 여러 스레드(화면 표시 · 썸네일 · 미리 읽기)에서 동시에 불러도 된다.
pub trait ImageSource: Send + Sync {
    fn info(&self) -> &ImageSourceInfo;

    /// 소스 안의 이미지 목록 (자연 정렬 순서).
    fn list_images(&self, cancel: &CancelToken) -> Result<Vec<ImageInfo>>;

    /// 이미지 데이터를 연다. 반환값은 탐색(Seek)할 수 있다.
    fn open_image(&self, image: &ImageInfo, cancel: &CancelToken) -> Result<ImageData>;
}

/// 이미지 파일의 내용: 디스크의 파일이거나, 압축 파일에서 푼 메모리 데이터.
pub enum ImageData {
    File(File),
    Memory(Cursor<Arc<[u8]>>),
}

impl ImageData {
    pub fn from_bytes(bytes: Arc<[u8]>) -> Self {
        ImageData::Memory(Cursor::new(bytes))
    }

    /// 내용 전체를 읽는다 (메모리 데이터는 복사 없이 공유).
    pub fn into_bytes(self) -> io::Result<Arc<[u8]>> {
        match self {
            ImageData::Memory(cursor) => Ok(cursor.into_inner()),
            ImageData::File(mut file) => {
                let mut buf = Vec::new();
                file.read_to_end(&mut buf)?;
                Ok(buf.into())
            }
        }
    }
}

impl Read for ImageData {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            ImageData::File(f) => f.read(buf),
            ImageData::Memory(c) => c.read(buf),
        }
    }
}

impl Seek for ImageData {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            ImageData::File(f) => f.seek(pos),
            ImageData::Memory(c) => c.seek(pos),
        }
    }
}

/// [`open`] 의 결과: 소스와, 이미지 파일 경로로 열었을 때 처음 선택할 파일명.
pub struct OpenedSource {
    pub source: Box<dyn ImageSource>,
    pub initial_file_name: Option<String>,
}

/// 폴더, 압축 파일, 또는 이미지 파일 경로로 소스를 만든다 (C# `ImageSourceFactory`).
/// 이미지 파일이면 그 파일이 있는 폴더를 열고, 그 파일을 처음에 선택하게 한다.
pub fn open(path: &Path, max_entry_bytes: u64) -> Result<OpenedSource> {
    if path.is_dir() {
        return Ok(OpenedSource {
            source: Box::new(FolderSource::new(path)),
            initial_file_name: None,
        });
    }
    if !path.is_file() {
        return Err(SourceError::user("경로를 찾을 수 없습니다."));
    }
    if format::is_archive_file(path) {
        return Ok(OpenedSource {
            source: Box::new(ArchiveSource::new(path, max_entry_bytes)),
            initial_file_name: None,
        });
    }
    if format::is_supported_path(path) {
        let folder: PathBuf = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            Some(_) => PathBuf::from("."),
            None => return Err(SourceError::user("폴더 경로를 확인할 수 없습니다.")),
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return Ok(OpenedSource {
            source: Box::new(FolderSource::new(folder)),
            initial_file_name: name,
        });
    }
    Err(SourceError::user(
        "지원하지 않는 파일 형식입니다. 폴더, 압축 파일(ZIP · 7z · RAR · TAR) 또는 이미지 파일을 열어 주세요.",
    ))
}
