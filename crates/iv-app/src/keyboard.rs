//! 단축키 (C# `KeyboardHelper`, `KeyUpActionGate`).
//!
//! 키는 가능하면 물리 키(자판 위치)로 판별한다. 한글 IME 가 켜져 있어도 단축키가 동작하게 하려는 것이다.

use egui::{Key, Modifiers};

/// 메인 창 단축키 동작.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutAction {
    ToggleFullScreen,
    Exit,
    Minimize,
    ToggleMenus,
    Previous,
    Next,
    PreviousPage,
    NextPage,
    PreviousSource,
    NextSource,
    RotateClockwise,
    RotateCounterClockwise,
    FlipHorizontal,
    FlipVertical,
    ToggleInfoPanel,
    ToggleComicMode,
    ToggleComicDirection,
    ToggleComicBlankPage,
    First,
    Last,
    OpenImageList,
    ModeOriginal,
    ModeFitWidth,
    ModeFitHeight,
    ModeFill,
    FilterNone,
    FilterSmooth,
    FilterSmoothSharpen,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleSlideShow,
    DeleteFile,
    OpenSettings,
}

/// 모달 대화 상자를 여는 단축키. KeyDown 에서 예약하고 KeyUp 에서 실행한다.
///
/// Wayland 에서 KeyDown 도중 모달 대화 상자로 부모 창이 비활성화되면 키 반복이 멈추지 않아
/// 창이 무한히 열렸다 닫히는 문제(C# v1.1.10 수정)를 피한다. 네이티브 파일 · 확인 대화 상자에도 같은 규칙을 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredDialogAction {
    OpenImageList,
    DeleteFile,
    OpenSettings,
    OpenFile,
    OpenFolder,
}

/// 상단 메뉴 (Alt + 문자).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopMenu {
    File,
    View,
    Filter,
    SlideShow,
    Settings,
}

/// 수식키 조합을 C# `KeyModifiers` 처럼 다룬다. Windows · Linux 의 `command` 는 Ctrl 이므로 쓰지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// macOS Command.
    pub meta: bool,
}

impl Mods {
    #[cfg(test)]
    pub const NONE: Self = Self {
        ctrl: false,
        shift: false,
        alt: false,
        meta: false,
    };

    pub fn from_egui(m: Modifiers) -> Self {
        Self {
            ctrl: m.ctrl,
            shift: m.shift,
            alt: m.alt,
            meta: m.mac_cmd,
        }
    }

    fn only_meta(self) -> bool {
        self.meta && !self.ctrl && !self.alt && !self.shift
    }
}

/// 메인 창 단축키를 판별한다.
pub fn get_action(key: Key, m: Mods) -> Option<ShortcutAction> {
    use ShortcutAction as A;

    if m.alt && key == Key::Enter {
        return Some(A::ToggleFullScreen);
    }
    // macOS 표준 전체 화면 전환 (Ctrl + Cmd + F)
    if m.ctrl && m.meta && !m.alt && !m.shift && key == Key::F {
        return Some(A::ToggleFullScreen);
    }
    // macOS Command 기본 단축키
    if m.only_meta() {
        return match key {
            Key::W | Key::Q => Some(A::Exit),
            Key::M => Some(A::Minimize),
            Key::Comma => Some(A::OpenSettings),
            Key::Backspace => Some(A::DeleteFile),
            Key::Plus | Key::Equals => Some(A::ZoomIn),
            Key::Minus => Some(A::ZoomOut),
            Key::Num0 => Some(A::ResetZoom),
            _ => None,
        };
    }
    // 배율 초기화 (C# 판 Ctrl+0)
    if m.ctrl && !m.alt && !m.shift && !m.meta && key == Key::Num0 {
        return Some(A::ResetZoom);
    }
    // Ctrl/Alt/Meta 조합은 메뉴 · OS 기본 단축키에 양보한다.
    if m.ctrl || m.alt || m.meta {
        return None;
    }

    Some(match key {
        Key::Escape => A::Exit,
        Key::Backtick => A::ToggleMenus,
        Key::ArrowLeft | Key::ArrowUp | Key::Backspace => A::Previous,
        Key::ArrowRight | Key::ArrowDown => A::Next,
        Key::PageUp => A::PreviousPage,
        Key::PageDown => A::NextPage,
        Key::OpenBracket => A::PreviousSource,
        Key::CloseBracket => A::NextSource,
        Key::R => A::RotateClockwise,
        Key::L => A::RotateCounterClockwise,
        Key::H => A::FlipHorizontal,
        Key::V => A::FlipVertical,
        Key::Tab => A::ToggleInfoPanel,
        Key::C => A::ToggleComicMode,
        Key::D => A::ToggleComicDirection,
        Key::B => A::ToggleComicBlankPage,
        Key::Home => A::First,
        Key::End => A::Last,
        Key::Enter => A::OpenImageList,
        Key::Num0 => A::ModeOriginal,
        Key::Num7 => A::ModeFitWidth,
        Key::Num8 => A::ModeFitHeight,
        Key::Num9 => A::ModeFill,
        Key::U => A::FilterNone,
        Key::I => A::FilterSmooth,
        Key::S => A::FilterSmoothSharpen,
        Key::Plus | Key::Equals => A::ZoomIn,
        Key::Minus => A::ZoomOut,
        Key::Space => A::ToggleSlideShow,
        Key::Delete => A::DeleteFile,
        _ => return None,
    })
}

