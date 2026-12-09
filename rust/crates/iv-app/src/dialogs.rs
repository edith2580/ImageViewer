//! 창 안의 대화 상자: 설정, 이미지 목록, 단축키 안내, 정보 (C# `SettingsWindow`, `ImageListWindow`,
//! `ShortcutsWindow`, `AboutWindow`). 열려 있는 동안 메인 창 단축키는 실행하지 않고, Esc(macOS Cmd+W)로 닫는다.

use egui::{Align, Context, Id, Key, Layout, Modal, RichText, Sense, vec2};
use iv_core::settings::ViewerSettings;
use iv_core::{MouseWheelAction, ViewerBackground, file_size, natural_sort};

use crate::info;
use crate::keyboard::{self, Mods};
use crate::viewer::Viewer;

pub enum Dialog {
    Settings(Box<ViewerSettings>),
    ImageList(ImageList),
    Shortcuts,
    About,
}

pub enum Outcome {
    Open,
    Close,
    ApplySettings(Box<ViewerSettings>),
    GoTo(usize),
}

impl Dialog {
    pub fn settings(current: ViewerSettings) -> Self {
        Self::Settings(Box::new(current))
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

pub struct ImageList {
    title: String,
    items: Vec<ListItem>,
    current: usize,
    /// 선택한 항목의 원래 위치 (이미지 순서).
    selected: usize,
    column: SortColumn,
    ascending: bool,
    scroll_to_selected: bool,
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

    fn header(&self, column: SortColumn, label: &str) -> String {
        if self.column == column {
            format!("{label}{}", if self.ascending { " ▲" } else { " ▼" })
        } else {
            label.to_owned()
        }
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
    }
}

/// 열려 있는 대화 상자를 그리고 결과를 돌려준다.
pub fn show(ctx: &Context, dialog: &mut Dialog, v: &Viewer, is_mac: bool) -> Outcome {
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
        Dialog::Settings(draft) => settings(ctx, draft, v),
        Dialog::ImageList(list) => image_list(ctx, list, v),
        Dialog::Shortcuts => shortcuts(ctx),
        Dialog::About => about(ctx, v),
    }
}

fn modal_frame(ctx: &Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(16.0)
}

fn settings(ctx: &Context, draft: &mut ViewerSettings, v: &Viewer) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = Modal::new(Id::unique("settings_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("설정");
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 160.0).max(200.0))
                .show(ui, |ui| {
                    section(ui, "표시");
                    egui::Grid::new("settings_display")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("배경");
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
                            ui.label("마우스 휠");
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

                    section(ui, "탐색 · 슬라이드쇼");
                    ui.checkbox(
                        &mut draft.navigation.wrap_around,
                        "처음과 마지막 이미지를 연결해 순환 탐색",
                    );
                    ui.checkbox(
                        &mut draft.navigation.watch_folder,
                        "폴더 변경(추가 · 삭제 · 수정)을 감시해 목록 자동 갱신",
                    );
                    ui.checkbox(
                        &mut draft.slideshow.repeat,
                        "슬라이드쇼가 끝나면 처음부터 반복",
                    );

                    section(ui, "썸네일");
                    ui.checkbox(&mut draft.thumbnail.visible, "하단 썸네일 목록 표시");
                    ui.checkbox(
                        &mut draft.thumbnail.show_scroll_bar,
                        "하단 썸네일 목록 아래에 가로 스크롤바 표시",
                    );
                    ui.horizontal(|ui| {
                        ui.label("크기");
                        ui.add(
                            egui::Slider::new(&mut draft.thumbnail.size, 48..=256).suffix(" px"),
                        );
                    });

                    section(ui, "필터 강도");
                    egui::Grid::new("settings_filter")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("부드럽게 강도");
                            ui.add(
                                egui::Slider::new(&mut draft.filter.smooth_sigma, 0.1..=2.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                            ui.label("선명하게 (sigma)");
                            ui.add(
                                egui::Slider::new(&mut draft.filter.sharpen_sigma, 0.1..=3.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                            ui.label("선명하게 (양)");
                            ui.add(
                                egui::Slider::new(&mut draft.filter.sharpen_amount, 0.1..=3.0)
                                    .fixed_decimals(1),
                            );
                            ui.end_row();
                        });

                    section(ui, "안전 한도");
                    ui.horizontal(|ui| {
                        ui.label("최대 이미지 크기");
                        ui.add(
                            egui::Slider::new(&mut draft.limits.max_image_megapixels, 10..=500)
                                .suffix(" MP"),
                        );
                    });

                    section(ui, "업데이트");
                    ui.checkbox(
                        &mut draft.update.auto_check,
                        "시작할 때 새 버전 자동 확인 (하루 한 번)",
                    );
                });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("취소").clicked() {
                    outcome = Outcome::Close;
                }
                if ui.button("확인").clicked() {
                    // 대화 상자에서 고칠 수 있는 항목만 옮긴다 (창 크기 · 보기 모드 등은 그대로).
                    let mut settings = v.settings().clone();
                    settings.display.background = draft.display.background;
                    settings.display.mouse_wheel = draft.display.mouse_wheel;
                    settings.navigation = draft.navigation.clone();
                    settings.slideshow.repeat = draft.slideshow.repeat;
                    settings.thumbnail = draft.thumbnail.clone();
                    settings.filter = draft.filter.clone();
                    settings.limits = draft.limits.clone();
                    settings.update = draft.update.clone();
                    outcome = Outcome::ApplySettings(Box::new(settings));
                }
            });
        });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Close;
    }
    outcome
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
        ViewerBackground::Black => "검정",
        ViewerBackground::DarkGray => "어두운 회색",
        ViewerBackground::Gray => "회색",
        ViewerBackground::White => "흰색",
        ViewerBackground::Checkerboard => "체크무늬",
    }
}

