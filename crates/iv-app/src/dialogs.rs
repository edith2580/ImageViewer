//! 창 안의 대화 상자: 설정, 이미지 목록, 단축키 안내, 정보 (C# `SettingsWindow`, `ImageListWindow`,
//! `ShortcutsWindow`, `AboutWindow`). 열려 있는 동안 메인 창 단축키는 실행하지 않고, Esc(macOS Cmd+W)로 닫는다.

use egui::{
    Align, Color32, Context, CornerRadius, Event, Frame, Id, Key, Layout, Margin, Modal, Rect,
    RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use iv_core::i18n::LanguageMeta;
use iv_core::settings::{SlideShowSettings, ViewerSettings};
use iv_core::{MouseWheelAction, SlideTransition, ViewerBackground, file_size, natural_sort};
use iv_core::{t, tf};

use crate::info;
use crate::keyboard::{self, Mods};
use crate::transition::transition_name;
use crate::update::{UpdateCommand, Updater};
use crate::viewer::{Thumb, Viewer};
use crate::wheel;

pub enum Dialog {
    Settings(Box<SettingsDialog>),
    ImageList(ImageList),
    Shortcuts,
    About,
}

pub enum Outcome {
    Open,
    Close,
    ApplySettings(Box<ViewerSettings>),
    GoTo(usize),
    /// 셸 연동 버튼: 대화 상자는 열어 둔 채 UI 가 프레임 뒤에 실행한다 (확인 창을 띄우므로).
    Shell(ShellAction),
    /// 정보 창의 업데이트 버튼 (대화 상자는 열어 둔다).
    Update(UpdateCommand),
}

/// 설정 대화 상자: 고치는 중인 설정과 셸 연동 상태.
pub struct SettingsDialog {
    pub draft: ViewerSettings,
    /// 탐색기 메뉴(Linux 는 데스크톱 엔트리)가 지금 실행 파일로 등록되어 있는지.
    pub shell_registered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellAction {
    Register,
    Unregister,
    OpenDefaultApps,
}

impl Dialog {
    pub fn settings(current: ViewerSettings, shell_registered: bool) -> Self {
        Self::Settings(Box::new(SettingsDialog {
            draft: current,
            shell_registered,
        }))
    }

    pub fn image_list(v: &Viewer) -> Self {
        let items = v
            .images
            .iter()
            .enumerate()
            .map(|(index, info)| ListItem {
                index,
                name: info.name.clone(),
                date: info
                    .modified_at
                    .as_ref()
                    .map(info::format_timestamp)
                    .unwrap_or_default(),
                size: info.size,
                size_text: file_size::format(info.size as i64),
                supported: info.is_supported,
            })
            .collect();
        let current = v.current_index().unwrap_or(0);
        let mut list = ImageList {
            title: v
                .source
                .as_ref()
                .map(|s| s.info().display_name())
                .unwrap_or_default(),
            items,
            current,
            selected: current,
            column: SortColumn::Name,
            ascending: true,
            scroll_to_selected: true,
            center_selected: true,
            settle_frames: SETTLE_FRAMES,
            strip_centered: None,
        };
        list.sort();
        Self::ImageList(list)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Date,
    Size,
}

pub struct ListItem {
    index: usize,
    name: String,
    date: String,
    size: u64,
    size_text: String,
    supported: bool,
}

/// 목록을 열거나 정렬한 뒤 가운데 맞춤을 다시 요청하는 프레임 수.
const SETTLE_FRAMES: u8 = 3;

pub struct ImageList {
    title: String,
    items: Vec<ListItem>,
    current: usize,
    /// 선택한 항목의 원래 위치 (이미지 순서).
    selected: usize,
    column: SortColumn,
    ascending: bool,
    scroll_to_selected: bool,
    /// 고른 항목을 목록 가운데로 옮길지 (열 때 · 정렬할 때). 키로 옮길 때는 보이는 만큼만 움직인다.
    center_selected: bool,
    /// 열거나 정렬한 뒤 몇 프레임 동안 가운데 맞춤을 다시 요청한다. egui 는 새 창의 첫 프레임을
    /// 크기 재기용으로 보이지 않게 그리므로, 그때 한 요청만으로는 첫 화면이 맨 위에서 시작할 수 있다.
    settle_frames: u8,
    /// 썸네일 줄을 마지막으로 가운데 맞춘 항목.
    strip_centered: Option<usize>,
}

impl ImageList {
    fn sort(&mut self) {
        let column = self.column;
        self.items.sort_by(|a, b| {
            let order = match column {
                SortColumn::Name => a.index.cmp(&b.index),
                SortColumn::Date => a
                    .date
                    .cmp(&b.date)
                    .then_with(|| natural_sort::compare(&a.name, &b.name)),
                SortColumn::Size => a
                    .size
                    .cmp(&b.size)
                    .then_with(|| natural_sort::compare(&a.name, &b.name)),
            };
            if self.ascending {
                order
            } else {
                order.reverse()
            }
        });
        self.scroll_to_selected = true;
        self.center_selected = true;
        self.settle_frames = SETTLE_FRAMES;
    }

    fn sort_by(&mut self, column: SortColumn) {
        if self.column == column {
            self.ascending = !self.ascending;
        } else {
            self.column = column;
            self.ascending = true;
        }
        self.sort();
    }

    fn position(&self) -> usize {
        self.items
            .iter()
            .position(|i| i.index == self.selected)
            .unwrap_or(0)
    }

    fn move_selection(&mut self, delta: i64) {
        if self.items.is_empty() {
            return;
        }
        let pos = (self.position() as i64 + delta).clamp(0, self.items.len() as i64 - 1);
        self.selected = self.items[pos as usize].index;
        self.scroll_to_selected = true;
        self.center_selected = false;
    }
}

/// 열려 있는 대화 상자를 그리고 결과를 돌려준다.
pub fn show(
    ctx: &Context,
    dialog: &mut Dialog,
    v: &mut Viewer,
    updater: &Updater,
    is_mac: bool,
) -> Outcome {
    let close_key = ctx.input(|i| {
        i.events.iter().any(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => keyboard::is_close_dialog_key(*key, Mods::from_egui(*modifiers), is_mac),
            _ => false,
        })
    });
    if close_key {
        return Outcome::Close;
    }
    match dialog {
        Dialog::Settings(dialog) => settings(ctx, dialog, v),
        Dialog::ImageList(list) => image_list(ctx, list, v),
        Dialog::Shortcuts => shortcuts(ctx, is_mac),
        Dialog::About => about(ctx, v, updater),
    }
}

fn modal_frame(ctx: &Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(16.0)
}

fn settings(ctx: &Context, dialog: &mut SettingsDialog, v: &Viewer) -> Outcome {
    let mut outcome = Outcome::Open;
    let shell_registered = dialog.shell_registered;
    let draft = &mut dialog.draft;
    let response = Modal::new(Id::unique("settings_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(t!("menu.settings"));
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 160.0).max(200.0))
                .show(ui, |ui| {
                    section(ui, t!("settings.section.display"));
                    egui::Grid::new("settings_display")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(t!("settings.language"));
                            language_combo(ui, &mut draft.language, v);
                            ui.end_row();
                            ui.label(t!("menu.view.background"));
                            egui::ComboBox::from_id_salt("background")
                                .selected_text(background_name(draft.display.background))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        ViewerBackground::Black,
                                        ViewerBackground::DarkGray,
                                        ViewerBackground::Gray,
                                        ViewerBackground::White,
                                        ViewerBackground::Checkerboard,
                                    ] {
                                        ui.selectable_value(
                                            &mut draft.display.background,
                                            b,
                                            background_name(b),
                                        );
                                    }
                                });
                            ui.end_row();
                            ui.label(t!("settings.mouse_wheel"));
                            egui::ComboBox::from_id_salt("wheel")
                                .selected_text(wheel_name(draft.display.mouse_wheel))
                                .show_ui(ui, |ui| {
                                    for w in [MouseWheelAction::Navigate, MouseWheelAction::Zoom] {
                                        ui.selectable_value(
                                            &mut draft.display.mouse_wheel,
                                            w,
                                            wheel_name(w),
                                        );
                                    }
                                });
                            ui.end_row();
                        });

                    section(ui, t!("settings.section.navigation"));
                    ui.checkbox(
                        &mut draft.navigation.wrap_around,
                        t!("settings.wrap_around"),
                    );
                    ui.checkbox(
                        &mut draft.navigation.watch_folder,
                        t!("settings.watch_folder"),
                    );
                    ui.checkbox(&mut draft.slideshow.repeat, t!("settings.slideshow_repeat"));
                    egui::Grid::new("settings_slideshow")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(t!("menu.slideshow.transition"));
                            egui::ComboBox::from_id_salt("slide_transition")
                                .selected_text(transition_name(draft.slideshow.transition))
                                .show_ui(ui, |ui| {
                                    for t in SlideTransition::ALL {
                                        ui.selectable_value(
                                            &mut draft.slideshow.transition,
                                            *t,
                                            transition_name(*t),
                                        );
                                    }
                                });
                            ui.end_row();
                            ui.label(t!("settings.transition_time"));
                            let mut seconds = draft.slideshow.transition_ms as f32 / 1000.0;
                            let min_s = SlideShowSettings::MIN_TRANSITION_MS as f32 / 1000.0;
                            let max_s = SlideShowSettings::MAX_TRANSITION_MS as f32 / 1000.0;
                            if ui
                                .add(
                                    egui::Slider::new(&mut seconds, min_s..=max_s)
                                        .step_by(0.1)
                                        .fixed_decimals(1)
                                        .suffix(t!("unit.seconds_suffix")),
                                )
                                .changed()
                            {
                                draft.slideshow.transition_ms =
                                    SlideShowSettings::clamp_transition_ms(
                                        (seconds * 1000.0).round() as i32,
                                    );
                            }
                            ui.end_row();
                        });

                    section(ui, t!("settings.section.thumbnails"));
                    ui.checkbox(
                        &mut draft.thumbnail.visible,
                        t!("settings.thumbnails_visible"),
                    );
                    if ui
                        .checkbox(
                            &mut draft.thumbnail.show_scroll_bar,
                            t!("settings.thumbnails_scrollbar"),
                        )
                        .changed()
                        && !draft.thumbnail.show_scroll_bar
                    {
                        draft.thumbnail.pin_scroll_bar = false;
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        if ui
                            .checkbox(
                                &mut draft.thumbnail.pin_scroll_bar,
                                t!("settings.thumbnails_scrollbar_pin"),
                            )
                            .changed()
                            && draft.thumbnail.pin_scroll_bar
                        {
                            draft.thumbnail.show_scroll_bar = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t!("common.size"));
                        ui.add(
                            egui::Slider::new(&mut draft.thumbnail.size, 48..=256).suffix(" px"),
                        );
                    });

                    section(ui, t!("settings.section.filter"));
                    egui::Grid::new("settings_filter")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(t!("settings.smooth_strength"));
                            ui.add(
                                egui::Slider::new(&mut draft.filter.smooth_sigma, 0.1..=2.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                            ui.label(t!("settings.sharpen_sigma"));
                            ui.add(
                                egui::Slider::new(&mut draft.filter.sharpen_sigma, 0.1..=3.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                            ui.label(t!("settings.sharpen_amount"));
                            ui.add(
                                egui::Slider::new(&mut draft.filter.sharpen_amount, 0.1..=3.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                        });

                    section(ui, t!("settings.section.limits"));
                    ui.horizontal(|ui| {
                        ui.label(t!("settings.max_image_size"));
                        ui.add(
                            egui::Slider::new(&mut draft.limits.max_image_megapixels, 10..=500)
                                .suffix(" MP"),
                        );
                    });

                    section(ui, t!("settings.section.update"));
                    ui.checkbox(&mut draft.update.auto_check, t!("settings.auto_update"));

                    if iv_shell::supports_shell_integration()
                        && let Some(action) = shell_section(ui, shell_registered)
                    {
                        outcome = Outcome::Shell(action);
                    }
                });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if cfg!(windows)
                    && ui
                        .button(t!("settings.default_apps"))
                        .on_hover_text(t!("settings.default_apps_tooltip"))
                        .clicked()
                {
                    outcome = Outcome::Shell(ShellAction::OpenDefaultApps);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if dialog_button(ui, t!("common.cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                    if dialog_button(ui, t!("common.ok")).clicked() {
                        // 대화 상자에서 고칠 수 있는 항목만 옮긴다 (창 크기 · 보기 모드 등은 그대로).
                        let mut settings = v.settings().clone();
                        settings.display.background = draft.display.background;
                        settings.display.mouse_wheel = draft.display.mouse_wheel;
                        settings.navigation = draft.navigation.clone();
                        settings.slideshow.repeat = draft.slideshow.repeat;
                        settings.slideshow.transition = draft.slideshow.transition;
                        settings.slideshow.transition_ms =
                            SlideShowSettings::clamp_transition_ms(draft.slideshow.transition_ms);
                        settings.thumbnail = draft.thumbnail.clone();
                        settings.filter = draft.filter.clone();
                        settings.limits = draft.limits.clone();
                        settings.update = draft.update.clone();
                        settings.language = draft.language.clone();
                        outcome = Outcome::ApplySettings(Box::new(settings));
                    }
                });
            });
        });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Close;
    }
    outcome
}

