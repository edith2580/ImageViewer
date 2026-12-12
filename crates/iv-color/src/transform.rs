//! 픽셀 색 공간 변환 (C# `ImageLoaderService.NormalizeColor`, ImageMagick `TransformColorSpace` 대신 lcms2).
//!
//! - 프로필 없는 RGB: sRGB 로 보고 출력 색 공간으로 변환 (출력이 sRGB 면 그대로)
//! - RGB 프로필이 든 이미지: 출력과 같은 프로필(설명이 같음)이 아니면 변환
//! - CMYK: 프로필이 있으면 그 프로필로, 없으면 단순 공식으로 RGB 로 바꾼 뒤 출력 색 공간으로
//!   (C# 판은 프로필 없는 CMYK 를 US Web Coated (SWOP) 로 간주했다. 그 프로필은 배포 조건 때문에 넣지 않았다)
//! - 회색조: 변환하지 않는다
//!
//! 변환기 생성은 비싸므로(LUT 프로필은 수 ms) 프로필 쌍별로 캐시하고, 큰 이미지는 여러 스레드로 나눠 변환한다.

use iv_core::t;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use lcms2::{DisallowCache, Flags, GlobalContext, Intent, PixelFormat, Profile, Transform};
use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::profile::{OutputColorProfile, describe};

type Rgba8Transform = Transform<[u8; 4], [u8; 4], GlobalContext, DisallowCache>;
type Cmyk8Transform = Transform<[u8; 4], [u8; 3], GlobalContext, DisallowCache>;

/// 한 번에 변환하는 픽셀 수 (스레드 하나 몫).
const CHUNK_PIXELS: usize = 1 << 16;
/// 캐시에 두는 변환기 수.
const MAX_CACHED: usize = 16;

/// 변환 실패. 표시를 막지 않도록 호출 쪽은 보통 무시한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorError(pub String);

impl std::fmt::Display for ColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ColorError {}

/// 변환 결과.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorOutcome {
    /// 이미지에 들어 있던 색 프로필 이름 (없으면 None = sRGB 로 간주).
    pub source_profile: Option<String>,
    /// 픽셀을 바꿨는지.
    pub converted: bool,
}

fn hash_key(icc: &[u8]) -> String {
    let hash = Sha256::digest(icc);
    hash[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// (키 → 변환, 오래된 순서의 키 목록).
type CacheItems<T> = (HashMap<String, Arc<T>>, Vec<String>);

struct TransformCache<T> {
    items: Mutex<CacheItems<T>>,
}

impl<T> TransformCache<T> {
    fn new() -> Self {
        Self {
            items: Mutex::new((HashMap::new(), Vec::new())),
        }
    }

    fn get_or_create(
        &self,
        key: String,
        create: impl FnOnce() -> Result<T, ColorError>,
    ) -> Result<Arc<T>, ColorError> {
        if let Some(hit) = self.items.lock().unwrap().0.get(&key) {
            return Ok(hit.clone());
        }
        let created = Arc::new(create()?);
        let mut guard = self.items.lock().unwrap();
        let (map, order) = &mut *guard;
        if !map.contains_key(&key) {
            if order.len() >= MAX_CACHED {
                let oldest = order.remove(0);
                map.remove(&oldest);
            }
            order.push(key.clone());
            map.insert(key, created.clone());
        }
        Ok(created)
    }
}

fn rgba_cache() -> &'static TransformCache<Rgba8Transform> {
    static CACHE: OnceLock<TransformCache<Rgba8Transform>> = OnceLock::new();
    CACHE.get_or_init(TransformCache::new)
}

fn cmyk_cache() -> &'static TransformCache<Cmyk8Transform> {
    static CACHE: OnceLock<TransformCache<Cmyk8Transform>> = OnceLock::new();
    CACHE.get_or_init(TransformCache::new)
}

fn rgba_transform(
    source: Option<(&[u8], &Profile)>,
    output: &OutputColorProfile,
) -> Result<Arc<Rgba8Transform>, ColorError> {
    let source_key = source.map_or_else(|| "srgb".to_owned(), |(icc, _)| hash_key(icc));
    let key = format!("{source_key}>{}", output.key());
    rgba_cache().get_or_create(key, || {
        let input = match source {
            Some((icc, _)) => Profile::new_icc(icc).map_err(|e| ColorError(e.to_string()))?,
            None => Profile::new_srgb(),
        };
        Transform::new_flags_context(
            GlobalContext::new(),
            &input,
            PixelFormat::RGBA_8,
            &output.lcms_profile(),
            PixelFormat::RGBA_8,
            Intent::Perceptual,
            Flags::NO_CACHE,
        )
        .map_err(|e| ColorError(e.to_string()))
    })
}

fn apply_rgba(transform: &Rgba8Transform, pixels: &mut [u8]) {
    let (chunks, _) = pixels.as_chunks_mut::<4>();
    if chunks.len() <= CHUNK_PIXELS {
        transform.transform_in_place(chunks);
    } else {
        chunks
            .par_chunks_mut(CHUNK_PIXELS)
            .for_each(|part| transform.transform_in_place(part));
    }
}

