//! 업데이트 확인 · 알림 · 설치 (C# `UpdateViewModel`).
//!
//! 메인 창 오른쪽 위 알림과 정보 창의 "업데이트" 칸이 같은 [`Updater`] 를 쓴다.
//! 확인 · 다운로드는 작업 스레드에서 하고 결과를 채널로 받는다. 설치할 준비가 되면 창을 닫고,
//! `main` 이 이벤트 루프가 끝난 뒤(설정 저장 뒤) [`run_pending`] 으로 설치 프로그램 또는 새 실행 파일을 실행한다.

use iv_core::{t, tf};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, Frame, Id, Layout, Margin, RichText, Stroke, Ui,
    ViewportCommand, vec2,
};
use iv_core::settings::UpdateSettings;
use iv_update::install;
use iv_update::net::{DownloadError, UpdateClient};
use iv_update::{InstallKind, ReleaseInfo, UpdateError};

/// 자동 확인 간격 (C# 판과 같음).
const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(20 * 60 * 60);
/// 시작한 뒤 자동 확인까지 기다리는 시간.
const AUTO_CHECK_DELAY: Duration = Duration::from_secs(5);
const NOTICE_WIDTH: f32 = 360.0;
const ACCENT: Color32 = Color32::from_rgb(0x4C, 0xA3, 0xFF);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Failed,
}

/// 알림 · 정보 창의 버튼.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateCommand {
    CheckNow,
    Install,
    CancelDownload,
    SkipVersion,
    Dismiss,
    OpenReleasePage,
}

enum Msg {
    Checked {
        quiet: bool,
        auto: bool,
        result: Result<Option<ReleaseInfo>, UpdateError>,
    },
    Progress(f64),
    Finished(Result<Command, DownloadError>),
}

/// 창이 닫힌 뒤 실행할 설치 프로그램 · 새 실행 파일.
static PENDING: Mutex<Option<Command>> = Mutex::new(None);

/// 이벤트 루프가 끝난 뒤 `main` 이 부른다.
pub fn run_pending() {
    let Some(mut command) = PENDING.lock().ok().and_then(|mut p| p.take()) else {
        return;
    };
    match command.spawn() {
        Ok(_) => log::info!("업데이트 적용: {command:?}"),
        Err(e) => log::error!("업데이트 프로그램을 실행하지 못했습니다: {command:?}: {e}"),
    }
}

/// 포터블 업데이트로 남은 이전 실행 파일(.old) 정리 (시작할 때 작업 스레드에서).
pub fn cleanup_leftovers_in_background() {
    std::thread::Builder::new()
        .name("update-cleanup".into())
        .spawn(|| install::cleanup_leftovers(&install::current_exe_path(), 20))
        .ok();
}

pub struct Updater {
    pub kind: InstallKind,
    exe_path: PathBuf,
    client: Arc<UpdateClient>,
    pub state: UpdateState,
    error: Option<String>,
    /// 0..=100
    pub progress: f64,
    release: Option<ReleaseInfo>,
    /// 메인 창 오른쪽 위 알림 표시 여부.
    pub notice_visible: bool,
    cancel: Option<Arc<AtomicBool>>,
    auto_due: Option<Instant>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: Context,
}

impl Updater {
    pub fn new(ctx: &Context, settings: &UpdateSettings) -> Self {
        let (tx, rx) = channel();
        let auto_due =
            needs_auto_check(settings, Utc::now()).then(|| Instant::now() + AUTO_CHECK_DELAY);
        if auto_due.is_some() {
            ctx.request_repaint_after(AUTO_CHECK_DELAY);
        }
        Self {
            kind: install::detect_current(),
            exe_path: install::current_exe_path(),
            client: Arc::new(UpdateClient::default()),
            state: UpdateState::Idle,
            error: None,
            progress: 0.0,
            release: None,
            notice_visible: false,
            cancel: None,
            auto_due,
            tx,
            rx,
            ctx: ctx.clone(),
        }
    }

    // ------------------------------------------------------------------
    // 표시 문구 (C# 판과 같음)

    pub fn current_version_text(&self) -> String {
        self.client.current.to_string()
    }

