//! 이미지 읽기 · 디코딩 캐시 (C# `ImageLoaderService` · `DecodedImage`).

use iv_core::{t, tf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;
use iv_color::{ColorManager, OutputColorProfile};
use iv_core::lru::LruCache;
use iv_core::resize::DecodeTarget;
use iv_core::{CancelToken, ImageInfo, MetadataItem};
use iv_sources::ImageSource;

use crate::animation::AnimationSource;
use crate::decode::{DecodeOptions, decode};
use crate::work::{PriorityGate, SharedWork};
use crate::{DecodeError, Result};

/// 디코딩된 이미지와 표시에 필요한 정보. 캐시와 호출자가 `Arc` 로 함께 가진다.
pub struct DecodedImage {
    pub info: ImageInfo,
    /// 방향 반영 · 출력 색 공간의 RGBA (애니메이션은 첫 프레임).
    pub image: Arc<RgbaImage>,
    /// 방향 반영 원본 크기. 축소 디코딩했으면 `image` 보다 크다.
    pub original_width: u32,
    pub original_height: u32,
    pub format: &'static str,
    pub page_index: usize,
    pub page_count: usize,
    pub animation: Option<Arc<AnimationSource>>,
    pub exif: Vec<MetadataItem>,
    pub metadata: Vec<MetadataItem>,
    pub source_color_profile: Option<String>,
    pub output: OutputColorProfile,
}

impl std::fmt::Debug for DecodedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodedImage")
            .field("key", &self.key())
            .field("format", &self.format)
            .field("size", &(self.width(), self.height()))
            .finish()
    }
}

pub(crate) fn cache_key(info: &ImageInfo, page: usize) -> String {
    format!("{}#{page}", info.key())
}

/// 캐시 키의 색 공간 부분 (sRGB 면 비어 있다).
fn color_suffix(output: &OutputColorProfile) -> String {
    if output.is_srgb() {
        String::new()
    } else {
        format!("@{}", output.key())
    }
}

const REDUCED_SUFFIX: &str = "~r";

impl DecodedImage {
    pub fn width(&self) -> u32 {
        self.image.width()
    }

    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// 화면 크기에 맞춰 줄여 디코딩했는지.
    pub fn is_reduced(&self) -> bool {
        self.width() < self.original_width || self.height() < self.original_height
    }

    pub fn frame_count(&self) -> usize {
        self.animation.as_ref().map_or(1, |a| a.frame_count())
    }

    pub fn is_animated(&self) -> bool {
        self.frame_count() > 1
    }

    /// 애니메이션 프레임 지연(ms). 정지 이미지는 비어 있다.
    pub fn frame_delays_ms(&self) -> &[u32] {
        self.animation.as_ref().map_or(&[], |a| a.delays_ms())
    }

    /// 렌더링 캐시 키 (이미지 · 페이지 · 축소 크기 · 색 공간).
    pub fn key(&self) -> String {
        let mut key = cache_key(&self.info, self.page_index);
        if self.is_reduced() {
            key.push_str(&format!("~{}x{}", self.width(), self.height()));
        }
        key.push_str(&color_suffix(&self.output));
        key
    }

    /// 메모리 사용량 추정 (바이트).
    pub fn cost(&self) -> u64 {
        self.width() as u64 * self.height() as u64 * 4
            + self.animation.as_ref().map_or(0, |a| a.data_len() as u64)
    }
}

struct LoaderInner {
    max_pixels: AtomicU64,
    color: Option<Arc<ColorManager>>,
    cache: LruCache<String, Arc<DecodedImage>>,
    foreground: PriorityGate,
    background: PriorityGate,
}

/// 이미지 읽기. 캐시 · 중복 디코딩 공유 · 전경/백그라운드 대기열을 관리한다.
#[derive(Clone)]
pub struct ImageLoader {
    inner: Arc<LoaderInner>,
    decodes: Arc<SharedWork<String, Arc<DecodedImage>>>,
}

/// 이미지 데이터 전체를 읽는다.
pub(crate) fn read_image(source: &dyn ImageSource, info: &ImageInfo) -> Result<Arc<[u8]>> {
    if !info.is_supported {
        return Err(DecodeError::failed(
            info.unsupported_reason
                .clone()
                .unwrap_or_else(|| t!("error.unsupported_entry").to_owned()),
        ));
    }
    let data = source.open_image(info, &CancelToken::none())?;
    data.into_bytes()
        .map_err(|e| DecodeError::failed(tf!("error.file_read", error = e)))
}

impl ImageLoader {
    /// `max_pixels`: 픽셀 수 한도 (설정의 MP × 1,000,000). `color`: 화면 색 관리 (없으면 sRGB).
    pub fn new(max_pixels: u64, color: Option<Arc<ColorManager>>) -> Self {
        Self {
            inner: Arc::new(LoaderInner {
                max_pixels: AtomicU64::new(max_pixels),
                color,
                cache: LruCache::new(8, 1024 * 1024 * 1024, |d: &Arc<DecodedImage>| d.cost()),
                foreground: PriorityGate::new(2, 4),
                background: PriorityGate::new(2, 2),
            }),
            decodes: Arc::new(SharedWork::new()),
        }
    }

