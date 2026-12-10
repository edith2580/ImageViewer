//! 받은 업데이트를 적용한다 (C# `UpdateInstaller`).
//!
//! - 설치 버전: 앱이 종료된 뒤 `setup.exe /S /RELAUNCH=경로` 를 실행한다. 설치 프로그램은 앱이 완전히 끝나기를
//!   기다렸다가 덮어쓰고, 끝나면 앱을 다시 실행한다 (현재 사용자 설치라 관리자 권한 창이 뜨지 않는다).
//! - 포터블: 실행 중인 exe 는 덮어쓸 수 없지만 이름은 바꿀 수 있다.
//!   `ImageViewer.exe` → `ImageViewer.exe.old`, 받은 `ImageViewer.exe.new` → `ImageViewer.exe` 로 바꾼 뒤
//!   새 exe 를 실행하고, 새 exe 가 시작하면서 `.old` 를 지운다. 파일 이름 · 경로가 그대로라
//!   바로 가기와 탐색기 메뉴 등록이 그대로 동작한다.
//!
//! 설치 프로그램 · 레지스트리 키 · 인수는 C# 판과 같다 (두 판이 서로의 설치본을 업데이트할 수 있다).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::{InstallKind, UpdateError};

/// 설치 프로그램이 기록하는 제거 정보 (HKCU).
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ImageViewer";
pub const NEW_SUFFIX: &str = ".new";
pub const OLD_SUFFIX: &str = ".old";

/// 실행 중인 exe.
pub fn current_exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ImageViewer.exe"))
}

/// 지금 실행 중인 ImageViewer 가 어떻게 설치되었는지.
/// Windows 가 아니거나 개발(debug) 빌드이면 자동 설치하지 않는다.
pub fn detect_current() -> InstallKind {
    // 개발 빌드에서만: IMAGEVIEWER_UPDATE_KIND=portable|installed 로 설치 방식을 정해 업데이트 과정을 시험할 수 있다.
    if cfg!(debug_assertions) {
        match std::env::var("IMAGEVIEWER_UPDATE_KIND").as_deref() {
            Ok("portable") => return InstallKind::Portable,
            Ok("installed") => return InstallKind::Installed,
            _ => {}
        }
    }
    if !cfg!(windows) || cfg!(debug_assertions) {
        return InstallKind::Unsupported;
    }
    detect(&current_exe_path(), read_install_location().as_deref())
}

/// `install_location`(설치 프로그램이 기록한 폴더)에 있는 exe 이면 설치 버전, 아니면 포터블.
pub fn detect(exe_path: &Path, install_location: Option<&str>) -> InstallKind {
    let dir = exe_path.parent().unwrap_or(Path::new(""));
    match install_location.map(|l| l.trim().trim_matches('"')) {
        Some(location) if !location.is_empty() && same_directory(dir, Path::new(location)) => {
            InstallKind::Installed
        }
        _ => InstallKind::Portable,
    }
}

fn same_directory(a: &Path, b: &Path) -> bool {
    let normalize = |p: &Path| {
        let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let text = full.to_string_lossy().replace('/', "\\");
        text.trim_end_matches('\\').to_lowercase()
    };
    normalize(a) == normalize(b)
}

#[cfg(windows)]
fn read_install_location() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(UNINSTALL_KEY)
        .ok()?
        .get_value::<String, _>("InstallLocation")
        .ok()
}

#[cfg(not(windows))]
fn read_install_location() -> Option<String> {
    None
}

/// 설치 파일을 내려받을 위치 (`%TEMP%\ImageViewer-update\파일명`).
pub fn installer_download_path(asset_name: &str) -> Result<PathBuf, UpdateError> {
    let dir = std::env::temp_dir().join("ImageViewer-update");
    std::fs::create_dir_all(&dir).map_err(|e| {
        UpdateError(format!(
            "업데이트 파일을 저장할 폴더를 만들지 못했습니다.\n{e}"
        ))
    })?;
    let name = Path::new(asset_name)
        .file_name()
        .map(|n| n.to_owned())
        .unwrap_or_else(|| "ImageViewer-setup.exe".into());
    Ok(dir.join(name))
}

