//! 메인 창 (C# `MainWindow`): 상단 메뉴 바, 이미지 영역, 하단 바(썸네일), 정보 패널 · OSD 등 겹쳐 그리는 요소,
//! 키보드 · 마우스 입력.

use iv_core::{t, tf};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Event, FontFamily, FontId, Frame, Id, Layout,
    Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions,
    TextureWrapMode, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use iv_core::i18n::LanguagePack;
use iv_core::settings::SettingsStore;
use iv_core::transform::ImageTransform;
use iv_core::{
    ColorManagementMode, ComicReadingDirection, DisplayMode, ImageFilter, MouseWheelAction,
    SlideShowMode, SlideTransition, ViewerBackground,
};
use iv_shell::ShellIntegration;

use crate::dialogs::{self, Dialog, language_tooltip};
use crate::icons::{Icon, Icons, MENU_ICON_COLOR, MENU_ICON_SIZE};
use crate::info;
use crate::keyboard::{self, DeferredDialogAction, KeyUpActionGate, Mods, ShortcutAction, TopMenu};
use crate::menu::{self, MenuKeys};
use crate::message_box::{MessageAction, MessageBox};
use crate::platform;
use crate::titlebar;
use crate::transition::{self, Layer, Paint};
use crate::update::{UpdateCommand, Updater};
use crate::viewer::{PendingConfirm, Thumb, Viewer};
use crate::wheel::{self, WheelStepFilter};

const ACCENT: Color32 = Color32::from_rgb(0x4C, 0xA3, 0xFF);
/// 고정 해제한 바를 보이게 하는 가장자리 영역의 최소 높이 (C# `MinRevealZone`).
/// 실제 영역은 각 바가 차지하는 높이만큼이다 (숨어 있어도 마지막으로 잰 높이를 쓴다).
const MIN_REVEAL_ZONE: f32 = 24.0;
/// 모니터 색 프로필을 다시 확인하기까지 창 이동 후 기다리는 시간.
const DISPLAY_COLOR_DELAY: Duration = Duration::from_millis(400);
/// 설정이 바뀐 뒤 저장하기까지 기다리는 시간.
const SETTINGS_SAVE_DELAY: Duration = Duration::from_secs(1);
/// 하단 바 고정 버튼 자리: 구분선 칸 + 간격 + 버튼 너비.
const PIN_SEPARATOR: f32 = 13.0;
const PIN_BLOCK: f32 = PIN_SEPARATOR + 8.0 + 32.0;
/// 정보 패널 최대 너비와 이름 · 값 사이 간격 (C# `InfoPanel`).
const INFO_PANEL_MAX_WIDTH: f32 = 380.0;
const INFO_COLUMN_GAP: f32 = 12.0;
/// OSD 안쪽 여백 (좌우, 위아래).
const OSD_MARGIN: Vec2 = vec2(22.0, 10.0);
/// 메뉴 최소 너비.
const MENU_WIDTH: f32 = 250.0;

