//! 직접 그린 타이틀바 (C# `MainWindow` 의 `TitleBarGrid`)와 가장자리 크기 조절.
//!
//! 창은 OS 장식 없이 띄우고, 타이틀바는 상단 메뉴와 함께 고정 · 자동 숨김된다.

use egui::{
    Align, Color32, CursorIcon, Layout, PointerButton, Rect, ResizeDirection, RichText, Sense,
    Stroke, TextureHandle, Ui, ViewportCommand, pos2, vec2,
};
use iv_core::t;

/// 타이틀바 높이 (포인트).
pub const HEIGHT: f32 = 32.0;
/// 창 가장자리에서 크기 조절을 잡는 너비 (포인트).
const RESIZE_BORDER: f32 = 6.0;
/// Windows 캡션 버튼 너비.
const CAPTION_WIDTH: f32 = 46.0;

const CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// 창 상태.
#[derive(Clone, Copy)]
pub struct WindowState {
    pub maximized: bool,
    pub fullscreen: bool,
}

impl WindowState {
    pub fn of(ctx: &egui::Context) -> Self {
        ctx.input(|i| {
            let v = i.viewport();
            Self {
                maximized: v.maximized.unwrap_or(false),
                fullscreen: v.fullscreen.unwrap_or(false),
            }
        })
    }
}

/// 최대화 버튼 · 타이틀바 더블클릭: 전체 화면이면 창 모드로, 아니면 최대화 / 복원.
pub fn toggle_maximize(ctx: &egui::Context) {
    let state = WindowState::of(ctx);
    if state.fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    } else {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!state.maximized));
    }
}

/// 타이틀바 한 줄: 아이콘 · 제목 · 캡션 버튼. 빈 곳을 끌면 창을 옮기고, 두 번 누르면 최대화한다.
pub fn show(ui: &mut Ui, icon: Option<&TextureHandle>, title: &str, is_mac: bool) {
    let ctx = ui.ctx().clone();
    let state = WindowState::of(&ctx);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());

    // 빈 곳(끌기 · 더블클릭)은 버튼보다 먼저 등록해 버튼이 위에 오게 한다.
    let drag = ui.interact(
        rect,
        ui.scope_id().with("title_drag"),
        Sense::click_and_drag(),
    );
    if drag.double_clicked_by(PointerButton::Primary) {
        toggle_maximize(&ctx);
    } else if drag.drag_started_by(PointerButton::Primary) && !state.fullscreen {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = 0.0;

    if is_mac {
        ui.add_space(12.0);
        mac_buttons(ui, state);
        ui.add_space(10.0);
    } else {
        ui.add_space(12.0);
    }
    if let Some(icon) = icon {
        ui.add(egui::Image::new((icon.id(), vec2(16.0, 16.0))));
        ui.add_space(10.0);
    }
    let caption_width = if is_mac { 0.0 } else { CAPTION_WIDTH * 3.0 };
    let title_width = (ui.available_width() - caption_width - 8.0).max(0.0);
    ui.allocate_ui_with_layout(
        vec2(title_width, HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .size(12.0)
                        .color(Color32::from_gray(0xD8)),
                )
                .truncate()
                .selectable(false)
                .sense(Sense::hover()),
            );
        },
    );
    if !is_mac {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            windows_buttons(ui, state);
        });
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn windows_buttons(ui: &mut Ui, state: WindowState) {
    let ctx = ui.ctx().clone();
    // 오른쪽부터: 닫기 · 최대화 · 최소화
    if caption_button(ui, Glyph::Close, true)
        .on_hover_text(t!("titlebar.close"))
        .clicked()
    {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    let (glyph, tip) = if state.fullscreen {
        (Glyph::Restore, t!("titlebar.leave_fullscreen"))
    } else if state.maximized {
        (Glyph::Restore, t!("titlebar.restore"))
    } else {
        (Glyph::Maximize, t!("titlebar.maximize"))
    };
    if caption_button(ui, glyph, false)
        .on_hover_text(tip)
        .clicked()
    {
        toggle_maximize(&ctx);
    }
    if caption_button(ui, Glyph::Minimize, false)
        .on_hover_text(t!("titlebar.minimize"))
        .clicked()
    {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

fn caption_button(ui: &mut Ui, glyph: Glyph, is_close: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(CAPTION_WIDTH, HEIGHT), Sense::click());
    let painter = ui.painter();
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let fill = match (is_close, hovered, pressed) {
        (true, true, _) => CLOSE_HOVER,
        (false, true, true) => Color32::from_white_alpha(0x18),
        (false, true, false) => Color32::from_white_alpha(0x10),
        _ => Color32::TRANSPARENT,
    };
    painter.rect_filled(rect, 0.0, fill);
    let color = if is_close && hovered {
        Color32::WHITE
    } else {
        Color32::from_gray(0xD8)
    };
    let stroke = Stroke::new(1.0, color);
    let c = rect.center();
    let h = 5.0;
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([pos2(c.x - h, c.y), pos2(c.x + h, c.y)], stroke);
        }
        Glyph::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(2.0 * h, 2.0 * h)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Glyph::Restore => {
            let back = Rect::from_min_size(
                pos2(c.x - h + 2.0, c.y - h),
                vec2(2.0 * h - 2.0, 2.0 * h - 2.0),
            );
            let front = back.translate(vec2(-2.0, 2.0));
            painter.line_segment([back.left_top(), back.right_top()], stroke);
            painter.line_segment([back.right_top(), back.right_bottom()], stroke);
            painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
        }
        Glyph::Close => {
            painter.line_segment([pos2(c.x - h, c.y - h), pos2(c.x + h, c.y + h)], stroke);
            painter.line_segment([pos2(c.x + h, c.y - h), pos2(c.x - h, c.y + h)], stroke);
        }
    }
    response
}

