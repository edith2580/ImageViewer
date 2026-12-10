//! Windows 레지스트리 등록 (C# `ShellIntegrationService` · `DefaultAppRegistration`).
//!
//! 탐색기 메뉴 "ImageViewer에서 보기(&3)":
//! - 폴더: `Directory\shell\ImageViewer` ("%1")
//! - 폴더 빈 공간: `Directory\Background\shell\ImageViewer` ("%V")
//! - 압축 파일 · 이미지 파일: `SystemFileAssociations\.ext\shell\ImageViewer` ("%1")
//!
//! 기본 앱 후보:
//! - `Classes\ImageViewer.Image` · `ImageViewer.Archive` 열기 명령과 아이콘 (ProgID)
//! - `Classes\.jpg\OpenWithProgids\ImageViewer.Image` "연결 프로그램" 목록
//! - `ImageViewer\Capabilities\FileAssociations` 기본 앱 설정에서 고를 수 있는 형식
//! - `RegisteredApplications\ImageViewer` 기본 앱 목록에 표시
//!
//! 모든 함수는 `software`(보통 [`SOFTWARE`], 테스트는 따로 만든 키) 아래에 쓴다.

use std::io;

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_NONE};
use winreg::{RegKey, RegValue};

use crate::{RegistrationState, archive_extensions, image_extensions};

pub const SOFTWARE: &str = "Software";
pub const VERB_NAME: &str = "ImageViewer";
pub const MENU_TEXT: &str = "ImageViewer에서 보기";
/// 메뉴 단축키. 다른 메뉴 항목과 겹치기 쉬운 영문자 대신 숫자 (Shift 를 누른 왼손으로 누르기 쉬운 3).
pub const ACCESS_KEY: char = '3';
pub const APP_NAME: &str = "ImageViewer";
pub const IMAGE_PROG_ID: &str = "ImageViewer.Image";
pub const ARCHIVE_PROG_ID: &str = "ImageViewer.Archive";