fn wheel_name(w: MouseWheelAction) -> &'static str {
    match w {
        MouseWheelAction::Navigate => "이전 / 다음 이미지",
        MouseWheelAction::Zoom => "확대 / 축소",
    }
}

fn image_list(ctx: &Context, list: &mut ImageList, v: &Viewer) -> Outcome {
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
            let width = (screen.width() - 120.0).clamp(360.0, 760.0);
            let height = (screen.height() - 200.0).clamp(200.0, 640.0);
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.heading(format!("이미지 목록 · {}", list.title));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}개", info::group(list.items.len() as u64))).weak(),
                    );
                });
            });
            ui.add_space(6.0);

            let row_height = 22.0;
            let name_header = list.header(
                SortColumn::Name,
                if comic {
                    "페이지 / 파일명"
                } else {
                    "파일명"
                },
            );
            let date_header = list.header(SortColumn::Date, "날짜");
            let size_header = list.header(SortColumn::Size, "크기");
            let scroll_row = list.scroll_to_selected.then(|| list.position());
            list.scroll_to_selected = false;

            let mut table = egui_extras::TableBuilder::new(ui)
                .striped(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(egui_extras::Column::remainder().clip(true))
                .column(egui_extras::Column::exact(150.0))
                .column(egui_extras::Column::exact(90.0))
                .min_scrolled_height(height)
                .max_scroll_height(height);
            if let Some(row) = scroll_row {
                table = table.scroll_to_row(row, Some(Align::Center));
            }
            table
                .header(row_height, |mut header| {
                    header.col(|ui| {
                        if ui.button(&name_header).clicked() {
                            list.sort_by(SortColumn::Name);
                        }
                    });
                    header.col(|ui| {
                        if ui.button(&date_header).clicked() {
                            list.sort_by(SortColumn::Date);
                        }
                    });
                    header.col(|ui| {
                        if ui.button(&size_header).clicked() {
                            list.sort_by(SortColumn::Size);
                        }
                    });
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
                if ui.button("취소").clicked() {
                    outcome = Outcome::Close;
                }
                if ui.button("확인").clicked() {
                    outcome = Outcome::GoTo(list.selected);
                }
                ui.label(RichText::new("Enter 이동 · Esc 닫기").weak());
            });
        });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Close;
    }
    outcome
}

fn shortcuts(ctx: &Context) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = Modal::new(Id::unique("shortcuts_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(520.0);
            ui.heading("단축키 안내");
            ui.add_space(8.0);
            egui::Grid::new("shortcut_grid")
                .num_columns(2)
                .striped(true)
                .spacing(vec2(16.0, 4.0))
                .show(ui, |ui| {
                    for (keys, action) in keyboard::SHORTCUT_GUIDE {
                        ui.label(RichText::new(*keys).strong());
                        ui.label(*action);
                        ui.end_row();
                    }
                });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("닫기").clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
    if response.should_close() {
        outcome = Outcome::Close;
    }
    outcome
}

fn about(ctx: &Context, v: &Viewer) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = Modal::new(Id::unique("about_dialog"))
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.vertical_centered(|ui| {
                ui.heading("ImageViewer");
                ui.label(format!("버전 {} (Rust 판)", env!("CARGO_PKG_VERSION")));
            });
            ui.add_space(10.0);
            egui::Grid::new("about_grid").num_columns(2).show(ui, |ui| {
                ui.label("라이선스");
                ui.label("GPL-3.0");
                ui.end_row();
                ui.label("글꼴");
                ui.label("나눔고딕 (SIL Open Font License)");
                ui.end_row();
                ui.label("화면 색");
                ui.label(v.color.status_text());
                ui.end_row();
                ui.label("설정 파일");
                ui.label(v.store.path().display().to_string());
                ui.end_row();
            });
            ui.add_space(6.0);
            ui.hyperlink_to(
                "소스 코드 (GitHub)",
                "https://github.com/edith2580/ImageViewer",
            );
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("닫기").clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
    if response.should_close() {
        outcome = Outcome::Close;
    }
    outcome
}