pub struct App {
    v: Viewer,
    gate: KeyUpActionGate<DeferredDialogAction>,
    keys: Vec<Event>,
    deferred: Option<DeferredDialogAction>,
    nav_wheel: WheelStepFilter,
    zoom_wheel: WheelStepFilter,
    dialog: Option<Dialog>,
    open_menu: Option<TopMenu>,
    pan: Option<(Pos2, Vec2)>,
    top_bar_height: f32,
    bottom_bar_rect: Rect,
    /// 상단 바 높이 / 하단 바가 창 아래에서 차지하는 높이. 숨어 있을 때도 불러내는 영역으로 쓴다 (C# `_topBarExtent`, `_bottomBarExtent`).
    top_bar_extent: f32,
    bottom_bar_extent: f32,
    /// 창 안에서 마지막으로 본 마우스 위치. 바 영역에서 창 밖으로 나가도 바를 그대로 둔다 (C# `OnWindowPointerExited`).
    last_pointer: Option<Pos2>,
    last_title: String,
    start_path: Option<PathBuf>,
    /// 탐색기 메뉴 · 기본 앱 · 데스크톱 엔트리 등록.
    shell: ShellIntegration,
    /// 설정 창에서 누른 셸 연동 버튼 (프레임 뒤에 실행한다).
    shell_action: Option<dialogs::ShellAction>,
    /// 알림 · 확인 상자 (앞의 것부터 하나씩 보여 준다).
    messages: VecDeque<MessageBox>,
    /// 업데이트 확인 · 알림 · 설치.
    updater: Updater,
    icons: Icons,
    menu_keys: MenuKeys,
    started: bool,
    checker: Option<TextureHandle>,
    window: Option<isize>,
    last_outer: Option<Rect>,
    display_check_at: Option<Instant>,
    last_thumb_index: Option<usize>,
    /// 하단 조작 줄의 너비 (지난 프레임).
    controls_width: f32,
    /// 정보 패널 이름 열 너비. 패널을 켜 둔 동안 줄이지 않는다 (이미지를 넘길 때 값이 좌우로 흔들리지 않게).
    info_label_width: f32,
    /// 타이틀바 아이콘.
    title_icon: Option<TextureHandle>,
    is_mac: bool,
    clock: Instant,
    /// 마지막으로 저장한 설정. 바뀌면 잠시 뒤 저장한다 (강제 종료돼도 남도록).
    saved_settings: iv_core::settings::ViewerSettings,
    save_due: Option<Instant>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        store: SettingsStore,
        languages: Vec<LanguagePack>,
        start_path: Option<PathBuf>,
        start_error: Option<String>,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        crate::macos_open::set_context(ctx.clone());
        let store_update = store.current().update.clone();
        // 언어 파일 문구와 언어 이름(목록에 보이는)을 그릴 글꼴을 준비한다.
        let font_text: String = languages
            .iter()
            .flat_map(|p| std::iter::once(&p.meta.name).chain(p.strings.values()))
            .map(String::as_str)
            .collect();
        platform::install_fonts(&ctx, &font_text);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.set_theme(egui::Theme::Dark);
        ctx.all_styles_mut(apply_style);
        let window = platform::window_id(cc);
        let is_mac = platform::is_mac();
        let saved_settings = store.current().clone();
        Self {
            v: Viewer::new(ctx.clone(), store, languages),
            gate: KeyUpActionGate::default(),
            keys: Vec::new(),
            deferred: None,
            nav_wheel: WheelStepFilter::for_navigation(is_mac),
            zoom_wheel: WheelStepFilter::for_zoom(is_mac),
            dialog: None,
            open_menu: None,
            pan: None,
            top_bar_height: 0.0,
            bottom_bar_rect: Rect::NOTHING,
            top_bar_extent: 70.0,
            bottom_bar_extent: 170.0,
            last_pointer: None,
            last_title: String::new(),
            start_path,
            shell: ShellIntegration::new(platform::ICON_PNG),
            shell_action: None,
            messages: start_error.map(MessageBox::info).into_iter().collect(),
            updater: Updater::new(&cc.egui_ctx, &store_update),
            icons: Icons::default(),
            menu_keys: MenuKeys::new(cfg!(target_os = "macos")),
            started: false,
            checker: None,
            window,
            last_outer: None,
            display_check_at: Some(Instant::now()),
            last_thumb_index: None,
            controls_width: 0.0,
            info_label_width: 0.0,
            title_icon: platform::icon().map(|icon| {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                ctx.load_texture("title_icon", image, TextureOptions::LINEAR)
            }),
            is_mac,
            clock: Instant::now(),
            saved_settings,
            save_due: None,
        }
    }

    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    // ------------------------------------------------------------------
    // 키보드

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let events = std::mem::take(&mut self.keys);
        for event in events {
            let Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            let mods = Mods::from_egui(modifiers);
            if !pressed {
                if let Some(action) = self.gate.try_consume(key) {
                    self.deferred = Some(action);
                }
                continue;
            }
            if let Some(menu) = keyboard::get_top_menu(key, mods) {
                self.gate.reset();
                self.open_menu = Some(menu);
                continue;
            }
            // 모달 대화 상자를 여는 단축키는 KeyDown 에서 예약하고 KeyUp 에서 실행한다 (Wayland 무한 반복 방지).
            if let Some(action) = keyboard::get_deferred_action(key, mods) {
                egui::Popup::close_all(ctx);
                self.gate.arm(key, action);
                continue;
            }
            self.gate.cancel_if_other_key(key);
            if let Some(action) = keyboard::get_action(key, mods) {
                // 메뉴가 열려 있을 때 누른 단축키도 실행하고 메뉴는 닫는다.
                egui::Popup::close_all(ctx);
                self.run_action(ctx, action);
            }
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, action: ShortcutAction) {
        use ShortcutAction as A;
        let v = &mut self.v;
        match action {
            A::ToggleFullScreen => toggle_fullscreen(ctx),
            A::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            A::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            A::ToggleMenus => {
                let d = &v.settings().display;
                let pin = !(d.top_bar_pinned || d.bottom_bar_pinned);
                v.settings_mut().display.top_bar_pinned = pin;
                v.settings_mut().display.bottom_bar_pinned = pin;
                v.show_osd(if pin {
                    t!("menu.view.pin_bars")
                } else {
                    t!("bar.unpin_bars_osd")
                });
            }
            A::Previous => v.previous(),
            A::Next => v.next(),
            A::PreviousPage => v.previous_page(),
            A::NextPage => v.next_page(),
            A::PreviousSource => {
                if !v.open_adjacent_source(-1) {
                    self.deferred = Some(DeferredDialogAction::OpenFile);
                }
            }
            A::NextSource => {
                if !v.open_adjacent_source(1) {
                    self.deferred = Some(DeferredDialogAction::OpenFile);
                }
            }
            A::RotateClockwise => v.apply_transform(ImageTransform::rotate_clockwise),
            A::RotateCounterClockwise => {
                v.apply_transform(ImageTransform::rotate_counter_clockwise)
            }
            A::FlipHorizontal => v.apply_transform(ImageTransform::flip_horizontally),
            A::FlipVertical => v.apply_transform(ImageTransform::flip_vertically),
            A::ToggleInfoPanel => {
                let visible = !v.settings().display.info_panel_visible;
                v.settings_mut().display.info_panel_visible = visible;
            }
            A::ToggleComicMode => v.toggle_comic_mode(),
            A::ToggleComicDirection => v.toggle_comic_direction(),
            A::ToggleComicBlankPage => v.toggle_comic_blank_page(),
            A::First => v.first(),
            A::Last => v.last(),
            A::ModeOriginal => v.set_display_mode(DisplayMode::Original),
            A::ModeFitWidth => v.set_display_mode(DisplayMode::FitWidth),
            A::ModeFitHeight => v.set_display_mode(DisplayMode::FitHeight),
            A::ModeFill => v.set_display_mode(DisplayMode::Fill),
            A::FilterNone => v.set_filter(ImageFilter::None),
            A::FilterSmooth => v.set_filter(ImageFilter::Smooth),
            A::FilterSmoothSharpen => v.set_filter(ImageFilter::SmoothSharpen),
            A::ZoomIn => v.zoom_step(true, None),
            A::ZoomOut => v.zoom_step(false, None),
            A::ResetZoom => v.zoom_reset(),
            A::ToggleSlideShow => v.toggle_slideshow(),
            A::OpenImageList => self.deferred = Some(DeferredDialogAction::OpenImageList),
            A::DeleteFile => self.deferred = Some(DeferredDialogAction::DeleteFile),
            A::OpenSettings => self.deferred = Some(DeferredDialogAction::OpenSettings),
        }
    }

    /// KeyUp 에서 꺼낸(또는 메뉴에서 고른) 대화 상자 동작을 실행한다. 프레임을 다 그린 뒤에 부른다.
    fn run_deferred(&mut self) {
        let Some(action) = self.deferred.take() else {
            return;
        };
        if self.dialog.is_some() {
            return;
        }
        match action {
            DeferredDialogAction::OpenImageList => {
                if !self.v.images.is_empty() {
                    self.dialog = Some(Dialog::image_list(&self.v));
                }
            }
            DeferredDialogAction::DeleteFile => self.v.request_delete(),
            DeferredDialogAction::OpenSettings => {
                let registered = self.shell.is_registered();
                self.dialog = Some(Dialog::settings(self.v.settings().clone(), registered));
            }
            DeferredDialogAction::OpenFile => {
                let mut extensions: Vec<&str> = iv_core::format::SUPPORTED_EXTENSIONS.to_vec();
                extensions.extend_from_slice(iv_core::format::ARCHIVE_EXTENSIONS);
                let picked = rfd::FileDialog::new()
                    .set_title(t!("dialog.open.title"))
                    .add_filter(t!("dialog.open.images_and_archives"), &extensions)
                    .add_filter(t!("dialog.open.all_files"), &["*"])
                    .pick_file();
                if let Some(path) = picked {
                    self.v.open_path(path);
                }
            }
            DeferredDialogAction::OpenFolder => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(t!("shortcuts.open_folder"))
                    .pick_folder()
                {
                    self.v.open_path(path);
                }
            }
        }
    }

    /// 설정 창의 셸 연동 버튼 (C# `SettingsViewModel` 의 등록 · 제거 · 기본 앱 설정).
    fn run_shell_action(&mut self) {
        use dialogs::ShellAction;
        let Some(action) = self.shell_action.take() else {
            return;
        };
        match action {
            ShellAction::Register => {
                let prompt = if cfg!(target_os = "linux") {
                    "현재 사용자의 데스크톱 엔트리(~/.local/share/applications/ImageViewer.desktop)를 등록합니다.\n\
                     파일 관리자의 '다른 프로그램으로 열기' 권장 목록과 앱 런처에 ImageViewer가 표시됩니다.\n\n계속하시겠습니까?"
                } else {
                    "폴더 및 압축 파일의 탐색기 우클릭 메뉴에 'ImageViewer에서 보기'를 추가합니다.\n\
                     (현재 사용자 레지스트리 HKCU\\Software\\Classes 에 등록)\n\n계속하시겠습니까?"
                };
                self.messages
                    .push_back(MessageBox::confirm(prompt, MessageAction::RegisterShell));
            }
            ShellAction::Unregister => {
                if let Err(e) = self.shell.unregister() {
                    self.messages.push_back(MessageBox::error(tf!(
                        "app.remove_integration_failed",
                        error = e
                    )));
                }
                self.update_shell_state();
            }
            ShellAction::OpenDefaultApps => {
                if self.shell.is_default_app_registered() {
                    self.open_default_apps();
                } else {
                    self.messages.push_back(MessageBox::confirm(
                        "ImageViewer 를 Windows 기본 앱 목록에 등록하고 [설정 > 앱 > 기본 앱] 을 엽니다.\n\
                         열리는 화면에서 ImageViewer 를 기본값으로 설정하거나, .jpg · .png 등 형식별로 선택해 주세요.\n\
                         (현재 사용자 레지스트리에 등록, 관리자 권한 불필요)\n\n계속하시겠습니까?",
                        MessageAction::RegisterDefaultApp,
                    ));
                }
            }
        }
    }

    fn open_default_apps(&mut self) {
        if let Err(e) = self.shell.open_default_apps_settings() {
            self.messages.push_back(MessageBox::error(tf!(
                "app.open_default_apps_failed",
                error = e
            )));
        }
    }

    fn update_shell_state(&mut self) {
        if let Some(Dialog::Settings(dialog)) = &mut self.dialog {
            dialog.shell_registered = self.shell.is_registered();
        }
    }

    /// 맨 앞의 알림 · 확인 상자를 그리고, 닫히면 "예" 에 딸린 일을 실행한다.
    fn show_messages(&mut self, ctx: &egui::Context) {
        // 보기 동작에서 생긴 오류 메시지
        for notice in self.v.notices.drain(..) {
            self.messages.push_back(MessageBox::error(notice));
        }
        let Some(message) = self.messages.front_mut() else {
            return;
        };
        let Some(yes) = message.show(ctx) else {
            return;
        };
        let action = self.messages.pop_front().and_then(|m| m.action);
        if yes && let Some(action) = action {
            self.run_message_action(action);
        }
        if self.messages.is_empty() && self.v.slideshow_playing {
            self.v.restart_slideshow_timer();
        }
        ctx.request_repaint();
    }

    fn run_message_action(&mut self, action: MessageAction) {
        match action {
            MessageAction::Delete { path, info } => self.v.delete_confirmed(&path, &info),
            MessageAction::RegisterShell => {
                if let Err(e) = self.shell.register() {
                    self.messages.push_back(MessageBox::error(tf!(
                        "app.register_integration_failed",
                        error = e
                    )));
                }
                self.update_shell_state();
            }
            MessageAction::RegisterDefaultApp => match self.shell.register_default_app() {
                Ok(()) => self.open_default_apps(),
                Err(e) => self.messages.push_back(MessageBox::error(tf!(
                    "app.register_default_apps_failed",
                    error = e
                ))),
            },
        }
    }

    fn run_confirm(&mut self) {
        let Some(confirm) = self.v.pending_confirm.take() else {
            return;
        };
        match confirm {
            PendingConfirm::Delete { path, info } => {
                let folder = path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let text = tf!(
                    "app.confirm_trash",
                    name = info.name,
                    size = iv_core::file_size::format(info.size as i64),
                    date = folder
                );
                self.messages.push_back(MessageBox::confirm(
                    text,
                    MessageAction::Delete { path, info },
                ));
            }
        }
    }

    fn update_command(&mut self, command: UpdateCommand) {
        let relaunch = self.v.relaunch_path();
        self.updater
            .command(command, &mut self.v.settings_mut().update, relaunch);
    }

    /// 설정이 바뀌면 1초 뒤에 저장한다.
    fn autosave(&mut self, ctx: &egui::Context) {
        if *self.v.settings() == self.saved_settings {
            self.save_due = None;
            return;
        }
        let now = Instant::now();
        let due = *self.save_due.get_or_insert(now + SETTINGS_SAVE_DELAY);
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.save_due = None;
        if let Err(e) = self.v.store.save() {
            log::warn!("설정을 저장하지 못했습니다: {e}");
        }
        self.saved_settings = self.v.settings().clone();
    }

    // ------------------------------------------------------------------
    // 창 상태 · 색

    fn track_window(&mut self, ctx: &egui::Context) {
        let (outer, inner, maximized, fullscreen) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.outer_rect,
                vp.inner_rect,
                vp.maximized.unwrap_or(false),
                vp.fullscreen.unwrap_or(false),
            )
        });
        if !fullscreen {
            let w = &mut self.v.settings_mut().window;
            w.is_maximized = maximized;
            if !maximized {
                if let Some(inner) = inner {
                    w.width = inner.width() as f64;
                    w.height = inner.height() as f64;
                }
                if let Some(outer) = outer {
                    w.left = Some(outer.min.x as f64);
                    w.top = Some(outer.min.y as f64);
                }
            }
        }
        // 창이 다른 모니터로 옮겨 갔을 수 있으면 잠시 뒤 모니터 색 프로필을 다시 읽는다.
        if outer != self.last_outer {
            self.last_outer = outer;
            self.display_check_at = Some(Instant::now() + DISPLAY_COLOR_DELAY);
        }
        if let Some(at) = self.display_check_at {
            let now = Instant::now();
            if now >= at {
                self.display_check_at = None;
                let display = platform::read_display_color(self.window);
                if self.v.color.set_display(display) {
                    self.v.on_color_changed();
                }
            } else {
                ctx.request_repaint_after(at - now);
            }
        }
    }

    // ------------------------------------------------------------------
    // 그리기

    fn background_color(&self) -> Color32 {
        match self.v.settings().display.background {
            ViewerBackground::DarkGray => Color32::from_rgb(0x20, 0x20, 0x20),
            ViewerBackground::Gray => Color32::from_rgb(0x80, 0x80, 0x80),
            ViewerBackground::White => Color32::WHITE,
            ViewerBackground::Checkerboard => Color32::from_rgb(0xCC, 0xCC, 0xCC),
            ViewerBackground::Black => Color32::BLACK,
        }
    }

    fn foreground_color(&self) -> Color32 {
        match self.v.settings().display.background {
            ViewerBackground::White | ViewerBackground::Checkerboard | ViewerBackground::Gray => {
                Color32::from_rgb(0x30, 0x30, 0x30)
            }
            _ => Color32::from_rgb(0xC8, 0xC8, 0xC8),
        }
    }

    fn paint_background(&mut self, ui: &Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        if self.v.settings().display.background != ViewerBackground::Checkerboard {
            painter.rect_filled(rect, 0.0, self.background_color());
            return;
        }
        let checker = self.checker.get_or_insert_with(|| {
            let light = Color32::from_rgb(0xCC, 0xCC, 0xCC);
            let dark = Color32::from_rgb(0x99, 0x99, 0x99);
            let pixels = (0..256)
                .map(|i| {
                    let (x, y) = (i % 16, i / 16);
                    if (x < 8) == (y < 8) { dark } else { light }
                })
                .collect();
            ui.ctx().load_texture(
                "checker",
                egui::ColorImage::new([16, 16], pixels),
                TextureOptions {
                    wrap_mode: TextureWrapMode::Repeat,
                    ..TextureOptions::NEAREST
                },
            )
        });
        let uv = Rect::from_min_max(
            pos2(0.0, 0.0),
            pos2(rect.width() / 16.0, rect.height() / 16.0),
        );
        painter.image(checker.id(), rect, uv, Color32::WHITE);
    }

    fn viewport_ui(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        self.v.viewport = rect;
        self.v.ppp = ctx.pixels_per_point();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        self.paint_background(ui, rect);
        let painter = ui.painter_at(rect);

        // 이미지
        let now = Instant::now();
        self.v.advance_transition(now);
        if self.v.shown_is_current()
            && let Some(layout) = self.v.layout()
        {
            self.v.update_position(layout.size);
            let origin = snap(rect.min + self.v.offset, self.v.ppp);
            match self.v.transition.as_ref().filter(|t| t.started.is_some()) {
                Some(t) => {
                    let progress = t.progress(now);
                    for step in transition::layers(t.effect, progress, t.direction, rect) {
                        match step {
                            Paint::From(layer) => {
                                self.paint_outgoing(&painter, rect, &t.from, &layer)
                            }
                            Paint::To(layer) => {
                                self.paint_current(&painter, rect, &layout, origin, &layer)
                            }
                        }
                    }
                }
                None => self.paint_current(&painter, rect, &layout, origin, &Layer::plain(rect)),
            }
        } else if let Some(t) = &self.v.transition {
            // 전환을 기다리는 동안(다음 이미지를 불러오는 중)에는 이전 이미지를 제자리에 그대로 둔다.
            self.paint_outgoing(&painter, rect, &t.from, &Layer::plain(rect));
        } else if self.v.show_placeholder() {
            self.paint_placeholder(&painter, rect);
        } else if let Some(shown) = &self.v.shown {
            // 다음 이미지를 불러오는 동안 이전 이미지를 그대로 둔다.
            let origin = snap(rect.center() - shown.layout.size / 2.0, self.v.ppp);
            let mut texture_index = 0;
            for page in &shown.layout.pages {
                if page.decoded.is_none() {
                    continue;
                }
                if let Some(texture) = shown.textures.get(texture_index) {
                    texture.paint(
                        &painter,
                        page.rect.translate(origin.to_vec2()),
                        Color32::WHITE,
                    );
                }
                texture_index += 1;
            }
        }

        self.viewport_input(&ctx, &response, rect);

        let fg = self.foreground_color();
        if let Some(message) = self.v.message.clone().or_else(|| {
            (self.v.source.is_none() && !self.v.opening)
                .then(|| info::placeholder_text().to_owned())
        }) {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                message,
                FontId::proportional(16.0),
                fg,
            );
        }

        response.context_menu(|ui| {
            self.context_menu(ui);
        });
    }

    /// 지금 이미지를 `layer` 대로(옮기고 · 키우고 · 비치게 · 일부만) 그린다.
    fn paint_current(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        layout: &crate::viewer::ViewLayout,
        origin: Pos2,
        layer: &Layer,
    ) {
        let Some(shown) = self.v.shown.as_ref() else {
            return;
        };
        let painter = painter.with_clip_rect(layer.clip.intersect(rect));
        let tint = Color32::WHITE.gamma_multiply(layer.alpha);
        for page in &layout.pages {
            let Some(decoded) = page.decoded else {
                continue;
            };
            let page_rect =
                transition::place(page.rect.translate(origin.to_vec2()), layer, rect.center());
            let anim = self.v.anim_texture.as_ref().filter(|_| !self.v.is_comic());
            let texture = self.v.texture_for_page(shown, decoded);
            paint_page(&painter, anim, texture, page_rect, tint, layer);
        }
    }

    /// 전환 효과에서 넘어가기 전 이미지를 `layer` 대로 그린다.
    fn paint_outgoing(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        from: &transition::Outgoing,
        layer: &Layer,
    ) {
        let painter = painter.with_clip_rect(layer.clip.intersect(rect));
        let tint = Color32::WHITE.gamma_multiply(layer.alpha);
        let origin = snap(rect.min + from.offset, self.v.ppp);
        for (page_rect, texture) in &from.pages {
            let page_rect =
                transition::place(page_rect.translate(origin.to_vec2()), layer, rect.center());
            paint_page(
                &painter,
                from.anim.as_ref(),
                texture.as_ref(),
                page_rect,
                tint,
                layer,
            );
        }
    }

    fn paint_placeholder(&self, painter: &egui::Painter, rect: Rect) {
        let Some(index) = self.v.current_index() else {
            return;
        };
        let Some(Thumb::Ready(handle, size)) = self.v.thumbs.get(&index) else {
            return;
        };
        let mode = self.v.settings().display.mode;
        let ppp = self.v.ppp as f64;
        let layout = iv_core::resize::calculate(
            mode,
            1.0,
            size[0] as u32,
            size[1] as u32,
            rect.width() as f64 * ppp,
            rect.height() as f64 * ppp,
        );
        let size = vec2(
            (layout.display_width / ppp) as f32,
            (layout.display_height / ppp) as f32,
        );
        let image_rect = Rect::from_center_size(rect.center(), size);
        painter.image(handle.id(), image_rect, unit_uv(), Color32::WHITE);
    }

    fn viewport_input(&mut self, ctx: &egui::Context, response: &egui::Response, rect: Rect) {
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let (extra1, extra2) = ctx.input(|i| {
            (
                i.pointer.button_pressed(PointerButton::Extra1),
                i.pointer.button_pressed(PointerButton::Extra2),
            )
        });
        if response.hovered() {
            if extra1 {
                self.v.previous();
            }
            if extra2 {
                self.v.next();
            }
        }

        if response.double_clicked_by(PointerButton::Primary) && !fullscreen {
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }

        // 끌기: 전체 화면이면 왼쪽 버튼으로 이동, 창 모드에서는 창 이동. 가운데 버튼은 항상 이동.
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        if response.drag_started_by(PointerButton::Middle)
            || (response.drag_started_by(PointerButton::Primary) && fullscreen)
        {
            if self.v.can_pan()
                && let Some(p) = pointer
            {
                self.pan = Some((p, self.v.offset));
            }
        } else if response.drag_started_by(PointerButton::Primary) && !fullscreen {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if let Some((start, start_offset)) = self.pan {
            if response.dragged()
                && let Some(p) = pointer
            {
                self.v.offset = start_offset + (p - start);
                let size = self.v.layout().map_or(Vec2::ZERO, |l| l.size);
                self.v.clamp_offset(size);
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            } else if !response.dragged() {
                self.pan = None;
            }
        } else if fullscreen && self.v.can_pan() && response.hovered() {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }

        // 휠
        if !response.hovered() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            let Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if modifiers.shift {
                let points = wheel::continuous_points(unit, delta.y + delta.x, self.is_mac);
                if points.abs() > 0.0 {
                    self.v.offset.y += points;
                    let size = self.v.layout().map_or(Vec2::ZERO, |l| l.size);
                    self.v.clamp_offset(size);
                }
                continue;
            }
            let mut zoom = self.v.settings().display.mouse_wheel == MouseWheelAction::Zoom;
            if modifiers.ctrl || modifiers.mac_cmd {
                zoom = !zoom;
            }
            let lines = wheel::to_lines(unit, delta.y);
            let now = self.now_ms();
            if zoom {
                self.nav_wheel.reset();
                let step = self.zoom_wheel.process(lines, now);
                if step != 0 {
                    let anchor = ctx
                        .input(|i| i.pointer.hover_pos())
                        .filter(|p| rect.contains(*p));
                    self.v.zoom_step(step > 0, anchor);
                }
            } else {
                self.zoom_wheel.reset();
                match self.nav_wheel.process(lines, now) {
                    s if s > 0 => self.v.previous(),
                    s if s < 0 => self.v.next(),
                    _ => {}
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // 메뉴

    /// 상단 바: 타이틀바 + 메뉴 줄. 둘이 함께 고정 · 자동 숨김된다.
    fn top_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        titlebar::show(ui, self.title_icon.as_ref(), &self.v.title, self.is_mac);
        egui::Frame::new()
            .inner_margin(Margin {
                left: 8,
                right: 8,
                top: 0,
                bottom: 4,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                self.menu_bar(ui);
            });
        let r = ui.min_rect();
        ui.painter().hline(
            r.x_range(),
            r.max.y - 0.5,
            Stroke::new(1.0, Color32::from_white_alpha(0x26)),
        );
    }

    fn menu_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let open = self.open_menu.take();
        egui::MenuBar::new().ui(ui, |ui| {
            // egui 메뉴 바 스타일은 제목 좌우 여백이 2px 이다. 제목 칸(마우스를 올렸을 때 칠해지는 곳)을 넓힌다.
            ui.spacing_mut().button_padding = vec2(10.0, 4.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            let r = ui
                .menu_button(
                    self.menu_title(&ctx, Icon::FolderOpen, t!("menu.file"), 'F'),
                    |ui| self.file_menu(ui),
                )
                .response;
            open_if(&ctx, &r, open == Some(TopMenu::File));
            let r = ui
                .menu_button(
                    self.menu_title(&ctx, Icon::View, t!("menu.view"), 'V'),
                    |ui| self.view_menu(ui),
                )
                .response;
            open_if(&ctx, &r, open == Some(TopMenu::View));
            let r = ui
                .menu_button(
                    self.menu_title(&ctx, Icon::Filter, t!("menu.filter"), 'T'),
                    |ui| self.filter_menu(ui),
                )
                .response;
            open_if(&ctx, &r, open == Some(TopMenu::Filter));
            let r = ui
                .menu_button(
                    self.menu_title(&ctx, Icon::Slideshow, t!("menu.slideshow"), 'S'),
                    |ui| self.slideshow_menu(ui),
                )
                .response;
            open_if(&ctx, &r, open == Some(TopMenu::SlideShow));
            let r = ui
                .menu_button(
                    self.menu_title(&ctx, Icon::Settings, t!("menu.settings"), 'O'),
                    |ui| self.settings_menu(ui),
                )
                .response;
            open_if(&ctx, &r, open == Some(TopMenu::Settings));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(2.0);
                let mut pinned = self.v.settings().display.top_bar_pinned;
                if pin_button(ui, &mut pinned) {
                    self.v.settings_mut().display.top_bar_pinned = pinned;
                }
            });
        });
    }

    // 하위 메뉴 항목의 액세스 키(괄호 안 글자)는 메뉴마다 겹치지 않게 정한다. C# 판에 있던 글자는 그대로 쓴다.

    fn file_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let k = &mut self.menu_keys;
        if k.item(ui, t!("menu.file.open_file"), 'O', "Ctrl+O") {
            self.deferred = Some(DeferredDialogAction::OpenFile);
        }
        if k.item(ui, t!("menu.file.open_folder"), 'D', "Ctrl+Shift+O") {
            self.deferred = Some(DeferredDialogAction::OpenFolder);
        }
        ui.separator();
        if k.item_enabled(
            ui,
            !self.v.images.is_empty(),
            t!("menu.file.image_list"),
            'L',
            "Enter",
        ) {
            self.deferred = Some(DeferredDialogAction::OpenImageList);
        }
        if k.item_enabled(
            ui,
            self.v.can_delete(),
            t!("menu.file.move_to_trash"),
            'R',
            "Del",
        ) {
            self.deferred = Some(DeferredDialogAction::DeleteFile);
        }
        ui.separator();
        let has_source = self.v.source.is_some();
        if k.item_enabled(ui, has_source, t!("menu.file.previous_source"), 'P', "[") {
            self.v.open_adjacent_source(-1);
        }
        if k.item_enabled(ui, has_source, t!("menu.file.next_source"), 'N', "]") {
            self.v.open_adjacent_source(1);
        }
        ui.separator();
        if k.item(ui, t!("menu.file.exit"), 'X', "Esc") {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let ctx = ui.ctx().clone();
        let reset_zoom = if self.is_mac { "Cmd+0" } else { "Ctrl+0" };
        let k = &mut self.menu_keys;
        let mode = self.v.settings().display.mode;
        for (m, label, access, key) in [
            (DisplayMode::Original, t!("display_mode.original"), 'O', "0"),
            (
                DisplayMode::FitWidth,
                t!("display_mode.fit_width"),
                'W',
                "7",
            ),
            (
                DisplayMode::FitHeight,
                t!("display_mode.fit_height"),
                'H',
                "8",
            ),
            (DisplayMode::Fill, t!("display_mode.fill"), 'F', "9"),
        ] {
            if k.selectable(ui, mode == m, label, access, key) {
                self.v.set_display_mode(m);
            }
        }
        ui.separator();
        if k.item(ui, t!("menu.view.zoom_in"), 'I', "+") {
            self.v.zoom_step(true, None);
        }
        if k.item(ui, t!("menu.view.zoom_out"), 'U', "-") {
            self.v.zoom_step(false, None);
        }
        if k.item(ui, t!("menu.view.reset_zoom"), 'R', reset_zoom) {
            self.v.zoom_reset();
        }
        ui.separator();
        if k.item(ui, t!("menu.view.rotate_right"), 'G', "R") {
            self.v.apply_transform(ImageTransform::rotate_clockwise);
        }
        if k.item(ui, t!("menu.view.rotate_left"), 'L', "L") {
            self.v
                .apply_transform(ImageTransform::rotate_counter_clockwise);
        }
        if k.item(ui, t!("menu.view.flip_horizontal"), 'Z', "H") {
            self.v.apply_transform(ImageTransform::flip_horizontally);
        }
        if k.item(ui, t!("menu.view.flip_vertical"), 'V', "V") {
            self.v.apply_transform(ImageTransform::flip_vertically);
        }
        ui.separator();
        let comic = self.v.is_comic();
        if k.selectable(ui, comic, t!("menu.view.comic"), 'C', "C") {
            self.v.toggle_comic_mode();
        }
        if k.item(ui, t!("menu.view.comic_direction"), 'D', "D") {
            self.v.toggle_comic_direction();
        }
        if k.item_enabled(ui, comic, t!("menu.view.blank_page"), 'B', "B") {
            self.v.toggle_comic_blank_page();
        }
        ui.separator();
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if k.selectable(ui, fullscreen, t!("menu.view.fullscreen"), 'S', "Alt+Enter") {
            toggle_fullscreen(&ctx);
        }
        let d = self.v.settings().display.clone();
        let mut info_visible = d.info_panel_visible;
        if k.check(
            ui,
            &mut info_visible,
            t!("menu.view.info_panel"),
            'N',
            "Tab",
        ) {
            self.v.settings_mut().display.info_panel_visible = info_visible;
        }
        let mut both = d.top_bar_pinned && d.bottom_bar_pinned;
        if k.check(
            ui,
            &mut both,
            t!("menu.view.pin_bars"),
            'M',
            t!("keys.backtick"),
        ) {
            self.v.settings_mut().display.top_bar_pinned = both;
            self.v.settings_mut().display.bottom_bar_pinned = both;
        }
        let mut top = d.top_bar_pinned;
        if k.check(ui, &mut top, t!("menu.view.pin_top_bar"), 'A', "") {
            self.v.settings_mut().display.top_bar_pinned = top;
        }
        let mut bottom = d.bottom_bar_pinned;
        if k.check(ui, &mut bottom, t!("menu.view.pin_bottom_bar"), 'P', "") {
            self.v.settings_mut().display.bottom_bar_pinned = bottom;
        }
        let mut thumbs = self.v.settings().thumbnail.visible;
        if k.check(ui, &mut thumbs, t!("menu.view.thumbnails"), 'T', "") {
            self.v.settings_mut().thumbnail.visible = thumbs;
        }
        let mut play = d.play_animations;
        if k.check(ui, &mut play, t!("menu.view.play_animations"), 'E', "") {
            self.v.settings_mut().display.play_animations = play;
            self.v.stop_animation();
            self.v.load_current(false);
        }
        ui.separator();
        let text = k.submenu(ui, t!("menu.view.background"), 'K');
        ui.menu_button(text, |ui| {
            menu::body(ui, MENU_WIDTH * 0.7);
            for (b, label, access) in [
                (ViewerBackground::Black, t!("background.black"), 'B'),
                (ViewerBackground::DarkGray, t!("background.dark_gray"), 'D'),
                (ViewerBackground::Gray, t!("background.gray"), 'G'),
                (ViewerBackground::White, t!("background.white"), 'W'),
                (
                    ViewerBackground::Checkerboard,
                    t!("background.checkerboard"),
                    'C',
                ),
            ] {
                if self.menu_keys.radio(ui, d.background == b, label, access) {
                    self.v.settings_mut().display.background = b;
                }
            }
        });
        let text = self
            .menu_keys
            .submenu(ui, t!("menu.view.color_management"), 'Y');
        ui.menu_button(text, |ui| {
            menu::body(ui, MENU_WIDTH);
            for (m, access) in [
                (ColorManagementMode::Auto, 'A'),
                (ColorManagementMode::Srgb, 'S'),
                (ColorManagementMode::DisplayP3, 'P'),
                (ColorManagementMode::AdobeRgb, 'R'),
            ] {
                if self
                    .menu_keys
                    .radio(ui, d.color_mode == m, info::color_mode_name(m), access)
                    && d.color_mode != m
                {
                    self.v.set_color_mode(m);
                }
            }
            ui.separator();
            menu::note(
                ui,
                tf!(
                    "menu.view.color_current",
                    status = self.v.color.status_text()
                ),
            );
        });
    }

    fn filter_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let current = self.v.settings().display.filter;
        for (f, access, key) in [
            (ImageFilter::None, 'N', "U"),
            (ImageFilter::Smooth, 'S', "I"),
            (ImageFilter::SmoothSharpen, 'A', "S"),
        ] {
            let label = if f == ImageFilter::None {
                t!("common.none")
            } else {
                info::filter_name(f)
            };
            if self
                .menu_keys
                .selectable(ui, current == f, label, access, key)
            {
                self.v.set_filter(f);
            }
        }
    }

    fn slideshow_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let k = &mut self.menu_keys;
        let playing = self.v.slideshow_playing;
        if k.item(
            ui,
            if playing {
                t!("menu.slideshow.stop")
            } else {
                t!("menu.slideshow.start")
            },
            'P',
            "Space",
        ) {
            self.v.toggle_slideshow();
        }
        ui.separator();
        let s = self.v.settings().slideshow.clone();
        let mut seconds = s.interval_seconds;
        let label = k.label(t!("menu.slideshow.interval"), 'I');
        let focus = k.focus_key(ui, 'I');
        let slider = ui
            .horizontal(|ui| {
                menu::indent(ui);
                ui.label(label);
                ui.add(
                    egui::Slider::new(
                        &mut seconds,
                        iv_core::settings::SlideShowSettings::MIN_INTERVAL_SECONDS
                            ..=iv_core::settings::SlideShowSettings::MAX_INTERVAL_SECONDS,
                    )
                    .suffix(t!("unit.seconds_suffix")),
                )
            })
            .inner;
        if focus {
            slider.request_focus();
        }
        if slider.changed() {
            self.v.set_slideshow_interval(seconds);
        }
        for (m, access) in [
            (SlideShowMode::Sequential, 'Q'),
            (SlideShowMode::Random, 'R'),
        ] {
            if k.radio(
                ui,
                s.mode == m,
                crate::viewer::slideshow_mode_name(m),
                access,
            ) {
                self.v.set_slideshow_mode(m);
            }
        }
        let mut repeat = s.repeat;
        if k.check(ui, &mut repeat, t!("menu.slideshow.repeat"), 'L', "") {
            self.v.set_slideshow_repeat(repeat);
        }
        ui.separator();
        let text = k.submenu(ui, t!("menu.slideshow.transition"), 'T');
        ui.menu_button(text, |ui| {
            menu::body(ui, MENU_WIDTH);
            for (t, access) in [
                (SlideTransition::None, 'N'),
                (SlideTransition::Fade, 'F'),
                (SlideTransition::Push, 'P'),
                (SlideTransition::Wipe, 'W'),
                (SlideTransition::ZoomFade, 'Z'),
                (SlideTransition::Split, 'S'),
                (SlideTransition::Blinds, 'B'),
                (SlideTransition::Checkerboard, 'C'),
                (SlideTransition::SoftWipe, 'O'),
                (SlideTransition::Iris, 'I'),
                (SlideTransition::Random, 'R'),
            ] {
                if self.menu_keys.radio(
                    ui,
                    s.transition == t,
                    transition::transition_name(t),
                    access,
                ) {
                    self.v.set_slideshow_transition(t);
                }
            }
            ui.separator();
            let mut seconds = s.transition_ms as f32 / 1000.0;
            let label = self
                .menu_keys
                .label(t!("menu.slideshow.transition_time"), 'D');
            let focus = self.menu_keys.focus_key(ui, 'D');
            let slider = ui
                .horizontal(|ui| {
                    menu::indent(ui);
                    ui.label(label);
                    ui.add(
                        egui::Slider::new(&mut seconds, 0.2..=2.0)
                            .step_by(0.1)
                            .fixed_decimals(1)
                            .suffix(t!("unit.seconds_suffix")),
                    )
                })
                .inner;
            if focus {
                slider.request_focus();
            }
            if slider.changed() {
                self.v
                    .set_slideshow_transition_ms((seconds * 1000.0).round() as i32);
            }
        });
    }

    fn settings_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let k = &mut self.menu_keys;
        if k.item(
            ui,
            t!("menu.settings.settings"),
            'S',
            if self.is_mac { "Cmd+," } else { "" },
        ) {
            self.deferred = Some(DeferredDialogAction::OpenSettings);
        }
        let text = k.submenu(ui, t!("menu.settings.language"), 'L');
        ui.menu_button(text, |ui| self.language_menu(ui));
        let k = &mut self.menu_keys;
        if k.item(ui, t!("menu.settings.shortcuts"), 'K', "") {
            self.dialog = Some(Dialog::Shortcuts);
        }
        if k.item(ui, t!("menu.settings.about"), 'A', "") {
            self.dialog = Some(Dialog::About);
        }
    }

    /// 언어 목록: 시스템 언어 + 언어 폴더의 언어 파일들.
    fn language_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let current = self.v.settings().language.clone();
        let system = tf!("language.system", name = self.v.system_language().meta.name);
        if self.menu_keys.radio(ui, current.is_empty(), &system, 'S') {
            self.v.set_language(String::new());
        }
        ui.separator();
        let choices: Vec<(String, String, String)> = self
            .v
            .languages
            .iter()
            .map(|p| {
                (
                    p.meta.code.clone(),
                    p.meta.name.clone(),
                    language_tooltip(&p.meta),
                )
            })
            .collect();
        let keys = "123456789ABCDEFGHIJKMNOPQRTUVWXYZ".chars();
        for ((code, name, tooltip), key) in
            choices.into_iter().zip(keys.chain(std::iter::repeat(' ')))
        {
            let selected = current.eq_ignore_ascii_case(&code);
            let response = ui.scope(|ui| self.menu_keys.radio(ui, selected, &name, key));
            if response.inner {
                self.v.set_language(code);
            }
            response.response.on_hover_text(tooltip);
        }
    }

    fn context_menu(&mut self, ui: &mut Ui) {
        menu::body(ui, MENU_WIDTH);
        let k = &mut self.menu_keys;
        if k.item(ui, t!("menu.file.open_file"), 'O', "Ctrl+O") {
            self.deferred = Some(DeferredDialogAction::OpenFile);
        }
        if k.item(ui, t!("menu.file.open_folder"), 'D', "Ctrl+Shift+O") {
            self.deferred = Some(DeferredDialogAction::OpenFolder);
        }
        if k.item_enabled(
            ui,
            !self.v.images.is_empty(),
            t!("menu.file.image_list"),
            'L',
            "Enter",
        ) {
            self.deferred = Some(DeferredDialogAction::OpenImageList);
        }
        ui.separator();
        let text = k.submenu(ui, t!("menu.view"), 'V');
        ui.menu_button(text, |ui| self.view_menu(ui));
        let text = self.menu_keys.submenu(ui, t!("menu.filter"), 'T');
        ui.menu_button(text, |ui| self.filter_menu(ui));
        let text = self.menu_keys.submenu(ui, t!("menu.slideshow"), 'S');
        ui.menu_button(text, |ui| self.slideshow_menu(ui));
        ui.separator();
        let k = &mut self.menu_keys;
        if k.item_enabled(
            ui,
            self.v.can_delete(),
            t!("menu.file.move_to_trash"),
            'R',
            "Del",
        ) {
            self.deferred = Some(DeferredDialogAction::DeleteFile);
        }
        if k.item(ui, t!("menu.settings.settings"), 'E', "") {
            self.deferred = Some(DeferredDialogAction::OpenSettings);
        }
    }

    // ------------------------------------------------------------------
    // 하단 바

    fn bottom_bar(&mut self, ctx: &egui::Context, viewport: Rect) {
        let max_width = (viewport.width() - 32.0).max(200.0);
        let response = egui::Area::new(Id::unique("bottom_bar"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))
            .constrain_to(viewport)
            .show(ctx, |ui| {
                bubble_frame().show(ui, |ui| {
                    ui.set_max_width(max_width);
                    let show_strip =
                        self.v.settings().thumbnail.visible && !self.v.images.is_empty();
                    let strip_width = if show_strip {
                        self.strip_width(max_width)
                    } else {
                        0.0
                    };
                    // 가운데 정렬: 조작 줄과 썸네일 줄 중 넓은 쪽에 맞춘다.
                    // 고정 버튼은 오른쪽 끝에 두므로 조작 줄 양옆에 그만큼 자리를 둔다 (C# 판).
                    let content = strip_width
                        .max(self.controls_width + 2.0 * (PIN_BLOCK + 8.0))
                        .min(max_width);
                    self.bottom_controls(ui, content);
                    if show_strip {
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            pad(ui, (content - strip_width) / 2.0);
                            self.thumbnail_strip(ui, strip_width);
                        });
                    }
                });
            })
            .response;
        self.bottom_bar_rect = response.rect;
    }

    /// 썸네일 줄 너비 (`max_width` 는 하단 바 안쪽 최대 너비).
    fn strip_width(&self, max_width: f32) -> f32 {
        let cell = self.v.settings().thumbnail.size as f32 + 6.0;
        (cell * self.v.images.len() as f32).min(max_width)
    }

    fn bottom_controls(&mut self, ui: &mut Ui, content: f32) {
        ui.horizontal(|ui| {
            let row_left = ui.cursor().min.x;
            pad(ui, (content - self.controls_width) / 2.0);
            let start = ui.cursor().min.x;
            if ui.button("－").on_hover_text(t!("bar.zoom_out")).clicked() {
                self.v.zoom_step(false, None);
            }
            let scale = self.v.layout().map(|l| l.scale);
            let text = scale.map_or("-".to_owned(), |s| format!("{:.0}%", s * 100.0));
            if ui
                .add(
                    egui::Button::new(text)
                        .frame(false)
                        .min_size(vec2(52.0, 0.0)),
                )
                .on_hover_text(t!("menu.view.reset_zoom"))
                .clicked()
            {
                self.v.zoom_reset();
            }
            if ui.button("＋").on_hover_text(t!("bar.zoom_in")).clicked() {
                self.v.zoom_step(true, None);
            }
            ui.separator();

            let comic = self.v.is_comic();
            if ui
                .add(egui::Button::selectable(comic, t!("bar.comic")))
                .on_hover_text(t!("bar.comic_tooltip"))
                .clicked()
            {
                self.v.toggle_comic_mode();
            }
            if comic {
                let dir = match self.v.settings().display.comic_direction {
                    ComicReadingDirection::RightToLeft => t!("bar.right_to_left"),
                    ComicReadingDirection::LeftToRight => t!("bar.left_to_right"),
                };
                if ui
                    .button(dir)
                    .on_hover_text(t!("bar.page_direction"))
                    .clicked()
                {
                    self.v.toggle_comic_direction();
                }
                if ui
                    .button(t!("bar.blank_page"))
                    .on_hover_text(t!("bar.blank_page_tooltip"))
                    .clicked()
                {
                    self.v.toggle_comic_blank_page();
                }
            }
            ui.separator();

            if ui.button("◀").on_hover_text(t!("bar.previous")).clicked() {
                self.v.previous();
            }
            let page = self
                .v
                .decoded
                .as_ref()
                .filter(|_| !self.v.is_comic())
                .map(|d| (d.page_index, d.page_count));
            let comic_pair = self.v.current_spread().map(|s| (s.first, s.second));
            let text = info::position_text(
                self.v.current_index(),
                self.v.images.len(),
                page,
                comic_pair,
            );
            ui.label(RichText::new(text).color(Color32::from_gray(230)));
            if ui.button("▶").on_hover_text(t!("bar.next")).clicked() {
                self.v.next();
            }
            if self.v.slideshow_playing {
                ui.separator();
                if ui
                    .button(t!("bar.slideshow_playing"))
                    .on_hover_text(t!("bar.stop_slideshow"))
                    .clicked()
                {
                    self.v.toggle_slideshow();
                }
            }
            // 다음 프레임의 가운데 정렬에 쓴다 (고정 버튼은 빼고 잰다).
            let width = ui.min_rect().max.x - start;
            if (width - self.controls_width).abs() > 0.5 {
                self.controls_width = width;
                ui.ctx().request_repaint();
            }

            // 고정 버튼: 오른쪽 끝 (구분선 + 버튼)
            pad(ui, row_left + content - PIN_BLOCK - ui.cursor().min.x);
            let (line, _) = ui.allocate_exact_size(vec2(PIN_SEPARATOR, 22.0), Sense::hover());
            ui.painter().vline(
                line.center().x,
                line.y_range(),
                Stroke::new(1.0, Color32::from_white_alpha(0x30)),
            );
            let mut pinned = self.v.settings().display.bottom_bar_pinned;
            if pin_button(ui, &mut pinned) {
                self.v.settings_mut().display.bottom_bar_pinned = pinned;
            }
        });
    }

    fn thumbnail_strip(&mut self, ui: &mut Ui, width: f32) {
        let size = self.v.settings().thumbnail.size as f32;
        let ppp = ui.ctx().pixels_per_point();
        let pixel_size = (size * ppp).round() as u32;
        let cell = vec2(size + 6.0, size + 6.0);
        let count = self.v.images.len();
        let total = cell.x * count as f32;
        let strip_width = width;
        let current = self.v.current_index();
        let spread = self.v.current_spread();

        let show_scroll_bar = self.v.settings().thumbnail.show_scroll_bar;
        let pin_scroll_bar = show_scroll_bar && self.v.settings().thumbnail.pin_scroll_bar;

        let mut scroll = egui::ScrollArea::horizontal()
            .id_salt("thumbs")
            .max_width(strip_width)
            .min_scrolled_width(strip_width)
            .scroll_bar_visibility(if show_scroll_bar {
                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
            } else {
                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
            });
        if current != self.last_thumb_index {
            self.last_thumb_index = current;
            if let Some(i) = current {
                let x = (i as f32 + 0.5) * cell.x - strip_width / 2.0;
                scroll =
                    scroll.horizontal_scroll_offset(x.clamp(0.0, (total - strip_width).max(0.0)));
            }
        }

        // 세로 휠로 가로 스크롤
        let wheel_points = ui.ctx().input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::MouseWheel { unit, delta, .. } => {
                        Some(wheel::continuous_points(*unit, delta.y, self.is_mac))
                    }
                    _ => None,
                })
                .sum::<f32>()
        });
        let mut clicked = None;
        let output = ui
            .scope(|ui| {
                if pin_scroll_bar {
                    // 자동 숨김 없는 고정(solid) 스크롤바: 썸네일 아래 전용 영역에 항상 100% 불투명으로 표시하고,
                    // thumb 색상은 기본 floating 스크롤바와 같은 밝은 전경색(fg_stroke)을 쓴다.
                    let mut scroll_style = egui::style::ScrollStyle::solid();
                    scroll_style.bar_width = 8.0;
                    scroll_style.bar_inner_margin = 4.0;
                    scroll_style.bar_outer_margin = 0.0;
                    scroll_style.foreground_color = true;
                    ui.style_mut().spacing.scroll = scroll_style;
                }
                scroll.show_viewport(ui, |ui, view| {
                    if wheel_points != 0.0 && ui.rect_contains_pointer(ui.clip_rect()) {
                        ui.scroll_with_delta(vec2(wheel_points, 0.0));
                    }
                    ui.set_height(cell.y);
                    // 내용의 왼쪽 끝에서 시작한다 (가운데 정렬 레이아웃이면 넓은 내용이 왼쪽 밖으로 밀린다).
                    let rect = Rect::from_min_size(ui.max_rect().min, vec2(total, cell.y));
                    ui.allocate_rect(rect, Sense::hover());
                    let first = (view.min.x / cell.x).floor().max(0.0) as usize;
                    let last = ((view.max.x / cell.x).ceil() as usize).min(count);
                    for index in first..last {
                        let cell_rect = Rect::from_min_size(
                            pos2(rect.min.x + index as f32 * cell.x, rect.min.y),
                            cell,
                        );
                        let response =
                            ui.interact(cell_rect, Id::unique(("thumb", index)), Sense::click());
                        if response.clicked() {
                            clicked = Some(index);
                        }
                        let selected = spread.map_or(current == Some(index), |s| s.contains(index));
                        let inner = cell_rect.shrink(3.0);
                        let painter = ui.painter();
                        painter.rect_filled(inner, 3.0, Color32::from_gray(40));
                        self.v.request_thumbnail(index, pixel_size);
                        if let Some(Thumb::Ready(handle, size)) = self.v.thumbs.get(&index) {
                            let fit = fit_size(
                                vec2(size[0] as f32, size[1] as f32) / ppp,
                                inner.size(),
                            );
                            painter.image(
                                handle.id(),
                                Rect::from_center_size(inner.center(), fit),
                                unit_uv(),
                                Color32::WHITE,
                            );
                        }
                        if selected {
                            painter.rect_stroke(
                                inner,
                                3.0,
                                Stroke::new(2.0, ACCENT),
                                egui::StrokeKind::Outside,
                            );
                        } else if response.hovered() {
                            painter.rect_stroke(
                                inner,
                                3.0,
                                Stroke::new(1.0, Color32::from_gray(160)),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if response.hovered()
                            && let Some(info) = self.v.images.get(index)
                        {
                            response.on_hover_text(&info.name);
                        }
                    }
                    first..last
                })
            })
            .inner;
        let visible = output.inner;
        self.v.trim_thumbnails(visible);

        if let Some(index) = clicked {
            self.v.go_to(index, true);
        }
    }

    // ------------------------------------------------------------------
    // 겹쳐 그리는 요소

    fn overlays(&mut self, ctx: &egui::Context, viewport: Rect) {
        // 업데이트 알림 (오른쪽 위)
        if let Some(command) = self.updater.notice(ctx, viewport) {
            self.update_command(command);
        }

        // 정보 패널 (왼쪽 위)
        if self.v.settings().display.info_panel_visible && !self.v.info_items.is_empty() {
            self.info_panel(ctx, viewport);
        } else {
            self.info_label_width = 0.0;
        }

        // 프레임 · 페이지 정보 (왼쪽 아래)
        if let Some(text) = self.v.frame_info() {
            let bottom_gap = 14.0;
            egui::Area::new(Id::unique("frame_info"))
                .anchor(Align2::LEFT_BOTTOM, vec2(14.0, -bottom_gap))
                .constrain_to(viewport)
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(Color32::from_black_alpha(0x8C))
                        .corner_radius(8.0)
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(text)
                                    .size(12.0)
                                    .color(Color32::from_white_alpha(0xE6)),
                            );
                        });
                });
        }

        // OSD (가운데 위)
        if let Some((text, _)) = &self.v.osd {
            egui::Area::new(Id::unique("osd"))
                .anchor(Align2::CENTER_TOP, vec2(0.0, 16.0))
                .constrain_to(viewport)
                .interactable(false)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    // 메시지 길이에 맞춘 너비. 창보다 길 때만 줄을 바꾼다.
                    let font = FontId::proportional(14.0);
                    let text_width = ctx.fonts_mut(|f| {
                        f.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE)
                            .size()
                            .x
                    });
                    let max_width = (viewport.width() - 2.0 * OSD_MARGIN.x - 32.0).max(120.0);
                    Frame::new()
                        .fill(Color32::from_black_alpha(0xC8))
                        .stroke(Stroke::new(1.0, Color32::from_white_alpha(0x20)))
                        .corner_radius(8.0)
                        .inner_margin(Margin::symmetric(OSD_MARGIN.x as i8, OSD_MARGIN.y as i8))
                        .show(ui, |ui| {
                            ui.set_width(text_width.ceil().min(max_width));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text).font(font).color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                        });
                });
        }

        // 오류
        if let Some(error) = &self.v.error {
            egui::Area::new(Id::unique("error"))
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .constrain_to(viewport)
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(0x2A, 0x1A, 0x1A, 0xCC))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(0x8A, 0x3A, 0x3A)))
                        .corner_radius(6.0)
                        .inner_margin(Margin::symmetric(24, 16))
                        .show(ui, |ui| {
                            ui.set_max_width(640.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(t!("viewer.cannot_display"))
                                        .size(15.0)
                                        .color(Color32::from_rgb(0xFF, 0x9A, 0x9A))
                                        .family(FontFamily::Name(platform::BOLD.into())),
                                );
                                ui.add_space(8.0);
                                ui.label(RichText::new(error).color(Color32::from_gray(0xE8)));
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(t!("viewer.cannot_display_hint"))
                                        .size(11.0)
                                        .color(Color32::from_gray(0xA0)),
                                );
                            });
                        });
                });
        }

        // 불러오는 중
        if (self.v.loading && self.v.show_placeholder()) || self.v.opening {
            egui::Area::new(Id::unique("loading"))
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .constrain_to(viewport)
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(Color32::from_black_alpha(0x99))
                        .corner_radius(38.0)
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.add(egui::Spinner::new().size(44.0).color(Color32::WHITE));
                        });
                });
        }

        // 끌어다 놓기
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("drop"),
            ));
            painter.rect_filled(viewport, 0.0, Color32::from_black_alpha(0x80));
            painter.rect_stroke(
                viewport.shrink(8.0),
                8.0,
                Stroke::new(2.0, ACCENT),
                egui::StrokeKind::Inside,
            );
            painter.text(
                viewport.center(),
                Align2::CENTER_CENTER,
                t!("viewer.drop_here"),
                FontId::proportional(20.0),
                Color32::WHITE,
            );
        }
    }

    fn info_panel(&mut self, ctx: &egui::Context, viewport: Rect) {
        let mut copied = None;
        let items = self.v.info_items.clone();
        // 너비는 매 프레임 글자 폭으로 정한다 (지난 프레임의 크기를 쓰면 이미지를 넘길 때 글자가 흔들린다).
        // C# 판: 이름 열은 가장 긴 이름에 맞추고, 값은 줄바꿈, 패널은 최대 380.
        let font = FontId::proportional(12.0);
        let measure = |text: &str| {
            ctx.fonts_mut(|f| {
                f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
        };
        let label_width = items
            .iter()
            .filter(|i| !i.is_header)
            .map(|i| measure(&i.label))
            .fold(self.info_label_width, f32::max)
            .ceil();
        self.info_label_width = label_width;
        let value_width = items
            .iter()
            .filter(|i| !i.is_header)
            .map(|i| measure(&i.value))
            .fold(0.0_f32, f32::max)
            .ceil();
        let header_width = items
            .iter()
            .filter(|i| i.is_header)
            .map(|i| measure(&i.label))
            .fold(0.0_f32, f32::max)
            .ceil();
        let max_content = (INFO_PANEL_MAX_WIDTH - 28.0)
            .min(viewport.width() - 52.0)
            .max(120.0);
        let content_width = (label_width + INFO_COLUMN_GAP + value_width)
            .max(header_width)
            .min(max_content);
        let value_column = (content_width - label_width - INFO_COLUMN_GAP).max(40.0);

        egui::Area::new(Id::unique("info_panel"))
            .fixed_pos(viewport.min + vec2(12.0, 12.0))
            .constrain_to(viewport)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x1B, 0x1B, 0x1E, 0xD9))
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(0x30)))
                    .corner_radius(10.0)
                    .inner_margin(Margin {
                        left: 14,
                        right: 14,
                        top: 4,
                        bottom: 10,
                    })
                    .show(ui, |ui| {
                        ui.set_width(content_width);
                        ui.spacing_mut().item_spacing = vec2(INFO_COLUMN_GAP, 2.0);
                        for item in &items {
                            let sense = if item.is_copyable {
                                Sense::click()
                            } else {
                                Sense::hover()
                            };
                            if item.is_header {
                                ui.add_space(6.0);
                                let text = RichText::new(&item.label)
                                    .color(ACCENT)
                                    .size(12.0)
                                    .family(FontFamily::Name(platform::BOLD.into()));
                                let r =
                                    ui.add(egui::Label::new(text).selectable(false).sense(sense));
                                if item.is_copyable {
                                    if r.clicked() {
                                        copied = Some(item.clone());
                                    }
                                    r.on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(t!("info.copy_all_tooltip"));
                                }
                                continue;
                            }
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    vec2(label_width, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(label_width);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&item.label)
                                                    .font(font.clone())
                                                    .color(Color32::from_gray(0xA8)),
                                            )
                                            .selectable(false),
                                        );
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    vec2(value_column, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(value_column);
                                        let value = RichText::new(&item.value)
                                            .font(font.clone())
                                            .color(Color32::from_gray(0xED));
                                        let r = ui.add(
                                            egui::Label::new(value)
                                                .wrap()
                                                .selectable(false)
                                                .sense(sense),
                                        );
                                        if item.is_copyable {
                                            if r.clicked() {
                                                copied = Some(item.clone());
                                            }
                                            r.on_hover_cursor(CursorIcon::PointingHand)
                                                .on_hover_text(t!("info.copy_tooltip"));
                                        }
                                    },
                                );
                            });
                        }
                    });
            });
        if let Some(item) = copied
            && let Some(text) = info::metadata_copy_text(&items, &item)
        {
            ctx.copy_text(text);
            self.v.show_osd(if item.is_header {
                t!("info.copied_all").to_owned()
            } else {
                tf!("info.copied_item", label = item.label)
            });
        }
    }
}

