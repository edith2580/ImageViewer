//! 화면 색 관리 (C# `Services/Color`).
//!
//! - [`OutputColorProfile`]: 출력 색 공간 (sRGB · Display P3 · Adobe RGB · 모니터 ICC)
//! - [`resolve`] · [`ColorManager`]: 설정(자동 · 직접 선택)과 모니터 정보로 출력 색 공간을 정한다
//! - [`convert_rgba8`] · [`cmyk_to_rgba8`]: lcms2 로 픽셀을 변환한다 (ImageMagick 의 색 변환 대신)
//! - [`display`]: 창이 있는 모니터의 ICC 프로필과 Windows 자동 색 관리 · HDR 상태

pub mod display;
mod manager;
mod profile;
mod transform;

pub use manager::{ColorManager, DisplayColorInfo, resolve};
pub use profile::{OutputColorProfile, icc_description, looks_like_srgb};
pub use transform::{ColorError, ColorOutcome, cmyk_to_rgba8, convert_rgba8};

#[cfg(test)]
mod tests;