/// macOS 신호등 버튼 (닫기 · 최소화 · 최대화).
fn mac_buttons(ui: &mut Ui, state: WindowState) {
    let ctx = ui.ctx().clone();
    let group = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let close = traffic_light(ui, Color32::from_rgb(0xFF, 0x5F, 0x57))
            .on_hover_text(t!("titlebar.close_mac"));
        let min = traffic_light(ui, Color32::from_rgb(0xFE, 0xBC, 0x2E))
            .on_hover_text(t!("titlebar.minimize_mac"));
        let tip = if state.fullscreen {
            t!("titlebar.leave_fullscreen_mac")
        } else if state.maximized {
            t!("titlebar.restore")
        } else {
            t!("titlebar.maximize")
        };
        let max = traffic_light(ui, Color32::from_rgb(0x28, 0xC8, 0x40)).on_hover_text(tip);
        (close, min, max)
    });
    let (close, min, max) = group.inner;
    if close.clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    if min.clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    if max.clicked() {
        toggle_maximize(&ctx);
    }
}

fn traffic_light(ui: &mut Ui, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::click());
    let color = if response.hovered() {
        color
    } else {
        color.gamma_multiply(0.85)
    };
    ui.painter().circle_filled(rect.center(), 6.0, color);
    response
}

/// 창 가장자리에서 크기를 조절한다 (OS 장식이 없으므로 직접 처리). 처리했으면 true.
pub fn handle_resize(ctx: &egui::Context) -> bool {
    let state = WindowState::of(ctx);
    if state.maximized || state.fullscreen {
        return false;
    }
    let screen = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return false;
    };
    let Some(direction) = resize_direction(screen, pos, RESIZE_BORDER) else {
        return false;
    };
    ctx.set_cursor_icon(cursor_for(direction));
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        return true;
    }
    false
}

/// 포인터가 창 가장자리 어디에 있는지.
fn resize_direction(screen: Rect, pos: egui::Pos2, border: f32) -> Option<ResizeDirection> {
    if !screen.contains(pos) {
        return None;
    }
    // 모서리는 조금 넓게 잡는다.
    let corner = border * 2.0;
    let left = pos.x <= screen.min.x + border;
    let right = pos.x >= screen.max.x - border;
    let top = pos.y <= screen.min.y + border;
    let bottom = pos.y >= screen.max.y - border;
    let near_left = pos.x <= screen.min.x + corner;
    let near_right = pos.x >= screen.max.x - corner;
    let near_top = pos.y <= screen.min.y + corner;
    let near_bottom = pos.y >= screen.max.y - corner;
    Some(match () {
        _ if (top && near_left) || (left && near_top) => ResizeDirection::NorthWest,
        _ if (top && near_right) || (right && near_top) => ResizeDirection::NorthEast,
        _ if (bottom && near_left) || (left && near_bottom) => ResizeDirection::SouthWest,
        _ if (bottom && near_right) || (right && near_bottom) => ResizeDirection::SouthEast,
        _ if top => ResizeDirection::North,
        _ if bottom => ResizeDirection::South,
        _ if left => ResizeDirection::West,
        _ if right => ResizeDirection::East,
        _ => return None,
    })
}

fn cursor_for(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_map_to_resize_directions() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let dir = |x, y| resize_direction(screen, pos2(x, y), 6.0);
        assert_eq!(dir(400.0, 300.0), None);
        assert_eq!(dir(400.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(dir(400.0, 598.0), Some(ResizeDirection::South));
        assert_eq!(dir(2.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(dir(798.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(dir(2.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(10.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(dir(798.0, 590.0), Some(ResizeDirection::SouthEast));
        assert_eq!(dir(900.0, 300.0), None);
    }
}