/// 언어 고르기: 시스템 언어 + 언어 파일들. 항목에 마우스를 올리면 작성자 · 기준 앱 버전을 보인다.
fn language_combo(ui: &mut Ui, language: &mut String, v: &Viewer) {
    let system = tf!("language.system", name = v.system_language().meta.name);
    let selected = if language.is_empty() {
        system.clone()
    } else {
        v.languages
            .iter()
            .find(|p| p.is(language))
            .map_or_else(|| language.clone(), |p| p.meta.name.clone())
    };
    egui::ComboBox::from_id_salt("language")
        .selected_text(selected)
        .show_ui(ui, |ui| {
            ui.selectable_value(language, String::new(), system);
            for pack in &v.languages {
                let chosen = pack.is(language);
                if ui
                    .selectable_label(chosen, &pack.meta.name)
                    .on_hover_text(language_tooltip(&pack.meta))
                    .clicked()
                {
                    *language = pack.meta.code.clone();
                }
            }
        });
}

/// 언어 항목 설명: 코드 · 작성자 · 기준 앱 버전 · 파일 위치.
pub fn language_tooltip(meta: &LanguageMeta) -> String {
    let unknown = || t!("language.unknown").to_owned();
    let or_unknown = |s: &str| {
        if s.is_empty() {
            unknown()
        } else {
            s.to_owned()
        }
    };
    tf!(
        "language.tooltip",
        code = meta.code,
        author = or_unknown(&meta.author),
        version = or_unknown(&meta.app_version)
    )
}