impl eframe::App for App {
    /// 작업 결과 반영 · 타이머(애니메이션 · 슬라이드쇼 · 지연 렌더링). 창이 가려져 그리지 않을 때도 불린다.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.v.update();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // 대화 상자가 열려 있으면 키는 대화 상자가 쓴다 (메인 창 단축키를 실행하지 않는다).
        if self.dialog.is_some() || !self.messages.is_empty() {
            self.gate.reset();
            return;
        }
        // 메뉴가 열려 있으면 메뉴 탐색 키(Esc · 화살표 · Tab · Enter · Space)만 메뉴에 남기고,
        // 나머지 단축키는 메인 창이 실행한다 (실행하면 메뉴를 닫는다).
        let menu_open = egui::Popup::is_any_open(ctx);
        self.menu_keys.begin_frame();
        // egui 가 Tab · 화살표를 포커스 이동에 쓰지 않도록 키 이벤트를 가져온다.
        let mut keys = Vec::new();
        raw.events.retain(|e| match e {
            Event::Key { key, .. } => {
                if menu_open && keyboard::is_menu_navigation_key(*key) {
                    return true;
                }
                // 메뉴가 열려 있을 때 수식키 없이 누른 글자 · 숫자는 메뉴 항목의 액세스 키다.
                if let Event::Key {
                    physical_key,
                    pressed,
                    modifiers,
                    ..
                } = e
                    && menu_open
                    && !(modifiers.ctrl || modifiers.alt || modifiers.mac_cmd)
                {
                    if *pressed && self.menu_keys.press(physical_key.unwrap_or(*key)) {
                        ctx.request_repaint();
                    }
                    if physical_key.is_some_and(|k| self.menu_keys.is_access_key(k))
                        || self.menu_keys.is_access_key(*key)
                    {
                        return false;
                    }
                }
                keys.push(e.clone());
                false
            }
            _ => true,
        });
        self.keys.extend(keys);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.started {
            self.started = true;
            if self.window.is_none() {
                self.window = platform::window_id(frame);
            }
            if let Some(path) = self.start_path.take() {
                self.v.open_path(path);
            }
        }

