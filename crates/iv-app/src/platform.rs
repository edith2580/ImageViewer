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
/// `text` (언어 파일 문구 · 언어 이름) 에 두 글꼴 모두 없는 글자가 있으면
/// 그 글자를 가진 시스템 글꼴을 찾아 대체 글꼴로 더한다 (일본어 · 중국어 · 태국어 등 제3자 언어 파일용).
pub fn install_fonts(ctx: &egui::Context, text: &str) {
    let mut fonts = FontDefinitions::default();
    let missing = missing_chars(&fonts, text);
    fonts.font_data.insert(
        "nanum".into(),
        Arc::new(FontData::from_static(NANUM_REGULAR).tweak(nanum_tweak())),
    );
    fonts.font_data.insert(
        "nanum-bold".into(),
        Arc::new(FontData::from_static(NANUM_BOLD).tweak(nanum_tweak())),
    );
    let mut fallback: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let system = if missing.is_empty() {
        Vec::new()
    } else {
        system_fallback_fonts(missing)
    };
    for (i, (name, data)) in system.into_iter().enumerate() {
        let key = format!("system-{i}");
        log::info!("대체 글꼴: {name}");
        fonts.font_data.insert(key.clone(), Arc::new(data));
        fallback.push(key.clone());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(key.clone());
        }
    }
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

/// 글꼴에 `ch` 글자가 있는지.
fn has_char(data: &[u8], index: u32, ch: char) -> bool {
    use skrifa::MetadataProvider;
    skrifa::FontRef::from_index(data, index).is_ok_and(|font| font.charmap().map(ch).is_some())
}

/// 나눔고딕과 egui 기본 글꼴 어디에도 없는 글자 (공백 · 제어 문자 제외).
fn missing_chars(defaults: &FontDefinitions, text: &str) -> Vec<char> {
    let mut chars: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    chars.sort_unstable();
    chars.dedup();
    let builtin: Vec<(&[u8], u32)> = [(NANUM_REGULAR, 0)]
        .into_iter()
        .chain(
            defaults
                .font_data
                .values()
                .map(|d| ((*d.font).as_ref(), d.index)),
        )
        .collect();
    chars.retain(|&c| {
        !builtin
            .iter()
            .any(|&(data, index)| has_char(data, index, c))
    });
    chars
}

/// 시스템 글꼴 가운데 `missing` 글자를 가진 것들 (먼저 찾은 글꼴이 우선).
fn system_fallback_fonts(mut missing: Vec<char>) -> Vec<(String, FontData)> {
    let mut found = Vec::new();
    for path in system_font_candidates() {
        if missing.is_empty() {
            break;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let before = missing.len();
        missing.retain(|&c| !has_char(&bytes, 0, c));
        if missing.len() < before {
            found.push((path.display().to_string(), FontData::from_owned(bytes)));
        }
    }
    if !missing.is_empty() {
        let sample: String = missing.iter().take(20).collect();
        log::warn!("그릴 글꼴이 없는 글자 {}개: {sample}", missing.len());
    }
    found
}

/// 대체 글꼴 후보: 널리 쓰는 다국어 글꼴을 먼저, 그다음 시스템 글꼴 폴더의 나머지.
fn system_font_candidates() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    let (dirs, preferred): (Vec<PathBuf>, &[&str]) = if cfg!(windows) {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let mut dirs = vec![PathBuf::from(windir).join("Fonts")];
        if let Some(local) = dirs::data_local_dir() {
            dirs.push(local.join("Microsoft").join("Windows").join("Fonts"));
        }
        (
            dirs,
            &[
                "segoeui.ttf",
                "YuGothM.ttc",
                "meiryo.ttc",
                "msyh.ttc",
                "msjh.ttc",
                "LeelawUI.ttf",
                "Nirmala.ttc",
                "Nirmala.ttf",
                "seguisym.ttf",
                "ebrima.ttf",
            ],
        )
    } else if cfg!(target_os = "macos") {
        (
            vec![
                PathBuf::from("/System/Library/Fonts"),
                PathBuf::from("/System/Library/Fonts/Supplemental"),
                PathBuf::from("/Library/Fonts"),
            ],
            &[
                "Helvetica.ttc",
                "ヒラギノ角ゴシック W3.ttc",
                "Hiragino Sans GB.ttc",
                "PingFang.ttc",
                "Arial Unicode.ttf",
                "Thonburi.ttc",
            ],
        )
    } else {
        let mut dirs = vec![
            PathBuf::from("/usr/share/fonts"),
            PathBuf::from("/usr/local/share/fonts"),
        ];
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".local/share/fonts"));
            dirs.push(home.join(".fonts"));
        }
        (
            dirs,
            &[
                "NotoSans-Regular.ttf",
                "NotoSansCJK-Regular.ttc",
                "NotoSansCJKjp-Regular.otf",
                "NotoSansCJKsc-Regular.otf",
                "DejaVuSans.ttf",
                "DroidSansFallbackFull.ttf",
                "NotoSansThai-Regular.ttf",
            ],
        )
    };
    let mut files = Vec::new();
    for dir in &dirs {
        collect_font_files(dir, 3, &mut files);
    }
    let rank = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        preferred
            .iter()
            .position(|w| w.eq_ignore_ascii_case(name))
            .unwrap_or(preferred.len())
    };
    files.sort_by_key(|p| rank(p));
    files
}

fn collect_font_files(dir: &std::path::Path, depth: u32, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_font_files(&path, depth - 1, out);
            }
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            ["ttf", "ttc", "otf"]
                .iter()
                .any(|x| x.eq_ignore_ascii_case(e))
        }) {
            out.push(path);
        }
    }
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
