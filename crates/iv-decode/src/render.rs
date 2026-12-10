//! 디코딩된 이미지를 화면 표시 크기로 바꾸고 필터 · 회전 · 반전을 적용한다 (C# `ImageRenderService`).
//! 결과는 (이미지, 크기, 필터, 변환) 단위로 LRU 캐시한다. 화면용 비트맵 변환은 UI 단계(3단계)에서 한다.

use std::sync::{Arc, Mutex};

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::RgbaImage;
use image::imageops;
use iv_core::lru::LruCache;
use iv_core::settings::FilterSettings;
use iv_core::transform::ImageTransform;
use iv_core::{CancelToken, ImageFilter, ImageInfo};

use crate::filter::apply_filter;
use crate::loader::DecodedImage;
use crate::work::{PriorityGate, SharedWork};
use crate::{DecodeError, Result};

/// 화면 크기보다 이 비율 이상이면 CPU 로 줄이지 않고 화면 표시 단계(GPU 고품질 스케일링)에 맡긴다.
pub const GPU_SCALE_THRESHOLD: f64 = 0.6;

/// CPU 축소가 필요한지. 화면 크기로 줄여 디코딩한 JPEG 처럼 원본이 화면보다 조금만 크면 화면이 표시하면서 줄이게 하고,
/// 크게 줄여야 할 때(60% 미만)만 CPU 로 줄인다. 확대는 항상 화면에서 처리한다.
pub fn needs_cpu_resize(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
) -> bool {
    if source_width == 0 || source_height == 0 {
        return false;
    }
    let ratio = (target_width as f64 / source_width as f64)
        .max(target_height as f64 / source_height as f64);
    ratio < GPU_SCALE_THRESHOLD
}

/// 쌍선형(삼각) 필터로 크기를 바꾼다. 알파는 곱한 뒤 보간한다 (투명한 곳의 색이 번지지 않게).
pub fn resize_rgba(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (width, height) = (width.max(1), height.max(1));
    if image.dimensions() == (width, height) {
        return image.clone();
    }
    let src = ImageRef::new(
        image.width(),
        image.height(),
        image.as_raw(),
        PixelType::U8x4,
    )
    .expect("buffer matches size");
    let mut dst = Image::new(width, height, PixelType::U8x4);
    Resizer::new()
        .resize(
            &src,
            &mut dst,
            &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)),
        )
        .expect("same pixel type");
    RgbaImage::from_raw(width, height, dst.into_vec()).expect("buffer matches size")
}