/// 모달 대화 상자를 여는 단축키인지 판별한다 (KeyDown 에서 예약, KeyUp 에서 실행).
pub fn get_deferred_action(key: Key, m: Mods) -> Option<DeferredDialogAction> {
    if key == Key::O && !m.alt {
        let primary = m.ctrl != m.meta; // Ctrl 또는 Cmd 하나만
        if primary && !m.shift {
            return Some(DeferredDialogAction::OpenFile);
        }
        if primary && m.shift {
            return Some(DeferredDialogAction::OpenFolder);
        }
    }
    match get_action(key, m)? {
        ShortcutAction::OpenImageList => Some(DeferredDialogAction::OpenImageList),
        ShortcutAction::DeleteFile => Some(DeferredDialogAction::DeleteFile),
        ShortcutAction::OpenSettings => Some(DeferredDialogAction::OpenSettings),
        _ => None,
    }
}

/// 대화 상자를 닫는 키 (Esc, macOS Cmd+W).
pub fn is_close_dialog_key(key: Key, m: Mods, is_mac: bool) -> bool {
    key == Key::Escape || (is_mac && m.only_meta() && key == Key::W)
}

/// 메뉴가 열려 있을 때 메뉴가 직접 쓰는 키 (닫기 · 항목 이동 · 고르기). 나머지 단축키는 메인 창이 실행한다.
pub fn is_menu_navigation_key(key: Key) -> bool {
    matches!(
        key,
        Key::Escape
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Tab
            | Key::Enter
            | Key::Space
    )
}

/// 상단 메뉴를 여는 단축키 (Alt + F/V/T/S/O).
pub fn get_top_menu(key: Key, m: Mods) -> Option<TopMenu> {
    if !m.alt || m.ctrl || m.meta || m.shift {
        return None;
    }
    match key {
        Key::F => Some(TopMenu::File),
        Key::V => Some(TopMenu::View),
        Key::T => Some(TopMenu::Filter),
        Key::S => Some(TopMenu::SlideShow),
        Key::O => Some(TopMenu::Settings),
        _ => None,
    }
}

/// KeyDown 에서 예약한 동작을 같은 키의 KeyUp 에서 한 번만 실행하게 한다 (C# `KeyUpActionGate`).
/// egui 는 수식키 자체를 키 이벤트로 보내지 않으므로, 다른 키가 눌리면 예약을 취소하기만 하면 된다.
#[derive(Debug)]
pub struct KeyUpActionGate<T: Copy> {
    pending: Option<(Key, T)>,
}

impl<T: Copy> Default for KeyUpActionGate<T> {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl<T: Copy> KeyUpActionGate<T> {
    #[cfg(test)]
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn arm(&mut self, key: Key, action: T) {
        self.pending = Some((key, action));
    }

