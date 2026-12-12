//! 공통 디코딩 절차 (C# `ImageLoaderService.Decode`).
//! 1) 빈 파일 · 스크립트/문서 거부 2) 내용으로 형식 판별 (확장자는 힌트)
//! 3) GIF / WebP 애니메이션은 첫 프레임만 디코딩 (나머지는 재생하며), 다중 페이지 TIFF 는 페이지 수 확인
//! 4) 크기 검사 후 디코딩 (JPEG 은 필요한 크기까지만) 5) EXIF · 메타 정보 읽기, 방향 반영
//! 6) 화면 색 공간으로 변환

use iv_core::t;
use std::sync::Arc;

use image::RgbaImage;
use image::metadata::Orientation;
use iv_color::OutputColorProfile;
use iv_core::MetadataItem;
use iv_core::resize::DecodeTarget;

use crate::animation::AnimationSource;
use crate::detect::{self, Kind};
use crate::formats::{self, Request};
use crate::{
    DecodeError, Result, ensure_within_pixel_limit, exif_items, jpeg, metadata, msg_no_codec,
    tiff_pages,
};

/// 디코딩 조건.
#[derive(Clone, Debug)]
pub struct DecodeOptions {
    /// 픽셀 수 한도 (설정의 MP × 1,000,000).
    pub max_pixels: u64,
    /// 썸네일: 긴 변이 이 크기 이상이면 충분하다. 첫 프레임 · 첫 페이지만 읽고 메타 정보는 읽지 않는다.
    pub thumbnail_hint: Option<u32>,
    /// 파일명 (내용으로 판별할 수 없는 형식의 힌트).
    pub file_name: Option<String>,
    /// 다중 페이지 이미지의 페이지 (범위를 벗어나면 가장 가까운 페이지).
    pub page: usize,
    /// 화면 표시 조건. 있으면 JPEG 은 필요한 크기까지만 디코딩한다.
    pub target: Option<DecodeTarget>,
    pub output: OutputColorProfile,
}

impl DecodeOptions {
    pub fn new(max_pixels: u64) -> Self {
        Self {
            max_pixels,
            thumbnail_hint: None,
            file_name: None,
            page: 0,
            target: None,
            output: OutputColorProfile::srgb(),
        }
    }
}

/// 디코딩 결과.
pub struct DecodeResult {
    /// 방향을 반영하고 출력 색 공간으로 바꾼 RGBA (애니메이션은 첫 프레임).
    pub image: RgbaImage,
    /// "JPEG", "PNG" 등.
    pub format: &'static str,
    /// 방향 반영 원본 크기 (축소 디코딩했으면 `image` 보다 크다).
    pub original_width: u32,
    pub original_height: u32,
    pub page_index: usize,
    pub page_count: usize,
    pub animation: Option<AnimationSource>,
    pub exif: Vec<MetadataItem>,
    pub metadata: Vec<MetadataItem>,
    /// 이미지에 들어 있던 색 프로필 이름 (없으면 None).
    pub source_color_profile: Option<String>,
    pub output: OutputColorProfile,
}

impl std::fmt::Debug for DecodeResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodeResult")
            .field("format", &self.format)
            .field("size", &self.image.dimensions())
            .field("original", &(self.original_width, self.original_height))
            .field("page", &(self.page_index, self.page_count))
            .field("animation", &self.animation)
            .finish_non_exhaustive()
    }
}

fn orient(image: RgbaImage, orientation: u8) -> RgbaImage {
    match Orientation::from_exif(orientation) {
        Some(Orientation::NoTransforms) | None => image,
        Some(o) => {
            let mut dynamic = image::DynamicImage::ImageRgba8(image);
            dynamic.apply_orientation(o);
            dynamic.into_rgba8()
        }
    }
}

/// 썸네일: 긴 변이 `hint` 이상이 되는 가장 작은 축소 비율.
fn thumbnail_required(width: u32, height: u32, hint: u32) -> (u32, u32) {
    let longest = width.max(height).max(1) as f64;
    let scale = (hint as f64 / longest).min(1.0);
    (
        (width as f64 * scale).ceil() as u32,
        (height as f64 * scale).ceil() as u32,
    )
}