    pub fn available_version_text(&self) -> Option<String> {
        self.release.as_ref().map(|r| r.version.to_string())
    }

    pub fn kind_text(&self) -> &'static str {
        match self.kind {
            InstallKind::Installed => t!("update.kind.installed"),
            InstallKind::Portable => t!("update.kind.portable"),
            InstallKind::Unsupported => t!("update.kind.unsupported"),
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Checking | UpdateState::Downloading | UpdateState::Installing
        )
    }

    pub fn is_downloading(&self) -> bool {
        self.state == UpdateState::Downloading
    }

    /// 알림 · 정보 창의 [업데이트] 버튼 표시 여부.
    pub fn can_install(&self) -> bool {
        self.release.is_some() && matches!(self.state, UpdateState::Available | UpdateState::Failed)
    }

    pub fn install_button_text(&self) -> &'static str {
        if self.kind == InstallKind::Unsupported
            || (self.state == UpdateState::Failed && self.release.is_some())
        {
            t!("update.download_page")
        } else {
            t!("update.update_now")
        }
    }

    pub fn status_text(&self) -> String {
        let current = self.current_version_text();
        let available = self.available_version_text().unwrap_or_default();
        match self.state {
            UpdateState::Checking => t!("update.checking").into(),
            UpdateState::UpToDate => tf!("update.up_to_date", current = current),
            UpdateState::Available => {
                tf!("update.available", available = available, current = current)
            }
            UpdateState::Downloading => {
                tf!(
                    "update.downloading",
                    percent = format!("{:.0}", self.progress),
                    available = available
                )
            }
            UpdateState::Installing => {
                if self.kind == InstallKind::Installed {
                    t!("update.running_installer").into()
                } else {
                    t!("update.restarting").into()
                }
            }
            UpdateState::Failed => self
                .error
                .clone()
                .unwrap_or_else(|| t!("update.failed").into()),
            UpdateState::Idle => tf!("update.current_version", current = current),
        }
    }

    // ------------------------------------------------------------------
    // 매 프레임

    /// 작업 결과를 반영하고, 자동 확인 시각이면 확인을 시작한다.
    pub fn tick(&mut self, settings: &mut UpdateSettings) {
        while let Ok(msg) = self.rx.try_recv() {
            self.on_message(msg, settings);
        }
        if let Some(due) = self.auto_due {
            let now = Instant::now();
            if now < due {
                self.ctx.request_repaint_after(due - now);
            } else {
                self.auto_due = None;
                // 그사이 직접 확인을 눌렀으면 건너뛴다.
                if self.state == UpdateState::Idle {
                    self.start_check(true, true);
                }
            }
        }
    }

    fn on_message(&mut self, msg: Msg, settings: &mut UpdateSettings) {
        match msg {
            Msg::Checked {
                quiet,
                auto,
                result,
            } => {
                let found = match result {
                    Ok(release) => {
                        log::info!(
                            "업데이트 확인: 현재 {}, 최신 {}",
                            self.client.current,
                            release.as_ref().map_or("(없음)", |r| r.tag.as_str())
                        );
                        self.release = release.filter(|r| r.version > self.client.current);
                        self.state = if self.release.is_some() {
                            UpdateState::Available
                        } else {
                            UpdateState::UpToDate
                        };
                        self.release.is_some()
                    }
                    Err(e) => {
                        log::warn!("업데이트 확인 실패: {e}");
                        self.error = Some(e.0);
                        self.state = if quiet {
                            UpdateState::Idle
                        } else {
                            UpdateState::Failed
                        };
                        false
                    }
                };
                if auto {
                    settings.last_check_utc =
                        Some(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, false));
                    let skipped = settings.skipped_version.as_deref();
                    if found && skipped != self.available_version_text().as_deref() {
                        self.notice_visible = true;
                    }
                } else if found {
                    self.notice_visible = true;
                }
            }
            Msg::Progress(p) => {
                if self.state == UpdateState::Downloading {
                    self.progress = p * 100.0;
                }
            }
            Msg::Finished(result) => {
                self.cancel = None;
                match result {
                    Ok(command) => {
                        self.state = UpdateState::Installing;
                        if let Ok(mut pending) = PENDING.lock() {
                            *pending = Some(command);
                        }
                        // 창을 닫으면 평소처럼 설정을 저장하고 끝난 뒤 main 이 실행한다.
                        self.ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    Err(DownloadError::Cancelled) => {
                        log::info!("업데이트 다운로드를 취소했습니다.");
                        self.progress = 0.0;
                        self.state = UpdateState::Available;
                    }
                    Err(DownloadError::Failed(e)) => {
                        log::warn!("업데이트 설치 실패: {e}");
                        self.error = Some(e.0);
                        self.state = UpdateState::Failed;
                    }
                }
            }
        }
        self.ctx.request_repaint();
    }

    // ------------------------------------------------------------------
    // 버튼

    /// `relaunch`: 업데이트 뒤 다시 열 경로 (보고 있던 이미지 또는 폴더 · 압축 파일).
    pub fn command(
        &mut self,
        command: UpdateCommand,
        settings: &mut UpdateSettings,
        relaunch: Option<PathBuf>,
    ) {
        match command {
            UpdateCommand::CheckNow => {
                if !self.is_busy() {
                    self.start_check(false, false);
                }
            }
            UpdateCommand::Install => self.install(relaunch),
            UpdateCommand::CancelDownload => {
                if let Some(cancel) = &self.cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
            UpdateCommand::SkipVersion => {
                settings.skipped_version = self.available_version_text();
                self.notice_visible = false;
            }
            UpdateCommand::Dismiss => {
                self.notice_visible = false;
                if self.state == UpdateState::Failed {
                    self.state = if self.release.is_some() {
                        UpdateState::Available
                    } else {
                        UpdateState::Idle
                    };
                }
            }
            UpdateCommand::OpenReleasePage => self.open_release_page(),
        }
    }

    fn start_check(&mut self, quiet: bool, auto: bool) {
        self.state = UpdateState::Checking;
        self.error = None;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let result = client.latest_release();
                let _ = tx.send(Msg::Checked {
                    quiet,
                    auto,
                    result,
                });
                ctx.request_repaint();
            })
            .ok();
    }

    fn install(&mut self, relaunch: Option<PathBuf>) {
        let Some(release) = self.release.clone() else {
            return;
        };
        if !self.can_install() {
            return;
        }
        // 개발 빌드이거나 이전 시도가 실패했으면 다운로드 페이지를 연다.
        if self.kind == InstallKind::Unsupported || self.state == UpdateState::Failed {
            self.open_release_page();
            return;
        }

        self.notice_visible = true;
        self.progress = 0.0;
        self.error = None;
        self.state = UpdateState::Downloading;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());

        let client = self.client.clone();
        let kind = self.kind;
        let exe = self.exe_path.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let mut last = -1i64;
                let mut progress = |p: f64| {
                    let percent = (p * 100.0) as i64;
                    if percent != last {
                        last = percent;
                        let _ = tx.send(Msg::Progress(p));
                        ctx.request_repaint();
                    }
                };
                let result = download_and_prepare(
                    &client,
                    &release,
                    kind,
                    &exe,
                    relaunch,
                    &mut progress,
                    &cancel,
                );
                let _ = tx.send(Msg::Finished(result));
                ctx.request_repaint();
            })
            .ok();
    }

    fn open_release_page(&self) {
        let url = self
            .release
            .as_ref()
            .map(|r| r.page_url.clone())
            .unwrap_or_else(|| {
                format!(
                    "https://github.com/{}/releases/latest",
                    iv_update::REPOSITORY
                )
            });
        self.ctx.open_url(egui::OpenUrl::new_tab(url));
    }

    // ------------------------------------------------------------------
    // 그리기

    /// 메인 창 오른쪽 위 알림. `viewport` 는 이미지 영역.
    pub fn notice(&self, ctx: &Context, viewport: egui::Rect) -> Option<UpdateCommand> {
        if !self.notice_visible {
            return None;
        }
        let mut clicked = None;
        let pos = viewport.right_top() + vec2(-16.0, 12.0);
        egui::Area::new(Id::unique("update_notice"))
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(0x1B, 0x1B, 0x1E, 0xF2))
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(0x40)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 8,
                        bottom: 12,
                    })
                    .shadow(egui::Shadow {
                        offset: [0, 2],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(0x73),
                    })
                    .show(ui, |ui| {
                        ui.set_width(NOTICE_WIDTH - 24.0);
                        self.notice_body(ui, &mut clicked);
                    });
            });
        clicked
    }

    fn notice_body(&self, ui: &mut Ui, clicked: &mut Option<UpdateCommand>) {
        ui.horizontal(|ui| {
            download_icon(ui);
            ui.label(
                RichText::new(tf!(
                    "update.new_version_title",
                    version = self.available_version_text().unwrap_or_default()
                ))
                .size(14.0)
                .strong()
                .color(Color32::from_gray(0xF0)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if close_button(ui)
                    .on_hover_text(t!("update.dismiss"))
                    .clicked()
                {
                    *clicked = Some(UpdateCommand::Dismiss);
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(self.status_text())
                    .size(12.0)
                    .color(Color32::from_gray(0xB4)),
            )
            .wrap(),
        );
        if self.is_downloading() {
            ui.add_space(8.0);
            ui.add(
                egui::ProgressBar::new((self.progress / 100.0) as f32)
                    .desired_height(4.0)
                    .fill(ACCENT),
            );
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(t!("common.cancel"))
                    .on_hover_text(t!("update.cancel_tooltip"))
                    .clicked()
                {
                    *clicked = Some(UpdateCommand::CancelDownload);
                }
            });
        }
        if self.can_install() {
            ui.add_space(4.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(t!("update.changes"))
                            .size(12.0)
                            .color(Color32::from_rgb(0x7D, 0xB4, 0xFF)),
                    )
                    .frame(false),
                )
                .on_hover_text(t!("update.open_release_page"))
                .clicked()
            {
                *clicked = Some(UpdateCommand::OpenReleasePage);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let install = egui::Button::new(
                        RichText::new(self.install_button_text()).color(Color32::WHITE),
                    )
                    .fill(ACCENT);
                    if ui.add(install).clicked() {
                        *clicked = Some(UpdateCommand::Install);
                    }
                    if ui
                        .button(t!("update.skip"))
                        .on_hover_text(t!("update.skip_tooltip"))
                        .clicked()
                    {
                        *clicked = Some(UpdateCommand::SkipVersion);
                    }
                });
            });
        }
    }

    /// 정보 창의 "업데이트" 칸: 상태 · 설치 방식, 그 아래 오른쪽 정렬 버튼 줄.
    pub fn about_section(&self, ui: &mut Ui) -> Option<UpdateCommand> {
        let mut clicked = None;
        ui.add(egui::Label::new(self.status_text()).wrap());
        ui.add(
            egui::Label::new(
                RichText::new(tf!("update.install_kind", kind = self.kind_text()))
                    .size(11.0)
                    .weak(),
            )
            .wrap(),
        );
        if self.is_downloading() {
            ui.add_space(4.0);
            ui.add(
                egui::ProgressBar::new((self.progress / 100.0) as f32)
                    .desired_height(4.0)
                    .fill(ACCENT),
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let min = vec2(96.0, 0.0);
                if self.can_install() {
                    let install = egui::Button::new(
                        RichText::new(self.install_button_text()).color(Color32::WHITE),
                    )
                    .fill(ACCENT)
                    .min_size(min);
                    if ui.add(install).clicked() {
                        clicked = Some(UpdateCommand::Install);
                    }
                }
                if self.is_downloading()
                    && ui
                        .add(egui::Button::new(t!("update.cancel_download")).min_size(min))
                        .clicked()
                {
                    clicked = Some(UpdateCommand::CancelDownload);
                }
                if ui
                    .add_enabled(
                        !self.is_busy(),
                        egui::Button::new(t!("update.check")).min_size(min),
                    )
                    .clicked()
                {
                    clicked = Some(UpdateCommand::CheckNow);
                }
            });
        });
        if let Some(release) = &self.release {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tf!("update.release_notes", version = release.version)).strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(t!("update.release_page")).min_size(vec2(96.0, 0.0)))
                        .on_hover_text(&release.page_url)
                        .clicked()
                    {
                        clicked = Some(UpdateCommand::OpenReleasePage);
                    }
                });
            });
            ui.add_space(4.0);
            Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("release_notes")
                        .max_height(220.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| release_notes(ui, &release.notes));
                });
        }
        clicked
    }
}

