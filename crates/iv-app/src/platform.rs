//! 운영체제별 처리: 글꼴, 창 아이콘, 창이 있는 모니터의 색 정보.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontTweak};
use iv_color::DisplayColorInfo;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

static NANUM_REGULAR: &[u8] = include_bytes!("../assets/fonts/NanumGothic-Regular.ttf");
static NANUM_BOLD: &[u8] = include_bytes!("../assets/fonts/NanumGothic-Bold.ttf");
pub static ICON_PNG: &[u8] = include_bytes!("../assets/ImageViewer.png");

/// 굵은 글꼴 계열 이름.
pub const BOLD: &str = "bold";

/// 나눔고딕은 한글 · 대문자가 글꼴 줄 상자(ascent 0.844, descent 0.156)의 가운데보다 조금 위에 놓여
/// 버튼 · 메뉴 글자가 위로 치우쳐 보인다. 글자만 살짝 내린다 (줄 배치는 그대로).
fn nanum_tweak() -> FontTweak {
    FontTweak {
        y_offset_factor: 0.06,
        ..Default::default()
    }
}

/// 나눔고딕을 기본 글꼴로 쓴다 (기호 · 그림 문자는 egui 기본 글꼴로 대신 그린다).
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "nanum".into(),
        Arc::new(FontData::from_static(NANUM_REGULAR).tweak(nanum_tweak())),
    );
    fonts.font_data.insert(
        "nanum-bold".into(),
        Arc::new(FontData::from_static(NANUM_BOLD).tweak(nanum_tweak())),
    );
    let fallback: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "nanum".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("nanum".into());
    let mut bold = vec!["nanum-bold".to_owned()];
    bold.extend(fallback);
    fonts.families.insert(FontFamily::Name(BOLD.into()), bold);
    ctx.set_fonts(fonts);
}

pub fn icon() -> Option<egui::IconData> {
    let image = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

/// 창 핸들 (Windows HWND). 다른 운영체제는 None.
pub fn window_id(window: &dyn HasWindowHandle) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// 창이 있는 모니터의 색 정보. Windows 만 읽는다 (macOS · Linux 는 sRGB 로 본다).
pub fn read_display_color(window: Option<isize>) -> DisplayColorInfo {
    match window {
        Some(hwnd) => iv_color::display::read_for_window(hwnd),
        None => DisplayColorInfo::unknown(),
    }
}

pub fn is_mac() -> bool {
    cfg!(target_os = "macos")
}