        // macOS Finder '다음으로 열기' · 더블클릭으로 전달된 파일 · 폴더
        if let Some(path) = crate::macos_open::take_pending_path() {
            self.dialog = None;
            self.messages.clear();
            self.v.open_path(path);
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        // 끌어다 놓은 파일 · 폴더
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
        });
        if let Some(path) = dropped {
            self.dialog = None;
            self.v.open_path(path);
        }

        // OS 장식이 없으므로 창 가장자리 크기 조절을 직접 처리한다.
        if self.dialog.is_none() && self.messages.is_empty() {
            titlebar::handle_resize(&ctx);
        }

        self.handle_keys(&ctx);
        self.track_window(&ctx);

        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let screen = ctx.content_rect();
        // 마우스가 창 밖으로 나가면 마지막 위치를 쓴다: 바 영역에서 나갔으면 바를 그대로 두고,
        // 그 밖에서 나갔으면 숨긴다.
        let hover = ctx.input(|i| i.pointer.hover_pos());
        if hover.is_some() {
            self.last_pointer = hover;
        }
        let pointer = hover.or(self.last_pointer);
        let d = self.v.settings().display.clone();
        let top_pinned = d.top_bar_pinned && !fullscreen;
        let top_zone = MIN_REVEAL_ZONE.max(self.top_bar_extent);
        let bottom_zone = MIN_REVEAL_ZONE.max(self.bottom_bar_extent);
        let near_top = pointer.is_some_and(|p| p.y <= screen.min.y + top_zone);
        let near_bottom = pointer.is_some_and(|p| {
            p.y >= screen.max.y - bottom_zone || self.bottom_bar_rect.expand(8.0).contains(p)
        });
        let menu_open = egui::Popup::is_any_open(&ctx) || self.open_menu.is_some();

        if top_pinned {
            let r = egui::Panel::top("top_bar")
                .frame(top_bar_frame())
                .resizable(false)
                .show(ui, |ui| self.top_bar(ui));
            self.top_bar_height = r.response.rect.height();
            self.top_bar_extent = self.top_bar_height;
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| self.viewport_ui(ui));
        let viewport = self.v.viewport;

        if !top_pinned && (near_top || menu_open) {
            let r = egui::Area::new(Id::unique("top_overlay"))
                .fixed_pos(screen.min)
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    top_bar_frame().show(ui, |ui| {
                        ui.set_width(screen.width());
                        self.top_bar(ui);
                    });
                });
            self.top_bar_height = r.response.rect.height();
            self.top_bar_extent = self.top_bar_height;
        } else if !top_pinned {
            self.top_bar_height = 0.0;
        }

        let bottom_visible = (d.bottom_bar_pinned && !fullscreen) || near_bottom;
        if bottom_visible && (self.v.source.is_some() || d.bottom_bar_pinned) {
            self.bottom_bar(&ctx, viewport);
            if self.bottom_bar_rect.is_positive() {
                self.bottom_bar_extent = screen.max.y - self.bottom_bar_rect.min.y;
            }
        } else {
            self.bottom_bar_rect = Rect::NOTHING;
        }

        self.overlays(&ctx, viewport);

        // 대화 상자
        // 확인 상자가 위에 떠 있는 동안은 아래 대화 상자의 결과(Esc 로 닫기 등)를 쓰지 않는다.
        let message_open = !self.messages.is_empty();
        if let Some(dialog) = &mut self.dialog {
            match dialogs::show(&ctx, dialog, &mut self.v, &self.updater, self.is_mac) {
                _ if message_open => {}
                dialogs::Outcome::Open => {}
                dialogs::Outcome::Close => self.dialog = None,
                dialogs::Outcome::ApplySettings(settings) => {
                    self.dialog = None;
                    self.v.apply_settings(*settings);
                }
                dialogs::Outcome::GoTo(index) => {
                    self.dialog = None;
                    self.v.go_to(index, true);
                }
                dialogs::Outcome::Shell(action) => self.shell_action = Some(action),
                dialogs::Outcome::Update(command) => self.update_command(command),
            }
        }

        if self.v.title != self.last_title {
            self.last_title = self.v.title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(self.last_title.clone()));
        }

        self.autosave(&ctx);

        // 네이티브 대화 상자는 프레임을 다 그린 뒤에 띄운다.
        let had_dialog = self.dialog.is_some();
        self.run_shell_action();
        self.run_deferred();
        self.run_confirm();
        self.show_messages(&ctx);
        self.updater.tick(&mut self.v.settings_mut().update);
        self.v.hold_refresh = self.dialog.is_some() || !self.messages.is_empty();
        if self.dialog.is_some() != had_dialog {
            // 창 안 대화 상자는 다음 프레임에 그려진다. 입력을 기다리지 않고 바로 다시 그린다.
            ctx.request_repaint();
        }
        if self.dialog.is_none() {
            self.v.dialog_thumb_range = None;
        }
    }

    fn on_exit(&mut self) {
        let _ = self.v.store.save();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.background_color().to_normalized_gamma_f32()
    }
}

