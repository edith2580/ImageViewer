//! 창 안의 알림 · 확인 상자 (C# `MessageBoxWindow`).
//!
//! 네이티브 메시지 상자(`MessageBoxW`)는 eframe 이 그리는 도중(WM_PAINT 처리 중)에 부르면 화면에 나타나지 않은 채
//! 프로그램이 멈추므로, egui 대화 상자로 그린다.
//! 키보드: ← / → 로 "예" / "아니오" 를 고르고 Enter · Space 로 고른 버튼을 누른다. Esc 는 "아니오"(닫기).
//! 닫는 키는 손을 뗄 때 실행해 키 반복이 메인 창으로 새지 않게 한다 (C# 판과 같음).

use iv_core::t;
use std::path::PathBuf;

use egui::{Align, Color32, Context, Event, Id, Key, Layout, Modal, RichText, Stroke, vec2};
use iv_core::ImageInfo;

/// "예" 를 누르면 실행할 일.
pub enum MessageAction {
    Delete { path: PathBuf, info: ImageInfo },
    RegisterShell,
    RegisterDefaultApp,
}

pub struct MessageBox {
    text: String,
    error: bool,
    yes_no: bool,
    /// "아니오" 버튼을 고른 상태인지 (Enter 로 눌릴 버튼).
    focus_no: bool,
    /// 이 상자가 열린 뒤 누른 키 (손을 뗄 때 실행한다).
    armed: Option<Key>,
    pub action: Option<MessageAction>,
}

impl MessageBox {
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(text.into(), false, false, None)
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(text.into(), true, false, None)
    }

    pub fn confirm(text: impl Into<String>, action: MessageAction) -> Self {
        Self::new(text.into(), false, true, Some(action))
    }

    fn new(text: String, error: bool, yes_no: bool, action: Option<MessageAction>) -> Self {
        Self {
            text,
            error,
            yes_no,
            focus_no: false,
            armed: None,
            action,
        }
    }

    /// 그린다. 닫히면 Some(예 · 확인이면 true).
    pub fn show(&mut self, ctx: &Context) -> Option<bool> {
        let mut result = self.handle_keys(ctx);
        let primary = if self.yes_no {
            t!("common.yes")
        } else {
            t!("common.ok")
        };
        Modal::new(Id::unique("message_box"))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .inner_margin(egui::Margin::symmetric(20, 16)),
            )
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 80.0).clamp(280.0, 580.0);
                ui.set_max_width(width);
                let color = if self.error {
                    Color32::from_rgb(0xFF, 0x9A, 0x9A)
                } else {
                    Color32::from_gray(0xE8)
                };
                ui.add(egui::Label::new(RichText::new(&self.text).color(color)).wrap());
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.yes_no && self.button(ui, t!("common.no"), self.focus_no) {
                        result = Some(false);
                    }
                    if self.button(ui, primary, !self.focus_no) {
                        result = Some(true);
                    }
                });
            });
        result
    }

    fn button(&self, ui: &mut egui::Ui, text: &str, focused: bool) -> bool {
        let mut button = egui::Button::new(text).min_size(vec2(84.0, 0.0));
        if focused && self.yes_no {
            button = button.stroke(Stroke::new(2.0, Color32::from_rgb(0x4C, 0xA3, 0xFF)));
        }
        ui.add(button).clicked()
    }

    fn handle_keys(&mut self, ctx: &Context) -> Option<bool> {
        let events = ctx.input(|i| i.events.clone());
        let mut result = None;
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
            if !modifiers.is_none() {
                continue;
            }
            if pressed {
                match key {
                    Key::ArrowLeft => self.focus_no = false,
                    Key::ArrowRight if self.yes_no => self.focus_no = true,
                    Key::ArrowUp | Key::ArrowDown if self.yes_no => self.focus_no = !self.focus_no,
                    Key::Enter | Key::Space | Key::Escape => self.armed = Some(key),
                    _ => {}
                }
            } else if self.armed == Some(key) {
                result = Some(match key {
                    Key::Escape => false,
                    _ => !(self.yes_no && self.focus_no),
                });
            }
        }
        result
    }
}