/// 포터블 새 exe 를 받을 위치 (실행 파일 옆 `ImageViewer.exe.new`). 폴더에 쓸 수 없으면 오류.
pub fn portable_download_path(exe_path: &Path) -> Result<PathBuf, UpdateError> {
    let target = with_suffix(exe_path, NEW_SUFFIX);
    let probe = with_suffix(exe_path, ".write-test");
    let writable = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    if !writable {
        let dir = exe_path.parent().unwrap_or(Path::new("")).display();
        return Err(UpdateError(format!(
            "실행 파일이 있는 폴더에 쓸 수 없어 자동으로 업데이트할 수 없습니다.\n{dir}"
        )));
    }
    Ok(target)
}

/// 설치 파일 실행 명령 (앱 종료 뒤 실행한다).
///
/// NSIS 는 `/S` 를 직접 해석하고, `/RELAUNCH=` 값은 다음 ` /` 앞까지 읽는다 (따옴표 없이 넘긴다).
pub fn installer_command(setup_path: &Path, relaunch_path: Option<&Path>) -> Command {
    let args = installer_arguments(relaunch_path);
    let mut command = Command::new(setup_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(args);
    }
    #[cfg(not(windows))]
    command.args(args.split(' '));
    command
}

/// `/S /RELAUNCH[=경로]`. 경로에 `" /"` 나 따옴표가 있으면 경로 없이 다시 실행만 한다.
pub fn installer_arguments(relaunch_path: Option<&Path>) -> String {
    let mut args = String::from("/S /RELAUNCH");
    if let Some(path) = relaunch_path.map(|p| p.to_string_lossy())
        && !path.is_empty()
        && !path.contains(" /")
        && !path.contains('"')
    {
        args.push('=');
        args.push_str(&path);
    }
    args
}

/// 포터블 exe 를 바꿔 끼운다. 실패하면 원래 상태로 되돌리고 오류.
pub fn swap_portable(exe_path: &Path, new_exe_path: &Path) -> Result<(), UpdateError> {
    let old = with_suffix(exe_path, OLD_SUFFIX);
    let step1 = (|| {
        if old.exists() {
            std::fs::remove_file(&old)?;
        }
        std::fs::rename(exe_path, &old)
    })();
    if let Err(e) = step1 {
        log::warn!("실행 파일 이름 바꾸기 실패: {e}");
        return Err(UpdateError(
            "실행 파일을 바꾸지 못했습니다. 같은 ImageViewer 가 여러 개 실행 중이면 모두 닫고 다시 시도해 주세요."
                .into(),
        ));
    }
    if let Err(e) = std::fs::rename(new_exe_path, exe_path) {
        log::warn!("새 실행 파일로 바꾸기 실패: {e}");
        let _ = std::fs::rename(&old, exe_path); // 되돌리기
        return Err(UpdateError("새 실행 파일로 바꾸지 못했습니다.".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(exe_path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

/// 포터블 업데이트 뒤 다시 실행할 명령.
pub fn relaunch_command(exe_path: &Path, path: Option<&Path>) -> Command {
    let mut command = Command::new(exe_path);
    if let Some(path) = path.filter(|p| !p.as_os_str().is_empty()) {
        command.arg(path);
    }
    command
}

/// 포터블 업데이트로 남은 `.old` / 받다 만 `.new` 를 지운다.
/// 이전 프로세스가 아직 끝나는 중일 수 있으므로 몇 초 동안 다시 시도한다 (작업 스레드에서 부른다).
pub fn cleanup_leftovers(exe_path: &Path, attempts: u32) {
    let new = with_suffix(exe_path, NEW_SUFFIX);
    for path in [
        with_suffix(exe_path, OLD_SUFFIX),
        crate::net::part_path(&new),
        new,
    ] {
        for _ in 0..attempts {
            if !path.exists() || std::fs::remove_file(&path).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
