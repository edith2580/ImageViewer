//! 이미지 항목 · 소스 정보 · 공용 열거형 (C# `Models/*`).

use crate::t;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// JSON 에서 C# `JsonStringEnumConverter` 처럼 읽고 쓰는 열거형을 만든다:
/// 이름 문자열(대소문자 무시) 또는 정수 값을 읽고, 이름 문자열로 쓴다.
macro_rules! string_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$vmeta:meta])* $variant:ident = $value:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        $vis enum $name { $($(#[$vmeta])* $variant = $value,)+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            pub fn name(self) -> &'static str {
                match self { $($name::$variant => stringify!($variant),)+ }
            }

            pub fn from_name(text: &str) -> Option<Self> {
                $(if text.trim().eq_ignore_ascii_case(stringify!($variant)) { return Some($name::$variant); })+
                None
            }

            pub fn from_value(value: i64) -> Option<Self> {
                match value { $($value => Some($name::$variant),)+ _ => None }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.name())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                use serde::de::Error;
                match serde_json::Value::deserialize(d)? {
                    serde_json::Value::String(s) => $name::from_name(&s)
                        .ok_or_else(|| D::Error::custom(format!("unknown {} value: {s}", stringify!($name)))),
                    serde_json::Value::Number(n) => n.as_i64().and_then($name::from_value)
                        .ok_or_else(|| D::Error::custom(format!("unknown {} value: {n}", stringify!($name)))),
                    other => Err(D::Error::custom(format!("invalid {} value: {other}", stringify!($name)))),
                }
            }
        }
    };
}

string_enum! {
    /// 이미지 크기 조절 모드 (단축키 0 / 7 / 8 / 9).
    pub enum DisplayMode {
        Original = 0,
        FitWidth = 1,
        FitHeight = 2,
        /// 비율을 유지한 채 이미지 전체를 창에 맞춰 최대한 크게 표시 (잘리지 않음).
        Fill = 3,
    }
}

string_enum! {
    /// 화면 색 관리: 이미지를 어떤 색 공간으로 변환해 모니터에 보낼지.
    pub enum ColorManagementMode {
        Auto = 0,
        Srgb = 1,
        DisplayP3 = 2,
        AdobeRgb = 3,
    }
}

string_enum! {
    /// 화면 표시용 이미지 필터 (단축키 U / I / S).
    pub enum ImageFilter {
        None = 0,
        Smooth = 1,
        SmoothSharpen = 2,
    }
}

string_enum! {
    pub enum SlideShowMode {
        Sequential = 0,
        Random = 1,
    }
}

string_enum! {
    /// 슬라이드쇼에서 다음 이미지로 넘어갈 때의 전환 효과. `Random` 은 넘길 때마다 나머지 중 하나를 고른다.
    pub enum SlideTransition {
        None = 0,
        Fade = 1,
        Push = 2,
        Wipe = 3,
        ZoomFade = 4,
        Split = 5,
        Blinds = 7,
        Checkerboard = 8,
        SoftWipe = 9,
        Iris = 10,
        Random = 6,
    }
}

string_enum! {
    pub enum MouseWheelAction {
        Zoom = 0,
        Navigate = 1,
    }
}

string_enum! {
    pub enum ViewerBackground {
        Black = 0,
        DarkGray = 1,
        Gray = 2,
        White = 3,
        Checkerboard = 4,
    }
}

string_enum! {
    /// 코믹 뷰어(2페이지 보기) 페이지 방향.
    pub enum ComicReadingDirection {
        /// 좌 → 우 ([1p, 2p]).
        LeftToRight = 0,
        /// 우 → 좌 ([2p, 1p]).
        RightToLeft = 1,
    }
}

/// 이미지가 들어 있는 곳.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageSourceType {
    File,
    /// 압축 파일 안의 항목 (ZIP · CBZ · 7z · CB7 · RAR · CBR · TAR · CBT).
    Archive,
}

/// 날짜와 시각 (시간대 정보가 없는 값). ZIP 항목의 DOS 시각처럼 지역 시각으로만 적힌 값에 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// 파일 · 항목의 수정 시각.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timestamp {
    /// 절대 시각 (파일 시스템, 7z, TAR).
    System(SystemTime),
    /// 시간대 없는 지역 시각 (ZIP).
    Local(CivilDateTime),
}

/// 이미지 목록의 항목. 일반 파일과 압축 파일 안의 항목을 같은 형태로 표현한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    /// 파일명 (압축 파일 항목은 마지막 경로 요소).
    pub name: String,
    pub source_type: ImageSourceType,
    /// 일반 파일의 전체 경로. 압축 파일 항목은 압축 파일 경로.
    pub full_path: PathBuf,
    /// 압축 파일 안의 경로 ('/' 구분). 일반 파일은 None.
    pub entry_path: Option<String>,
    /// 파일 크기 (압축 파일 항목은 압축 해제 크기).
    pub size: u64,
    pub modified_at: Option<Timestamp>,
    pub is_supported: bool,
    pub unsupported_reason: Option<String>,
}