fn toggle_fullscreen(ctx: &egui::Context) {
    let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
}

/// 상단 메뉴 제목. Windows · Linux 는 Alt 단축 문자를 붙인다 (예: "파일(F)").
impl App {
    /// 상단 메뉴 제목: C# 판처럼 아이콘(15×15, #7DB4FF) 뒤에 이름 · 액세스 키.
    fn menu_title(
        &mut self,
        ctx: &egui::Context,
        icon: Icon,
        name: &str,
        access_key: char,
    ) -> (egui::Image<'static>, String) {
        (
            self.icons.image(ctx, icon, MENU_ICON_SIZE, MENU_ICON_COLOR),
            menu_title(name, access_key, self.is_mac),
        )
    }
}

fn menu_title(name: &str, access_key: char, is_mac: bool) -> String {
    if is_mac {
        name.to_owned()
    } else {
        format!("{name}({access_key})")
    }
}

fn open_if(ctx: &egui::Context, response: &egui::Response, open: bool) {
    if open {
        egui::Popup::open_id(ctx, egui::Popup::default_response_id(response));
        ctx.request_repaint();
    }
}

/// 기본 egui 간격은 데스크톱 앱으로는 빽빽하다. C# 판(Fluent)에 가깝게 여백을 넓힌다.
fn apply_style(style: &mut egui::Style) {
    use egui::{FontFamily, FontId, TextStyle};
    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    // Windows 11 기본 버튼: 높이 32, 좌우 여백 12.
    s.button_padding = vec2(12.0, 5.0);
    s.interact_size.y = 32.0;
    s.menu_margin = Margin::same(6);
    s.menu_spacing = 4.0;
    s.window_margin = Margin::same(14);
    s.icon_spacing = 6.0;
    // 모서리는 Windows 기본값 정도로 (버튼 4, 메뉴 · 창 8).
    let v = &mut style.visuals;
    let radius = CornerRadius::same(4);
    v.widgets.noninteractive.corner_radius = radius;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = radius;
        w.expansion = 0.0;
    }
    // 버튼 테두리를 옅게 넣어 평평한 배경 위에서도 버튼으로 보이게 한다.
    v.widgets.inactive.weak_bg_fill = Color32::from_gray(0x37);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_gray(0x48));
    v.widgets.hovered.weak_bg_fill = Color32::from_gray(0x42);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_gray(0x58));
    v.widgets.active.weak_bg_fill = Color32::from_gray(0x30);
    v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_gray(0x48));
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_corner_radius = CornerRadius::same(8);
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(19.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
}

