//! 하위 메뉴 항목 (C# 판 `MenuItem` 대응).
//!
//! - 모든 항목에 액세스 키를 붙인다: "설정..." + 'S' → "설정(S)...". 메뉴가 열려 있을 때 그 글자를 누르면
//!   가장 안쪽에 열린 메뉴의 항목이 실행된다 (하위 메뉴 항목이면 하위 메뉴를 연다). macOS 는 표시 · 처리하지 않는다.
//! - 단축키(전역 키)는 항목 오른쪽에 흐리게 표시한다.
//! - Windows 메뉴처럼 모든 항목 왼쪽에 표시 칸(체크 · 점)을 두어 글자 줄을 맞춘다.
//! - egui 기본 메뉴 스타일은 항목 좌우 여백이 2px 이므로 Windows 메뉴 정도로 넓힌다.

use egui::containers::menu::{MenuState, SubMenu};
use egui::{Button, Color32, Image, Key, RichText, Ui, vec2};

use crate::icons::{Icon, Icons};

/// 메뉴 항목 좌우 여백 (egui 기본 2px → Windows 11 메뉴 정도).
pub const ITEM_PADDING: egui::Vec2 = vec2(14.0, 5.0);
/// 왼쪽 표시 칸(체크 · 점) 크기.
const MARK_SIZE: f32 = 16.0;

/// 메뉴 항목 도우미. 메뉴가 열려 있을 때 누른 액세스 키(한 프레임만 유효)와 표시 칸 아이콘을 가진다.
#[derive(Default)]
pub struct MenuKeys {
    pending: Option<char>,
    disabled: bool,
    marks: Icons,
}

impl MenuKeys {
    pub fn new(is_mac: bool) -> Self {
        Self {
            pending: None,
            disabled: is_mac,
            marks: Icons::default(),
        }
    }

    /// 메뉴가 열려 있을 때 수식키 없이 누른 키. 액세스 키로 쓰면 true (메인 창 단축키로 보내지 않는다).
    pub fn press(&mut self, key: Key) -> bool {
        if self.disabled {
            return false;
        }
        match access_char(key) {
            Some(c) => {
                self.pending = Some(c);
                true
            }
            None => false,
        }
    }

    /// 액세스 키로 쓰는 키인지 (누름 · 뗌 모두 메인 창 단축키로 보내지 않는다).
    pub fn is_access_key(&self, key: Key) -> bool {
        !self.disabled && access_char(key).is_some()
    }

    /// 새 입력을 받기 전: 지난 프레임에 맞는 항목이 없던 키는 버린다.
    pub fn begin_frame(&mut self) {
        self.pending = None;
    }

    /// 액세스 키가 눌렸으면 true (메뉴를 닫지 않는다. 슬라이더처럼 포커스만 옮기는 항목용).
    pub fn focus_key(&mut self, ui: &Ui, key: char) -> bool {
        self.take(ui, key)
    }

    /// 이름에 액세스 키를 붙인다. 끝의 "..." 은 뒤로 보낸다.
    pub fn label(&self, label: &str, key: char) -> String {
        if self.disabled {
            return label.to_owned();
        }
        match label.strip_suffix("...") {
            Some(base) => format!("{base}({key})..."),
            None => format!("{label}({key})"),
        }
    }

    /// 이 항목의 액세스 키가 눌렸는지. 이 메뉴 안에 하위 메뉴가 열려 있으면 그쪽이 받는다.
    fn take(&mut self, ui: &Ui, key: char) -> bool {
        if self.pending != Some(key) {
            return false;
        }
        let deepest = MenuState::from_ui(ui, |state, _| state.open_item.is_none());
        if deepest {
            self.pending = None;
        }
        deepest
    }

