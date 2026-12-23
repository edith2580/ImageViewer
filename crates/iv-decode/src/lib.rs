//! 이미지 디코딩 · 메타 정보 · 필터 · 렌더링 · 썸네일 (C# `ImageLoaderService` · `ImageRenderService` ·
//! `ImageFilterService` · `ThumbnailService` · `ExifReader` · `MetadataReader` · `AnimationSource`).
//!
//! C# 판의 Magick.NET · SkiaSharp 대신 순수 Rust 디코더(image, jxl-oxide, hayro-jpeg2000, heic-decoder,
//! rav1d, rawler, psd)와 mozjpeg(축소 · CMYK JPEG), lcms2(색 관리)를 쓴다.
//!
//! 픽셀은 8bit RGBA(알파 곱하지 않음) 로 다룬다. 화면 색 공간 변환은 디코딩할 때 한 번 한다.

mod animation;
mod decode;
mod detect;
mod exif_items;
mod filter;
mod formats;
mod jpeg;
mod loader;
mod metadata;
mod render;
mod thumbnail;
mod tiff_pages;
mod webp_frames;
mod work;

use iv_core::{t, tf};
use std::fmt;

pub use animation::{AnimationSource, normalize_delays};
pub use decode::{DecodeOptions, DecodeResult, decode};
pub use detect::{Kind, RAW_EXTENSIONS, sniff};
pub use exif_items::{format_exif_date, format_exposure};
pub use filter::{apply_filter, filter_display_name};
pub use image::RgbaImage;
pub use jpeg::jpeg_scale_hint;
pub use loader::{DecodedImage, ImageLoader};
pub use metadata::{MAX_VALUE_LENGTH, MAX_VALUE_LINES, decode_user_comment, decode_xp, truncate};
pub use render::{GPU_SCALE_THRESHOLD, Renderer, apply_transform, needs_cpu_resize, resize_rgba};
pub use thumbnail::{ThumbnailCallback, ThumbnailService, create_thumbnail};
pub use work::{PriorityGate, SharedWork};

/// 애니메이션 · 다중 페이지 이미지의 최대 프레임 수.
pub const MAX_FRAMES: usize = 1000;

/// 디코딩 실패. 메시지는 사용자에게 그대로 보여 준다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Cancelled,
    Failed(String),
}

impl DecodeError {
    pub fn failed(message: impl Into<String>) -> Self {
        DecodeError::Failed(message.into())
    }

    pub fn message(&self) -> &str {
        match self {
            DecodeError::Cancelled => t!("error.cancelled"),
            DecodeError::Failed(m) => m,
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for DecodeError {}

impl From<iv_sources::SourceError> for DecodeError {
    fn from(e: iv_sources::SourceError) -> Self {
        match e {
            iv_sources::SourceError::Cancelled => DecodeError::Cancelled,
            other => DecodeError::Failed(other.message().to_owned()),
        }
    }
}

pub type Result<T, E = DecodeError> = std::result::Result<T, E>;

pub(crate) fn msg_corrupt() -> &'static str {
    t!("error.corrupt")
}
pub(crate) fn msg_no_codec() -> &'static str {
    t!("error.no_codec")
}
pub(crate) fn msg_no_memory() -> &'static str {
    t!("error.out_of_memory")
}
pub(crate) fn msg_undecodable() -> &'static str {
    t!("error.undecodable")
}

/// `image` 크레이트 오류를 사용자 메시지로 (C# `DescribeMagickError`).
pub(crate) fn describe_image_error(e: &image::ImageError) -> DecodeError {
    use image::ImageError as E;
    let message = match e {
        E::Decoding(_) => msg_corrupt(),
        E::Unsupported(_) => msg_no_codec(),
        E::Limits(_) => msg_no_memory(),
        E::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof => msg_corrupt(),
        E::IoError(io) if io.kind() == std::io::ErrorKind::OutOfMemory => msg_no_memory(),
        _ => msg_undecodable(),
    };
    DecodeError::failed(message)
}

/// 천 단위 쉼표 (C# "N0").
pub(crate) fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 디코딩 전 픽셀 수 검사 (C# `EnsureWithinPixelLimit`).
pub fn ensure_within_pixel_limit(width: u64, height: u64, max_pixels: u64) -> Result<()> {
    if width.saturating_mul(height) > max_pixels {
        return Err(DecodeError::Failed(tf!(
            "error.image_too_large",
            width = group_digits(width),
            height = group_digits(height),
            limit = group_digits(max_pixels / 1_000_000)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