/// 회전(시계 방향) 후 좌우 반전 (C# `ImageTransform.Apply`).
pub fn apply_transform(image: RgbaImage, transform: ImageTransform) -> RgbaImage {
    let rotated = match transform.rotation {
        90 => imageops::rotate90(&image),
        180 => imageops::rotate180(&image),
        270 => imageops::rotate270(&image),
        _ => image,
    };
    if transform.flip_horizontal {
        imageops::flip_horizontal(&rotated)
    } else {
        rotated
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RenderKey {
    image_key: String,
    width: u32,
    height: u32,
    filter: ImageFilter,
    transform: ImageTransform,
}

struct RenderInner {
    cache: LruCache<RenderKey, Arc<RgbaImage>>,
    foreground: PriorityGate,
    background: PriorityGate,
    filter_settings: Mutex<FilterSettings>,
}

/// 화면 표시용 렌더링 (축소 · 필터 · 회전/반전) 과 그 캐시.
#[derive(Clone)]
pub struct Renderer {
    inner: Arc<RenderInner>,
    renders: Arc<SharedWork<RenderKey, Arc<RgbaImage>>>,
}

impl Renderer {
    pub fn new(filter_settings: FilterSettings) -> Self {
        Self {
            inner: Arc::new(RenderInner {
                cache: LruCache::new(16, 384 * 1024 * 1024, |b: &Arc<RgbaImage>| {
                    b.width() as u64 * b.height() as u64 * 4
                }),
                // 전경은 2개까지 동시에, 이미 지나간 이미지의 작업이 자리를 막으면 4개까지 넘어선다.
                foreground: PriorityGate::new(2, 4),
                background: PriorityGate::new(2, 2),
                filter_settings: Mutex::new(filter_settings),
            }),
            renders: Arc::new(SharedWork::new()),
        }
    }

    /// 필터 강도가 바뀌면 캐시한 결과를 버린다.
    pub fn set_filter_settings(&self, settings: FilterSettings) {
        let mut current = self
            .inner
            .filter_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *current != settings {
            *current = settings;
            drop(current);
            self.inner.cache.clear();
        }
    }

    /// 정지 이미지를 렌더링한다. `width` · `height` 는 회전 후(화면 기준) 크기.
    /// 같은 렌더링이 진행 중이면(미리 읽기 등) 그 결과를 함께 기다린다.
    /// `background`: 미리 읽기 등 화면에 바로 필요하지 않은 작업.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        image: &Arc<DecodedImage>,
        width: u32,
        height: u32,
        filter: ImageFilter,
        transform: ImageTransform,
        cancel: &CancelToken,
        background: bool,
    ) -> Result<Arc<RgbaImage>> {
        let key = RenderKey {
            image_key: image.key(),
            width,
            height,
            filter,
            transform,
        };
        if let Some(cached) = self.inner.cache.get(&key) {
            return Ok(cached);
        }
        self.renders.run(key.clone(), cancel, || {
            let inner = self.inner.clone();
            let image = image.clone();
            let key = key.clone();
            let owner = cancel.clone();
            move || {
                let gate = if background {
                    &inner.background
                } else {
                    &inner.foreground
                };
                let _slot = gate.enter(&owner)?;
                if let Some(cached) = inner.cache.get(&key) {
                    return Ok(cached);
                }
                if owner.is_cancelled() {
                    return Err(DecodeError::Cancelled);
                }
                // 시작한 렌더링은 끝까지 수행한다 (함께 기다리는 다른 요청이 결과를 쓸 수 있도록).
                let settings = inner
                    .filter_settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let rendered = Arc::new(
                    render_core(&image.image, &key, &settings)
                        .unwrap_or_else(|| image.image.as_ref().clone()),
                );
                inner.cache.insert(key, rendered.clone());
                Ok(rendered)
            }
        })
    }

    /// 파일이 바뀌었을 때 해당 이미지의 렌더링 결과를 버린다.
    pub fn invalidate(&self, info: &ImageInfo) {
        let prefix = format!("{}#", info.key());
        self.inner
            .cache
            .remove_where(|k| k.image_key.starts_with(&prefix));
    }

    pub fn clear_cache(&self) {
        self.inner.cache.clear();
    }
}

/// 축소 · 필터 · 변환. 바꿀 것이 없으면 None (원본을 그대로 쓴다).
fn render_core(
    source: &RgbaImage,
    key: &RenderKey,
    settings: &FilterSettings,
) -> Option<RgbaImage> {
    // 회전 전 기준 크기로 먼저 축소한 뒤 회전한다 (픽셀 수가 적을 때 회전하는 편이 빠르다).
    let (target_w, target_h) = key.transform.apply_size(key.width, key.height);
    let resize = needs_cpu_resize(source.width(), source.height(), target_w, target_h);
    if !resize && key.filter == ImageFilter::None && key.transform.is_identity() {
        return None;
    }
    let mut work = if resize {
        resize_rgba(source, target_w, target_h)
    } else {
        source.clone()
    };
    // 필터 강도는 화면 픽셀 기준: CPU 로 줄이지 않은 경우 화면이 확대 · 축소하는 비율을 반영한다.
    let display_scale = if work.width() > 0 {
        target_w as f64 / work.width() as f64
    } else {
        1.0
    };
    apply_filter(&mut work, key.filter, settings, display_scale);
    Some(apply_transform(work, key.transform))
}