    /// 왼쪽 표시 칸. 표시가 없으면 같은 크기의 빈 칸.
    fn mark(&mut self, ui: &Ui, icon: Option<Icon>, enabled: bool) -> Image<'static> {
        let tint = match icon {
            None => Color32::TRANSPARENT,
            Some(_) if enabled => ui.visuals().strong_text_color(),
            Some(_) => ui.visuals().weak_text_color(),
        };
        self.marks
            .image(ui.ctx(), icon.unwrap_or(Icon::Check), MARK_SIZE, tint)
    }

    fn button(
        &mut self,
        ui: &mut Ui,
        enabled: bool,
        mark: Option<Icon>,
        label: &str,
        key: char,
        shortcut: &str,
    ) -> bool {
        let mark = self.mark(ui, mark, enabled);
        let text = self.label(label, key);
        let clicked = ui
            .add_enabled(enabled, Button::new((mark, text)).shortcut_text(shortcut))
            .clicked();
        clicked || self.activate(ui, enabled, key)
    }

    // ------------------------------------------------------------------
    // 항목

    /// 일반 항목. 눌리면 true.
    pub fn item(&mut self, ui: &mut Ui, label: &str, key: char, shortcut: &str) -> bool {
        self.button(ui, true, None, label, key, shortcut)
    }

    pub fn item_enabled(
        &mut self,
        ui: &mut Ui,
        enabled: bool,
        label: &str,
        key: char,
        shortcut: &str,
    ) -> bool {
        self.button(ui, enabled, None, label, key, shortcut)
    }

    /// 고른 상태에 체크 표시가 붙는 항목 (표시 방식 · 필터 · 전체 화면 등). 눌리면 true.
    pub fn selectable(
        &mut self,
        ui: &mut Ui,
        selected: bool,
        label: &str,
        key: char,
        shortcut: &str,
    ) -> bool {
        self.selectable_enabled(ui, true, selected, label, key, shortcut)
    }

    pub fn selectable_enabled(
        &mut self,
        ui: &mut Ui,
        enabled: bool,
        selected: bool,
        label: &str,
        key: char,
        shortcut: &str,
    ) -> bool {
        let mark = selected.then_some(Icon::Check);
        self.button(ui, enabled, mark, label, key, shortcut)
    }

    /// 켜고 끄는 항목. 바뀌면 true.
    pub fn check(
        &mut self,
        ui: &mut Ui,
        value: &mut bool,
        label: &str,
        key: char,
        shortcut: &str,
    ) -> bool {
        let changed = self.selectable(ui, *value, label, key, shortcut);
        if changed {
            *value = !*value;
        }
        changed
    }

    /// 여럿 가운데 하나를 고르는 항목 (점 표시). 눌리면 true.
    pub fn radio(&mut self, ui: &mut Ui, selected: bool, label: &str, key: char) -> bool {
        let mark = selected.then_some(Icon::RadioDot);
        self.button(ui, true, mark, label, key, "")
    }

    /// 하위 메뉴 이름 (빈 표시 칸 + 이름). 액세스 키가 눌렸으면 바로 다음에 그릴
    /// `ui.menu_button` 의 하위 메뉴를 연다.
    pub fn submenu(&mut self, ui: &Ui, label: &str, key: char) -> (Image<'static>, String) {
        if self.take(ui, key) {
            // SubMenuButton 이 만들 버튼의 id 로 하위 메뉴를 열어 둔다.
            let submenu = SubMenu::id_from_widget_id(ui.next_auto_id());
            MenuState::mark_shown(ui.ctx(), submenu);
            MenuState::from_ui(ui, |state, _| state.open_item = Some(submenu));
            ui.ctx().request_repaint();
        }
        (self.mark(ui, None, true), self.label(label, key))
    }

    /// 액세스 키로 항목을 실행하면 메뉴를 닫는다 (마우스로 누를 때와 같게).
    fn activate(&mut self, ui: &Ui, enabled: bool, key: char) -> bool {
        if enabled && self.take(ui, key) {
            ui.close();
            return true;
        }
        false
    }
}

/// 메뉴 본문 공통 설정: 최소 폭 · 항목 좌우 여백.
pub fn body(ui: &mut Ui, min_width: f32) {
    if min_width > 0.0 {
        ui.set_min_width(min_width);
    }
    ui.spacing_mut().button_padding = ITEM_PADDING;
}

/// 항목 글자와 같은 위치에서 시작하도록 가로 줄 앞에 여백을 둔다 (설명 · 슬라이더 줄).
pub fn indent(ui: &mut Ui) {
    // 버튼 글자 위치 = 좌우 여백 + 표시 칸 + 아이콘 간격. 줄 맨 앞의 add_space 뒤에는 item_spacing 이 붙지 않는다.
    ui.add_space(ITEM_PADDING.x + MARK_SIZE + ui.spacing().icon_spacing);
}

/// 메뉴 안의 설명 줄.
pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.horizontal(|ui| {
        indent(ui);
        ui.label(RichText::new(text.into()).weak());
    });
}

/// 액세스 키로 쓰는 글자 (A–Z). 숫자는 메뉴가 열려 있어도 표시 방식 단축키(0 · 7 · 8 · 9)로 쓴다.
fn access_char(key: Key) -> Option<char> {
    let name = key.name();
    let mut chars = name.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_alphabetic()).then(|| c.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_keys_are_added_before_the_ellipsis() {
        let keys = MenuKeys::new(false);
        assert_eq!(keys.label("설정...", 'S'), "설정(S)...");
        assert_eq!(keys.label("종료", 'X'), "종료(X)");
        assert_eq!(MenuKeys::new(true).label("종료", 'X'), "종료");
    }

    #[test]
    fn only_letters_are_access_keys() {
        let mut keys = MenuKeys::new(false);
        assert!(keys.press(Key::S));
        assert_eq!(keys.pending, Some('S'));
        assert!(!keys.press(Key::Num7));
        assert!(!keys.press(Key::Space));
        assert!(!keys.press(Key::F1));
        assert!(!MenuKeys::new(true).press(Key::S));
    }
}
