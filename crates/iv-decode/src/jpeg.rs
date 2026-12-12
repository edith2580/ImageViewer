//! JPEG: 마커 읽기, 축소 디코딩(libjpeg 의 1/8 ~ 7/8), CMYK.
//!
//! 화면 크기로만 볼 때는 mozjpeg(libjpeg-turbo 계열)의 DCT 축소로 필요한 크기까지만 디코딩한다 (C# 의 "jpeg:size").
//! 원본 크기 디코딩은 더 빠른 zune-jpeg(`image` 크레이트)이 맡는다.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::{DecodeError, Result, msg_corrupt};

/// libjpeg 축소 디코딩 비율(n/8)을 필요한 크기 이상이 되도록 고른다. 축소 효과가 없으면(n = 8) None.
pub(crate) fn scale_numerator(
    stored_width: u32,
    stored_height: u32,
    required: (u32, u32),
) -> Option<u8> {
    if stored_width == 0 || stored_height == 0 {
        return None;
    }
    let ratio =
        (required.0 as f64 / stored_width as f64).max(required.1 as f64 / stored_height as f64);
    let n = (ratio * 8.0 - 1e-9).ceil() as i64;
    if n >= 8 {
        return None;
    }
    Some(n.max(1) as u8)
}

/// C# `JpegScaleHint`: 축소 비율 n/8 이 나오도록 ImageMagick 에 넘기던 "jpeg:size" 값.
/// Rust 판은 비율을 직접 쓰지만, 같은 결과 크기가 나오는지 시험하려고 남겨 둔다.
pub fn jpeg_scale_hint(
    stored_width: u32,
    stored_height: u32,
    required: (u32, u32),
) -> Option<(u32, u32)> {
    let n = scale_numerator(stored_width, stored_height, required)? as f64;
    Some((
        (stored_width as f64 * n / 8.0).ceil() as u32 + 1,
        (stored_height as f64 * n / 8.0).ceil() as u32 + 1,
    ))
}

/// 축소 디코딩 결과 크기 (libjpeg: ceil(크기 × n / 8)).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn scaled_size(width: u32, height: u32, n: u8) -> (u32, u32) {
    (
        (width as u64 * n as u64).div_ceil(8) as u32,
        (height as u64 * n as u64).div_ceil(8) as u32,
    )
}

/// 메타 정보로 쓰는 JPEG 마커.
#[derive(Default, Debug)]
pub(crate) struct JpegMarkers {
    /// COM 마커 (주석).
    pub comments: Vec<String>,
    /// Adobe APP14: CMYK 값이 반전되어 저장되었다 (Photoshop).
    pub adobe: bool,
    /// SOF 의 크기와 성분 수.
    pub width: u32,
    pub height: u32,
    pub components: u8,
}

/// SOS 전까지 마커를 읽는다. 손상되었으면 읽은 데까지.
pub(crate) fn scan_markers(data: &[u8]) -> JpegMarkers {
    let mut markers = JpegMarkers::default();
    let mut pos = 2;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            break;
        }
        let marker = data[pos + 1];
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            pos += 2;
            continue;
        }
        let length = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
        if length < 2 || pos + 2 + length > data.len() {
            break;
        }
        let body = &data[pos + 4..pos + 2 + length];
        match marker {
            0xFE => {
                let text = decode_text(body);
                if !text.trim().is_empty() {
                    markers.comments.push(text);
                }
            }
            0xEE if body.starts_with(b"Adobe") => markers.adobe = true,
            0xC0..=0xCF if marker != 0xC4 && marker != 0xC8 && marker != 0xCC => {
                if body.len() >= 6 {
                    markers.height = u16::from_be_bytes([body[1], body[2]]) as u32;
                    markers.width = u16::from_be_bytes([body[3], body[4]]) as u32;
                    markers.components = body[5];
                }
            }
            0xDA | 0xD9 => break,
            _ => {}
        }
        pos += 2 + length;
    }
    markers
}

/// 주석 바이트: UTF-8 이 아니면 Latin-1 로 읽는다.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let trimmed = bytes
        .iter()
        .rposition(|&b| b != 0)
        .map_or(&bytes[..0], |end| &bytes[..=end]);
    match std::str::from_utf8(trimmed) {
        Ok(s) => s.to_owned(),
        Err(_) => trimmed.iter().map(|&b| b as char).collect(),
    }
}

/// mozjpeg 디코딩 결과.
pub(crate) enum MozPixels {
    Rgba(Vec<u8>),
    /// CMYK 그대로 (픽셀당 4바이트). 색 변환은 호출하는 쪽에서.
    Cmyk(Vec<u8>),
}

pub(crate) struct MozDecoded {
    pub width: u32,
    pub height: u32,
    pub pixels: MozPixels,
}

/// mozjpeg 로 n/8 크기로 디코딩한다 (n = 8 이면 원본). CMYK · YCCK 는 CMYK 로 꺼낸다.
/// libjpeg 의 오류는 패닉으로 전달되므로 여기서 받아 사용자 메시지로 바꾼다.
pub(crate) fn decode_moz(data: &[u8], numerator: u8) -> Result<MozDecoded> {
    let result = catch_unwind(AssertUnwindSafe(|| -> std::io::Result<MozDecoded> {
        let mut decompress = mozjpeg::Decompress::with_markers(&[]).from_mem(data)?;
        decompress.scale(numerator.clamp(1, 8));
        let cmyk = matches!(
            decompress.color_space(),
            mozjpeg::ColorSpace::JCS_CMYK | mozjpeg::ColorSpace::JCS_YCCK
        );
        if cmyk {
            let mut started = decompress.to_colorspace(mozjpeg::ColorSpace::JCS_CMYK)?;
            let (width, height) = (started.width() as u32, started.height() as u32);
            let pixels = started.read_scanlines::<u8>()?;
            started.finish()?;
            Ok(MozDecoded {
                width,
                height,
                pixels: MozPixels::Cmyk(pixels),
            })
        } else {
            let mut started = decompress.rgba()?;
            let (width, height) = (started.width() as u32, started.height() as u32);
            let pixels = started.read_scanlines::<u8>()?;
            started.finish()?;
            Ok(MozDecoded {
                width,
                height,
                pixels: MozPixels::Rgba(pixels),
            })
        }
    }));
    match result {
        Ok(Ok(decoded)) => {
            let expected = decoded.width as usize * decoded.height as usize * 4;
            let len = match &decoded.pixels {
                MozPixels::Rgba(p) | MozPixels::Cmyk(p) => p.len(),
            };
            if len < expected {
                return Err(DecodeError::failed(msg_corrupt()));
            }
            Ok(decoded)
        }
        _ => Err(DecodeError::failed(msg_corrupt())),
    }
}