/// RGBA 8bit 픽셀(알파는 그대로 둔다)을 이미지 프로필에서 출력 색 공간으로 바꾼다.
/// `source_icc` 가 RGB 프로필이 아니면(회색조 · CMYK 프로필이 붙은 RGB 데이터 등) 변환하지 않는다.
pub fn convert_rgba8(
    pixels: &mut [u8],
    source_icc: Option<&[u8]>,
    output: &OutputColorProfile,
) -> ColorOutcome {
    let parsed = source_icc.and_then(|icc| Profile::new_icc(icc).ok().map(|p| (icc, p)));
    let source_profile = match (&parsed, source_icc) {
        (Some((_, p)), _) => Some(source_name(describe(p))),
        (None, Some(_)) => Some(t!("color.unreadable_profile").to_owned()),
        (None, None) => None,
    };

    let outcome = |converted| ColorOutcome {
        source_profile: source_profile.clone(),
        converted,
    };

    match &parsed {
        Some((icc, profile)) => {
            if profile.color_space() != lcms2::ColorSpaceSignature::RgbData {
                return outcome(false);
            }
            // 출력과 같은 프로필이면 변환하지 않는다 (C#: 설명이 같으면).
            let same = match output.icc() {
                None => describe(profile).is_some_and(|d| is_srgb_description(&d)),
                Some(out) => {
                    out.as_ref() == *icc
                        || describe(profile).is_some_and(|d| {
                            Profile::new_icc(out)
                                .ok()
                                .and_then(|o| describe(&o))
                                .is_some_and(|od| od == d)
                        })
                }
            };
            if same {
                return outcome(false);
            }
            match rgba_transform(Some((icc, profile)), output) {
                Ok(t) => {
                    apply_rgba(&t, pixels);
                    outcome(true)
                }
                Err(_) => outcome(false),
            }
        }
        None => {
            if output.is_srgb() {
                return outcome(false);
            }
            match rgba_transform(None, output) {
                Ok(t) => {
                    apply_rgba(&t, pixels);
                    outcome(true)
                }
                Err(_) => outcome(false),
            }
        }
    }
}

/// 표준 sRGB 프로필의 설명인지 ("sRGB IEC61966-2.1", "sRGB built-in" 등). 출력이 sRGB 면 변환하지 않는다.
fn is_srgb_description(description: &str) -> bool {
    let d = description.trim().to_ascii_lowercase();
    d.starts_with("srgb")
}

fn source_name(description: Option<String>) -> String {
    description
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| t!("color.unnamed_profile").to_owned())
}

/// CMYK 8bit(픽셀당 4바이트)를 출력 색 공간의 RGBA 8bit 로 바꾼다.
/// `inverted` 는 Adobe Photoshop 이 저장한 JPEG 처럼 값이 반전(0 = 잉크 가득)된 경우.
/// 프로필이 없거나 쓸 수 없으면 단순 공식(R = (1-C)(1-K) ...)으로 바꾼다.
pub fn cmyk_to_rgba8(
    cmyk: &[u8],
    icc: Option<&[u8]>,
    inverted: bool,
    output: &OutputColorProfile,
) -> (Vec<u8>, ColorOutcome) {
    let (pixels, _) = cmyk.as_chunks::<4>();
    let mut rgba = vec![255u8; pixels.len() * 4];

    let profile = icc.and_then(|data| {
        Profile::new_icc(data)
            .ok()
            .filter(|p| p.color_space() == lcms2::ColorSpaceSignature::CmykData)
            .map(|p| (data, p))
    });

    if let Some((data, profile)) = &profile {
        let key = format!(
            "{}{}>{}",
            hash_key(data),
            if inverted { "~" } else { "" },
            output.key()
        );
        let transform = cmyk_cache().get_or_create(key, || {
            let input = Profile::new_icc(data).map_err(|e| ColorError(e.to_string()))?;
            let format = if inverted {
                PixelFormat::CMYK_8_REV
            } else {
                PixelFormat::CMYK_8
            };
            Transform::new_flags_context(
                GlobalContext::new(),
                &input,
                format,
                &output.lcms_profile(),
                PixelFormat::RGB_8,
                Intent::Perceptual,
                Flags::NO_CACHE,
            )
            .map_err(|e| ColorError(e.to_string()))
        });
        if let Ok(t) = transform {
            let (out, _) = rgba.as_chunks_mut::<4>();
            out.par_chunks_mut(CHUNK_PIXELS)
                .zip(pixels.par_chunks(CHUNK_PIXELS))
                .for_each(|(dst, src)| {
                    let mut rgb = vec![[0u8; 3]; src.len()];
                    t.transform_pixels(src, &mut rgb);
                    for (d, s) in dst.iter_mut().zip(&rgb) {
                        d[..3].copy_from_slice(s);
                    }
                });
            return (
                rgba,
                ColorOutcome {
                    source_profile: Some(source_name(describe(profile))),
                    converted: true,
                },
            );
        }
    }

    // 프로필 없음: 단순 공식으로 sRGB 로 본 뒤 출력 색 공간으로
    let (out, _) = rgba.as_chunks_mut::<4>();
    out.par_chunks_mut(CHUNK_PIXELS)
        .zip(pixels.par_chunks(CHUNK_PIXELS))
        .for_each(|(dst, src)| {
            for (d, s) in dst.iter_mut().zip(src) {
                let [c, m, y, k] = if inverted {
                    [255 - s[0], 255 - s[1], 255 - s[2], 255 - s[3]]
                } else {
                    *s
                };
                let w = 255 - k as u32;
                d[0] = ((255 - c as u32) * w / 255) as u8;
                d[1] = ((255 - m as u32) * w / 255) as u8;
                d[2] = ((255 - y as u32) * w / 255) as u8;
            }
        });
    let converted = convert_rgba8(&mut rgba, None, output).converted;
    (
        rgba,
        ColorOutcome {
            source_profile: icc.map(|_| t!("color.unreadable_profile").to_owned()),
            converted,
        },
    )
}
