//! 뷰어 상태와 동작 (C# `MainViewModel`): 소스 열기, 디코딩 · 렌더링 작업, 탐색, 확대 · 이동, 코믹 뷰어,
//! 슬라이드쇼, 미리 읽기, 썸네일, 삭제. 무거운 작업은 작업 스레드에서 하고 결과를 채널로 받는다.

use iv_core::i18n::{self, LanguagePack};
use iv_core::{t, tf};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, Vec2, vec2};
use iv_color::ColorManager;
use iv_core::comic::{self, ComicSpread};
use iv_core::navigation::Navigation;
use iv_core::resize::{self, DecodeTarget, DisplayLayout};
use iv_core::settings::{SettingsStore, ViewerSettings};
use iv_core::slideshow::{SlideShowOrder, SplitMix64};
use iv_core::transform::ImageTransform;
use iv_core::{
    CancelToken, ComicReadingDirection, DisplayMode, ImageFilter, ImageInfo, ImageSourceType,
    MetadataItem, SlideShowMode, SlideTransition,
};
use iv_decode::{DecodeError, DecodedImage, ImageLoader, Renderer, ThumbnailService};
use iv_sources::ImageSource;

use crate::info::{self, ColorPanelInfo};
use crate::playback::{self, Playback};
use crate::texture::{PreparedImage, TiledTexture, texture_options};
use crate::transition::{self, Effect, Outgoing, Transition};
use crate::watch;

/// OSD 표시 시간.
const OSD_DURATION: Duration = Duration::from_millis(1800);
/// 불러오는 동안 이 시간이 지나면 썸네일을 임시로 보여 준다.
const PLACEHOLDER_DELAY: Duration = Duration::from_millis(250);
/// 확대 · 창 크기 변경 후 정확한 크기로 다시 그리기까지 기다리는 시간.
const RENDER_DEBOUNCE: Duration = Duration::from_millis(120);
/// 보관할 썸네일 텍스처 수.
const MAX_THUMBNAILS: usize = 600;

/// 작업 스레드 → UI 메시지.
pub enum Msg {
    Opened {
        generation: u64,
        path: PathBuf,
        result: Result<Opened, String>,
    },
    Loaded {
        version: u64,
        reset_transform: bool,
        result: iv_decode::Result<(Arc<DecodedImage>, Option<Arc<DecodedImage>>)>,
    },
    Rendered {
        version: u64,
        request: RenderRequest,
        result: iv_decode::Result<Vec<PreparedImage>>,
    },
    Upgraded {
        version: u64,
        old_key: String,
        decoded: Arc<DecodedImage>,
    },
    Thumbnail {
        generation: u64,
        index: usize,
        image: Option<ColorImage>,
    },
    /// 감시 중인 폴더에서 이미지 파일이 바뀌었다.
    FolderChanged { generation: u64 },
    Refreshed {
        generation: u64,
        result: Result<Vec<ImageInfo>, String>,
        message: Option<String>,
    },
}

pub struct Opened {
    pub source: Arc<dyn ImageSource>,
    pub images: Vec<ImageInfo>,
    pub initial_file_name: Option<String>,
}

/// 한 페이지의 렌더링 요청.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRender {
    pub key: String,
    pub width: u32,
    pub height: u32,
}

/// 화면 하나(1 · 2 페이지)의 렌더링 요청. 같으면 다시 그리지 않는다.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    pub pages: Vec<PageRender>,
    pub filter: ImageFilter,
    pub transform: ImageTransform,
    /// 크게 확대해 픽셀을 그대로 보여 줄지 (텍스처 필터).
    pub nearest: bool,
}

/// 화면에 놓을 한 페이지. `decoded` 는 0 = 앞 페이지, 1 = 뒤 페이지, None = 빈 페이지.
#[derive(Clone, Debug)]
pub struct PagePlacement {
    pub decoded: Option<usize>,
    pub layout: DisplayLayout,
    /// 전체 표시 영역 안에서의 위치와 크기 (포인트).
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub struct ViewLayout {
    pub size: Vec2,
    pub scale: f64,
    pub pages: Vec<PagePlacement>,
}

/// 화면에 올린 렌더링 결과.
pub struct Shown {
    pub request: RenderRequest,
    pub textures: Vec<TiledTexture>,
    /// 그렸을 때의 배치 (다른 이미지로 넘어가는 동안 이전 이미지를 그대로 보여 줄 때 쓴다).
    pub layout: ViewLayout,
}

pub enum Thumb {
    Pending,
    Ready(TextureHandle, [usize; 2]),
    Failed,
}

/// 확인을 받아야 하는 동작 (UI 가 대화 상자를 띄운다).
pub enum PendingConfirm {
    Delete { path: PathBuf, info: ImageInfo },
}

pub struct Viewer {
    pub ctx: Context,
    pub store: SettingsStore,
    pub color: Arc<ColorManager>,
    pub loader: Arc<ImageLoader>,
    pub renderer: Arc<Renderer>,
    pub thumbnails: ThumbnailService,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    // 소스
    pub source: Option<Arc<dyn ImageSource>>,
    pub images: Arc<Vec<ImageInfo>>,
    pub nav: Navigation,
    source_generation: u64,
    pub opening: bool,
    pub message: Option<String>,

    // 현재 이미지
    pub page: usize,
    pub transform: ImageTransform,
    pub zoom: f64,
    pub decoded: Option<Arc<DecodedImage>>,
    pub second: Option<Arc<DecodedImage>>,
    pub error: Option<String>,
    pub loading: bool,
    loading_since: Instant,
    load_version: u64,
    load_cancel: CancelToken,
    prefetch_cancel: CancelToken,
    upgrading_key: Option<String>,
    pub info_items: Vec<MetadataItem>,
    /// 고를 수 있는 언어 (내장 + 언어 폴더). 이름 순서.
    pub languages: Vec<LanguagePack>,
    /// 정보 패널이 아직 이전 이미지의 내용인지. 새 이미지를 읽는 동안 잠깐은 그대로 두어 깜빡이지 않게 한다.
    info_stale: bool,

    // 렌더링 · 표시
    pub shown: Option<Shown>,
    requested: Option<RenderRequest>,
    render_version: u64,
    render_cancel: CancelToken,
    layout_changed_at: Option<Instant>,
    pub playback: Option<Playback>,
    pub anim_texture: Option<TextureHandle>,
    pub anim_index: usize,
    anim_due: Instant,
    anim_started: Instant,

    // 화면 배치 (포인트)
    pub viewport: Rect,
    pub ppp: f32,
    pub offset: Vec2,
    last_size: Vec2,
    last_viewport: Vec2,
    reset_position: bool,
    pub zoom_anchor: Option<Pos2>,

    // 코믹 뷰어
    wide: Vec<bool>,
    blanks: HashSet<usize>,
    pub spreads: Vec<ComicSpread>,

    // 슬라이드쇼
    pub slideshow: SlideShowOrder,
    pub slideshow_playing: bool,
    slideshow_due: Instant,
    last_direction: i32,
    last_manual_navigation: Option<Instant>,
    /// 진행 중이거나 다음 이미지를 기다리는 전환 효과.
    pub transition: Option<Transition>,
    transition_rng: SplitMix64,
    last_effect: Option<Effect>,
    rapid_navigation: bool,

    // 썸네일
    pub thumbs: HashMap<usize, Thumb>,
    thumb_generation: u64,
    pub thumb_pixel_size: u32,
    /// 대화 상자(이미지 목록)의 썸네일 줄에 보이는 범위. 정리할 때 함께 남긴다.
    pub dialog_thumb_range: Option<std::ops::Range<usize>>,

