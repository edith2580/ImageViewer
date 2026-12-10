//! 표시 모드 · 확대 배율 · 표시 영역으로 화면 표시 크기와 렌더링 크기를 계산한다 (C# `ImageResizeService`, `DecodeTarget`).
//! 모든 값은 장치 픽셀 기준.

use crate::models::DisplayMode;

pub const MIN_SCALE: f64 = 0.01;
pub const MAX_SCALE: f64 = 32.0;
pub const ZOOM_STEP: f64 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayLayout {
    pub scale: f64,
    pub display_width: f64,
    pub display_height: f64,
    pub render_width: u32,
    pub render_height: u32,
}

/// 표시 모드에 따른 기본 배율 (이미지 1px → 장치 픽셀 수). 맞춤 모드는 작은 이미지도 확대한다.
pub fn base_scale(
    mode: DisplayMode,
    image_width: f64,
    image_height: f64,
    viewport_width: f64,
    viewport_height: f64,
) -> f64 {
    if image_width <= 0.0 || image_height <= 0.0 || viewport_width <= 0.0 || viewport_height <= 0.0
    {
        return 1.0;
    }
    let sx = viewport_width / image_width;
    let sy = viewport_height / image_height;
    let scale = match mode {
        DisplayMode::Original => 1.0,
        DisplayMode::FitWidth => sx,
        DisplayMode::FitHeight => sy,
        DisplayMode::Fill => sx.min(sy),
    };
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

pub fn calculate(
    mode: DisplayMode,
    zoom: f64,
    image_width: u32,
    image_height: u32,
    viewport_width: f64,
    viewport_height: f64,
) -> DisplayLayout {
    let base = base_scale(
        mode,
        image_width as f64,
        image_height as f64,
        viewport_width,
        viewport_height,
    );
    let scale = (base * zoom).clamp(MIN_SCALE, MAX_SCALE);
    let display_width = image_width as f64 * scale;
    let display_height = image_height as f64 * scale;

    // 축소 표시는 표시 크기로 렌더링해 품질을 확보하고, 확대 표시는 원본 크기로 렌더링해 화면에서 확대한다.
    let (render_width, render_height) = if scale < 1.0 {
        (
            display_width.round().max(1.0) as u32,
            display_height.round().max(1.0) as u32,
        )
    } else {
        (image_width, image_height)
    };
    DisplayLayout {
        scale,
        display_width,
        display_height,
        render_width,
        render_height,
    }
}

/// 현재 배율에서 한 단계 확대/축소한 확대 배율(zoom)을 구한다. 100% 를 지나칠 때는 100% 에 멈춘다.
pub fn step_zoom(base_scale: f64, zoom: f64, zoom_in: bool) -> f64 {
    let current = base_scale * zoom;
    let mut next = if zoom_in {
        current * ZOOM_STEP
    } else {
        current / ZOOM_STEP
    };
    if (current < 1.0 && next > 1.0) || (current > 1.0 && next < 1.0) {
        next = 1.0;
    }
    next = next.clamp(MIN_SCALE, MAX_SCALE);
    if base_scale <= 0.0 {
        1.0
    } else {
        next / base_scale
    }
}

/// 화면 표시에 필요한 크기만큼만 디코딩하기 위한 정보 (C# `DecodeTarget`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecodeTarget {
    pub mode: DisplayMode,
    pub viewport_width: f64,
    pub viewport_height: f64,
}

impl DecodeTarget {
    /// 원본(방향 반영) 크기 `width`×`height` 인 이미지를 표시하는 데 필요한 크기.
    /// 축소 효과가 작으면(배율 0.9 이상) None = 원본 디코딩.
    pub fn required_size(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 || self.viewport_width <= 0.0 || self.viewport_height <= 0.0 {
            return None;
        }
        let scale = base_scale(
            self.mode,
            width as f64,
            height as f64,
            self.viewport_width,
            self.viewport_height,
        );
        if scale >= 0.9 {
            return None;
        }
        Some((
            (width as f64 * scale).ceil() as u32,
            (height as f64 * scale).ceil() as u32,
        ))
    }