    pub fn set_max_pixels(&self, max_pixels: u64) {
        self.inner.max_pixels.store(max_pixels, Ordering::Relaxed);
    }

    /// 지금 이미지를 변환할 화면 색 공간.
    pub fn output(&self) -> OutputColorProfile {
        self.inner
            .color
            .as_ref()
            .map_or_else(OutputColorProfile::srgb, |c| c.current())
    }

    /// 이미지(다중 페이지면 지정한 페이지)를 디코딩해 반환한다.
    /// `target` 이 있으면 화면 표시에 필요한 크기까지만 디코딩할 수 있다 (JPEG).
    /// 캐시에 원본이 있거나 충분히 큰 결과가 있으면 그것을 돌려주고,
    /// 같은 디코딩이 진행 중이면(미리 읽기 등) 그 결과를 함께 기다린다.
    /// `background`: 미리 읽기 등 화면에 바로 필요하지 않은 작업.
    pub fn load(
        &self,
        source: &Arc<dyn ImageSource>,
        info: &ImageInfo,
        page: usize,
        target: Option<DecodeTarget>,
        cancel: &CancelToken,
        background: bool,
    ) -> Result<Arc<DecodedImage>> {
        let output = self.output();
        let full_key = cache_key(info, page) + &color_suffix(&output);
        let reduced_key = full_key.clone() + REDUCED_SUFFIX;
        let request_key = match &target {
            None => full_key.clone(),
            Some(t) => format!(
                "{reduced_key}|{:?}|{:.0}x{:.0}",
                t.mode, t.viewport_width, t.viewport_height
            ),
        };

        if let Some(cached) = self.find_suitable(&full_key, &reduced_key, target.as_ref()) {
            return Ok(cached);
        }

        self.decodes.run(request_key, cancel, || {
            let inner = self.inner.clone();
            let source = source.clone();
            let info = info.clone();
            let output = output.clone();
            let owner = cancel.clone();
            let (full_key, reduced_key) = (full_key.clone(), reduced_key.clone());
            let this = self.clone();
            move || {
                // 전경 작업은 이미 지나간 이미지의 작업이 자리를 막고 있으면 넘어서 바로 시작한다.
                let gate = if background {
                    &inner.background
                } else {
                    &inner.foreground
                };
                let _slot = gate.enter(&owner)?;
                if let Some(cached) = this.find_suitable(&full_key, &reduced_key, target.as_ref()) {
                    return Ok(cached);
                }
                if owner.is_cancelled() {
                    return Err(DecodeError::Cancelled);
                }

                // 시작한 디코딩은 끝까지 수행한다 (함께 기다리는 다른 요청이 결과를 쓸 수 있도록).
                let data = read_image(source.as_ref(), &info)?;
                let options = DecodeOptions {
                    max_pixels: inner.max_pixels.load(Ordering::Relaxed),
                    thumbnail_hint: None,
                    file_name: Some(info.name.clone()),
                    page,
                    target,
                    output: output.clone(),
                };
                let result = decode(data, &options)?;
                let decoded = Arc::new(DecodedImage {
                    info,
                    image: Arc::new(result.image),
                    original_width: result.original_width,
                    original_height: result.original_height,
                    format: result.format,
                    page_index: result.page_index,
                    page_count: result.page_count,
                    animation: result.animation.map(Arc::new),
                    exif: result.exif,
                    metadata: result.metadata,
                    source_color_profile: result.source_color_profile,
                    output: result.output,
                });
                // 범위를 벗어난 페이지를 요청했으면 실제 페이지 키로 저장된다.
                let key = cache_key(&decoded.info, decoded.page_index)
                    + &color_suffix(&output)
                    + if decoded.is_reduced() {
                        REDUCED_SUFFIX
                    } else {
                        ""
                    };
                inner.cache.insert(key, decoded.clone());
                Ok(decoded)
            }
        })
    }

    /// 원본이 캐시에 있으면 원본을, 없으면 이 표시 조건에 충분한 축소 결과를 찾는다.
    fn find_suitable(
        &self,
        full_key: &str,
        reduced_key: &str,
        target: Option<&DecodeTarget>,
    ) -> Option<Arc<DecodedImage>> {
        if let Some(full) = self.inner.cache.get(&full_key.to_owned()) {
            return Some(full);
        }
        let target = target?;
        let reduced = self.inner.cache.get(&reduced_key.to_owned())?;
        target
            .is_satisfied_by(
                (reduced.width(), reduced.height()),
                (reduced.original_width, reduced.original_height),
            )
            .then_some(reduced)
    }

    /// 캐시에 있는 항목 수 (테스트용).
    pub fn cached_count(&self) -> usize {
        self.inner.cache.len()
    }

    pub fn clear_cache(&self) {
        self.inner.cache.clear();
    }

    /// 파일이 바뀌었을 때 해당 이미지의 모든 페이지를 캐시에서 제거한다.
    pub fn invalidate(&self, info: &ImageInfo) {
        let prefix = format!("{}#", info.key());
        self.inner.cache.remove_where(|k| k.starts_with(&prefix));
    }
}
