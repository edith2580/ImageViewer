//! Linux(FreeDesktop) 사용자 데스크톱 엔트리 (C# `LinuxDesktopRegistration`).
//!
//! `~/.local/share/applications/ImageViewer.desktop` 을 써서 파일 관리자의 "다른 프로그램으로 열기" 권장 목록과
//! 앱 런처에 표시한다. 파일 내용만 다루므로 어느 OS 에서든 테스트할 수 있다.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::RegistrationState;

pub const DESKTOP_FILE_NAME: &str = "ImageViewer.desktop";
pub const ICON_FILE_NAME: &str = "ImageViewer.png";

pub const MIME_TYPES: &str = concat!(
    "image/jpeg;image/png;image/gif;image/webp;image/bmp;image/tiff;",
    "image/heic;image/heif;image/avif;image/x-icon;image/jxl;image/jp2;",
    "image/x-tga;image/vnd.adobe.photoshop;image/x-portable-pixmap;",
    "image/x-portable-graymap;image/x-portable-bitmap;image/x-portable-anymap;",
    "image/x-dcraw;application/zip;application/vnd.comicbook+zip;",
    "application/x-7z-compressed;application/x-cb7;application/vnd.rar;application/x-rar;",
    "application/x-rar-compressed;application/vnd.comicbook-rar;application/x-cbr;",
    "application/x-tar;application/x-cbt;inode/directory;",
);

/// `$XDG_DATA_HOME`, 없으면 `~/.local/share`.
pub fn data_home() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg);
    }
    dirs_home().join(".local").join("share")
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn desktop_file_path(data_home: &Path) -> PathBuf {
    data_home.join("applications").join(DESKTOP_FILE_NAME)
}

pub fn icon_file_path(data_home: &Path) -> PathBuf {
    data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join(ICON_FILE_NAME)
}

pub fn exec_line(exe: &str) -> String {
    format!(
        "Exec=\"{}\" %F",
        exe.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

pub fn desktop_entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=ImageViewer\n\
         Comment=Cross-platform image viewer for folders and archives (ZIP, 7z, RAR, TAR)\n\
         {}\n\
         Icon=ImageViewer\n\
         Terminal=false\n\
         Categories=Graphics;Viewer;\n\
         MimeType={MIME_TYPES}\n",
        exec_line(exe)
    )
}

/// 이 실행 파일을 가리키지 않으면 미등록, 내용이 지금 버전과 같으면 최신, 다르면 예전 등록.
pub fn state(exe: &str, data_home: &Path) -> io::Result<RegistrationState> {
    let path = desktop_file_path(data_home);
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(RegistrationState::None),
        Err(e) => return Err(e),
    };
    if !content.contains(&exec_line(exe)) {
        return Ok(RegistrationState::None);
    }
    Ok(if content == desktop_entry(exe) {
        RegistrationState::Current
    } else {
        RegistrationState::Outdated
    })
}

pub fn register(exe: &str, data_home: &Path, icon_png: &[u8]) -> io::Result<()> {
    let apps = data_home.join("applications");
    fs::create_dir_all(&apps)?;
    // 아이콘 복사 실패가 데스크톱 엔트리 등록을 막지 않게 한다.
    let icon = icon_file_path(data_home);
    if !icon_png.is_empty()
        && let Some(dir) = icon.parent()
    {
        let _ = fs::create_dir_all(dir).and_then(|()| fs::write(&icon, icon_png));
    }
    fs::write(desktop_file_path(data_home), desktop_entry(exe))?;
    run_tool("update-desktop-database", &[apps.as_os_str()]);
    let hicolor = data_home.join("icons").join("hicolor");
    run_tool(
        "gtk-update-icon-cache",
        &["-f".as_ref(), "-t".as_ref(), hicolor.as_os_str()],
    );
    Ok(())
}

pub fn unregister(data_home: &Path) -> io::Result<()> {
    for path in [desktop_file_path(data_home), icon_file_path(data_home)] {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    run_tool(
        "update-desktop-database",
        &[data_home.join("applications").as_os_str()],
    );
    Ok(())
}

/// 배포판에 도구가 없을 수 있으므로 실패는 무시한다. 3초 넘게 걸리면 기다리지 않는다.
fn run_tool(program: &str, args: &[&std::ffi::OsStr]) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/ImageViewer/ImageViewer";

    #[test]
    fn entry_missing_new_mime_types_is_outdated_until_registered_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert_eq!(state(EXE, home).unwrap(), RegistrationState::None);

        register(EXE, home, b"png").unwrap();
        assert_eq!(state(EXE, home).unwrap(), RegistrationState::Current);
        assert_eq!(fs::read(icon_file_path(home)).unwrap(), b"png");
        assert_eq!(
            state("/other/ImageViewer", home).unwrap(),
            RegistrationState::None
        );

        // 예전 버전: 7z · RAR MIME 타입이 없다
        let old = desktop_entry(EXE).replace("application/x-7z-compressed;", "");
        fs::write(desktop_file_path(home), old).unwrap();
        assert_eq!(state(EXE, home).unwrap(), RegistrationState::Outdated);

        register(EXE, home, b"png").unwrap();
        assert_eq!(state(EXE, home).unwrap(), RegistrationState::Current);

        unregister(home).unwrap();
        assert_eq!(state(EXE, home).unwrap(), RegistrationState::None);
        assert!(!icon_file_path(home).exists());
    }

    #[test]
    fn exec_line_quotes_paths() {
        assert_eq!(
            exec_line("/home/a b/Image\"Viewer"),
            "Exec=\"/home/a b/Image\\\"Viewer\" %F"
        );
        assert!(desktop_entry(EXE).contains("MimeType=image/jpeg;"));
    }
}
