//! 화면 표시용 필터 (C# `ImageFilterService`): 가우시안 흐림 · 언샵 마스크. 원본은 바꾸지 않는다.

use image::RgbaImage;
use iv_core::ImageFilter;
use iv_core::settings::FilterSettings;
use iv_core::t;
use rayon::prelude::*;

/// 이보다 작은 sigma 는 눈에 띄는 차이가 없어 건너뛴다.
pub const MIN_EFFECTIVE_SIGMA: f64 = 0.05;

pub fn filter_display_name(filter: ImageFilter) -> &'static str {
    match filter {
        ImageFilter::Smooth => t!("filter.smooth"),
        ImageFilter::SmoothSharpen => t!("filter.smooth_sharpen"),
        _ => t!("filter.none"),
    }
}

/// 필터를 적용한다. 설정의 sigma 는 **화면 픽셀** 기준이다.
/// `display_scale` 은 이 이미지의 한 픽셀이 화면에서 몇 픽셀로 보이는지
/// (작은 이미지를 키워 보이면 1보다 크고, 화면이 줄여 보이면 1보다 작다).
/// 이미지 픽셀 기준으로 sigma 를 그대로 쓰면, 작은 이미지를 확대해 볼 때 흐림도 같이 확대되어 과하게 뭉개진다.
pub fn apply_filter(
    image: &mut RgbaImage,
    filter: ImageFilter,
    settings: &FilterSettings,
    display_scale: f64,
) {
    if filter == ImageFilter::None {
        return;
    }
    let scale = if display_scale > 0.0 && display_scale.is_finite() {
        display_scale
    } else {
        1.0
    };
    let smooth_sigma = settings.smooth_sigma / scale;
    let sharpen_sigma = settings.sharpen_sigma / scale;

    if smooth_sigma >= MIN_EFFECTIVE_SIGMA {
        let blurred = gaussian_blur(image, smooth_sigma);
        image.copy_from_slice(&blurred);
    }
    if filter == ImageFilter::SmoothSharpen && sharpen_sigma >= MIN_EFFECTIVE_SIGMA {
        unsharp_mask(image, sharpen_sigma, settings.sharpen_amount, 0.01);
    }
}

fn kernel(sigma: f64) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil().max(1.0) as i32;
    let mut k: Vec<f32> = (-radius..=radius)
        .map(|x| (-(x * x) as f64 / (2.0 * sigma * sigma)).exp() as f32)
        .collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// 분리형 가우시안 흐림 (가장자리는 끝 픽셀을 늘린다). 결과는 새 버퍼.
pub(crate) fn gaussian_blur(image: &RgbaImage, sigma: f64) -> Vec<u8> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w == 0 || h == 0 {
        return image.to_vec();
    }
    let k = kernel(sigma);
    let r = (k.len() / 2) as isize;
    let src = image.as_raw();
    let stride = w * 4;

    // 가로
    let mut horizontal = vec![0f32; w * h * 4];
    horizontal
        .par_chunks_mut(stride)
        .zip(src.par_chunks(stride))
        .for_each(|(out, row)| {
            for x in 0..w {
                let mut acc = [0f32; 4];
                for (i, kv) in k.iter().enumerate() {
                    let sx = (x as isize + i as isize - r).clamp(0, w as isize - 1) as usize * 4;
                    for c in 0..4 {
                        acc[c] += row[sx + c] as f32 * kv;
                    }
                }
                out[x * 4..x * 4 + 4].copy_from_slice(&acc);
            }
        });

    // 세로
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(stride).enumerate().for_each(|(y, row)| {
        let mut acc = vec![0f32; stride];
        for (i, kv) in k.iter().enumerate() {
            let sy = (y as isize + i as isize - r).clamp(0, h as isize - 1) as usize;
            let src_row = &horizontal[sy * stride..(sy + 1) * stride];
            for (a, s) in acc.iter_mut().zip(src_row) {
                *a += s * kv;
            }
        }
        for (o, a) in row.iter_mut().zip(&acc) {
            *o = a.round().clamp(0.0, 255.0) as u8;
        }
    });
    out
}

/// 언샵 마스크 (ImageMagick `UnsharpMask(0, sigma, amount, threshold)`):
/// 원본과 흐린 이미지의 차이가 threshold(0~1, 최댓값 대비) 이상인 곳만 amount 배로 강조한다. 알파는 그대로.
pub(crate) fn unsharp_mask(image: &mut RgbaImage, sigma: f64, amount: f64, threshold: f64) {
    let blurred = gaussian_blur(image, sigma);
    let limit = (threshold * 255.0) as f32;
    let amount = amount as f32;
    image
        .as_mut()
        .par_chunks_mut(4)
        .zip(blurred.par_chunks(4))
        .for_each(|(px, bl)| {
            for c in 0..3 {
                let diff = px[c] as f32 - bl[c] as f32;
                if diff.abs() >= limit {
                    px[c] = (px[c] as f32 + amount * diff).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
}