/// 릴리스 설명(GitHub 마크다운)을 간단히 그린다: 제목 · 목록(들여쓰기) · 굵게 · 코드 · 구분선.
fn release_notes(ui: &mut Ui, notes: &str) {
    let notes = notes.trim();
    if notes.is_empty() {
        ui.label(RichText::new(t!("update.no_release_notes")).weak());
        return;
    }
    ui.spacing_mut().item_spacing.y = 3.0;
    for line in notes.lines() {
        let trimmed = line.trim_start();
        let indent = (line.len() - trimmed.len()) as f32;
        let trimmed = trimmed.trim_end();
        if trimmed.is_empty() {
            ui.add_space(4.0);
        } else if trimmed.chars().all(|c| c == '-' || c == '*' || c == '_') && trimmed.len() >= 3 {
            ui.separator();
        } else if let Some(heading) = trimmed.strip_prefix('#') {
            let heading = heading.trim_start_matches('#').trim();
            ui.add_space(2.0);
            ui.label(RichText::new(strip_inline(heading)).strong().size(13.5));
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            ui.horizontal_top(|ui| {
                ui.add_space(indent * 6.0);
                ui.label(if indent > 0.0 { "·" } else { "•" });
                ui.add(egui::Label::new(inline_job(ui, item)).wrap());
            });
        } else {
            ui.add(egui::Label::new(inline_job(ui, trimmed)).wrap());
        }
    }
}