/// 셸 연동 구역 (C# 설정 창의 "Windows 탐색기 연동" / "Linux 데스크톱 연동"). 누른 버튼을 돌려준다.
fn shell_section(ui: &mut Ui, registered: bool) -> Option<ShellAction> {
    let (title, description) = if cfg!(target_os = "linux") {
        (
            t!("settings.linux_integration"),
            t!("settings.linux_integration_help"),
        )
    } else {
        (
            t!("settings.explorer_integration"),
            t!("settings.explorer_integration_help"),
        )
    };
    section(ui, title);
    ui.label(RichText::new(description).color(Color32::from_gray(0xA0)));
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(if registered {
            t!("settings.integration_registered")
        } else {
            t!("settings.integration_not_registered")
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(egui::Button::new(t!("common.remove")).min_size(vec2(70.0, 0.0)))
                .clicked()
            {
                action = Some(ShellAction::Unregister);
            }
            if ui
                .add(egui::Button::new(t!("common.register")).min_size(vec2(70.0, 0.0)))
                .clicked()
            {
                action = Some(ShellAction::Register);
            }
        });
    });
    action
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(title)
            .strong()
            .color(egui::Color32::from_rgb(0x4C, 0xA3, 0xFF)),
    );
    ui.separator();
}

fn background_name(b: ViewerBackground) -> &'static str {
    match b {
        ViewerBackground::Black => t!("background.black"),
        ViewerBackground::DarkGray => t!("background.dark_gray"),
        ViewerBackground::Gray => t!("background.gray"),
        ViewerBackground::White => t!("background.white"),
        ViewerBackground::Checkerboard => t!("background.checkerboard"),
    }
}

