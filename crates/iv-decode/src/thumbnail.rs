//! 하단 네비게이션용 썸네일 (C# `ThumbnailService`).
//! 요청은 LIFO 로 처리해 가장 최근에 화면에 나타난 항목을 먼저 만든다.
//! 소스가 바뀌면 [`ThumbnailService::cancel_all`] 로 대기 중인 요청을 버린다.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use image::RgbaImage;
use iv_color::{ColorManager, OutputColorProfile};
use iv_core::ImageInfo;
use iv_sources::ImageSource;

use crate::Result;
use crate::decode::{DecodeOptions, decode};
use crate::loader::read_image;
use crate::render::resize_rgba;

const MAX_WORKERS: usize = 2;
const MAX_PENDING: usize = 400;

/// (썸네일, 처리 완료 여부). 처리 완료 여부가 false 이면 요청이 버려진 것이라 다시 요청할 수 있다.
/// 백그라운드 스레드에서 불린다.
pub type ThumbnailCallback = Box<dyn FnOnce(Option<RgbaImage>, bool) + Send>;

/// 썸네일 하나를 만든다: 첫 프레임 · 첫 페이지를 `2 × pixel_size` 정도로 디코딩한 뒤,
/// 긴 변이 `pixel_size` 가 되도록 줄인다 (더 작은 이미지는 키우지 않는다).
pub fn create_thumbnail(
    source: &dyn ImageSource,
    info: &ImageInfo,
    pixel_size: u32,
    max_pixels: u64,
    output: &OutputColorProfile,
) -> Result<RgbaImage> {
    let data = read_image(source, info)?;
    let options = DecodeOptions {
        max_pixels,
        thumbnail_hint: Some(pixel_size.saturating_mul(2)),
        file_name: Some(info.name.clone()),
        page: 0,
        target: None,
        output: output.clone(),
    };
    let image = decode(data, &options)?.image;
    let (w, h) = image.dimensions();
    let longest = w.max(h);
    if longest <= pixel_size || pixel_size == 0 {
        return Ok(image);
    }
    let scale = pixel_size as f64 / longest as f64;
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    Ok(resize_rgba(&image, tw, th))
}

struct Request {
    generation: u64,
    source: Arc<dyn ImageSource>,
    info: ImageInfo,
    pixel_size: u32,
    callback: ThumbnailCallback,
}

#[derive(Default)]
struct State {
    pending: Vec<Request>,
    generation: u64,
    workers: usize,
}

struct Inner {
    state: Mutex<State>,
    max_pixels: AtomicU64,
    color: Option<Arc<ColorManager>>,
}

#[derive(Clone)]
pub struct ThumbnailService {
    inner: Arc<Inner>,
}

impl ThumbnailService {
    pub fn new(max_pixels: u64, color: Option<Arc<ColorManager>>) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State::default()),
                max_pixels: AtomicU64::new(max_pixels),
                color,
            }),
        }
    }

    pub fn set_max_pixels(&self, max_pixels: u64) {
        self.inner.max_pixels.store(max_pixels, Ordering::Relaxed);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 썸네일 생성을 요청한다.
    pub fn request(
        &self,
        source: Arc<dyn ImageSource>,
        info: ImageInfo,
        pixel_size: u32,
        callback: ThumbnailCallback,
    ) {
        let mut state = self.lock();
        let generation = state.generation;
        state.pending.push(Request {
            generation,
            source,
            info,
            pixel_size,
            callback,
        });
        let dropped = (state.pending.len() > MAX_PENDING).then(|| state.pending.remove(0));
        let start_worker = state.workers < MAX_WORKERS;
        if start_worker {
            state.workers += 1;
        }
        drop(state);

        // 가장 오래된(화면에서 이미 벗어났을 가능성이 높은) 요청을 버린다.
        if let Some(dropped) = dropped {
            (dropped.callback)(None, false);
        }
        if start_worker {
            let this = self.clone();
            std::thread::Builder::new()
                .name("iv-thumbnail".into())
                .spawn(move || this.worker_loop())
                .expect("thread spawn");
        }
    }

    /// 대기 중인 요청을 모두 버린다 (콜백은 부르지 않는다). 진행 중인 요청의 결과도 버린다.
    pub fn cancel_all(&self) {
        let mut state = self.lock();
        state.generation += 1;
        state.pending.clear();
    }

    /// 대기 중인 요청 수 (테스트용).
    pub fn pending_count(&self) -> usize {
        self.lock().pending.len()
    }

    fn worker_loop(&self) {
        loop {
            let request = {
                let mut state = self.lock();
                match state.pending.pop() {
                    Some(r) if r.generation == state.generation => r,
                    Some(_) => continue,
                    None => {
                        state.workers -= 1;
                        return;
                    }
                }
            };
            let output = self
                .inner
                .color
                .as_ref()
                .map_or_else(OutputColorProfile::srgb, |c| c.current());
            let max_pixels = self.inner.max_pixels.load(Ordering::Relaxed);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                create_thumbnail(
                    request.source.as_ref(),
                    &request.info,
                    request.pixel_size,
                    max_pixels,
                    &output,
                )
            }))
            .ok()
            .and_then(|r| r.ok());
            if request.generation != self.lock().generation {
                continue;
            }
            (request.callback)(result, true);
        }
    }
}