fn try_animation(
    data: &Arc<[u8]>,
    kind: Kind,
    options: &DecodeOptions,
) -> Result<Option<DecodeResult>> {
    let Some(animation) = AnimationSource::try_create(data.clone(), kind, options.output.clone())
    else {
        return Ok(None);
    };
    // 프레임 크기는 작아도 논리 화면(캔버스)은 65535×65535 일 수 있다. 재생 · 썸네일은 캔버스 크기로 디코딩하므로
    // 캔버스로 검사한다 (이 오류는 다시 시도하지 않고 그대로 보여 준다).
    ensure_within_pixel_limit(
        animation.width() as u64,
        animation.height() as u64,
        options.max_pixels,
    )?;
    let Ok(first) = animation.decode_first_frame() else {
        return Ok(None);
    };
    let (w, h) = first.dimensions();
    Ok(Some(DecodeResult {
        image: first,
        format: kind.name(),
        original_width: w,
        original_height: h,
        page_index: 0,
        page_count: 1,
        source_color_profile: animation.source_color_profile().map(str::to_owned),
        output: options.output.clone(),
        animation: options.thumbnail_hint.is_none().then_some(animation),
        exif: Vec::new(),
        metadata: Vec::new(),
    }))
}

/// 이미지 데이터 전체를 디코딩한다.
pub fn decode(data: Arc<[u8]>, options: &DecodeOptions) -> Result<DecodeResult> {
    if data.is_empty() {
        return Err(DecodeError::failed(t!("error.empty_file")));
    }
    if iv_core::format::looks_like_script_or_document(&data[..data.len().min(64)]) {
        return Err(DecodeError::failed(t!("error.text_or_vector_format")));
    }
    let kind = detect::sniff(&data, options.file_name.as_deref())
        .ok_or_else(|| DecodeError::failed(msg_no_codec()))?;

    if kind.may_be_animated()
        && let Some(result) = try_animation(&data, kind, options)?
    {
        return Ok(result);
    }

    let paged = kind == Kind::Tiff;
    let page_count = if paged && options.thumbnail_hint.is_none() {
        tiff_pages::count_pages(&data)
    } else {
        1
    };
    let page = if paged {
        options.page.min(page_count - 1)
    } else {
        0
    };

    let max_pixels = options.max_pixels;
    let check = move |w: u32, h: u32| {
        if w == 0 || h == 0 {
            return Err(DecodeError::failed(t!("error.no_image_size")));
        }
        ensure_within_pixel_limit(w as u64, h as u64, max_pixels)
    };
    let jpeg_scale = |w: u32, h: u32, orientation: u8| -> Option<u8> {
        if let Some(hint) = options.thumbnail_hint {
            return jpeg::scale_numerator(w, h, thumbnail_required(w, h, hint));
        }
        // 방향이 90° 회전(5~8)이면 화면 기준 폭 · 높이가 바뀐다.
        let swapped = (5..=8).contains(&orientation);
        let (dw, dh) = if swapped { (h, w) } else { (w, h) };
        let (rw, rh) = options.target?.required_size(dw, dh)?;
        jpeg::scale_numerator(w, h, if swapped { (rh, rw) } else { (rw, rh) })
    };
    let request = Request {
        data: &data,
        page,
        check: &check,
        jpeg_scale: &jpeg_scale,
        thumbnail: options.thumbnail_hint.is_some(),
        output: &options.output,
    };
    let raster = formats::decode_kind(kind, &request)?;

    let parsed_exif = raster.exif.as_deref().and_then(exif_items::parse);
    let orientation = raster.orientation.unwrap_or_else(|| {
        if raster.use_exif_orientation {
            parsed_exif.as_ref().map_or(1, exif_items::orientation)
        } else {
            1
        }
    });
    let swapped = (5..=8).contains(&orientation);

    let (exif, metadata) = if options.thumbnail_hint.is_none() {
        let exif = parsed_exif
            .as_ref()
            .map(exif_items::read)
            .unwrap_or_default();
        let metadata = metadata::read(&raster.meta, parsed_exif.as_ref(), &exif);
        (exif, metadata)
    } else {
        (Vec::new(), Vec::new())
    };

    let mut image = orient(raster.image, orientation);
    let source_color_profile = match raster.color_done {
        Some(outcome) => outcome.source_profile,
        None if raster.gray => raster.icc.as_deref().map(|icc| {
            iv_color::icc_description(icc).unwrap_or_else(|| t!("color.unnamed_profile").to_owned())
        }),
        None => {
            iv_color::convert_rgba8(&mut image, raster.icc.as_deref(), &options.output)
                .source_profile
        }
    };

    let (stored_w, stored_h) = if swapped {
        (raster.stored_height, raster.stored_width)
    } else {
        (raster.stored_width, raster.stored_height)
    };
    let (w, h) = image.dimensions();
    Ok(DecodeResult {
        image,
        format: kind.name(),
        original_width: stored_w.max(w),
        original_height: stored_h.max(h),
        page_index: page,
        page_count,
        animation: None,
        exif,
        metadata,
        source_color_profile,
        output: options.output.clone(),
    })
}