fn wheel_name(w: MouseWheelAction) -> &'static str {
    match w {
        MouseWheelAction::Navigate => t!("wheel.navigate"),
        MouseWheelAction::Zoom => t!("wheel.zoom"),
    }
}

fn image_list(ctx: &Context, list: &mut ImageList, v: &mut Viewer) -> Outcome {
    let mut outcome = Outcome::Open;
    let page = 15;
    ctx.input(|i| {
        for e in &i.events {
            if let egui::Event::Key {
                key, pressed: true, ..
            } = e
            {
                match key {
                    Key::ArrowUp => list.move_selection(-1),
                    Key::ArrowDown => list.move_selection(1),
                    Key::PageUp => list.move_selection(-page),
                    Key::PageDown => list.move_selection(page),
                    Key::Home => list.move_selection(-(list.items.len() as i64)),
                    Key::End => list.move_selection(list.items.len() as i64),
                    Key::Enter => outcome = Outcome::GoTo(list.selected),
                    _ => {}
                }
            }
        }
    });
    if !matches!(outcome, Outcome::Open) {
        return outcome;
    }

    let screen = ctx.content_rect();
    let comic = v.is_comic();
    let response = Modal::new(Id::unique("image_list_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            // C# 판(780 × 640)보다 30% 작게.
            let width = ((screen.width() - 120.0) * 0.7).clamp(360.0, 540.0);
            let show_strip = v.settings().thumbnail.visible;
            let strip_height = if show_strip { STRIP_CELL.y + 24.0 } else { 0.0 };
            let height = ((screen.height() - 200.0 - strip_height) * 0.7).clamp(140.0, 420.0);
            ui.set_width(width);
            ui.horizontal(|ui| {
                // 제목은 본문 크기로 (큰 제목 글꼴은 목록 창에 비해 너무 크다).
                ui.label(
                    RichText::new(tf!("list.title", title = list.title))
                        .strong()
                        .color(Color32::from_gray(0xE8)),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(tf!(
                            "list.count",
                            count = info::group(list.items.len() as u64)
                        ))
                        .weak(),
                    );
                });
            });
            ui.add_space(6.0);

            if show_strip {
                thumbnail_strip(ui, list, v, width);
                ui.add_space(10.0);
            }

            let row_height = 22.0;
            let name_header = if comic {
                t!("list.page_and_name")
            } else {
                t!("list.name")
            };
            let date_header = t!("list.date");
            let size_header = t!("common.size");
            if list.settle_frames > 0 {
                list.settle_frames -= 1;
                list.scroll_to_selected = true;
                list.center_selected = true;
                ui.ctx().request_repaint();
            }
            let scroll_row = list.scroll_to_selected.then(|| list.position());
            let scroll_align = list.center_selected.then_some(Align::Center);
            list.scroll_to_selected = false;

            let mut table = egui_extras::TableBuilder::new(ui)
                .striped(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(egui_extras::Column::remainder().clip(true))
                .column(egui_extras::Column::exact(150.0))
                .column(egui_extras::Column::exact(90.0))
                .min_scrolled_height(height)
                .max_scroll_height(height)
                // 스크롤 애니메이션을 쓰면 목록을 열 때 처음부터 현재 항목까지 굴러가는 모습이 보인다.
                // 처음 보이는 프레임부터 현재 항목에 맞춰 둔다.
                .animate_scrolling(false);
            if let Some(row) = scroll_row {
                table = table.scroll_to_row(row, scroll_align);
            }
            table
                .header(HEADER_HEIGHT, |mut header| {
                    for (column, label, right) in [
                        (SortColumn::Name, &name_header, false),
                        (SortColumn::Date, &date_header, false),
                        (SortColumn::Size, &size_header, true),
                    ] {
                        header.col(|ui| {
                            let sort = (list.column == column).then_some(list.ascending);
                            if header_cell(ui, label, sort, right) {
                                list.sort_by(column);
                            }
                        });
                    }
                })
                .body(|body| {
                    let count = list.items.len();
                    body.rows(row_height, count, |mut row| {
                        let item = &list.items[row.index()];
                        row.set_selected(item.index == list.selected);
                        let mut name = String::new();
                        if comic {
                            name.push_str(&format!("{}p  ", item.index + 1));
                        }
                        if item.index == list.current {
                            name.insert_str(0, "● ");
                        }
                        name.push_str(&item.name);
                        let mut text = RichText::new(name);
                        if !item.supported {
                            text = text.weak();
                        }
                        row.col(|ui| {
                            ui.add(egui::Label::new(text).truncate().selectable(false));
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(&item.date).selectable(false));
                        });
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(egui::Label::new(&item.size_text).selectable(false));
                            });
                        });
                        let response = row.response();
                        if response.clicked() {
                            list.selected = item.index;
                        }
                        if response.double_clicked() {
                            outcome = Outcome::GoTo(item.index);
                        }
                    });
                });

            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if dialog_button(ui, t!("common.cancel")).clicked() {
                    outcome = Outcome::Close;
                }
                if dialog_button(ui, t!("common.ok")).clicked() {
                    outcome = Outcome::GoTo(list.selected);
                }
                ui.label(RichText::new(t!("list.hint")).weak());
            });
        });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Close;
    }
    outcome
}