/// 레지스트리에 쓰는 메뉴 이름. 탐색기는 "&" 다음 글자를 밑줄 친 단축키로 표시한다.
pub fn menu_label() -> String {
    format!("{MENU_TEXT}(&{ACCESS_KEY})")
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

/// 탐색기 메뉴 키 (`Classes` 아래 상대 경로) 와 폴더 빈 공간 여부.
pub fn shell_target_keys() -> Vec<(String, bool)> {
    let mut keys = vec![
        (format!(r"Directory\shell\{VERB_NAME}"), false),
        (format!(r"Directory\Background\shell\{VERB_NAME}"), true),
    ];
    for ext in archive_extensions().into_iter().chain(image_extensions()) {
        keys.push((
            format!(r"SystemFileAssociations\{ext}\shell\{VERB_NAME}"),
            false,
        ));
    }
    keys
}

pub fn shell_command(exe: &str, background: bool) -> String {
    format!("\"{exe}\" \"{}\"", if background { "%V" } else { "%1" })
}

fn classes(software: &str) -> String {
    format!(r"{software}\Classes")
}

fn open(path: &str) -> Option<RegKey> {
    hkcu().open_subkey_with_flags(path, KEY_READ).ok()
}

fn default_value(key: &RegKey) -> Option<String> {
    key.get_value::<String, _>("").ok()
}

/// 탐색기 메뉴 등록 상태. 폴더 메뉴가 이 실행 파일을 가리키지 않으면 미등록, 모든 대상의 메뉴 이름과 명령이 맞으면 최신,
/// 그 밖에는(새로 지원하게 된 형식이 빠짐 · 예전 메뉴 이름) 예전 등록이다.
pub fn shell_state(exe: &str, software: &str) -> io::Result<RegistrationState> {
    let classes = classes(software);
    let keys = shell_target_keys();
    let folder_command =
        open(&format!(r"{classes}\{}\command", keys[0].0)).and_then(|k| default_value(&k));
    if !folder_command.is_some_and(|c| c.to_lowercase().contains(&exe.to_lowercase())) {
        return Ok(RegistrationState::None);
    }
    let label = menu_label();
    for (path, background) in &keys {
        let key = open(&format!(r"{classes}\{path}"));
        let name = key.as_ref().and_then(default_value);
        let command = open(&format!(r"{classes}\{path}\command")).and_then(|k| default_value(&k));
        let command_ok =
            command.is_some_and(|c| c.eq_ignore_ascii_case(&shell_command(exe, *background)));
        if name.as_deref() != Some(label.as_str()) || !command_ok {
            return Ok(RegistrationState::Outdated);
        }
    }
    Ok(RegistrationState::Current)
}

pub fn register_shell(exe: &str, software: &str) -> io::Result<()> {
    let classes = classes(software);
    let label = menu_label();
    let icon = format!("\"{exe}\",0");
    for (path, background) in shell_target_keys() {
        let (key, _) = hkcu().create_subkey(format!(r"{classes}\{path}"))?;
        key.set_value("", &label)?;
        key.set_value("Icon", &icon)?;
        key.set_value("MultiSelectModel", &"Single")?;
        let (command, _) = key.create_subkey("command")?;
        command.set_value("", &shell_command(exe, background))?;
    }
    Ok(())
}

pub fn unregister_shell(software: &str) -> io::Result<()> {
    let classes = classes(software);
    for (path, _) in shell_target_keys() {
        delete_tree(&format!(r"{classes}\{path}"))?;
    }
    Ok(())
}

/// 키가 없으면 아무것도 하지 않는다.
fn delete_tree(path: &str) -> io::Result<()> {
    match hkcu().delete_subkey_all(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

// ----------------------------------------------------------------------
// 기본 앱

/// 기본 앱으로 고를 수 있는 확장자와 ProgID (이미지 + 압축 파일).
pub fn associations() -> Vec<(String, &'static str)> {
    image_extensions()
        .into_iter()
        .map(|e| (e, IMAGE_PROG_ID))
        .chain(
            archive_extensions()
                .into_iter()
                .map(|e| (e, ARCHIVE_PROG_ID)),
        )
        .collect()
}

fn capabilities(software: &str) -> String {
    format!(r"{software}\{APP_NAME}\Capabilities")
}

/// `RegisteredApplications` 에 쓰는 값. 실제 레지스트리 기준이 아닌 테스트 키에서도 같은 상대 경로를 쓴다 (C# 판과 같음).
const CAPABILITIES_VALUE: &str = r"Software\ImageViewer\Capabilities";

pub fn open_command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

fn write_prog_id(path: &str, friendly_name: &str, exe: &str) -> io::Result<()> {
    let (key, _) = hkcu().create_subkey(path)?;
    key.set_value("", &friendly_name)?;
    let (icon, _) = key.create_subkey("DefaultIcon")?;
    icon.set_value("", &format!("\"{exe}\",0"))?;
    let (command, _) = key.create_subkey(r"shell\open\command")?;
    command.set_value("", &open_command(exe))?;
    Ok(())
}

pub fn register_default_app(exe: &str, software: &str) -> io::Result<()> {
    let classes = classes(software);
    write_prog_id(
        &format!(r"{classes}\{IMAGE_PROG_ID}"),
        "ImageViewer 이미지",
        exe,
    )?;
    write_prog_id(
        &format!(r"{classes}\{ARCHIVE_PROG_ID}"),
        "ImageViewer 이미지 묶음 (압축 파일)",
        exe,
    )?;
    let list = associations();
    for (ext, prog_id) in &list {
        let (open_with, _) = hkcu().create_subkey(format!(r"{classes}\{ext}\OpenWithProgids"))?;
        open_with.set_raw_value(
            prog_id,
            &RegValue {
                bytes: std::borrow::Cow::Borrowed(&[]),
                vtype: REG_NONE,
            },
        )?;
    }
    let (caps, _) = hkcu().create_subkey(capabilities(software))?;
    caps.set_value("ApplicationName", &APP_NAME)?;
    caps.set_value("ApplicationDescription", &"폴더 · 압축 파일 이미지 뷰어")?;
    caps.set_value("ApplicationIcon", &format!("\"{exe}\",0"))?;
    let (files, _) = caps.create_subkey("FileAssociations")?;
    for (ext, prog_id) in &list {
        files.set_value(ext, prog_id)?;
    }
    let (apps, _) = hkcu().create_subkey(format!(r"{software}\RegisteredApplications"))?;
    apps.set_value(APP_NAME, &CAPABILITIES_VALUE)?;
    Ok(())
}

pub fn unregister_default_app(software: &str) -> io::Result<()> {
    let classes = classes(software);
    for (ext, prog_id) in associations() {
        if let Ok(open_with) = hkcu().open_subkey_with_flags(
            format!(r"{classes}\{ext}\OpenWithProgids"),
            KEY_READ | KEY_WRITE,
        ) {
            ignore_missing(open_with.delete_value(prog_id))?;
        }
    }
    delete_tree(&format!(r"{classes}\{IMAGE_PROG_ID}"))?;
    delete_tree(&format!(r"{classes}\{ARCHIVE_PROG_ID}"))?;
    delete_tree(&capabilities(software))?;
    let app_key = format!(r"{software}\{APP_NAME}");
    if let Some(app) = open(&app_key)
        && let Ok(info) = app.query_info()
        && info.sub_keys == 0
        && info.values == 0
    {
        drop(app);
        ignore_missing(hkcu().delete_subkey(&app_key))?;
    }
    if let Ok(apps) = hkcu().open_subkey_with_flags(
        format!(r"{software}\RegisteredApplications"),
        KEY_READ | KEY_WRITE,
    ) {
        ignore_missing(apps.delete_value(APP_NAME))?;
    }
    Ok(())
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// 지금 실행 파일로 등록되어 있는지 (열기 명령이 이 exe 를 가리키는지).
pub fn default_app_is_registered(exe: &str, software: &str) -> io::Result<bool> {
    let registered = open(&format!(r"{software}\RegisteredApplications"))
        .is_some_and(|k| k.get_value::<String, _>(APP_NAME).is_ok());
    let command = open(&format!(
        r"{}\{IMAGE_PROG_ID}\shell\open\command",
        classes(software)
    ))
    .and_then(|k| default_value(&k));
    Ok(registered && command.is_some_and(|c| c.to_lowercase().contains(&exe.to_lowercase())))
}

/// 기본 앱 후보 등록 상태. 이 실행 파일로 등록되어 있지 않으면 미등록,
/// 모든 형식이 "연결 프로그램" 목록과 기본 앱 설정에 들어 있으면 최신, 일부가 빠졌으면 예전 등록이다.
pub fn default_app_state(exe: &str, software: &str) -> io::Result<RegistrationState> {
    if !default_app_is_registered(exe, software)? {
        return Ok(RegistrationState::None);
    }
    let classes = classes(software);
    let archive_command = open(&format!(r"{classes}\{ARCHIVE_PROG_ID}\shell\open\command"))
        .and_then(|k| default_value(&k));
    if !archive_command.is_some_and(|c| c.eq_ignore_ascii_case(&open_command(exe))) {
        return Ok(RegistrationState::Outdated);
    }
    let files = open(&format!(r"{}\FileAssociations", capabilities(software)));
    for (ext, prog_id) in associations() {
        let listed = open(&format!(r"{classes}\{ext}\OpenWithProgids")).is_some_and(|k| {
            k.enum_values()
                .flatten()
                .any(|(name, _)| name.eq_ignore_ascii_case(prog_id))
        });
        let capable = files
            .as_ref()
            .and_then(|f| f.get_value::<String, _>(&ext).ok())
            .is_some_and(|v| v == prog_id);
        if !listed || !capable {
            return Ok(RegistrationState::Outdated);
        }
    }
    Ok(RegistrationState::Current)
}

/// 연결 정보가 바뀌었음을 탐색기에 알린다.
pub fn notify_shell() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: 항목 포인터 없이 연결 변경만 알리는 호출.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as _,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
}

/// 설정 > 앱 > 기본 앱의 ImageViewer 화면을 연다. 그 화면을 지원하지 않으면 기본 앱 첫 화면.
pub fn open_default_apps_settings() -> io::Result<()> {
    shell_open(&format!(
        "ms-settings:defaultapps?registeredAppUser={APP_NAME}"
    ))
    .or_else(|_| shell_open("ms-settings:defaultapps"))
}

fn shell_open(target: &str) -> io::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(target));
    // SAFETY: 널로 끝나는 UTF-16 문자열을 넘긴다. 반환값이 32 이하이면 실패.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "ShellExecute 실패 ({})",
            result as usize
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps\ImageViewer\ImageViewer.exe";

    /// 실제 등록과 섞이지 않게 테스트마다 HKCU\Software\ImageViewer.Tests\<고유 이름> 아래에 쓴다.
    struct TestKey(String);

    impl TestKey {
        fn new(name: &str) -> Self {
            let unique = format!(
                r"Software\ImageViewer.Tests\{name}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
            );
            Self(unique.replace([' ', ':', '{', '}'], ""))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = delete_tree(&self.0);
            if let Some(parent) = open(r"Software\ImageViewer.Tests")
                && parent
                    .query_info()
                    .is_ok_and(|i| i.sub_keys == 0 && i.values == 0)
            {
                drop(parent);
                let _ = hkcu().delete_subkey(r"Software\ImageViewer.Tests");
            }
        }
    }

    #[test]
    fn shell_menu_missing_new_formats_is_outdated_until_registered_again() {
        let key = TestKey::new("shell");
        let base = key.0.as_str();
        assert_eq!(shell_state(EXE, base).unwrap(), RegistrationState::None);

        register_shell(EXE, base).unwrap();
        assert_eq!(shell_state(EXE, base).unwrap(), RegistrationState::Current);
        // 다른 실행 파일의 등록은 건드리지 않는다
        assert_eq!(
            shell_state(r"D:\Other\ImageViewer.exe", base).unwrap(),
            RegistrationState::None
        );

        // 예전 버전(ZIP · CBZ 만 지원)으로 등록한 상태
        delete_tree(&format!(r"{base}\Classes\SystemFileAssociations\.7z")).unwrap();
        delete_tree(&format!(r"{base}\Classes\SystemFileAssociations\.rar")).unwrap();
        assert_eq!(shell_state(EXE, base).unwrap(), RegistrationState::Outdated);

        register_shell(EXE, base).unwrap();
        assert_eq!(shell_state(EXE, base).unwrap(), RegistrationState::Current);
        let rar = open(&format!(
            r"{base}\Classes\SystemFileAssociations\.rar\shell\ImageViewer\command"
        ))
        .unwrap();
        assert_eq!(default_value(&rar).unwrap(), shell_command(EXE, false));
        let background = open(&format!(
            r"{base}\Classes\Directory\Background\shell\ImageViewer"
        ))
        .unwrap();
        assert_eq!(
            default_value(&background).unwrap(),
            "ImageViewer에서 보기(&3)"
        );

        unregister_shell(base).unwrap();
        assert_eq!(shell_state(EXE, base).unwrap(), RegistrationState::None);
    }

    #[test]
    fn default_app_missing_formats_is_outdated_until_registered_again() {
        let key = TestKey::new("default");
        let base = key.0.as_str();
        assert_eq!(
            default_app_state(EXE, base).unwrap(),
            RegistrationState::None
        );

        register_default_app(EXE, base).unwrap();
        assert!(default_app_is_registered(EXE, base).unwrap());
        assert_eq!(
            default_app_state(EXE, base).unwrap(),
            RegistrationState::Current
        );

        let open_with = hkcu()
            .open_subkey_with_flags(
                format!(r"{base}\Classes\.rar\OpenWithProgids"),
                KEY_READ | KEY_WRITE,
            )
            .unwrap();
        open_with.delete_value(ARCHIVE_PROG_ID).unwrap();
        assert_eq!(
            default_app_state(EXE, base).unwrap(),
            RegistrationState::Outdated
        );

        register_default_app(EXE, base).unwrap();
        assert_eq!(
            default_app_state(EXE, base).unwrap(),
            RegistrationState::Current
        );

        unregister_default_app(base).unwrap();
        assert!(!default_app_is_registered(EXE, base).unwrap());
        assert!(open(&format!(r"{base}\{APP_NAME}")).is_none());
    }

    #[test]
    fn targets_cover_folders_archives_and_images() {
        let keys = shell_target_keys();
        assert_eq!(keys[0].0, r"Directory\shell\ImageViewer");
        assert!(keys[1].1);
        assert!(keys.iter().any(|(k, _)| k.contains(r"\.cbr\")));
        assert!(keys.iter().any(|(k, _)| k.contains(r"\.jpg\")));
        assert_eq!(
            keys.len(),
            2 + iv_core::format::ARCHIVE_EXTENSIONS.len()
                + iv_core::format::SUPPORTED_EXTENSIONS.len()
        );
    }
}