/// `**굵게**` · `` `코드` `` 표시를 뺀 글자.
fn strip_inline(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

/// 한 줄 안의 `**굵게**` · `` `코드` `` 를 글꼴로 나타낸다.
fn inline_job(ui: &Ui, text: &str) -> egui::text::LayoutJob {
    use egui::{FontFamily, FontId, TextFormat};
    let size = 12.5;
    let color = ui.visuals().text_color();
    let mut job = egui::text::LayoutJob::default();
    let (mut bold, mut code) = (false, false);
    let mut rest = text;
    while !rest.is_empty() {
        let next = [rest.find("**"), rest.find('`')]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(rest.len());
        if next > 0 {
            let family = if code {
                FontFamily::Monospace
            } else if bold {
                FontFamily::Name(crate::platform::BOLD.into())
            } else {
                FontFamily::Proportional
            };
            let format = TextFormat {
                font_id: FontId::new(size, family),
                color: if code {
                    Color32::from_rgb(0xD6, 0xBA, 0x7D)
                } else if bold {
                    ui.visuals().strong_text_color()
                } else {
                    color
                },
                ..Default::default()
            };
            job.append(&rest[..next], 0.0, format);
        }
        rest = &rest[next..];
        if let Some(r) = rest.strip_prefix("**") {
            if !code {
                bold = !bold;
            }
            rest = r;
        } else if let Some(r) = rest.strip_prefix('`') {
            code = !code;
            rest = r;
        }
    }
    job
}

/// 내려받기 아이콘 (내장 글꼴에 화살표 글자가 없어 선으로 그린다).
fn download_icon(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
    let p = ui.painter();
    let stroke = Stroke::new(1.6, ACCENT);
    let c = rect.center();
    p.line_segment(
        [
            egui::pos2(c.x, rect.top() + 1.0),
            egui::pos2(c.x, rect.bottom() - 4.0),
        ],
        stroke,
    );
    p.line_segment(
        [
            egui::pos2(c.x - 4.0, c.y),
            egui::pos2(c.x, rect.bottom() - 4.0),
        ],
        stroke,
    );
    p.line_segment(
        [
            egui::pos2(c.x + 4.0, c.y),
            egui::pos2(c.x, rect.bottom() - 4.0),
        ],
        stroke,
    );
    p.line_segment(
        [
            egui::pos2(rect.left() + 1.0, rect.bottom() - 1.0),
            egui::pos2(rect.right() - 1.0, rect.bottom() - 1.0),
        ],
        stroke,
    );
}

/// 알림 닫기 단추 (✕ 를 선으로 그린다).
fn close_button(ui: &mut Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 26.0), egui::Sense::click());
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect, CornerRadius::same(4), Color32::from_white_alpha(0x18));
    }
    let color = if response.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(0xB4)
    };
    let stroke = Stroke::new(1.3, color);
    let c = rect.center();
    let h = 5.0;
    p.line_segment(
        [egui::pos2(c.x - h, c.y - h), egui::pos2(c.x + h, c.y + h)],
        stroke,
    );
    p.line_segment(
        [egui::pos2(c.x + h, c.y - h), egui::pos2(c.x - h, c.y + h)],
        stroke,
    );
    response
}