const HEADER_HEIGHT: f32 = 26.0;
/// 단축키 안내의 묶음 제목 색 (메뉴 아이콘과 같은 파랑).
const ACCENT_TEXT: Color32 = Color32::from_rgb(0x7D, 0xB4, 0xFF);

/// 대화 상자 아래쪽 버튼 (Windows 기본처럼 최소 너비 80).
fn dialog_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text).min_size(vec2(80.0, 0.0)))
}

/// 표 머리글 칸: 평평한 배경 · 아래 테두리 · 칸 사이 구분선, 정렬 중인 열은 화살표. 누르면 true.
fn header_cell(ui: &mut Ui, label: &str, sort: Option<bool>, align_right: bool) -> bool {
    // 표가 칸 사이에 둔 간격까지 덮어 머리글이 한 줄로 이어지게 한다.
    let gap = ui.spacing().item_spacing.x / 2.0;
    let rect = ui.max_rect().expand2(vec2(gap, 0.0));
    let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = if response.is_pointer_button_down_on() {
        Color32::from_gray(0x3A)
    } else if response.hovered() {
        Color32::from_gray(0x33)
    } else {
        Color32::from_gray(0x2B)
    };
    painter.rect_filled(rect, 0.0, fill);
    let line = Stroke::new(1.0, Color32::from_gray(0x44));
    painter.hline(rect.x_range(), rect.max.y - 0.5, line);
    painter.vline(rect.max.x - 0.5, rect.y_range().shrink(5.0), line);

    let text_color = if sort.is_some() {
        Color32::from_gray(0xF0)
    } else {
        Color32::from_gray(0xC8)
    };
    let font = egui::FontId::proportional(12.5);
    let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
    let arrow_space = 14.0;
    let padding = 8.0;
    let x = if align_right {
        rect.max.x - padding - galley.size().x - if sort.is_some() { arrow_space } else { 0.0 }
    } else {
        rect.min.x + padding
    };
    let text_pos = pos2(x, rect.center().y - galley.size().y / 2.0);
    let text_right = text_pos.x + galley.size().x;
    painter.galley(text_pos, galley, text_color);
    if let Some(ascending) = sort {
        // 작은 삼각형 (오름차순 ▲, 내림차순 ▼)
        let c = pos2(text_right + 4.0 + 4.0, rect.center().y);
        let (h, w) = (3.0, 4.0);
        let points = if ascending {
            vec![
                pos2(c.x - w, c.y + h),
                pos2(c.x + w, c.y + h),
                pos2(c.x, c.y - h),
            ]
        } else {
            vec![
                pos2(c.x - w, c.y - h),
                pos2(c.x + w, c.y - h),
                pos2(c.x, c.y + h),
            ]
        };
        painter.add(egui::Shape::convex_polygon(
            points,
            STRIP_ACCENT,
            Stroke::NONE,
        ));
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// 목록 위 썸네일 칸 크기 (C# `ImageListWindow`: 96 + 안쪽 2 + 테두리 2, 좌우 2 간격).
const STRIP_CELL: egui::Vec2 = vec2(104.0, 108.0);
const STRIP_THUMB: f32 = 96.0;
const STRIP_ACCENT: Color32 = Color32::from_rgb(0x4C, 0xA3, 0xFF);

/// 이미지 목록 위의 썸네일 줄. 누르면 목록에서 그 이미지를 고르고, 고른 항목이 바뀌면 가운데로 옮긴다.
fn thumbnail_strip(ui: &mut Ui, list: &mut ImageList, v: &mut Viewer, width: f32) {
    let count = v.images.len();
    if count == 0 {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    // 메인 썸네일 줄과 같은 크기로 요청해야 캐시를 함께 쓴다 (다르면 전부 다시 만든다).
    let pixel_size = (v.settings().thumbnail.size as f32 * ppp).round() as u32;
    let cell = STRIP_CELL;
    let total = cell.x * count as f32;
    let inner_width = width - 12.0;

    Frame::new()
        .fill(Color32::from_rgb(0x1E, 0x1E, 0x1E))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin {
            left: 6,
            right: 6,
            top: 6,
            bottom: 2,
        })
        .show(ui, |ui| {
            let mut scroll = egui::ScrollArea::horizontal()
                .id_salt("image_list_strip")
                .max_width(inner_width)
                .min_scrolled_width(inner_width)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            if list.strip_centered != Some(list.selected) {
                list.strip_centered = Some(list.selected);
                let x = (list.selected as f32 + 0.5) * cell.x - inner_width / 2.0;
                scroll =
                    scroll.horizontal_scroll_offset(x.clamp(0.0, (total - inner_width).max(0.0)));
            }
            let wheel_points =
                ui.ctx().input(|i| {
                    i.events
                        .iter()
                        .filter_map(|e| match e {
                            Event::MouseWheel { unit, delta, .. } => Some(
                                wheel::continuous_points(*unit, delta.y, cfg!(target_os = "macos")),
                            ),
                            _ => None,
                        })
                        .sum::<f32>()
                });
            let mut clicked = None;
            let output = scroll.show_viewport(ui, |ui, view| {
                if wheel_points != 0.0 && ui.rect_contains_pointer(ui.clip_rect()) {
                    ui.scroll_with_delta(vec2(wheel_points, 0.0));
                }
                ui.set_height(cell.y);
                let origin = ui.max_rect().min;
                ui.allocate_rect(
                    Rect::from_min_size(origin, vec2(total, cell.y)),
                    Sense::hover(),
                );
                let first = (view.min.x / cell.x).floor().max(0.0) as usize;
                let last = ((view.max.x / cell.x).ceil() as usize).min(count);
                for index in first..last {
                    let cell_rect =
                        Rect::from_min_size(pos2(origin.x + index as f32 * cell.x, origin.y), cell);
                    let card = Rect::from_min_size(
                        cell_rect.min + vec2(2.0, 0.0),
                        vec2(STRIP_THUMB + 8.0, STRIP_THUMB + 8.0),
                    );
                    let response =
                        ui.interact(card, Id::unique(("list_thumb", index)), Sense::click());
                    if response.clicked() {
                        clicked = Some(index);
                    }
                    let selected = index == list.selected;
                    let painter = ui.painter();
                    let (fill, border) = if selected {
                        (Color32::from_rgb(0x20, 0x34, 0x50), Color32::WHITE)
                    } else if response.hovered() {
                        (
                            Color32::from_rgb(0x2A, 0x2A, 0x2A),
                            Color32::from_gray(0x77),
                        )
                    } else {
                        (Color32::from_rgb(0x2A, 0x2A, 0x2A), Color32::TRANSPARENT)
                    };
                    painter.rect_filled(card, 4.0, fill);
                    painter.rect_stroke(card, 4.0, Stroke::new(2.0, border), StrokeKind::Inside);
                    let image_box = card.shrink(4.0);
                    v.request_thumbnail(index, pixel_size);
                    match v.thumbs.get(&index) {
                        Some(Thumb::Ready(handle, size)) => {
                            let fit = crate::app::fit_size(
                                vec2(size[0] as f32, size[1] as f32),
                                image_box.size(),
                            );
                            // 작은 썸네일도 칸에 맞게 키운다 (C# Stretch=Uniform).
                            let scale = (image_box.width() / fit.x).min(image_box.height() / fit.y);
                            painter.image(
                                handle.id(),
                                Rect::from_center_size(image_box.center(), fit * scale.max(1.0)),
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        _ => {
                            if let Some(info) = v.images.get(index) {
                                let galley = painter.layout(
                                    info.name.clone(),
                                    egui::FontId::proportional(10.0),
                                    Color32::from_gray(0x80),
                                    image_box.width() - 8.0,
                                );
                                let pos = image_box.center() - galley.size() / 2.0;
                                painter.with_clip_rect(image_box).galley(
                                    pos,
                                    galley,
                                    Color32::GRAY,
                                );
                            }
                        }
                    }
                    // 지금 보고 있는 이미지 표시 (아래 가운데 점)
                    if index == list.current {
                        painter.circle_filled(
                            pos2(card.center().x, cell_rect.max.y - 2.5),
                            2.5,
                            STRIP_ACCENT,
                        );
                    }
                    if response.hovered()
                        && let Some(info) = v.images.get(index)
                    {
                        response.on_hover_text(&info.name);
                    }
                }
                first..last
            });
            v.dialog_thumb_range = Some(output.inner);
            if let Some(index) = clicked {
                list.selected = index;
                // 목록도 그 항목으로 옮긴다. 썸네일 줄은 누른 자리를 그대로 둔다.
                list.scroll_to_selected = true;
                list.center_selected = true;
                list.strip_centered = Some(index);
            }
        });
}

fn shortcuts(ctx: &Context, is_mac: bool) -> Outcome {
    let mut outcome = Outcome::Open;
    let groups = keyboard::shortcut_groups(is_mac);
    let max_height = (ctx.content_rect().height() - 200.0).max(240.0);
    let response = Modal::new(Id::unique("shortcuts_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(600.0);
            ui.horizontal(|ui| {
                ui.heading(t!("menu.settings.shortcuts"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(keyboard::shortcut_platform_notice(is_mac)).weak());
                });
            });
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    // 모든 묶음이 같은 칸 위치 · 같은 줄무늬 너비를 쓰도록, 키 칸은 가장 긴 키에 맞추고
                    // 설명 칸은 나머지 너비를 모두 쓴다.
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let key_width = groups
                        .iter()
                        .flat_map(|g| g.items.iter())
                        .map(|(keys, _)| {
                            ui.painter()
                                .layout_no_wrap((*keys).to_owned(), font.clone(), Color32::WHITE)
                                .size()
                                .x
                        })
                        .fold(0.0_f32, f32::max)
                        .ceil();
                    for (i, group) in groups.iter().enumerate() {
                        if i > 0 {
                            ui.add_space(10.0);
                        }
                        ui.label(RichText::new(group.title).strong().color(ACCENT_TEXT));
                        ui.add_space(2.0);
                        shortcut_rows(ui, &group.items, key_width);
                    }
                });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if dialog_button(ui, t!("common.close")).clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
    if response.should_close() {
        outcome = Outcome::Close;
    }
    outcome
}

/// 단축키 표 (키 | 설명). 줄무늬는 표 너비 전체를 채우고, 글자는 줄 높이 가운데에 둔다.
/// 설명이 길면 설명 칸 안에서 줄을 바꾸고 그 줄의 높이를 늘린다.
fn shortcut_rows(ui: &mut Ui, items: &[(&str, &str)], key_width: f32) {
    const PAD_X: f32 = 8.0;
    const PAD_Y: f32 = 6.0;
    const GAP: f32 = 16.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = ui.available_width();
    let text_width = (width - PAD_X * 2.0 - key_width - GAP).max(80.0);
    let key_color = ui.visuals().strong_text_color();
    let text_color = ui.visuals().text_color();
    let stripe = ui.visuals().faint_bg_color;
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, (keys, action)) in items.iter().enumerate() {
        let painter = ui.painter();
        let key = painter.layout_no_wrap((*keys).to_owned(), font.clone(), key_color);
        let text = painter.layout((*action).to_owned(), font.clone(), text_color, text_width);
        let height = key.size().y.max(text.size().y) + PAD_Y * 2.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter();
        if i % 2 == 1 {
            painter.rect_filled(rect, 2.0, stripe);
        }
        let center = rect.center().y;
        let key_pos = pos2(rect.left() + PAD_X, center - key.size().y / 2.0);
        let text_pos = pos2(
            rect.left() + PAD_X + key_width + GAP,
            center - text.size().y / 2.0,
        );
        painter.galley(key_pos, key, key_color);
        painter.galley(text_pos, text, text_color);
    }
}

/// 정보 창 폭.
const ABOUT_WIDTH: f32 = 500.0;
/// 정보 창 항목 이름 칸 폭.
const ABOUT_KEY_WIDTH: f32 = 110.0;

/// 정보 창의 "이름  값" 한 줄. 값은 남은 폭에서 줄바꿈한다 (경로처럼 띄어쓰기가 없는 값은 아무 데서나).
fn info_row(ui: &mut Ui, key: &str, value: &str, break_anywhere: bool) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(ABOUT_KEY_WIDTH, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(ABOUT_KEY_WIDTH);
                ui.add(egui::Label::new(RichText::new(key).weak()).wrap());
            },
        );
        let mut job = egui::text::LayoutJob::simple(
            value.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            ui.available_width(),
        );
        job.wrap.break_anywhere = break_anywhere;
        // 미리 배치한 글자를 넘긴다 (Label 이 가로 줄 안에서 줄바꿈 설정을 덮어쓰지 않게).
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        ui.add(egui::Label::new(galley).selectable(true));
    });
}