/// 바 고정 토글 (C# `PinToggleButton`). 눌러서 바뀌면 true.
fn pin_button(ui: &mut Ui, pinned: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
    let response = response.on_hover_text(if *pinned {
        t!("bar.unpin")
    } else {
        t!("bar.pin")
    });
    let hovered = response.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, 3.0, Color32::from_white_alpha(0x14));
    }
    let color = if hovered {
        Color32::from_rgb(0x7D, 0xB4, 0xFF)
    } else if *pinned {
        ACCENT
    } else {
        Color32::from_gray(0xD8)
    };
    paint_pin(ui.painter(), rect.center(), 14.0, *pinned, color);
    let clicked = response.clicked();
    if clicked {
        *pinned = !*pinned;
    }
    clicked
}

/// 압정 아이콘 (C# `IconPin` / `IconPinFilled`, 24×24 좌표계).
fn paint_pin(painter: &egui::Painter, center: Pos2, size: f32, filled: bool, color: Color32) {
    let scale = size / 20.0;
    // 아이콘의 실제 범위(6..18 × 2..22)를 가운데에 맞춘다.
    let p = |x: f32, y: f32| pos2(center.x + (x - 12.0) * scale, center.y + (y - 12.0) * scale);
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(p(x0, y0), p(x1, y1));
    // 바늘
    painter.rect_filled(rect(11.2, 16.0, 12.8, 22.0), 0.0, color);
    if filled {
        painter.rect_filled(rect(7.0, 2.0, 17.0, 4.0), 0.0, color);
        painter.rect_filled(rect(8.0, 4.0, 16.0, 12.0), 0.0, color);
        painter.add(egui::Shape::convex_polygon(
            vec![p(8.0, 12.0), p(16.0, 12.0), p(18.0, 14.0), p(6.0, 14.0)],
            color,
            Stroke::NONE,
        ));
        painter.rect_filled(rect(6.0, 14.0, 18.0, 16.0), 0.0, color);
    } else {
        let outline = vec![
            p(16.0, 12.0),
            p(16.0, 4.0),
            p(17.0, 4.0),
            p(17.0, 2.0),
            p(7.0, 2.0),
            p(7.0, 4.0),
            p(8.0, 4.0),
            p(8.0, 12.0),
            p(6.0, 14.0),
            p(6.0, 16.0),
            p(18.0, 16.0),
            p(18.0, 14.0),
        ];
        painter.add(egui::Shape::closed_line(
            outline,
            Stroke::new(1.6 * scale.max(0.75), color),
        ));
    }
}

