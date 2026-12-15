//! 명령행 인수 (C# `CommandLineHelper`).
//!
//! `imageviewer [경로] [--register-shell | --unregister-shell]` — 경로는 첫 번째 것만 쓴다.

use crate::{t, tf};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CommandLineOptions {
    pub path: Option<PathBuf>,
    pub register_shell: bool,
    pub unregister_shell: bool,
    /// 경로가 잘못되었거나 없을 때 보여 줄 메시지.
    pub error: Option<String>,
}

pub fn parse<I, S>(args: I) -> CommandLineOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut options = CommandLineOptions::default();
    let mut path: Option<String> = None;
    for raw in args {
        let raw = raw.as_ref();
        if raw.trim().is_empty() {
            continue;
        }
        match raw.trim().to_lowercase().as_str() {
            "--register-shell" | "/register-shell" => options.register_shell = true,
            "--unregister-shell" | "/unregister-shell" => options.unregister_shell = true,
            // macOS LaunchServices 가 구버전/특정 실행 경로에서 넘기는 프로세스 일련번호 인수는 무시한다.
            s if s.starts_with("-psn_") => {}
            _ => {
                if path.is_none() {
                    path = Some(raw.to_owned());
                }
            }
        }
    }
    let Some(path) = path else {
        return options;
    };
    match normalize_path(&path) {
        None => options.error = Some(t!("error.invalid_path").to_owned()),
        Some(p) if !p.exists() => {
            options.error = Some(tf!("error.path_not_found_at", path = p.display()));
        }
        Some(p) => options.path = Some(p),
    }
    options
}

/// 명령행 경로를 정규화한다.
/// 탐색기가 드라이브 루트를 "%1" 로 넘기면 `D:\"` 가 `D:"` 로 깨지는 문제를 보정한다.
pub fn normalize_path(path: &str) -> Option<PathBuf> {
    let mut p = path.trim().trim_matches('"').trim().to_owned();
    if p.is_empty() {
        return None;
    }
    let bytes = p.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        p.push(std::path::MAIN_SEPARATOR);
    }
    if p.chars().any(is_invalid_path_char) {
        return None;
    }
    std::path::absolute(Path::new(&p)).ok()
}

/// .NET `Path.GetInvalidPathChars()` 와 같은 글자 (Windows: NUL · 제어 문자 · '|', 그 밖: NUL).
fn is_invalid_path_char(c: char) -> bool {
    if cfg!(windows) {
        c == '|' || (c as u32) < 32
    } else {
        c == '\0'
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn drive_root_with_broken_quote_is_repaired() {
        // 탐색기가 "D:\" 를 "%1" 로 넘기면 D:" 로 들어온다.
        assert_eq!(normalize_path("C:\"").unwrap(), PathBuf::from("C:\\"));
    }

    #[test]
    fn existing_folder_is_accepted() {
        let dir = std::env::temp_dir();
        let options = parse([dir.to_string_lossy()]);
        assert_eq!(options.error, None);
        assert_eq!(options.path, Some(std::path::absolute(&dir).unwrap()));
    }

    #[test]
    fn missing_path_reports_error() {
        let missing = std::env::temp_dir().join("iv-missing-7d1c0f3a9b");
        let options = parse([missing.to_string_lossy()]);
        assert_eq!(options.path, None);
        assert!(
            options
                .error
                .unwrap()
                .starts_with("경로를 찾을 수 없습니다.")
        );
    }

    #[test]
    fn shell_switches_are_parsed_and_first_path_wins() {
        let options = parse(["--register-shell"]);
        assert!(options.register_shell && !options.unregister_shell);
        assert_eq!(options.path, None);

        let dir = std::env::temp_dir();
        let options = parse(["", "/UNREGISTER-SHELL", &dir.to_string_lossy(), "b.jpg"]);
        assert!(options.unregister_shell);
        assert_eq!(options.path, Some(std::path::absolute(&dir).unwrap()));
    }

    #[test]
    fn invalid_characters_are_rejected() {
        assert_eq!(normalize_path("   "), None);
        assert_eq!(normalize_path("a\0b"), None);
    }

    #[test]
    fn macos_psn_argument_is_ignored() {
        let options = parse(["-psn_0_123456"]);
        assert_eq!(options.path, None);
        assert_eq!(options.error, None);
    }
}
