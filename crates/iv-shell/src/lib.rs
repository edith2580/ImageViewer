//! OS 연동: Windows 탐색기 메뉴 · 기본 앱 후보, Linux 데스크톱 엔트리 (C# `ShellIntegrationService`).
//!
//! 모두 현재 사용자 범위(HKCU, `~/.local/share`)에 쓰므로 관리자 권한이 필요 없다.
//! 설치 프로그램도 `--register-shell` / `--unregister-shell` 로 같은 키를 쓴다.

pub mod linux;
#[cfg(windows)]
pub mod windows;

use iv_core::t;
use std::io;
use std::path::PathBuf;

/// 등록 상태 (C# `RegistrationState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationState {
    /// 등록되어 있지 않다 (또는 다른 실행 파일로 등록되어 있다).
    None,
    /// 이 실행 파일로 등록되어 있지만, 등록한 뒤 새로 지원하게 된 형식이 빠져 있거나 메뉴 이름 등이 예전 것이다.
    /// 사용자가 이미 등록에 동의했으므로 시작할 때 조용히 다시 등록한다.
    Outdated,
    /// 이 실행 파일로 빠짐없이 등록되어 있다.
    Current,
}

/// 확장자 목록 (점 포함, 소문자). 이미지는 이름순, 압축 파일은 C# 판과 같은 순서.
pub(crate) fn image_extensions() -> Vec<String> {
    let mut list: Vec<String> = iv_core::format::SUPPORTED_EXTENSIONS
        .iter()
        .map(|e| format!(".{e}"))
        .collect();
    list.sort();
    list
}

pub(crate) fn archive_extensions() -> Vec<String> {
    iv_core::format::ARCHIVE_EXTENSIONS
        .iter()
        .map(|e| format!(".{e}"))
        .collect()
}

/// 이 OS 에서 셸 연동(탐색기 메뉴 · 데스크톱 엔트리)을 지원하는지.
pub const fn supports_shell_integration() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

/// 지금 실행 파일 경로 (Linux AppImage 는 `APPIMAGE`).
pub fn executable_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(app_image) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return PathBuf::from(app_image);
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ImageViewer"))
}

/// 셸 연동 (탐색기 메뉴 · 기본 앱 후보 · 데스크톱 엔트리). `icon_png` 는 Linux 아이콘으로 복사한다.
pub struct ShellIntegration {
    exe: PathBuf,
    icon_png: &'static [u8],
}

impl ShellIntegration {
    pub fn new(icon_png: &'static [u8]) -> Self {
        Self {
            exe: executable_path(),
            icon_png,
        }
    }

    fn exe(&self) -> String {
        self.exe.to_string_lossy().into_owned()
    }

    /// 탐색기 메뉴(Linux 는 데스크톱 엔트리)가 지금 실행 파일로 빠짐없이 등록되어 있는지.
    pub fn is_registered(&self) -> bool {
        self.state() == RegistrationState::Current
    }

    /// 탐색기 메뉴(Linux 는 데스크톱 엔트리) 등록 상태.
    pub fn state(&self) -> RegistrationState {
        #[cfg(windows)]
        {
            windows::shell_state(&self.exe(), windows::SOFTWARE).unwrap_or_else(|e| {
                log::warn!("컨텍스트 메뉴 등록 상태를 확인하지 못했습니다: {e}");
                RegistrationState::None
            })
        }
        #[cfg(target_os = "linux")]
        {
            linux::state(&self.exe(), &linux::data_home()).unwrap_or_else(|e| {
                log::warn!("Linux 데스크톱 엔트리 등록 상태를 확인하지 못했습니다: {e}");
                RegistrationState::None
            })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            RegistrationState::None
        }
    }

    pub fn register(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            windows::register_shell(&self.exe(), windows::SOFTWARE)?;
            windows::notify_shell();
            log::info!(
                "탐색기 컨텍스트 메뉴를 등록했습니다. ({}개 항목)",
                windows::shell_target_keys().len()
            );
        }
        #[cfg(target_os = "linux")]
        {
            linux::register(&self.exe(), &linux::data_home(), self.icon_png)?;
            log::info!("Linux 데스크톱 엔트리를 등록했습니다.");
        }
        let _ = self.icon_png;
        Ok(())
    }

    pub fn unregister(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            windows::unregister_shell(windows::SOFTWARE)?;
            windows::notify_shell();
            log::info!("탐색기 컨텍스트 메뉴를 제거했습니다.");
        }
        #[cfg(target_os = "linux")]
        {
            linux::unregister(&linux::data_home())?;
            log::info!("Linux 데스크톱 엔트리를 제거했습니다.");
        }
        Ok(())
    }

    /// Windows 기본 앱 후보로 지금 실행 파일이 등록되어 있는지.
    pub fn is_default_app_registered(&self) -> bool {
        #[cfg(windows)]
        {
            windows::default_app_is_registered(&self.exe(), windows::SOFTWARE).unwrap_or_else(|e| {
                log::warn!("기본 앱 등록 상태를 확인하지 못했습니다: {e}");
                false
            })
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Windows 기본 앱 후보로 등록한다 (기본 앱 지정은 사용자가 Windows 설정에서 한다).
    pub fn register_default_app(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            windows::register_default_app(&self.exe(), windows::SOFTWARE)?;
            windows::notify_shell();
            log::info!(
                "Windows 기본 앱 후보로 등록했습니다. ({}개 형식)",
                windows::associations().len()
            );
        }
        Ok(())
    }

    pub fn unregister_default_app(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            windows::unregister_default_app(windows::SOFTWARE)?;
            windows::notify_shell();
            log::info!("Windows 기본 앱 등록을 제거했습니다.");
        }
        Ok(())
    }

    /// 설정 > 앱 > 기본 앱의 ImageViewer 화면을 연다 (Windows 11, 지원하지 않으면 기본 앱 첫 화면).
    pub fn open_default_apps_settings(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            windows::open_default_apps_settings()
        }
        #[cfg(not(windows))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                t!("shell.windows_only"),
            ))
        }
    }

    /// 시작할 때: 이 실행 파일로 등록해 둔 것 중 예전 등록(새로 지원하게 된 형식이 빠짐)을 다시 등록한다.
    /// 등록하지 않았거나 다른 실행 파일로 등록된 것은 건드리지 않는다. 다시 등록한 항목 이름을 돌려준다.
    pub fn refresh_outdated_registrations(&self) -> Vec<&'static str> {
        let mut refreshed = Vec::new();
        if self.state() == RegistrationState::Outdated {
            match self.register() {
                Ok(()) => refreshed.push(if cfg!(target_os = "linux") {
                    t!("shell.linux_desktop_entry")
                } else {
                    t!("shell.explorer_menu")
                }),
                Err(e) => log::warn!("예전 등록을 새로 고치지 못했습니다: {e}"),
            }
        }
        #[cfg(windows)]
        if windows::default_app_state(&self.exe(), windows::SOFTWARE)
            .is_ok_and(|s| s == RegistrationState::Outdated)
        {
            match self.register_default_app() {
                Ok(()) => refreshed.push(t!("shell.default_app")),
                Err(e) => log::warn!("예전 등록을 새로 고치지 못했습니다: {e}"),
            }
        }
        if !refreshed.is_empty() {
            log::info!(
                "새로 지원하는 형식을 등록에 추가했습니다: {}",
                refreshed.join(", ")
            );
        }
        refreshed
    }
}
