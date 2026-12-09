//! ImageViewer (Rust 판) 프로그램.
//!
//! 사용법: `imageviewer [경로]` — 경로는 폴더, 압축 파일(ZIP · 7z · RAR · TAR) 또는 이미지 파일.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adjacent;
mod app;
mod dialogs;
mod info;
mod keyboard;
mod platform;
mod playback;
mod texture;
mod titlebar;
mod viewer;
mod wheel;

use std::path::PathBuf;

use iv_core::settings::SettingsStore;

/// 명령행에서 첫 번째 경로 인수를 고른다 (셸 등록 옵션은 아직 지원하지 않는다).
fn parse_path(args: impl Iterator<Item = String>) -> Option<PathBuf> {
    args.filter(|a| !a.trim().is_empty())
        .find(|a| {
            let lower = a.trim().to_lowercase();
            !matches!(
                lower.as_str(),
                "--register-shell" | "/register-shell" | "--unregister-shell" | "/unregister-shell"
            )
        })
        .map(|a| {
            let path = PathBuf::from(a.trim().trim_matches('"'));
            std::path::absolute(&path).unwrap_or(path)
        })
}

fn main() -> eframe::Result {
    let start_path = parse_path(std::env::args().skip(1));
    // 시험용: IMAGEVIEWER_SETTINGS 로 설정 파일 위치를 바꿀 수 있다 (기본은 C# 판과 같은 파일).
    let mut store = match std::env::var_os("IMAGEVIEWER_SETTINGS") {
        Some(path) if !path.is_empty() => SettingsStore::new(PathBuf::from(path)),
        _ => SettingsStore::at_default_location(),
    };
    store.load();
    let window = store.current().window.clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ImageViewer")
        .with_app_id("imageviewer")
        .with_inner_size([window.width as f32, window.height as f32])
        .with_min_inner_size([320.0, 240.0])
        .with_maximized(window.is_maximized)
        .with_drag_and_drop(true)
        // 타이틀바는 직접 그려 상단 메뉴와 함께 보이고 숨긴다 (C# 판과 같음).
        .with_decorations(false)
        .with_resizable(true);
    if let (Some(left), Some(top)) = (window.left, window.top) {
        viewport = viewport.with_position([left as f32, top as f32]);
    }
    if let Some(icon) = platform::icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: window.left.is_none(),
        ..Default::default()
    };
    eframe::run_native(
        "ImageViewer",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, store, start_path)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_first_path_argument() {
        let args = ["--register-shell", "", "a.jpg", "b.jpg"].map(String::from);
        let path = parse_path(args.into_iter()).unwrap();
        assert!(path.ends_with("a.jpg"));
        assert!(parse_path(["/unregister-shell".to_owned()].into_iter()).is_none());
    }
}