    /// 이미 디코딩한 이미지(`decoded` 크기, 원본 `original` 크기)가 이 표시 조건에 충분한 해상도인지.
    pub fn is_satisfied_by(&self, decoded: (u32, u32), original: (u32, u32)) -> bool {
        let reduced = decoded.0 < original.0 || decoded.1 < original.1;
        if !reduced {
            return true;
        }
        self.required_size(original.0, original.1)
            .is_some_and(|(w, h)| decoded.0 >= w && decoded.1 >= h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DisplayMode::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn original_is_one_to_one() {
        let l = calculate(Original, 1.0, 4000, 3000, 1000.0, 800.0);
        assert_eq!(l.scale, 1.0);
        assert_eq!(l.display_width, 4000.0);
        assert_eq!(l.render_width, 4000);
    }

    #[test]
    fn fit_width_matches_viewport_width_and_renders_at_display_size() {
        let l = calculate(FitWidth, 1.0, 4000, 3000, 1000.0, 800.0);
        assert!(close(l.scale, 0.25));
        assert!(close(l.display_width, 1000.0) && close(l.display_height, 750.0));
        assert_eq!((l.render_width, l.render_height), (1000, 750));
    }

    #[test]
    fn fit_height_matches_viewport_height() {
        let l = calculate(FitHeight, 1.0, 4000, 3000, 1000.0, 600.0);
        assert!(close(l.display_height, 600.0) && close(l.display_width, 800.0));
    }

    #[test]
    fn fill_shows_whole_image_as_large_as_possible() {
        let p = calculate(Fill, 1.0, 1000, 2000, 800.0, 600.0);
        assert!(close(p.display_height, 600.0) && close(p.display_width, 300.0));
        let l = calculate(Fill, 1.0, 2000, 1000, 800.0, 600.0);
        assert!(close(l.display_width, 800.0) && close(l.display_height, 400.0));
        let w = calculate(Fill, 1.0, 1000, 900, 800.0, 600.0);
        assert!(close(w.display_height, 600.0) && w.display_width <= 800.0);
        assert!(close(
            calculate(Fill, 1.0, 200, 100, 1000.0, 800.0).scale,
            5.0
        ));
    }

    #[test]
    fn small_images_follow_display_mode() {
        let fw = calculate(FitWidth, 1.0, 200, 100, 1000.0, 800.0);
        assert!(close(fw.scale, 5.0));
        assert_eq!(fw.render_width, 200);
        assert!(close(
            calculate(FitHeight, 1.0, 200, 100, 1000.0, 800.0).scale,
            8.0
        ));
        assert_eq!(calculate(Original, 1.0, 200, 100, 1000.0, 800.0).scale, 1.0);
    }

    #[test]
    fn zoom_steps_stop_at_100_percent() {
        let zoom = step_zoom(0.9, 1.0, true);
        assert!(close(0.9 * zoom, 1.0));
        let next = step_zoom(0.9, zoom, true);
        assert!(close(0.9 * next, 1.25));
    }

    #[test]
    fn zoom_is_clamped() {
        let mut zoom = 1.0;
        for _ in 0..100 {
            zoom = step_zoom(1.0, zoom, false);
        }
        assert!(close(zoom, MIN_SCALE));
    }

    #[test]
    fn decode_target_requests_reduced_size_only_when_worthwhile() {
        let t = DecodeTarget {
            mode: Fill,
            viewport_width: 1000.0,
            viewport_height: 800.0,
        };
        assert_eq!(t.required_size(4000, 3000), Some((1000, 750)));
        assert_eq!(t.required_size(1050, 800), None); // 축소 효과가 작다
        assert!(t.is_satisfied_by((1000, 750), (4000, 3000)));
        assert!(!t.is_satisfied_by((500, 375), (4000, 3000)));
        assert!(t.is_satisfied_by((4000, 3000), (4000, 3000)));
        let zoomed_out_view = DecodeTarget {
            mode: Original,
            ..t
        };
        assert!(!zoomed_out_view.is_satisfied_by((1000, 750), (4000, 3000)));
    }
}
