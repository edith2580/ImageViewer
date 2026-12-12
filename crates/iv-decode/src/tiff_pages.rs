//! 다중 페이지 TIFF: 페이지 수 세기와 두 번째 이후 페이지 디코딩.
//! (첫 페이지는 `image` 크레이트의 TIFF 디코더가 읽는다. 그 디코더는 페이지를 고를 수 없다.)

use std::io::Cursor;

use image::RgbaImage;
use tiff::ColorType;
use tiff::decoder::{Decoder, DecodingResult};

use crate::{DecodeError, MAX_FRAMES, Result, msg_corrupt, msg_no_codec};

/// 페이지 수. 읽을 수 없으면 1.
pub(crate) fn count_pages(data: &[u8]) -> usize {
    let Ok(mut decoder) = Decoder::new(Cursor::new(data)) else {
        return 1;
    };
    let mut count = 1;
    while count < MAX_FRAMES && decoder.more_images() {
        if decoder.next_image().is_err() {
            break;
        }
        count += 1;
    }
    count
}

fn corrupt<E>(_: E) -> DecodeError {
    DecodeError::failed(msg_corrupt())
}

/// 페이지 하나의 결과. (회색조인지, 픽셀)
pub(crate) struct Page {
    pub image: RgbaImage,
    pub gray: bool,
    pub cmyk: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
}

/// `page` 번째(0부터) 페이지를 RGBA 로 읽는다. 크기는 `check` 로 먼저 검사한다.
pub(crate) fn decode_page(
    data: &[u8],
    page: usize,
    check: &dyn Fn(u32, u32) -> Result<()>,
) -> Result<Page> {
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(corrupt)?;
    decoder.seek_to_image(page).map_err(corrupt)?;
    let (width, height) = decoder.dimensions().map_err(corrupt)?;
    check(width, height)?;
    let color = decoder.colortype().map_err(corrupt)?;
    let icc = decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).ok();
    let result = decoder.read_image().map_err(corrupt)?;

    // 8bit 로 줄인 표본
    let samples: Vec<u8> = match result {
        DecodingResult::U8(v) => v,
        DecodingResult::U16(v) => v.iter().map(|&s| (s >> 8) as u8).collect(),
        DecodingResult::F32(v) => v
            .iter()
            .map(|&s| (s.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
        _ => return Err(DecodeError::failed(msg_no_codec())),
    };
    let pixels = width as usize * height as usize;
    let channels = match color {
        ColorType::Gray(_) => 1,
        ColorType::GrayA(_) => 2,
        ColorType::RGB(_) => 3,
        ColorType::RGBA(_) | ColorType::CMYK(_) => 4,
        ColorType::CMYKA(_) => 5,
        _ => return Err(DecodeError::failed(msg_no_codec())),
    };
    if samples.len() < pixels * channels {
        return Err(DecodeError::failed(msg_corrupt()));
    }

    if matches!(color, ColorType::CMYK(_) | ColorType::CMYKA(_)) {
        let cmyk: Vec<u8> = samples
            .chunks_exact(channels)
            .take(pixels)
            .flat_map(|p| [p[0], p[1], p[2], p[3]])
            .collect();
        return Ok(Page {
            image: RgbaImage::new(width, height),
            gray: false,
            cmyk: Some(cmyk),
            icc,
        });
    }

    let mut rgba = Vec::with_capacity(pixels * 4);
    for p in samples.chunks_exact(channels).take(pixels) {
        match channels {
            1 => rgba.extend_from_slice(&[p[0], p[0], p[0], 255]),
            2 => rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]),
            3 => rgba.extend_from_slice(&[p[0], p[1], p[2], 255]),
            _ => rgba.extend_from_slice(&p[..4]),
        }
    }
    let image = RgbaImage::from_raw(width, height, rgba).ok_or_else(|| corrupt(()))?;
    Ok(Page {
        image,
        gray: channels <= 2,
        cmyk: None,
        icc,
    })
}
