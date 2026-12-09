//! 애니메이션 재생 (C# `AnimationPlayback`): 작업 스레드가 프레임을 차례로 디코딩해 보관하고,
//! UI 는 타이머에 맞춰 꺼내 쓴다. 모든 프레임이 메모리 한도 안이면 한 번만 디코딩해 반복 재생하고,
//! 넘으면 재생 위치 앞쪽의 몇 프레임만 유지하며 계속 디코딩한다(스트리밍).

use std::sync::{Arc, Condvar, Mutex};

use egui::{Color32, ColorImage};
use iv_core::transform::ImageTransform;
use iv_decode::{AnimationSource, DecodedImage, RgbaImage, apply_transform, resize_rgba};

/// 모든 프레임을 보관할 수 있는 메모리 한도.
pub const DEFAULT_BUDGET_BYTES: u64 = 512 * 1024 * 1024;
/// 스트리밍할 때 앞쪽에 쌓아 둘 프레임의 메모리 한도.
pub const STREAMING_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
const MIN_WINDOW: usize = 4;
/// 프레임 한 변의 최대 크기 (텍스처 한 장으로 올린다).
const MAX_FRAME_SIDE: u32 = crate::texture::TILE_SIZE;

/// 애니메이션을 표시할 디코딩 배율. 모든 프레임을 원본 크기로 보관할 수 있으면 1,
/// 아니면 화면 표시에 필요한 크기와 메모리 한도에 맞는 크기 중 큰 쪽.
pub fn animation_scale(
    decoded: &DecodedImage,
    animation: &AnimationSource,
    transform: ImageTransform,
    render_width: u32,
    render_height: u32,
) -> f64 {
    let all = animation.width() as f64
        * animation.height() as f64
        * 4.0
        * animation.frame_count().max(1) as f64;
    let budget_scale = (DEFAULT_BUDGET_BYTES as f64 / all).sqrt();
    if budget_scale >= 1.0 {
        return 1.0;
    }
    let (w, h) = transform.apply_size(decoded.original_width, decoded.original_height);
    let display_scale =
        (render_width as f64 / w.max(1) as f64).max(render_height as f64 / h.max(1) as f64);
    budget_scale.max(display_scale).min(1.0)
}

struct State {
    frames: Vec<Option<Arc<ColorImage>>>,
    position: usize,
    cancelled: bool,
    error: Option<String>,
}

pub struct Playback {
    pub source: Arc<AnimationSource>,
    pub transform: ImageTransform,
    pub scale: f64,
    delays: Vec<u32>,
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Playback {
    /// 재생을 준비하고 디코딩 스레드를 시작한다. `on_frame` 은 프레임이 하나 준비될 때마다 불린다.
    pub fn start(
        source: Arc<AnimationSource>,
        transform: ImageTransform,
        scale: f64,
        on_frame: impl Fn() + Send + 'static,
    ) -> Self {
        let n = source.frame_count().max(1);
        let (fw, fh) = frame_size(&source, scale);
        let frame_bytes = (fw as u64 * fh as u64 * 4).max(1);
        let fits = frame_bytes * n as u64 <= DEFAULT_BUDGET_BYTES;
        let window = if fits {
            n
        } else {
            ((DEFAULT_BUDGET_BYTES.min(STREAMING_BUDGET_BYTES) / frame_bytes) as usize)
                .clamp(MIN_WINDOW.min(n), n)
        };
        let shared = Arc::new((
            Mutex::new(State {
                frames: vec![None; n],
                position: 0,
                cancelled: false,
                error: None,
            }),
            Condvar::new(),
        ));
        let delays = source.delays_ms().to_vec();

        let worker_shared = shared.clone();
        let worker_source = source.clone();
        std::thread::Builder::new()
            .name("animation".into())
            .spawn(move || {
                let result = decode_loop(
                    &worker_source,
                    transform,
                    (fw, fh),
                    fits,
                    window,
                    &worker_shared,
                    &on_frame,
                );
                if let Err(message) = result {
                    let (lock, cv) = &*worker_shared;
                    lock.lock().unwrap_or_else(|e| e.into_inner()).error = Some(message);
                    cv.notify_all();
                    on_frame();
                }
            })
            .ok();

        Self {
            source,
            transform,
            scale,
            delays,
            shared,
        }
    }

    pub fn frame_count(&self) -> usize {
        self.delays.len().max(1)
    }

    pub fn delays_ms(&self) -> &[u32] {
        &self.delays
    }

    pub fn try_get_frame(&self, index: usize) -> Option<Arc<ColorImage>> {
        let state = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        state.frames.get(index).cloned().flatten()
    }

    pub fn error(&self) -> Option<String> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .error
            .clone()
    }

