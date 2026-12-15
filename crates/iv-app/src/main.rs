//! ImageViewer (Rust 판) 프로그램.
//!
//! 사용법: `imageviewer [경로]` — 경로는 폴더, 압축 파일(ZIP · 7z · RAR · TAR) 또는 이미지 파일.
//! 설치 · 제거 프로그램은 `--register-shell` / `--unregister-shell` 로 탐색기 메뉴를 등록 · 제거한다 (창 없이 끝남).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adjacent;
mod app;
mod dialogs;
mod icons;
mod info;
mod keyboard;
mod macos_open;
mod menu;
mod message_box;
mod platform;
mod playback;
mod texture;
mod titlebar;
mod transition;
mod update;
mod viewer;
mod watch;
mod wheel;

use iv_core::t;
use std::path::PathBuf;

use iv_core::cmdline::{self, CommandLineOptions};
use iv_core::settings::SettingsStore;
use iv_shell::ShellIntegration;

/// 설치 · 제거 프로그램이 부르는 등록/해제 모드. 성공하면 0.
fn run_shell_command(options: &CommandLineOptions) -> i32 {
    let shell = ShellIntegration::new(platform::ICON_PNG);
    let result = (|| {
        if options.unregister_shell {
            // 제거 프로그램이 실행한다: 탐색기 메뉴와 기본 앱 등록을 함께 지운다.
            shell.unregister()?;
            shell.unregister_default_app()?;
        }
        if options.register_shell {
            shell.register()?;
        }
        std::io::Result::Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(e) => {
            log::error!("셸 연동 명령 실패: {e}");
            1
        }
    }
}

/// 처리되지 않은 패닉을 로그에 남긴다 (기본 처리기도 그대로 부른다).
fn install_panic_logger() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!(" ({}:{})", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current();
        log::error!(
            "처리되지 않은 패닉 [{}]{location}: {message}",
            thread.name().unwrap_or(t!("app.unnamed_thread"))
        );
        default(info);
    }));
}

fn main() -> eframe::Result {
    iv_core::logging::FileLogger::new(iv_core::paths::log_directory()).install();
    install_panic_logger();

    // 시험용: IMAGEVIEWER_SETTINGS 로 설정 파일 위치를 바꿀 수 있다 (기본은 C# 판과 같은 파일).
    let mut store = match std::env::var_os("IMAGEVIEWER_SETTINGS") {
        Some(path) if !path.is_empty() => SettingsStore::new(PathBuf::from(path)),
        _ => SettingsStore::at_default_location(),
    };
    store.load();
    // 화면 문구(명령줄 오류 포함)를 만들기 전에 언어를 정한다.
    let languages = iv_core::i18n::init(&store.current().language);

    let options = cmdline::parse(std::env::args().skip(1));
    if options.register_shell || options.unregister_shell {
        std::process::exit(run_shell_command(&options));
    }
    log::info!("ImageViewer {} 시작", env!("CARGO_PKG_VERSION"));

    // 이 실행 파일로 등록해 둔 탐색기 메뉴 · 기본 앱 후보가 예전 것이면 새 형식을 추가로 등록한다.
    // 이미 등록에 동의한 경우만 대상이고, 현재 사용자 범위라 관리자 권한이 필요 없다.
    let _ = std::thread::Builder::new()
        .name("refresh-registrations".into())
        .spawn(|| {
            ShellIntegration::new(platform::ICON_PNG).refresh_outdated_registrations();
        });
    // 포터블 업데이트로 남은 이전 실행 파일(.old) 정리
    update::cleanup_leftovers_in_background();

    let CommandLineOptions {
        path: start_path,
        error: start_error,
        ..
    } = options;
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
    macos_open::install();
    let result = eframe::run_native(
        "ImageViewer",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                store,
                languages,
                start_path,
                start_error,
            )))
        }),
    );
    // 업데이트를 적용하려고 창을 닫았으면 (설정 저장 뒤) 설치 프로그램 또는 새 실행 파일을 실행한다.
    update::run_pending();
    result
}