    pub osd: Option<(String, Instant)>,
    // 폴더 감시
    watcher: Option<watch::FolderWatcher>,
    watch_due: Option<Instant>,
    /// 대화 상자가 열려 있는 동안 true (UI 가 매 프레임 알려 준다). 폴더 변경 반영 · 슬라이드쇼를 미룬다.
    pub hold_refresh: bool,
    /// UI 가 알림 상자로 보여 줄 오류 메시지.
    pub notices: Vec<String>,
    pub pending_confirm: Option<PendingConfirm>,
    /// 창 제목이 바뀌었으면 UI 가 반영한다.
    pub title: String,
}

impl Viewer {
    pub fn new(ctx: Context, store: SettingsStore, languages: Vec<LanguagePack>) -> Self {
        let settings = store.current().clone();
        let color = Arc::new(ColorManager::new());
        color.set_mode(settings.display.color_mode);
        let max_pixels = max_pixels(&settings);
        let loader = Arc::new(ImageLoader::new(max_pixels, Some(color.clone())));
        let renderer = Arc::new(Renderer::new(settings.filter.clone()));
        let thumbnails = ThumbnailService::new(max_pixels, Some(color.clone()));
        let (tx, rx) = channel();
        let mut slideshow = SlideShowOrder::default();
        slideshow.set_mode(settings.slideshow.mode);
        slideshow.set_interval_seconds(settings.slideshow.interval_seconds);
        slideshow.repeat = settings.slideshow.repeat;
        let now = Instant::now();
        Self {
            ctx,
            color,
            loader,
            renderer,
            thumbnails,
            tx,
            rx,
            source: None,
            images: Arc::new(Vec::new()),
            nav: Navigation::new(settings.navigation.wrap_around),
            source_generation: 0,
            opening: false,
            message: None,
            page: 0,
            transform: ImageTransform::IDENTITY,
            zoom: 1.0,
            decoded: None,
            second: None,
            error: None,
            loading: false,
            loading_since: now,
            load_version: 0,
            load_cancel: CancelToken::new(),
            prefetch_cancel: CancelToken::new(),
            upgrading_key: None,
            info_items: Vec::new(),
            languages,
            info_stale: false,
            shown: None,
            requested: None,
            render_version: 0,
            render_cancel: CancelToken::new(),
            layout_changed_at: None,
            playback: None,
            anim_texture: None,
            anim_index: 0,
            anim_due: now,
            anim_started: now,
            viewport: Rect::NOTHING,
            ppp: 1.0,
            offset: Vec2::ZERO,
            last_size: Vec2::ZERO,
            last_viewport: Vec2::ZERO,
            reset_position: true,
            zoom_anchor: None,
            wide: Vec::new(),
            blanks: HashSet::new(),
            spreads: Vec::new(),
            slideshow,
            slideshow_playing: false,
            slideshow_due: now,
            last_direction: 1,
            last_manual_navigation: None,
            transition: None,
            transition_rng: SplitMix64::from_time(),
            last_effect: None,
            rapid_navigation: false,
            thumbs: HashMap::new(),
            thumb_generation: 0,
            thumb_pixel_size: 0,
            dialog_thumb_range: None,
            osd: None,
            watcher: None,
            watch_due: None,
            hold_refresh: false,
            notices: Vec::new(),
            pending_confirm: None,
            title: "ImageViewer".into(),
            store,
        }
    }

    pub fn settings(&self) -> &ViewerSettings {
        self.store.current()
    }

    pub fn settings_mut(&mut self) -> &mut ViewerSettings {
        self.store.current_mut()
    }

    pub fn show_osd(&mut self, text: impl Into<String>) {
        self.osd = Some((text.into(), Instant::now() + OSD_DURATION));
        self.ctx.request_repaint_after(OSD_DURATION);
    }

    pub fn is_comic(&self) -> bool {
        self.settings().display.comic_mode
    }

    pub fn current_index(&self) -> Option<usize> {
        self.nav.current()
    }

    pub fn current_info(&self) -> Option<&ImageInfo> {
        self.current_index().and_then(|i| self.images.get(i))
    }

    /// 업데이트 뒤 다시 열 경로: 보고 있던 이미지 파일, 아니면 폴더 · 압축 파일 (C# `RelaunchPath`).
    pub fn relaunch_path(&self) -> Option<PathBuf> {
        if let Some(info) = self.current_info()
            && info.source_type == ImageSourceType::File
            && info.full_path.is_file()
        {
            return Some(info.full_path.clone());
        }
        self.source.as_ref().map(|s| s.info().path.clone())
    }

    fn send(&self) -> (Sender<Msg>, Context) {
        (self.tx.clone(), self.ctx.clone())
    }

    // ------------------------------------------------------------------
    // 소스 열기