/// 가로 줄 앞에 여백을 둔다.
fn pad(ui: &mut Ui, width: f32) {
    if width > 0.5 {
        ui.add_space(width);
    }
}

/// 상단 바 배경 (C# `TopBar`: #E61B1B1E, 아래 테두리 #26FFFFFF).
fn top_bar_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0x1B, 0x1B, 0x1E, 0xE6))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::ZERO)
}

fn bubble_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0x20, 0x20, 0x22, 0xD0))
        .stroke(Stroke::new(1.0, Color32::from_white_alpha(0x30)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 8))
}

/// 한 페이지를 그린다: 애니메이션이면 지금 프레임을, 아니면 타일 텍스처를. 층에 고리가 있으면 그 안쪽만.
fn paint_page(
    painter: &egui::Painter,
    anim: Option<&TextureHandle>,
    texture: Option<&crate::texture::TiledTexture>,
    rect: Rect,
    tint: Color32,
    layer: &Layer,
) {
    match (anim, texture, layer.ring) {
        (Some(anim), _, None) => {
            painter.image(anim.id(), rect, unit_uv(), tint);
        }
        (Some(anim), _, Some(ring)) => {
            crate::texture::paint_in_ring(painter, anim.id(), rect, unit_uv(), tint, ring);
        }
        (None, Some(texture), None) => texture.paint(painter, rect, tint),
        (None, Some(texture), Some(ring)) => texture.paint_ring(painter, rect, tint, ring),
        (None, None, _) => {}
    }
}

fn unit_uv() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// 화면 픽셀 경계에 맞춘다 (이미지가 흐려지지 않게).
fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

pub(crate) fn fit_size(size: Vec2, bounds: Vec2) -> Vec2 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.x / size.x).min(bounds.y / size.y).min(1.0);
    size * scale
}