fn about(ctx: &Context, v: &Viewer, updater: &Updater) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = Modal::new(Id::unique("about_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            // 폭을 고정한다 (긴 설정 파일 경로 · 영문 문구가 창을 넓히지 않고 줄바꿈되게).
            ui.set_width(ABOUT_WIDTH);
            ui.vertical_centered(|ui| {
                ui.heading("ImageViewer");
                ui.label(tf!("about.version", version = env!("CARGO_PKG_VERSION")));
            });
            ui.add_space(10.0);
            ui.label(RichText::new(t!("settings.section.update")).strong());
            ui.add_space(2.0);
            if let Some(command) = updater.about_section(ui) {
                outcome = Outcome::Update(command);
            }
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            info_row(ui, t!("about.license"), "GPL-3.0", false);
            info_row(ui, t!("about.font"), t!("about.font_name"), false);
            info_row(ui, t!("about.display_color"), &v.color.status_text(), false);
            info_row(
                ui,
                t!("about.settings_file"),
                &v.store.path().display().to_string(),
                true,
            );
            ui.add_space(6.0);
            ui.hyperlink_to(
                t!("about.source_code"),
                "https://github.com/edith2580/ImageViewer",
            );
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if dialog_button(ui, t!("common.close")).clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
    if response.should_close() {
        outcome = Outcome::Close;
    }
    outcome
}