    /// 폴더 · 압축 파일 · 이미지 파일을 연다 (목록 읽기는 작업 스레드).
    pub fn open_path(&mut self, path: PathBuf) {
        self.source_generation += 1;
        let generation = self.source_generation;
        let max_entry = self.settings().limits.max_entry_bytes();
        self.opening = true;
        let (tx, ctx) = self.send();
        std::thread::spawn(move || {
            let result = iv_sources::open(&path, max_entry)
                .map_err(|e| e.to_string())
                .and_then(|opened| {
                    let source: Arc<dyn ImageSource> = Arc::from(opened.source);
                    let images = source
                        .list_images(&CancelToken::new())
                        .map_err(|e| e.to_string())?;
                    Ok(Opened {
                        source,
                        images,
                        initial_file_name: opened.initial_file_name,
                    })
                });
            let _ = tx.send(Msg::Opened {
                generation,
                path,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn on_opened(&mut self, path: &Path, result: Result<Opened, String>) {
        self.opening = false;
        let opened = match result {
            Ok(o) => o,
            Err(message) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                log::warn!("열지 못했습니다: {}: {message}", path.display());
                self.notices
                    .push(tf!("viewer.cannot_open", name = name, message = message));
                return;
            }
        };
        let initial = opened
            .initial_file_name
            .as_deref()
            .and_then(|name| {
                opened
                    .images
                    .iter()
                    .position(|i| i.name.eq_ignore_ascii_case(name))
            })
            .unwrap_or(0);
        self.set_source(opened.source, opened.images, initial);
    }

    fn set_source(&mut self, source: Arc<dyn ImageSource>, images: Vec<ImageInfo>, initial: usize) {
        self.stop_slideshow(false);
        self.cancel_work();
        self.thumbnails.cancel_all();
        self.loader.clear_cache();
        self.renderer.clear_cache();
        self.reset_thumbnails();
        self.slideshow.reset_order();

        let count = images.len();
        let empty = no_images_message(source.info().source_type);
        self.source = Some(source);
        self.refresh_watcher();
        self.images = Arc::new(images);
        self.nav.reset(count, initial);
        self.wide = vec![false; count];
        self.blanks.clear();
        self.rebuild_spreads();
        self.clear_current();
        self.last_direction = 1;

        if count == 0 {
            self.message = Some(empty.to_owned());
            self.update_title();
            return;
        }
        self.message = None;
        if self.is_comic()
            && let Some(start) = self
                .current_index()
                .and_then(|i| comic::spread_start(&self.spreads, i))
        {
            self.nav.move_to(start);
        }
        self.load_current(true);
    }

    fn clear_current(&mut self) {
        self.decoded = None;
        self.second = None;
        self.shown = None;
        self.transition = None;
        self.requested = None;
        self.stop_animation();
        self.error = None;
        self.info_items.clear();
        self.loading = false;
        self.zoom = 1.0;
        self.page = 0;
    }

    fn cancel_work(&mut self) {
        self.load_cancel.cancel();
        self.render_cancel.cancel();
        self.prefetch_cancel.cancel();
        self.load_version += 1;
        self.render_version += 1;
    }

    /// 목록을 다시 읽는다 (삭제 후). 같은 위치의 이미지를 보여 준다.
    pub fn refresh_source(&mut self, message: Option<String>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        let generation = self.source_generation;
        let (tx, ctx) = self.send();
        std::thread::spawn(move || {
            let result = source
                .list_images(&CancelToken::new())
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Refreshed {
                generation,
                result,
                message,
            });
            ctx.request_repaint();
        });
    }

    /// 이미지 목록을 다시 읽은 결과를 반영한다 (C# `RefreshSourceAsync`).
    /// 현재 이미지는 그대로 두고, 지워졌으면 같은 위치의 이미지를, 내용이 바뀌었으면 다시 읽어 표시한다.
    /// 바뀌지 않은 항목의 썸네일 · 캐시는 그대로 쓴다. `message` 가 있으면 변경 요약 대신 그것을 보여 준다.
    fn on_refreshed(&mut self, result: Result<Vec<ImageInfo>, String>, message: Option<String>) {
        let images = match result {
            Ok(images) => images,
            Err(e) => {
                log::warn!("변경된 폴더를 다시 읽지 못했습니다: {e}");
                return;
            }
        };
        let Some(source) = self.source.clone() else {
            return;
        };
        let old = Arc::clone(&self.images);
        let old_by_key: HashMap<String, usize> = old
            .iter()
            .enumerate()
            .map(|(i, info)| (info.key(), i))
            .collect();

        // 바뀐 파일의 캐시를 버린다.
        let mut any_modified = false;
        for image in &images {
            if let Some(&i) = old_by_key.get(&image.key())
                && is_modified(&old[i], image)
            {
                any_modified = true;
                self.loader.invalidate(image);
                self.renderer.invalidate(image);
            }
        }
        // 이미 반영한 변경(뒤늦게 온 폴더 감시 이벤트 등)이면 아무것도 하지 않는다.
        if !any_modified
            && images.len() == old.len()
            && images
                .iter()
                .zip(old.iter())
                .all(|(a, b)| a.key() == b.key())
        {
            if let Some(message) = message {
                self.show_osd(message);
            }
            return;
        }

        let previous = self.current_info().cloned();
        let previous_index = self.current_index().unwrap_or(0);
        let found = previous
            .as_ref()
            .and_then(|p| images.iter().position(|i| i.key() == p.key()));
        let current_removed = previous.is_some() && found.is_none();
        let current_modified = found.is_some_and(|i| {
            previous
                .as_ref()
                .is_some_and(|p| is_modified(p, &images[i]))
        });
        let index = found.unwrap_or_else(|| previous_index.min(images.len().saturating_sub(1)));

        // 바뀌지 않은 항목의 썸네일 · 양면 판정은 새 위치로 옮긴다 (진행 중인 요청은 버린다).
        let new_index_of = |old_index: usize| -> Option<usize> {
            let info = old.get(old_index)?;
            let key = info.key();
            images
                .iter()
                .position(|i| i.key() == key)
                .filter(|&n| !is_modified(info, &images[n]))
        };
        let old_thumbs = std::mem::take(&mut self.thumbs);
        self.thumbnails.cancel_all();
        self.thumb_generation += 1;
        for (old_index, thumb) in old_thumbs {
            if matches!(thumb, Thumb::Ready(..))
                && let Some(n) = new_index_of(old_index)
            {
                self.thumbs.insert(n, thumb);
            }
        }
        let mut wide = vec![false; images.len()];
        for (old_index, &w) in self.wide.iter().enumerate() {
            if w && let Some(n) = new_index_of(old_index) {
                wide[n] = true;
            }
        }

        let old_count = old.len();
        let count = images.len();
        self.images = Arc::new(images);
        self.nav.reset(count, index);
        self.slideshow.reset_order();
        self.wide = wide;
        self.blanks.clear();
        self.rebuild_spreads();

        if count == 0 {
            self.stop_slideshow(false);
            self.cancel_work();
            self.clear_current();
            let empty = no_images_message(source.info().source_type);
            self.message = Some(empty.to_owned());
            self.update_title();
            self.show_osd(message.unwrap_or_else(|| t!("osd.no_images_in_folder").to_owned()));
            return;
        }
        self.message = None;
        if self.is_comic()
            && let Some(start) = comic::spread_start(&self.spreads, index)
        {
            self.nav.move_to(start);
        }
        if current_removed || current_modified || self.decoded.is_none() {
            self.load_current(current_removed);
        } else {
            self.update_title();
        }

        let summary = match count as i64 - old_count as i64 {
            d if d > 0 => tf!("osd.folder_added", total = group(count), count = d),
            d if d < 0 => tf!("osd.folder_removed", count = -d, total = group(count)),
            _ if current_modified => t!("osd.current_image_reloaded").to_owned(),
            _ => tf!("osd.folder_changed", total = group(count)),
        };
        self.show_osd(message.unwrap_or(summary));
    }

    // ------------------------------------------------------------------
    // 폴더 감시

    /// 일반 폴더를 열었고 설정이 켜져 있으면 폴더를 감시한다 (하위 폴더 제외). 그 밖에는 감시를 멈춘다.
    pub fn refresh_watcher(&mut self) {
        self.watcher = None;
        self.watch_due = None;
        if !self.settings().navigation.watch_folder {
            return;
        }
        let Some(folder) = self
            .source
            .as_ref()
            .map(|s| s.info())
            .filter(|i| i.source_type == iv_core::ImageSourceType::File)
            .map(|i| i.path.clone())
        else {
            return;
        };
        let generation = self.source_generation;
        let (tx, ctx) = self.send();
        match watch::watch_folder(&folder, move || {
            let _ = tx.send(Msg::FolderChanged { generation });
            ctx.request_repaint();
        }) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(e) => log::warn!("폴더 감시를 시작하지 못했습니다: {e}"),
        }
    }

    /// 감시 이벤트를 잠시(0.7초) 모았다가 한 번에 목록을 다시 읽는다. 대화 상자가 열려 있으면 닫힐 때까지 미룬다.
    fn tick_watch(&mut self, now: Instant) {
        let Some(due) = self.watch_due else {
            return;
        };
        if now < due {
            self.ctx.request_repaint_after(due - now);
            return;
        }
        if self.hold_refresh {
            self.ctx.request_repaint_after(WATCH_DEBOUNCE);
            return;
        }
        self.watch_due = None;
        self.refresh_source(None);
    }

    // ------------------------------------------------------------------
    // 메시지 처리 · 매 프레임

    /// 작업 결과를 반영하고 타이머(애니메이션 · 슬라이드쇼 · 지연 렌더링)를 진행한다.
    pub fn update(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
        let now = Instant::now();
        if self.osd.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.osd = None;
        }
        self.tick_watch(now);
        self.tick_slideshow(now);
        self.tick_animation(now);
        self.update_render(now);
        if self.loading && self.info_stale && now - self.loading_since >= PLACEHOLDER_DELAY {
            self.info_stale = false;
            if let Some(info) = self.current_info().cloned() {
                self.info_items = info::build_info_items(&info, None, self.transform, None);
            }
        }
        if self.loading {
            let wait = PLACEHOLDER_DELAY.saturating_sub(now - self.loading_since);
            self.ctx
                .request_repaint_after(wait.max(Duration::from_millis(30)));
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Opened {
                generation,
                path,
                result,
            } => {
                if generation == self.source_generation {
                    self.on_opened(&path, result);
                }
            }
            Msg::Loaded {
                version,
                reset_transform,
                result,
            } => {
                if version == self.load_version {
                    self.on_loaded(reset_transform, result);
                }
            }
            Msg::Rendered {
                version,
                request,
                result,
            } => {
                if version == self.render_version {
                    self.on_rendered(request, result);
                }
            }
            Msg::Upgraded {
                version,
                old_key,
                decoded,
            } => {
                if self.upgrading_key.as_deref() == Some(old_key.as_str()) {
                    self.upgrading_key = None;
                }
                if version == self.load_version
                    && self.decoded.as_ref().is_some_and(|d| d.key() == old_key)
                {
                    self.decoded = Some(decoded);
                }
            }
            Msg::Thumbnail {
                generation,
                index,
                image,
            } => {
                if generation == self.thumb_generation {
                    self.on_thumbnail(index, image);
                }
            }
            Msg::FolderChanged { generation } => {
                if generation == self.source_generation {
                    self.watch_due = Some(Instant::now() + WATCH_DEBOUNCE);
                }
            }
            Msg::Refreshed {
                generation,
                result,
                message,
            } => {
                if generation == self.source_generation {
                    self.on_refreshed(result, message);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // 디코딩

    fn decode_target(&self) -> Option<DecodeTarget> {
        let (w, h) = self.viewport_pixels()?;
        Some(DecodeTarget {
            mode: self.settings().display.mode,
            viewport_width: w,
            viewport_height: h,
        })
    }

    fn viewport_pixels(&self) -> Option<(f64, f64)> {
        (self.viewport.is_positive()).then(|| {
            (
                (self.viewport.width() * self.ppp) as f64,
                (self.viewport.height() * self.ppp) as f64,
            )
        })
    }

    /// 현재 이미지(코믹 뷰어면 현재 화면의 1 · 2 페이지)를 디코딩한다.
    pub fn load_current(&mut self, reset_transform: bool) {
        self.load_cancel.cancel();
        self.render_cancel.cancel();
        self.prefetch_cancel.cancel();
        self.load_version += 1;
        let version = self.load_version;
        let cancel = CancelToken::new();
        self.load_cancel = cancel.clone();

        let (Some(source), Some(index)) = (self.source.clone(), self.current_index()) else {
            return;
        };
        let Some(info) = self.images.get(index).cloned() else {
            return;
        };

        let comic = self.is_comic();
        let spread = comic
            .then(|| comic::find_spread(&self.spreads, index).copied())
            .flatten();
        let target = self.decode_target();
        let first_target = match (comic, spread, target) {
            (true, Some(s), Some(t)) if !s.is_wide_single => Some(DecodeTarget {
                viewport_width: (t.viewport_width / 2.0).max(1.0),
                ..t
            }),
            _ => target,
        };
        let second_info = spread
            .and_then(|s| s.second)
            .and_then(|i| self.images.get(i).cloned());
        let page = if comic { 0 } else { self.page };

        self.loading = true;
        self.loading_since = Instant::now();
        self.error = None;
        if self.info_items.is_empty() {
            self.info_items = info::build_info_items(&info, None, self.transform, None);
        } else {
            // 금방 읽히면 바로 새 내용으로 바꾼다. 오래 걸리면 update() 가 파일 정보만 먼저 보여 준다.
            self.info_stale = true;
        }
        self.update_title_for(&[info.name.as_str()]);

        let loader = self.loader.clone();
        let (tx, ctx) = self.send();
        std::thread::spawn(move || {
            let result = loader
                .load(&source, &info, page, first_target, &cancel, false)
                .map(|first| {
                    let second = second_info.and_then(|second| {
                        loader
                            .load(&source, &second, 0, first_target, &cancel, false)
                            .ok()
                    });
                    (first, second)
                });
            let _ = tx.send(Msg::Loaded {
                version,
                reset_transform,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn on_loaded(
        &mut self,
        reset_transform: bool,
        result: iv_decode::Result<(Arc<DecodedImage>, Option<Arc<DecodedImage>>)>,
    ) {
        self.loading = false;
        let (first, mut second) = match result {
            Ok(r) => r,
            Err(DecodeError::Cancelled) => return,
            Err(e) => {
                let name = self
                    .current_info()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.decoded = None;
                self.second = None;
                self.shown = None;
                self.transition = None;
                self.requested = None;
                self.stop_animation();
                log::warn!("이미지를 읽지 못했습니다: {name}: {}", e.message());
                self.error = Some(format!("{name}\n\n{}", e.message()));
                self.info_stale = false;
                if let Some(info) = self.current_info().cloned() {
                    self.info_items = info::build_info_items(&info, None, self.transform, None);
                }
                return;
            }
        };

        // 코믹 뷰어: 정사각형 · 가로 이미지는 단독 1장으로 표시한다.
        if self.is_comic()
            && let Some(index) = self.current_index()
        {
            let first_wide =
                comic::is_wide_image(first.original_width, first.original_height, false);
            let second_index = comic::find_spread(&self.spreads, index).and_then(|s| s.second);
            let second_wide = second
                .as_ref()
                .is_some_and(|s| comic::is_wide_image(s.original_width, s.original_height, false));
            let mut changed = self.set_wide(index, first_wide);
            if let Some(si) = second_index
                && second.is_some()
            {
                changed |= self.set_wide(si, second_wide);
            }
            if first_wide || second_wide {
                second = None;
            }
            if changed {
                self.rebuild_spreads();
            }
        }

        self.stop_animation();
        if reset_transform {
            self.transform = ImageTransform::IDENTITY;
        }
        self.zoom = 1.0;
        self.reset_position = true;
        self.page = first.page_index;
        self.decoded = Some(first);
        self.second = second;
        self.refresh_info();
        self.update_title();
        self.start_prefetch();
    }

    fn set_wide(&mut self, index: usize, wide: bool) -> bool {
        match self.wide.get_mut(index) {
            Some(w) if *w != wide => {
                *w = wide;
                true
            }
            _ => false,
        }
    }

    pub fn rebuild_spreads(&mut self) {
        self.spreads =
            comic::build_spreads(self.images.len(), Some(&self.wide), Some(&self.blanks));
    }

    /// 정보 패널 내용을 새로 만든다 (색 관리 방식 · 모니터가 바뀐 경우 포함).
    pub fn refresh_info(&mut self) {
        self.info_stale = false;
        if let Some(info) = self.current_info().cloned() {
            let color = ColorPanelInfo {
                mode: info::color_mode_name(self.settings().display.color_mode).to_owned(),
                status: self.color.status_text(),
            };
            self.info_items = info::build_info_items(
                &info,
                self.decoded.as_deref(),
                self.transform,
                Some(&color),
            );
        }
    }

    pub fn update_title(&mut self) {
        let names: Vec<String> = match (&self.decoded, &self.second) {
            (Some(a), Some(b)) => {
                let (l, r) = comic::order_pair(
                    Some(a.info.name.clone()),
                    Some(b.info.name.clone()),
                    self.settings().display.comic_direction,
                );
                l.into_iter().chain(r).collect()
            }
            (Some(a), None) => vec![a.info.name.clone()],
            _ => self
                .current_info()
                .map(|i| vec![i.name.clone()])
                .unwrap_or_default(),
        };
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.update_title_for(&refs);
    }

    fn update_title_for(&mut self, names: &[&str]) {
        let source_name = self.source.as_ref().map(|s| s.info().display_name());
        self.title = info::window_title(names, source_name.as_deref());
    }

    // ------------------------------------------------------------------
    // 배치 · 렌더링

    /// 지금 표시 조건에서의 화면 배치. 디코딩된 이미지나 표시 영역이 없으면 None.
    pub fn layout(&self) -> Option<ViewLayout> {
        let first = self.decoded.as_ref()?;
        let (vw, vh) = self.viewport_pixels()?;
        let mode = self.settings().display.mode;
        let ppp = self.ppp as f64;
        let size_of = |d: &DecodedImage| {
            self.transform
                .apply_size(d.original_width, d.original_height)
        };
        let to_points = |l: &DisplayLayout| {
            vec2(
                (l.display_width / ppp) as f32,
                (l.display_height / ppp) as f32,
            )
        };

        if !self.is_comic() {
            let (w, h) = size_of(first);
            let layout = resize::calculate(mode, self.zoom, w, h, vw, vh);
            let size = to_points(&layout);
            return Some(ViewLayout {
                size,
                scale: layout.scale,
                pages: vec![PagePlacement {
                    decoded: Some(0),
                    layout,
                    rect: Rect::from_min_size(Pos2::ZERO, size),
                }],
            });
        }

        let index = self.current_index()?;
        let spread = comic::find_spread(&self.spreads, index).copied();
        let wide_single = self.second.is_none()
            && comic::is_wide_image(first.original_width, first.original_height, false);
        let half = (vw / 2.0).max(1.0);
        let (fw, fh) = size_of(first);
        let first_layout = resize::calculate(
            mode,
            self.zoom,
            fw,
            fh,
            if wide_single { vw } else { half },
            vh,
        );
        let second_layout = self.second.as_ref().map(|s| {
            let (sw, sh) = size_of(s);
            resize::calculate(mode, self.zoom, sw, sh, half, vh)
        });
        let trailing_blank = spread.is_some_and(|s| s.trailing_blank) && !wide_single;

        let first_size = to_points(&first_layout);
        let mut slots: Vec<(Option<usize>, DisplayLayout, Vec2)> =
            vec![(Some(0), first_layout, first_size)];
        if let Some(l) = second_layout {
            slots.push((Some(1), l, to_points(&l)));
        } else if trailing_blank {
            slots.push((None, first_layout, first_size));
        }
        if slots.len() == 2
            && self.settings().display.comic_direction == ComicReadingDirection::RightToLeft
        {
            slots.reverse();
        }
        let width: f32 = slots.iter().map(|s| s.2.x).sum();
        let height = slots.iter().map(|s| s.2.y).fold(0.0, f32::max);
        let mut x = 0.0;
        let pages = slots
            .into_iter()
            .map(|(decoded, layout, size)| {
                let rect = Rect::from_min_size(Pos2::new(x, (height - size.y) / 2.0), size);
                x += size.x;
                PagePlacement {
                    decoded,
                    layout,
                    rect,
                }
            })
            .collect();
        Some(ViewLayout {
            size: vec2(width, height),
            scale: first_layout.scale,
            pages,
        })
    }

    fn decoded_page(&self, index: usize) -> Option<&Arc<DecodedImage>> {
        match index {
            0 => self.decoded.as_ref(),
            _ => self.second.as_ref(),
        }
    }

    fn render_request(&self, layout: &ViewLayout) -> RenderRequest {
        let pages = layout
            .pages
            .iter()
            .filter_map(|p| {
                let d = self.decoded_page(p.decoded?)?;
                Some(PageRender {
                    key: d.key(),
                    width: p.layout.render_width,
                    height: p.layout.render_height,
                })
            })
            .collect();
        RenderRequest {
            pages,
            filter: self.settings().display.filter,
            transform: self.transform,
            nearest: layout.scale >= 3.0,
        }
    }

    /// 필요한 렌더링을 시작한다. 같은 이미지의 크기만 바뀌었으면 잠시 기다렸다가 다시 그린다.
    fn update_render(&mut self, now: Instant) {
        let Some(layout) = self.layout() else {
            return;
        };
        let request = self.render_request(&layout);
        if self.requested.as_ref() == Some(&request) {
            return;
        }
        let same_image = self.shown.as_ref().is_some_and(|s| {
            s.request
                .pages
                .iter()
                .map(|p| &p.key)
                .eq(request.pages.iter().map(|p| &p.key))
                && s.request.filter == request.filter
                && s.request.transform == request.transform
        });
        if same_image {
            if self.shown.as_ref().is_some_and(|s| s.request == request) {
                self.requested = Some(request);
                return;
            }
            let since = *self.layout_changed_at.get_or_insert(now);
            if now - since < RENDER_DEBOUNCE {
                self.ctx
                    .request_repaint_after(RENDER_DEBOUNCE - (now - since));
                return;
            }
        }
        self.layout_changed_at = None;
        self.dispatch_render(request, &layout);
    }

    fn dispatch_render(&mut self, request: RenderRequest, layout: &ViewLayout) {
        self.render_cancel.cancel();
        self.render_version += 1;
        let version = self.render_version;
        let cancel = CancelToken::new();
        self.render_cancel = cancel.clone();
        self.requested = Some(request.clone());

        // 줄여 읽은 이미지로는 해상도가 모자라면(원본 크기 · 확대) 원본을 백그라운드에서 읽는다.
        if !self.is_comic()
            && let Some(decoded) = self.decoded.clone()
        {
            let page = &layout.pages[0].layout;
            self.request_full_resolution(&decoded, page);
            // 애니메이션 재생
            self.ensure_playback(&decoded, page);
        }

        let jobs: Vec<(Arc<DecodedImage>, u32, u32)> = layout
            .pages
            .iter()
            .filter_map(|p| {
                let d = self.decoded_page(p.decoded?)?.clone();
                Some((d, p.layout.render_width, p.layout.render_height))
            })
            .collect();
        let renderer = self.renderer.clone();
        let (filter, transform) = (request.filter, request.transform);
        let (tx, ctx) = self.send();
        std::thread::spawn(move || {
            let result = jobs
                .iter()
                .map(|(d, w, h)| {
                    renderer
                        .render(d, *w, *h, filter, transform, &cancel, false)
                        .map(|image| PreparedImage::from_rgba(&image))
                })
                .collect::<iv_decode::Result<Vec<_>>>();
            let _ = tx.send(Msg::Rendered {
                version,
                request,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn on_rendered(
        &mut self,
        request: RenderRequest,
        result: iv_decode::Result<Vec<PreparedImage>>,
    ) {
        match result {
            Ok(prepared) => {
                let options = if request.nearest {
                    texture_options(4.0)
                } else {
                    texture_options(1.0)
                };
                let textures = prepared
                    .into_iter()
                    .map(|p| p.upload(&self.ctx, "image", options))
                    .collect();
                let layout = self.layout().unwrap_or(ViewLayout {
                    size: Vec2::ZERO,
                    scale: 1.0,
                    pages: Vec::new(),
                });
                self.shown = Some(Shown {
                    request,
                    textures,
                    layout,
                });
                self.error = None;
            }
            Err(DecodeError::Cancelled) => {
                self.requested = None;
            }
            Err(e) => {
                let name = self
                    .current_info()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                log::warn!("표시용 변환 실패: {name}: {}", e.message());
                self.error = Some(tf!(
                    "viewer.render_failed",
                    message = e.message(),
                    name = name
                ));
            }
        }
    }

    /// 지금 화면에 보이는 렌더링 결과가 현재 이미지의 것인지.
    pub fn shown_is_current(&self) -> bool {
        let Some(shown) = &self.shown else {
            return false;
        };
        let keys: Vec<String> = [self.decoded.as_ref(), self.second.as_ref()]
            .into_iter()
            .flatten()
            .map(|d| d.key())
            .collect();
        // 원본 해상도로 바꿔 끼운 직후에는 키가 달라도 같은 파일이다. 코믹 방향을 바꾸면 순서만 다르다.
        shown.request.pages.len() == keys.len()
            && shown.request.transform == self.transform
            && keys.iter().all(|k| {
                shown
                    .request
                    .pages
                    .iter()
                    .any(|p| strip_reduced(&p.key) == strip_reduced(k))
            })
    }

    /// 화면의 한 페이지(0 = 앞, 1 = 뒤)에 그릴 텍스처.
    pub fn texture_for_page<'a>(&self, shown: &'a Shown, page: usize) -> Option<&'a TiledTexture> {
        let key = self.decoded_page(page)?.key();
        let index = shown
            .request
            .pages
            .iter()
            .position(|p| strip_reduced(&p.key) == strip_reduced(&key))?;
        shown.textures.get(index)
    }

    /// 불러오는 중에 썸네일을 임시로 보여 줄 때인지.
    pub fn show_placeholder(&self) -> bool {
        self.loading
            && self.loading_since.elapsed() >= PLACEHOLDER_DELAY
            && !self.shown_is_current()
    }

    fn request_full_resolution(&mut self, decoded: &Arc<DecodedImage>, layout: &DisplayLayout) {
        if !decoded.is_reduced() {
            return;
        }
        let (w, h) = self.transform.apply_size(decoded.width(), decoded.height());
        if layout.render_width as f64 <= w as f64 * 1.02
            && layout.render_height as f64 <= h as f64 * 1.02
        {
            return;
        }
        let key = decoded.key();
        if self.upgrading_key.as_deref() == Some(key.as_str()) {
            return;
        }
        let Some(source) = self.source.clone() else {
            return;
        };
        self.upgrading_key = Some(key.clone());
        let version = self.load_version;
        let loader = self.loader.clone();
        let (info, page) = (decoded.info.clone(), decoded.page_index);
        let (tx, ctx) = self.send();
        std::thread::spawn(move || {
            if let Ok(full) = loader.load(&source, &info, page, None, &CancelToken::new(), true) {
                let _ = tx.send(Msg::Upgraded {
                    version,
                    old_key: key,
                    decoded: full,
                });
                ctx.request_repaint();
            }
        });
    }

    // ------------------------------------------------------------------
    // 애니메이션

    fn ensure_playback(&mut self, decoded: &Arc<DecodedImage>, layout: &DisplayLayout) {
        let Some(animation) = decoded.animation.clone() else {
            self.stop_animation();
            return;
        };
        if !decoded.is_animated() || !self.settings().display.play_animations {
            self.stop_animation();
            return;
        }
        let scale = playback::animation_scale(
            decoded,
            &animation,
            self.transform,
            layout.render_width,
            layout.render_height,
        );
        if self
            .playback
            .as_ref()
            .is_some_and(|p| p.can_reuse(&animation, self.transform, scale))
        {
            return;
        }
        self.stop_animation();
        let ctx = self.ctx.clone();
        self.playback = Some(Playback::start(
            animation,
            self.transform,
            scale,
            move || ctx.request_repaint(),
        ));
        self.anim_index = usize::MAX;
        self.anim_due = Instant::now();
        self.anim_started = Instant::now();
    }

    pub fn stop_animation(&mut self) {
        self.playback = None;
        self.anim_texture = None;
        self.anim_index = 0;
    }

    fn tick_animation(&mut self, now: Instant) {
        let Some(playback) = &self.playback else {
            return;
        };
        if now < self.anim_due {
            self.ctx.request_repaint_after(self.anim_due - now);
            return;
        }
        let n = playback.frame_count();
        let next = if self.anim_index == usize::MAX {
            0
        } else {
            (self.anim_index + 1) % n
        };
        let Some(frame) = playback.try_get_frame(next) else {
            if let Some(error) = playback.error() {
                tracing_error(&error);
                self.playback = None;
                return;
            }
            // 다음 프레임을 아직 디코딩 중: 곧 다시 확인한다.
            self.ctx.request_repaint_after(Duration::from_millis(10));
            return;
        };
        playback.set_position(next);
        let delay =
            Duration::from_millis(playback.delays_ms().get(next).copied().unwrap_or(100) as u64);
        let options = texture_options(1.0);
        match &mut self.anim_texture {
            Some(handle) => handle.set(egui::ImageData::Color(frame), options),
            None => {
                self.anim_texture = Some(self.ctx.load_texture(
                    "animation",
                    egui::ImageData::Color(frame),
                    options,
                ));
            }
        }
        // 늦어진 만큼 다음 간격을 줄이되, 크게 밀렸으면 지금부터 다시 센다.
        self.anim_due =
            if self.anim_index == usize::MAX || now - self.anim_due > Duration::from_millis(250) {
                now + delay
            } else {
                self.anim_due + delay
            };
        self.anim_index = next;
        self.ctx
            .request_repaint_after(self.anim_due.saturating_duration_since(now));
    }

    /// 왼쪽 아래 프레임 · 페이지 정보.
    pub fn frame_info(&self) -> Option<String> {
        let decoded = self.decoded.as_ref()?;
        if self.is_comic() {
            return None;
        }
        if let Some(p) = &self.playback
            && self.anim_texture.is_some()
        {
            return Some(info::format_animation_info(
                self.anim_index.min(p.frame_count() - 1),
                p.delays_ms(),
                decoded.width(),
                decoded.height(),
                decoded.format,
            ));
        }
        info::static_frame_info(decoded)
    }

    // ------------------------------------------------------------------
    // 화면 위치 (이동 · 확대 기준점)

    /// 표시 크기 · 표시 영역이 바뀌면 위치를 다시 잡고, 범위를 벗어나지 않게 한다.
    pub fn update_position(&mut self, size: Vec2) {
        let vp = self.viewport.size();
        if self.reset_position || self.last_size.x <= 0.0 || self.last_size.y <= 0.0 {
            self.offset = vec2(
                (vp.x - size.x) / 2.0,
                if size.y > vp.y {
                    0.0
                } else {
                    (vp.y - size.y) / 2.0
                },
            );
            self.reset_position = false;
        } else if size != self.last_size || vp != self.last_viewport {
            let anchor = self
                .zoom_anchor
                .map_or(self.last_viewport / 2.0, |p| p.to_vec2());
            let f = (anchor - self.offset) / self.last_size;
            let new_anchor = self.zoom_anchor.map_or(vp / 2.0, |p| p.to_vec2());
            self.offset = new_anchor - f * size;
        }
        self.zoom_anchor = None;
        self.last_size = size;
        self.last_viewport = vp;
        self.clamp_offset(size);
    }

    pub fn clamp_offset(&mut self, size: Vec2) {
        let vp = self.viewport.size();
        self.offset.x = if size.x <= vp.x {
            (vp.x - size.x) / 2.0
        } else {
            self.offset.x.clamp(vp.x - size.x, 0.0)
        };
        self.offset.y = if size.y <= vp.y {
            (vp.y - size.y) / 2.0
        } else {
            self.offset.y.clamp(vp.y - size.y, 0.0)
        };
    }

    pub fn can_pan(&self) -> bool {
        let vp = self.viewport.size();
        self.last_size.x > vp.x + 0.5 || self.last_size.y > vp.y + 0.5
    }

    // ------------------------------------------------------------------
    // 확대 · 보기 모드 · 변환

    pub fn zoom_step(&mut self, zoom_in: bool, anchor: Option<Pos2>) {
        let Some(layout) = self.layout() else {
            return;
        };
        let base = layout.scale / self.zoom.max(f64::EPSILON);
        self.zoom = resize::step_zoom(base, self.zoom, zoom_in);
        self.zoom_anchor = anchor.map(|p| (p - self.viewport.min).to_pos2());
    }

    pub fn zoom_reset(&mut self) {
        self.zoom = 1.0;
    }

    pub fn set_display_mode(&mut self, mode: DisplayMode) {
        self.settings_mut().display.mode = mode;
        self.zoom = 1.0;
        self.show_osd(info::display_mode_name(mode));
    }

    pub fn set_filter(&mut self, filter: ImageFilter) {
        self.settings_mut().display.filter = filter;
        self.show_osd(tf!("osd.filter", name = info::filter_name(filter)));
    }

    pub fn apply_transform(&mut self, f: fn(ImageTransform) -> ImageTransform) {
        if self.decoded.is_none() {
            return;
        }
        self.transform = f(self.transform);
        self.zoom = 1.0;
        self.reset_position = true;
        self.refresh_info();
        self.show_osd(self.transform.describe());
    }

    // ------------------------------------------------------------------
    // 탐색

    fn note_manual_navigation(&mut self) {
        let now = Instant::now();
        self.rapid_navigation = self
            .last_manual_navigation
            .is_some_and(|t| now - t < Duration::from_millis(600));
        self.last_manual_navigation = Some(now);
    }

    fn navigate(&mut self, target: Option<usize>, direction: i32, edge_message: &str) {
        match target {
            Some(index) => {
                self.note_manual_navigation();
                self.last_direction = direction;
                self.go_to(index, true);
            }
            None => {
                if self.current_index().is_some() {
                    self.show_osd(edge_message);
                }
            }
        }
    }

    /// `index` 로 이동한다 (코믹 뷰어면 그 페이지가 있는 화면으로).
    pub fn go_to(&mut self, index: usize, manual: bool) {
        let index = if self.is_comic() {
            comic::spread_start(&self.spreads, index).unwrap_or(index)
        } else {
            index
        };
        if Some(index) == self.current_index() && self.decoded.is_some() {
            return;
        }
        if manual {
            // 직접 넘기면 전환 효과 없이 바로 바꾼다.
            self.transition = None;
            if self.slideshow_playing {
                self.restart_slideshow_timer();
            }
        }
        self.nav.move_to(index);
        self.page = 0;
        self.load_current(true);
    }

    pub fn next(&mut self) {
        let wrap = self.settings().navigation.wrap_around;
        if self.is_comic() {
            let target = self
                .current_index()
                .and_then(|i| comic::next_spread_start(&self.spreads, i, wrap));
            self.navigate(target, 1, t!("osd.last_page"));
        } else {
            let target = self.nav.next();
            self.navigate(target, 1, t!("osd.last_image"));
        }
    }

    pub fn previous(&mut self) {
        let wrap = self.settings().navigation.wrap_around;
        if self.is_comic() {
            let target = self
                .current_index()
                .and_then(|i| comic::previous_spread_start(&self.spreads, i, wrap));
            self.navigate(target, -1, t!("osd.first_page"));
        } else {
            let target = self.nav.previous();
            self.navigate(target, -1, t!("osd.first_image"));
        }
    }

    pub fn first(&mut self) {
        let target = self.nav.first();
        self.navigate(target, 1, "");
    }

    pub fn last(&mut self) {
        let target = if self.is_comic() {
            comic::last_spread_start(&self.spreads)
        } else {
            self.nav.last()
        };
        self.navigate(target, -1, "");
    }

    pub fn next_page(&mut self) {
        match &self.decoded {
            Some(d) if d.page_count > 1 && !self.is_comic() => {
                if d.page_index + 1 < d.page_count {
                    self.page = d.page_index + 1;
                    self.load_current(false);
                } else {
                    self.show_osd(t!("osd.last_page"));
                }
            }
            _ => self.next(),
        }
    }

    pub fn previous_page(&mut self) {
        match &self.decoded {
            Some(d) if d.page_count > 1 && !self.is_comic() => {
                if d.page_index > 0 {
                    self.page = d.page_index - 1;
                    self.load_current(false);
                } else {
                    self.show_osd(t!("osd.first_page_short"));
                }
            }
            _ => self.previous(),
        }
    }

    /// 이전 · 다음 폴더 또는 압축 파일을 연다.
    pub fn open_adjacent_source(&mut self, direction: i32) -> bool {
        let Some(source) = &self.source else {
            return false;
        };
        let info = source.info().clone();
        match crate::adjacent::find_adjacent_source_path(&info, direction) {
            Some(path) => {
                self.open_path(path);
            }
            None => {
                let archive = info.source_type == ImageSourceType::Archive;
                self.show_osd(match (direction < 0, archive) {
                    (true, true) => t!("osd.no_previous_archive"),
                    (false, true) => t!("osd.no_next_archive"),
                    (true, false) => t!("osd.no_previous_folder"),
                    (false, false) => t!("osd.no_next_folder"),
                });
            }
        }
        true
    }

    // ------------------------------------------------------------------
    // 코믹 뷰어

    pub fn toggle_comic_mode(&mut self) {
        let on = !self.is_comic();
        self.settings_mut().display.comic_mode = on;
        let direction = info::comic_direction_text(self.settings().display.comic_direction);
        self.show_osd(if on {
            tf!("osd.comic_on", direction = direction)
        } else {
            t!("osd.comic_off").to_owned()
        });
        self.zoom = 1.0;
        if let Some(index) = self.current_index() {
            let index = if on {
                comic::spread_start(&self.spreads, index).unwrap_or(index)
            } else {
                index
            };
            self.nav.move_to(index);
            self.page = 0;
            self.load_current(false);
        }
    }

    pub fn toggle_comic_direction(&mut self) {
        let next = match self.settings().display.comic_direction {
            ComicReadingDirection::LeftToRight => ComicReadingDirection::RightToLeft,
            ComicReadingDirection::RightToLeft => ComicReadingDirection::LeftToRight,
        };
        self.settings_mut().display.comic_direction = next;
        self.show_osd(tf!(
            "osd.comic_direction",
            direction = info::comic_direction_text(next)
        ));
        self.update_title();
    }

    pub fn toggle_comic_blank_page(&mut self) {
        if !self.is_comic() {
            self.show_osd(t!("osd.blank_page_comic_only"));
            return;
        }
        let Some(spread) = self
            .current_index()
            .and_then(|i| comic::find_spread(&self.spreads, i).copied())
        else {
            return;
        };
        if spread.is_wide_single {
            self.show_osd(t!("osd.blank_page_wide"));
            return;
        }
        let message = if self.blanks.remove(&spread.first) {
            tf!("osd.blank_page_removed", page = spread.first + 1)
        } else if spread.second.is_none() {
            self.show_osd(t!("osd.blank_page_two_pages_only"));
            return;
        } else {
            self.blanks.insert(spread.first);
            tf!("osd.blank_page_inserted", page = spread.first + 1)
        };
        self.rebuild_spreads();
        self.nav.move_to(spread.first);
        self.show_osd(message);
        self.load_current(false);
    }

    /// 코믹 뷰어의 현재 화면 (위치 글 · 썸네일 강조용).
    pub fn current_spread(&self) -> Option<ComicSpread> {
        if !self.is_comic() {
            return None;
        }
        self.current_index()
            .and_then(|i| comic::find_spread(&self.spreads, i).copied())
    }

    // ------------------------------------------------------------------
    // 슬라이드쇼

    pub fn toggle_slideshow(&mut self) {
        if self.slideshow_playing {
            self.stop_slideshow(true);
        } else if self.images.len() > 1 {
            self.slideshow_playing = true;
            self.restart_slideshow_timer();
            self.show_osd(tf!(
                "osd.slideshow_started",
                seconds = self.settings().slideshow.interval_seconds,
                mode = slideshow_mode_name(self.settings().slideshow.mode)
            ));
            self.start_prefetch();
        } else {
            self.show_osd(t!("osd.slideshow_no_images"));
        }
    }

    pub fn stop_slideshow(&mut self, notify: bool) {
        if self.slideshow_playing {
            self.slideshow_playing = false;
            if notify {
                self.show_osd(t!("osd.slideshow_stopped"));
            }
        }
    }

    pub fn restart_slideshow_timer(&mut self) {
        let seconds = self.settings().slideshow.interval_seconds.max(1) as u64;
        self.slideshow_due = Instant::now() + Duration::from_secs(seconds);
    }

    pub fn set_slideshow_mode(&mut self, mode: SlideShowMode) {
        self.settings_mut().slideshow.mode = mode;
        self.slideshow.set_mode(mode);
        self.show_osd(slideshow_mode_name(mode));
    }

    pub fn set_slideshow_interval(&mut self, seconds: i32) {
        let seconds = iv_core::settings::SlideShowSettings::clamp_interval(seconds);
        self.settings_mut().slideshow.interval_seconds = seconds;
        self.slideshow.set_interval_seconds(seconds);
    }

    pub fn set_slideshow_repeat(&mut self, repeat: bool) {
        self.settings_mut().slideshow.repeat = repeat;
        self.slideshow.repeat = repeat;
    }

    pub fn set_slideshow_transition(&mut self, t: SlideTransition) {
        self.settings_mut().slideshow.transition = t;
        self.show_osd(tf!("osd.transition", name = transition::transition_name(t)));
    }

    pub fn set_slideshow_transition_ms(&mut self, ms: i32) {
        self.settings_mut().slideshow.transition_ms =
            iv_core::settings::SlideShowSettings::clamp_transition_ms(ms);
    }

    /// 지금 보이는 이미지를 잡아 두고, 다음 이미지가 화면에 올라오면 전환 효과를 시작하게 한다.
    /// 지금 이미지가 다 그려지지 않았거나 효과가 `없음` 이면 바로 바꾼다.
    fn begin_transition(&mut self, direction: f32) {
        self.transition = None;
        let s = self.settings().slideshow.clone();
        let Some(effect) =
            transition::pick(s.transition, self.last_effect, &mut self.transition_rng)
        else {
            return;
        };
        if !self.shown_is_current() {
            return;
        }
        let (Some(shown), Some(layout)) = (&self.shown, self.layout()) else {
            return;
        };
        let anim = if self.is_comic() {
            None
        } else {
            self.anim_texture.clone()
        };
        let pages = layout
            .pages
            .iter()
            .filter_map(|p| {
                let page = p.decoded?;
                Some((p.rect, self.texture_for_page(shown, page).cloned()))
            })
            .collect();
        self.last_effect = Some(effect);
        self.transition = Some(Transition {
            from: Outgoing {
                pages,
                anim,
                offset: self.offset,
            },
            effect,
            direction,
            duration: Duration::from_millis(
                iv_core::settings::SlideShowSettings::clamp_transition_ms(s.transition_ms) as u64,
            ),
            started: None,
        });
    }

    /// 다음 이미지가 올라왔으면 전환을 시작하고, 끝난 전환은 정리한다. 진행 중이면 다시 그리기를 요청한다.
    pub fn advance_transition(&mut self, now: Instant) {
        let current = self.shown_is_current();
        let Some(t) = &mut self.transition else {
            return;
        };
        if t.started.is_none() {
            if !current {
                return;
            }
            t.started = Some(now);
        }
        if t.progress(now) >= 1.0 {
            self.transition = None;
        } else {
            self.ctx.request_repaint();
        }
    }

    fn tick_slideshow(&mut self, now: Instant) {
        if !self.slideshow_playing {
            return;
        }
        // 대화 상자 · 확인 상자가 열려 있는 동안은 넘기지 않는다 (닫히면 UI 가 타이머를 다시 시작한다).
        if self.hold_refresh {
            return;
        }
        if now < self.slideshow_due {
            self.ctx.request_repaint_after(self.slideshow_due - now);
            return;
        }
        let count = self.images.len();
        let next = if self.is_comic() {
            let wrap = self.settings().slideshow.repeat;
            self.current_index()
                .and_then(|i| comic::next_spread_start(&self.spreads, i, wrap))
        } else {
            self.slideshow.next_index(self.current_index(), count)
        };
        match next {
            Some(index) => {
                self.last_direction = 1;
                self.restart_slideshow_timer();
                self.begin_transition(1.0);
                self.go_to(index, false);
            }
            None => {
                self.slideshow_playing = false;
                self.show_osd(t!("osd.slideshow_finished"));
            }
        }
    }

    // ------------------------------------------------------------------
    // 미리 읽기

    fn prefetch_candidates(&mut self) -> Vec<usize> {
        let count = self.images.len();
        let Some(current) = self.current_index() else {
            return Vec::new();
        };
        if count < 2 {
            return Vec::new();
        }
        let wrap = self.nav.wrap_around;
        let mut candidates = Vec::new();
        let mut add_index = |candidates: &mut Vec<usize>, index: usize| {
            if index < count && index != current && !candidates.contains(&index) {
                candidates.push(index);
            }
        };
        let add_offset = |candidates: &mut Vec<usize>,
                          add: &mut dyn FnMut(&mut Vec<usize>, usize),
                          offset: i64| {
            let mut index = current as i64 + offset;
            if wrap {
                index = index.rem_euclid(count as i64);
            }
            if index >= 0 {
                add(candidates, index as usize);
            }
        };

        if self.is_comic() {
            // 다음 화면의 두 페이지, 이전 화면의 첫 페이지
            let next = comic::next_spread_start(&self.spreads, current, wrap);
            if let Some(n) = next.and_then(|n| comic::find_spread(&self.spreads, n).copied()) {
                add_index(&mut candidates, n.first);
                if let Some(s) = n.second {
                    add_index(&mut candidates, s);
                }
            }
            if let Some(p) = comic::previous_spread_start(&self.spreads, current, wrap) {
                add_index(&mut candidates, p);
            }
            return candidates;
        }

        let forward: i64 = if self.last_direction >= 0 { 1 } else { -1 };
        let manual_recently = self
            .last_manual_navigation
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        let slideshow_next = self
            .slideshow_playing
            .then(|| self.slideshow.peek_next_index(Some(current), count))
            .flatten();
        if let Some(first) = slideshow_next
            && !manual_recently
        {
            add_index(&mut candidates, first);
            add_offset(&mut candidates, &mut add_index, 1);
            add_offset(&mut candidates, &mut add_index, -1);
            return candidates;
        }
        add_offset(&mut candidates, &mut add_index, forward);
        add_offset(&mut candidates, &mut add_index, forward * 2);
        if self.rapid_navigation {
            add_offset(&mut candidates, &mut add_index, forward * 3);
            add_offset(&mut candidates, &mut add_index, forward * 4);
        }
        if let Some(next) = slideshow_next {
            add_index(&mut candidates, next);
        }
        add_offset(&mut candidates, &mut add_index, -forward);
        candidates
    }

    /// 다음에 볼 가능성이 높은 이미지를 미리 디코딩하고 현재 표시 조건으로 렌더링해 둔다.
    pub fn start_prefetch(&mut self) {
        let (Some(source), Some(target), Some((vw, vh))) = (
            self.source.clone(),
            self.decode_target(),
            self.viewport_pixels(),
        ) else {
            return;
        };
        let candidates = self.prefetch_candidates();
        if candidates.is_empty() {
            return;
        }
        self.prefetch_cancel.cancel();
        let cancel = CancelToken::new();
        self.prefetch_cancel = cancel.clone();
        let comic = self.is_comic();
        let target = if comic {
            DecodeTarget {
                viewport_width: (vw / 2.0).max(1.0),
                ..target
            }
        } else {
            target
        };
        let images: Vec<ImageInfo> = candidates
            .iter()
            .filter_map(|&i| self.images.get(i).cloned())
            .collect();
        let (loader, renderer) = (self.loader.clone(), self.renderer.clone());
        let mode = self.settings().display.mode;
        let filter = self.settings().display.filter;
        std::thread::spawn(move || {
            for info in images {
                if cancel.is_cancelled() {
                    return;
                }
                let Ok(decoded) = loader.load(&source, &info, 0, Some(target), &cancel, true)
                else {
                    continue;
                };
                if comic || decoded.is_animated() {
                    continue;
                }
                let layout = resize::calculate(
                    mode,
                    1.0,
                    decoded.original_width,
                    decoded.original_height,
                    vw,
                    vh,
                );
                let _ = renderer.render(
                    &decoded,
                    layout.render_width,
                    layout.render_height,
                    filter,
                    ImageTransform::IDENTITY,
                    &cancel,
                    true,
                );
            }
        });
    }

    // ------------------------------------------------------------------
    // 썸네일

    pub fn reset_thumbnails(&mut self) {
        self.thumbnails.cancel_all();
        self.thumbs.clear();
        self.thumb_generation += 1;
    }

    /// 보이는 썸네일을 요청한다 (`pixel_size` 는 장치 픽셀).
    pub fn request_thumbnail(&mut self, index: usize, pixel_size: u32) {
        if pixel_size != self.thumb_pixel_size {
            if self.thumb_pixel_size != 0 {
                self.reset_thumbnails();
            }
            self.thumb_pixel_size = pixel_size;
        }
        if self.thumbs.contains_key(&index) {
            return;
        }
        let (Some(source), Some(info)) = (self.source.clone(), self.images.get(index).cloned())
        else {
            return;
        };
        self.thumbs.insert(index, Thumb::Pending);
        let generation = self.thumb_generation;
        let (tx, ctx) = self.send();
        self.thumbnails.request(
            source,
            info,
            pixel_size,
            Box::new(move |image, _| {
                let image = image.map(playback::to_color_image);
                let _ = tx.send(Msg::Thumbnail {
                    generation,
                    index,
                    image,
                });
                ctx.request_repaint();
            }),
        );
    }

    /// 화면에서 멀리 벗어난 썸네일 텍스처를 놓는다.
    pub fn trim_thumbnails(&mut self, visible: std::ops::Range<usize>) {
        if self.thumbs.len() <= MAX_THUMBNAILS {
            return;
        }
        let keep = MAX_THUMBNAILS / 2;
        let lo = visible.start.saturating_sub(keep / 2);
        let hi = visible.end + keep / 2;
        let dialog = self.dialog_thumb_range.clone().unwrap_or(0..0);
        self.thumbs.retain(|&i, t| {
            matches!(t, Thumb::Pending) || (lo..hi).contains(&i) || dialog.contains(&i)
        });
    }

    fn on_thumbnail(&mut self, index: usize, image: Option<ColorImage>) {
        let Some(image) = image else {
            self.thumbs.insert(index, Thumb::Failed);
            return;
        };
        let size = image.resolution();
        // 코믹 뷰어: 썸네일 비율로 양면(가로) 이미지를 미리 알아 둔다.
        if self.is_comic() && self.decoded.is_some() {
            let wide = comic::is_wide_image(size[0] as u32, size[1] as u32, false);
            if self.set_wide(index, wide) {
                let before = self.current_spread();
                self.rebuild_spreads();
                let after = self.current_spread();
                if before != after
                    && let Some(current) = self.current_index()
                {
                    if let Some(start) = comic::spread_start(&self.spreads, current) {
                        self.nav.move_to(start);
                    }
                    self.load_current(false);
                }
            }
        }
        let handle = self
            .ctx
            .load_texture(format!("thumb{index}"), image, TextureOptions::LINEAR);
        self.thumbs.insert(index, Thumb::Ready(handle, size));
    }

    // ------------------------------------------------------------------
    // 색 관리 · 설정 반영

    /// 출력 색 공간이 바뀌었을 때: 캐시를 비우고 다시 읽는다.
    pub fn on_color_changed(&mut self) {
        self.loader.clear_cache();
        self.renderer.clear_cache();
        self.reset_thumbnails();
        self.stop_animation();
        self.requested = None;
        if self.current_index().is_some() {
            self.load_current(false);
        }
        self.refresh_info();
    }

    pub fn set_color_mode(&mut self, mode: iv_core::ColorManagementMode) {
        self.settings_mut().display.color_mode = mode;
        let changed = self.color.set_mode(mode);
        self.show_osd(tf!(
            "osd.color_management",
            name = info::color_mode_name(mode)
        ));
        if changed {
            self.on_color_changed();
        } else {
            self.refresh_info();
        }
    }

    /// 설정 창에서 바뀐 값을 반영한다.
    /// 설정의 언어(`""` = 시스템 언어)가 가리키는 언어.
    pub fn resolved_language(&self) -> &LanguagePack {
        i18n::resolve(
            &self.settings().language,
            &self.languages,
            i18n::system_locales(),
        )
    }

    /// 시스템 언어를 골랐을 때 쓰일 언어.
    pub fn system_language(&self) -> &LanguagePack {
        i18n::resolve("", &self.languages, i18n::system_locales())
    }

    /// 화면 언어를 바꾸고 저장한다 (`""` = 시스템 언어).
    pub fn set_language(&mut self, code: String) {
        if self.settings().language == code {
            return;
        }
        self.settings_mut().language = code;
        self.apply_language();
        if let Err(e) = self.store.save() {
            self.show_osd(tf!("osd.settings_save_failed", error = e));
        }
    }

    /// 설정의 언어를 적용하고 이미 만들어 둔 문구(정보 패널 등)를 새로 만든다.
    fn apply_language(&mut self) {
        let pack = self.resolved_language().clone();
        i18n::set_language(&pack);
        log::info!("언어 변경: {}", pack.meta.code);
        self.refresh_info();
        self.osd = None;
        self.ctx.request_repaint();
    }

    pub fn apply_settings(&mut self, new: ViewerSettings) {
        let old = self.settings().clone();
        *self.settings_mut() = new.clone();
        if old.language != new.language {
            self.apply_language();
        }
        self.nav.wrap_around = new.navigation.wrap_around;
        self.slideshow.repeat = new.slideshow.repeat;
        if old.filter != new.filter {
            self.renderer.set_filter_settings(new.filter.clone());
            self.renderer.clear_cache();
            self.requested = None;
            self.shown = None;
            self.transition = None;
        }
        if old.limits != new.limits {
            let max = max_pixels(&new);
            self.loader.set_max_pixels(max);
            self.thumbnails.set_max_pixels(max);
        }
        if old.thumbnail.size != new.thumbnail.size {
            self.reset_thumbnails();
        }
        if old.navigation.watch_folder != new.navigation.watch_folder {
            self.refresh_watcher();
        }
        if let Err(e) = self.store.save() {
            self.show_osd(tf!("osd.settings_save_failed", error = e));
        }
    }

    // ------------------------------------------------------------------
    // 삭제

    /// 현재 이미지를 지울 수 있는지: 폴더에서 연 일반 이미지 파일만.
    pub fn can_delete(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| s.info().source_type == ImageSourceType::File)
            && self.current_info().is_some_and(|i| {
                i.source_type == ImageSourceType::File && !i.full_path.as_os_str().is_empty()
            })
    }

    /// 휴지통으로 옮기기 전에 확인을 요청한다.
    pub fn request_delete(&mut self) {
        let Some(info) = self.current_info().cloned() else {
            return;
        };
        if !self.can_delete() {
            self.show_osd(t!("osd.cannot_delete_in_archive"));
            return;
        }
        self.pending_confirm = Some(PendingConfirm::Delete {
            path: info.full_path.clone(),
            info,
        });
    }

    pub fn delete_confirmed(&mut self, path: &Path, info: &ImageInfo) {
        if self.slideshow_playing {
            self.restart_slideshow_timer();
        }
        self.loader.invalidate(info);
        self.renderer.invalidate(info);
        if let Err(e) = trash::delete(path) {
            log::warn!("휴지통으로 옮기지 못했습니다: {}: {e}", path.display());
            self.notices
                .push(tf!("viewer.delete_failed", name = info.name, error = e));
            return;
        }
        self.refresh_source(Some(tf!("osd.moved_to_trash", name = info.name)));
    }
}

/// 폴더 감시 이벤트를 모으는 시간 (C# 판과 같음).
const WATCH_DEBOUNCE: Duration = Duration::from_millis(700);

fn is_modified(before: &ImageInfo, after: &ImageInfo) -> bool {
    before.size != after.size || before.modified_at != after.modified_at
}

/// 천 단위 구분 (1,234).
fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn strip_reduced(key: &str) -> &str {
    key.split("~r").next().unwrap_or(key)
}

pub fn max_pixels(settings: &ViewerSettings) -> u64 {
    settings.limits.max_image_megapixels.max(1) as u64 * 1_000_000
}

pub fn slideshow_mode_name(mode: SlideShowMode) -> &'static str {
    match mode {
        SlideShowMode::Sequential => t!("slideshow_mode.sequential"),
        SlideShowMode::Random => t!("slideshow_mode.random"),
    }
}

fn tracing_error(message: &str) {
    log::warn!("애니메이션 재생 실패: {message}");
}

/// 열었지만 이미지가 없는 폴더 · 압축 파일 안내.
fn no_images_message(source_type: ImageSourceType) -> &'static str {
    match source_type {
        ImageSourceType::Archive => t!("viewer.no_images_in_archive"),
        ImageSourceType::File => t!("viewer.no_images_in_folder"),
    }
}