impl ImageInfo {
    pub fn file(path: impl Into<PathBuf>, size: u64, modified_at: Option<Timestamp>) -> Self {
        let full_path = path.into();
        let name = full_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            name,
            source_type: ImageSourceType::File,
            full_path,
            entry_path: None,
            size,
            modified_at,
            is_supported: true,
            unsupported_reason: None,
        }
    }

    pub fn archive_entry(
        archive: impl Into<PathBuf>,
        entry_path: impl Into<String>,
        size: u64,
        modified_at: Option<Timestamp>,
    ) -> Self {
        let entry_path = entry_path.into();
        let name = entry_path
            .rsplit('/')
            .next()
            .unwrap_or(&entry_path)
            .to_owned();
        Self {
            name,
            source_type: ImageSourceType::Archive,
            full_path: archive.into(),
            entry_path: Some(entry_path),
            size,
            modified_at,
            is_supported: true,
            unsupported_reason: None,
        }
    }

    /// 읽을 수 없는 항목으로 표시한다 (목록에는 남기고 이유를 보여 준다).
    pub fn unsupported(mut self, reason: impl Into<String>) -> Self {
        self.is_supported = false;
        self.unsupported_reason = Some(reason.into());
        self
    }

    /// 목록 · 정렬에 쓰는 표시 경로 (압축 파일은 안쪽 경로, 파일은 파일명).
    pub fn display_path(&self) -> &str {
        self.entry_path.as_deref().unwrap_or(&self.name)
    }

    /// 캐시 키로 쓰는 고유 식별자 (C# 과 같은 형식, 압축 파일은 예전 이름 "zip" 을 유지).
    pub fn key(&self) -> String {
        match self.source_type {
            ImageSourceType::Archive => format!(
                "zip|{}|{}",
                self.full_path.display(),
                self.entry_path.as_deref().unwrap_or_default()
            ),
            ImageSourceType::File => format!("file|{}", self.full_path.display()),
        }
    }
}

/// 지금 열려 있는 이미지 소스(폴더 또는 압축 파일) 정보.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageSourceInfo {
    pub path: PathBuf,
    pub source_type: ImageSourceType,
}

impl ImageSourceInfo {
    pub fn new(path: impl Into<PathBuf>, source_type: ImageSourceType) -> Self {
        Self {
            path: path.into(),
            source_type,
        }
    }

    pub fn display_name(&self) -> String {
        let trimmed = trim_trailing_separator(&self.path);
        match trimmed.file_name() {
            Some(name) if !name.is_empty() => name.to_string_lossy().into_owned(),
            _ => self.path.display().to_string(),
        }
    }

    pub fn label(&self) -> &'static str {
        match self.source_type {
            ImageSourceType::Archive => t!("common.archive"),
            ImageSourceType::File => t!("common.folder"),
        }
    }
}

fn trim_trailing_separator(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// 정보 패널의 한 줄. `is_header` 이면 구역 제목.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataItem {
    pub label: String,
    pub value: String,
    pub is_header: bool,
    /// "메타 정보" 구역의 항목. 클릭하면 클립보드에 복사한다.
    pub is_copyable: bool,
    /// 잘리지 않은 원래 값 (복사할 때 쓴다).
    pub full_value: Option<String>,
}

impl MetadataItem {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            is_header: false,
            is_copyable: false,
            full_value: None,
        }
    }

    pub fn header(title: impl Into<String>) -> Self {
        Self {
            is_header: true,
            ..Self::new(title, "")
        }
    }

    pub fn copy_value(&self) -> &str {
        self.full_value.as_deref().unwrap_or(&self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_csharp_format() {
        let f = ImageInfo::file("C:/a/b.jpg", 1, None);
        assert_eq!(f.key(), "file|C:/a/b.jpg");
        assert_eq!(f.name, "b.jpg");
        let z = ImageInfo::archive_entry("C:/a/c.zip", "dir/p01.png", 1, None);
        assert_eq!(z.key(), "zip|C:/a/c.zip|dir/p01.png");
        assert_eq!(z.name, "p01.png");
        assert_eq!(z.display_path(), "dir/p01.png");
    }

    #[test]
    fn source_display_name_ignores_trailing_separator() {
        assert_eq!(
            ImageSourceInfo::new("C:/pics/", ImageSourceType::File).display_name(),
            "pics"
        );
        assert_eq!(
            ImageSourceInfo::new("D:/b.cbz", ImageSourceType::Archive).label(),
            "압축 파일"
        );
    }

    #[test]
    fn enums_read_names_case_insensitively_and_numbers() {
        let m: DisplayMode = serde_json::from_str("\"fitwidth\"").unwrap();
        assert_eq!(m, DisplayMode::FitWidth);
        let m: DisplayMode = serde_json::from_str("3").unwrap();
        assert_eq!(m, DisplayMode::Fill);
        assert!(serde_json::from_str::<DisplayMode>("\"Bogus\"").is_err());
        assert_eq!(
            serde_json::to_string(&ViewerBackground::DarkGray).unwrap(),
            "\"DarkGray\""
        );
    }
}