    /// 예약한 키가 아닌 다른 키가 눌리면 예약을 취소한다.
    pub fn cancel_if_other_key(&mut self, key: Key) {
        if matches!(self.pending, Some((k, _)) if k != key) {
            self.pending = None;
        }
    }

    /// 예약한 키가 떼어졌으면 동작을 꺼낸다.
    pub fn try_consume(&mut self, key: Key) -> Option<T> {
        match self.pending {
            Some((k, action)) if k == key => {
                self.pending = None;
                Some(action)
            }
            _ => None,
        }
    }

    pub fn reset(&mut self) {
        self.pending = None;
    }
}

/// 단축키 안내 창의 한 묶음 (C# `ShortcutsWindow.BuildGroups` 대응). README 의 단축키 표도 이 내용과 같게 둔다.
pub struct ShortcutGroup {
    pub title: &'static str,
    pub items: Vec<(&'static str, &'static str)>,
}

/// 단축키 안내 창 위에 적는 기준 플랫폼.
pub fn shortcut_platform_notice(is_mac: bool) -> &'static str {
    if is_mac {
        "macOS 단축키 기준"
    } else if cfg!(target_os = "linux") {
        "Linux 단축키 기준"
    } else {
        "Windows 단축키 기준"
    }
}

/// 단축키 안내 (도움말 창). 실제로 동작하는 키만 적는다 (`get_action` · `get_deferred_action` · `get_top_menu`).
pub fn shortcut_groups(is_mac: bool) -> Vec<ShortcutGroup> {
    let window = if is_mac {
        vec![
            ("⌃ + ⌘ + F / ⌥ + Enter", "전체 화면 전환"),
            (
                "⌘ + W / ⌘ + Q / Esc",
                "프로그램 종료 (대화 상자에서는 닫기)",
            ),
            ("⌘ + M", "창 최소화"),
            ("⌘ + ,", "설정 열기"),
            ("백틱 (Esc 아래 키)", "상단 · 하단 바 고정(Pin) 일괄 전환"),
            (
                "⌥ + F / V / T / S / O",
                "상단 메뉴 열기 (파일 · 보기 · 필터 · 슬라이드쇼 · 설정)",
            ),
            ("⌘ + O", "파일 / 압축 파일 열기"),
            ("⌘ + ⇧ + O", "폴더 열기"),
            ("Tab", "이미지 정보(EXIF) 패널"),
            ("Return", "이미지 목록"),
            (
                "⌘ + ⌫ / Delete",
                "현재 이미지 파일 삭제 (확인 후 휴지통으로, 압축 파일 안의 이미지 제외)",
            ),
        ]
    } else {
        vec![
            ("Alt + Enter", "전체 화면 전환"),
            ("Esc", "프로그램 종료 (대화 상자에서는 닫기)"),
            ("백틱 (Esc 아래 키)", "상단 · 하단 바 고정(Pin) 일괄 전환"),
            (
                "Alt + F / V / T / S / O",
                "상단 메뉴 열기 (파일 · 보기 · 필터 · 슬라이드쇼 · 설정)",
            ),
            (
                "메뉴에서 괄호 안 글자",
                "그 메뉴 항목 실행 (예: 파일 메뉴의 \"종료(X)\" 는 X)",
            ),
            ("Ctrl + O", "파일 / 압축 파일 열기"),
            ("Ctrl + Shift + O", "폴더 열기"),
            ("Tab", "이미지 정보(EXIF) 패널"),
            ("Enter", "이미지 목록"),
            (
                "Del",
                "현재 이미지 파일 삭제 (확인 후 휴지통으로, 압축 파일 안의 이미지 제외)",
            ),
        ]
    };
    vec![
        ShortcutGroup {
            title: "창 · 일반",
            items: window,
        },
        ShortcutGroup {
            title: "탐색 · 슬라이드쇼",
            items: vec![
                (
                    if is_mac {
                        "← / ↑ / ⌫"
                    } else {
                        "← / ↑ / Backspace"
                    },
                    "이전 이미지",
                ),
                ("→ / ↓", "다음 이미지"),
                ("Home / End", "처음 / 마지막 이미지"),
                ("[ / ]", "이전 / 다음 폴더 또는 압축 파일"),
                (
                    "PgUp / PgDn",
                    "이전 / 다음 페이지 (다중 페이지 TIFF, 그 밖에는 이미지)",
                ),
                ("Space", "슬라이드쇼 재생 / 일시정지"),
            ],
        },
        ShortcutGroup {
            title: "보기 · 배율 · 필터",
            items: vec![
                ("0", "원본 크기"),
                ("7", "너비 맞춤"),
                ("8", "높이 맞춤"),
                ("9", "화면 맞춤"),
                (if is_mac { "⌘ + + / + / =" } else { "+ / =" }, "확대"),
                (if is_mac { "⌘ + - / -" } else { "-" }, "축소"),
                (if is_mac { "⌘ + 0" } else { "Ctrl + 0" }, "배율 초기화"),
                ("R / L", "시계 / 반시계 방향 90° 회전"),
                ("H / V", "좌우 / 상하 반전"),
                ("U", "필터 없음"),
                ("I", "부드럽게"),
                ("S", "부드럽게 + 선명하게"),
            ],
        },
        ShortcutGroup {
            title: "코믹 뷰어 (2페이지 보기)",
            items: vec![
                ("C", "코믹 뷰어 (2페이지 보기) 전환"),
                ("D", "페이지 방향 전환 (좌→우 [1p,2p] / 우→좌 [2p,1p])"),
                ("B", "현재 2페이지 사이에 빈 페이지 삽입 / 제거"),
            ],
        },
        ShortcutGroup {
            title: "마우스",
            items: vec![
                ("휠 위 / 아래", "이전 / 다음 이미지 (설정 변경 가능)"),
                (
                    if is_mac { "⌘ + 휠" } else { "Ctrl + 휠" },
                    "확대 / 축소 (휠 설정과 반대 동작)",
                ),
                (
                    if is_mac { "⇧ + 휠" } else { "Shift + 휠" },
                    "이미지 상하 이동",
                ),
                ("드래그", "창 이동 (전체 화면에서는 이미지 이동)"),
                ("가운데 버튼 드래그", "이미지 이동"),
                ("더블클릭", "최대화 / 복원"),
                ("뒤로 / 앞으로 버튼", "이전 / 다음 이미지"),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_zero_resets_zoom() {
        assert_eq!(get_action(Key::Num0, CTRL), Some(ShortcutAction::ResetZoom));
        assert_eq!(get_action(Key::Num0, META), Some(ShortcutAction::ResetZoom));
        assert_eq!(
            get_action(Key::Num0, Mods::NONE),
            Some(ShortcutAction::ModeOriginal)
        );
    }

    #[test]
    fn shortcut_guide_has_the_same_groups_on_every_platform() {
        let titles = |mac| {
            shortcut_groups(mac)
                .iter()
                .map(|g| g.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(true), titles(false));
        for mac in [true, false] {
            for group in shortcut_groups(mac) {
                assert!(!group.items.is_empty(), "{}", group.title);
            }
        }
    }

    const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    const META: Mods = Mods {
        meta: true,
        ..Mods::NONE
    };

    #[test]
    fn plain_keys() {
        assert_eq!(
            get_action(Key::ArrowLeft, Mods::NONE),
            Some(ShortcutAction::Previous)
        );
        assert_eq!(
            get_action(Key::Backspace, Mods::NONE),
            Some(ShortcutAction::Previous)
        );
        assert_eq!(
            get_action(Key::Num9, Mods::NONE),
            Some(ShortcutAction::ModeFill)
        );
        assert_eq!(
            get_action(Key::Equals, Mods::NONE),
            Some(ShortcutAction::ZoomIn)
        );
        let shift = Mods {
            shift: true,
            ..Mods::NONE
        };
        assert_eq!(get_action(Key::Plus, shift), Some(ShortcutAction::ZoomIn));
        assert_eq!(
            get_action(Key::Escape, Mods::NONE),
            Some(ShortcutAction::Exit)
        );
        assert_eq!(get_action(Key::Q, Mods::NONE), None);
    }

    #[test]
    fn open_menus_keep_only_navigation_keys() {
        assert!(is_menu_navigation_key(Key::Escape));
        assert!(is_menu_navigation_key(Key::ArrowDown));
        assert!(is_menu_navigation_key(Key::Enter));
        // 메뉴가 열려 있어도 실행되어야 하는 단축키
        assert!(!is_menu_navigation_key(Key::O));
        assert!(!is_menu_navigation_key(Key::R));
        assert!(!is_menu_navigation_key(Key::Delete));
    }

    #[test]
    fn modifier_combinations_yield_to_menus() {
        assert_eq!(get_action(Key::ArrowLeft, CTRL), None);
        assert_eq!(get_action(Key::R, CTRL), None);
        let alt = Mods {
            alt: true,
            ..Mods::NONE
        };
        assert_eq!(
            get_action(Key::Enter, alt),
            Some(ShortcutAction::ToggleFullScreen)
        );
        assert_eq!(get_action(Key::F, alt), None);
        assert_eq!(get_top_menu(Key::F, alt), Some(TopMenu::File));
        assert_eq!(get_top_menu(Key::F, Mods::NONE), None);
    }

    #[test]
    fn mac_command_shortcuts() {
        assert_eq!(get_action(Key::W, META), Some(ShortcutAction::Exit));
        assert_eq!(
            get_action(Key::Comma, META),
            Some(ShortcutAction::OpenSettings)
        );
        assert_eq!(
            get_action(Key::Backspace, META),
            Some(ShortcutAction::DeleteFile)
        );
        let ctrl_meta = Mods {
            ctrl: true,
            meta: true,
            ..Mods::NONE
        };
        assert_eq!(
            get_action(Key::F, ctrl_meta),
            Some(ShortcutAction::ToggleFullScreen)
        );
        assert!(is_close_dialog_key(Key::W, META, true));
        assert!(!is_close_dialog_key(Key::W, META, false));
        assert!(is_close_dialog_key(Key::Escape, Mods::NONE, false));
    }

    #[test]
    fn deferred_dialog_actions() {
        use DeferredDialogAction as D;
        assert_eq!(get_deferred_action(Key::O, CTRL), Some(D::OpenFile));
        assert_eq!(get_deferred_action(Key::O, META), Some(D::OpenFile));
        let ctrl_shift = Mods {
            shift: true,
            ..CTRL
        };
        assert_eq!(get_deferred_action(Key::O, ctrl_shift), Some(D::OpenFolder));
        assert_eq!(
            get_deferred_action(Key::Enter, Mods::NONE),
            Some(D::OpenImageList)
        );
        assert_eq!(
            get_deferred_action(Key::Delete, Mods::NONE),
            Some(D::DeleteFile)
        );
        assert_eq!(get_deferred_action(Key::Comma, META), Some(D::OpenSettings));
        assert_eq!(get_deferred_action(Key::O, Mods::NONE), None);
        assert_eq!(get_deferred_action(Key::ArrowRight, Mods::NONE), None);
    }

    #[test]
    fn key_up_gate_runs_once_on_matching_key_up() {
        let mut gate = KeyUpActionGate::default();
        gate.arm(Key::Enter, DeferredDialogAction::OpenImageList);
        assert!(gate.has_pending());
        // 키 반복(같은 키 KeyDown)은 예약을 유지한다
        gate.cancel_if_other_key(Key::Enter);
        assert_eq!(gate.try_consume(Key::Space), None);
        assert_eq!(
            gate.try_consume(Key::Enter),
            Some(DeferredDialogAction::OpenImageList)
        );
        // 두 번째 KeyUp 은 아무것도 하지 않는다
        assert_eq!(gate.try_consume(Key::Enter), None);
    }

    #[test]
    fn key_up_gate_cancels_on_other_key() {
        let mut gate = KeyUpActionGate::default();
        gate.arm(Key::Delete, DeferredDialogAction::DeleteFile);
        gate.cancel_if_other_key(Key::ArrowRight);
        assert!(!gate.has_pending());
        assert_eq!(gate.try_consume(Key::Delete), None);

        gate.arm(Key::O, DeferredDialogAction::OpenFile);
        gate.reset();
        assert_eq!(gate.try_consume(Key::O), None);
    }
}