/// 받고 바꿔 끼운 뒤, 창이 닫히면 실행할 명령을 돌려준다 (작업 스레드).
fn download_and_prepare(
    client: &UpdateClient,
    release: &ReleaseInfo,
    kind: InstallKind,
    exe: &std::path::Path,
    relaunch: Option<PathBuf>,
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<Command, DownloadError> {
    let package = client.resolve_package(release, kind)?;
    if kind == InstallKind::Installed {
        let setup = install::installer_download_path(&package.asset.name)?;
        client.download(&package, &setup, progress, cancel)?;
        Ok(install::installer_command(&setup, relaunch.as_deref()))
    } else {
        let target = install::portable_download_path(exe)?;
        client.download(&package, &target, progress, cancel)?;
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(&target);
            return Err(DownloadError::Cancelled);
        }
        install::swap_portable(exe, &target)?;
        Ok(install::relaunch_command(exe, relaunch.as_deref()))
    }
}

/// 자동 확인을 할 때인지: 설정에서 껐거나 최근(20시간 안)에 확인했으면 건너뛴다.
/// 마지막 확인 시각이 미래(시계가 바뀜)이면 다시 확인한다.
pub fn needs_auto_check(settings: &UpdateSettings, now: DateTime<Utc>) -> bool {
    if !settings.auto_check {
        return false;
    }
    let Some(last) = settings
        .last_check_utc
        .as_deref()
        .and_then(|t| DateTime::parse_from_rfc3339(t.trim()).ok())
    else {
        return true;
    };
    let last = last.with_timezone(&Utc);
    let elapsed = now.signed_duration_since(last);
    elapsed < chrono::Duration::zero()
        || elapsed >= chrono::Duration::from_std(AUTO_CHECK_INTERVAL).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(auto: bool, last: Option<&str>) -> UpdateSettings {
        UpdateSettings {
            auto_check: auto,
            last_check_utc: last.map(str::to_string),
            skipped_version: None,
        }
    }

    #[test]
    fn auto_check_runs_at_most_every_20_hours() {
        let now = DateTime::parse_from_rfc3339("2026-12-10T12:00:00+00:00")
            .unwrap()
            .with_timezone(&Utc);
        assert!(needs_auto_check(&settings(true, None), now));
        assert!(!needs_auto_check(&settings(false, None), now));
        // C# 판이 저장한 형식
        assert!(!needs_auto_check(
            &settings(true, Some("2026-12-10T09:30:00+00:00")),
            now
        ));
        assert!(!needs_auto_check(
            &settings(true, Some("2026-12-10T18:30:00.123+09:00")),
            now
        ));
        assert!(needs_auto_check(
            &settings(true, Some("2026-12-09T15:59:00+00:00")),
            now
        ));
        // 미래 시각 · 알 수 없는 형식은 다시 확인한다.
        assert!(needs_auto_check(
            &settings(true, Some("2026-12-11T00:00:00+00:00")),
            now
        ));
        assert!(needs_auto_check(&settings(true, Some("어제")), now));
    }

    #[test]
    fn saved_check_time_is_readable_by_both_versions() {
        let text = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, false);
        assert!(text.ends_with("+00:00"), "{text}");
        assert!(DateTime::parse_from_rfc3339(&text).is_ok());
    }
}