    /// 재생 위치를 알린다 (스트리밍이면 뒤쪽 프레임을 버리고 앞쪽을 디코딩하게 한다).
    pub fn set_position(&self, index: usize) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).position = index;
        cv.notify_all();
    }

    /// 지금 재생 중인 것을 이 조건에서 그대로 쓸 수 있는지 (해상도가 모자라면 다시 만든다).
    pub fn can_reuse(
        &self,
        source: &Arc<AnimationSource>,
        transform: ImageTransform,
        scale: f64,
    ) -> bool {
        Arc::ptr_eq(&self.source, source)
            && self.transform == transform
            && (self.scale >= 0.999 || self.scale + 0.02 >= scale)
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).cancelled = true;
        cv.notify_all();
    }
}

fn frame_size(source: &AnimationSource, scale: f64) -> (u32, u32) {
    let (w, h) = (source.width().max(1), source.height().max(1));
    let mut s = scale.min(1.0);
    let longest = w.max(h) as f64 * s;
    if longest > MAX_FRAME_SIDE as f64 {
        s *= MAX_FRAME_SIDE as f64 / longest;
    }
    if s >= 0.999 {
        (w, h)
    } else {
        (
            ((w as f64 * s).round() as u32).max(1),
            ((h as f64 * s).round() as u32).max(1),
        )
    }
}

fn distance(from: usize, to: usize, n: usize) -> usize {
    (to + n - from % n) % n
}

fn decode_loop(
    source: &AnimationSource,
    transform: ImageTransform,
    (fw, fh): (u32, u32),
    fits: bool,
    window: usize,
    shared: &(Mutex<State>, Condvar),
    on_frame: &dyn Fn(),
) -> Result<(), String> {
    let (lock, cv) = shared;
    let n = source.frame_count().max(1);
    loop {
        let frames = source.frames().map_err(|e| e.message().to_owned())?;
        for (index, frame) in frames.enumerate().take(n) {
            // 스트리밍: 재생 위치 앞쪽 창(window) 안에 들어올 때까지 기다린다.
            {
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if state.cancelled {
                        return Ok(());
                    }
                    if fits || distance(state.position, index, n) < window {
                        break;
                    }
                    state = cv.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                if state.frames[index].is_some() {
                    continue;
                }
            }
            let frame = frame.map_err(|e| e.message().to_owned())?;
            let image = Arc::new(to_color_image(prepare(frame, fw, fh, transform)));

            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            if state.cancelled {
                return Ok(());
            }
            state.frames[index] = Some(image);
            if !fits {
                let position = state.position;
                for (i, slot) in state.frames.iter_mut().enumerate() {
                    if i != position && distance(position, i, n) >= window {
                        *slot = None;
                    }
                }
            }
            drop(state);
            on_frame();
        }
        // 모두 보관했으면 끝 (한 프레임이라도 실패했으면 위에서 오류로 끝났다).
        let state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if fits || state.frames.iter().all(Option::is_some) {
            return Ok(());
        }
    }
}

fn prepare(frame: RgbaImage, fw: u32, fh: u32, transform: ImageTransform) -> RgbaImage {
    let frame = if frame.width() != fw || frame.height() != fh {
        resize_rgba(&frame, fw, fh)
    } else {
        frame
    };
    if transform.is_identity() {
        frame
    } else {
        apply_transform(frame, transform)
    }
}

pub fn to_color_image(image: RgbaImage) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];
    let pixels = image
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .collect();
    ColorImage::new(size, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_wraps() {
        assert_eq!(distance(0, 0, 5), 0);
        assert_eq!(distance(3, 1, 5), 3);
        assert_eq!(distance(4, 0, 5), 1);
    }
}
