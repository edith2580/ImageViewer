//! 일자별 로그 파일 (C# `FileLoggerProvider` · `LogSanitizer`).
//!
//! `logs/imageviewer-YYYYMMDD.log` 에 남기고 7일 지난 파일은 지운다.
//! 개인 정보 보호를 위해 메시지의 전체 경로는 마지막 이름만 남긴다.
//! 여러 ImageViewer 창(프로세스)이 같은 파일에 쓰므로, 다른 창이 쓰는 중이면 잠시 기다렸다가 다시 쓴다.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};
use log::{Level, LevelFilter, Log, Metadata, Record};
use regex::Regex;

const RETENTION_DAYS: u64 = 7;

/// 경로 조각에 쓸 수 없는 글자 + 따옴표 · 줄바꿈 · 콜론(스택 추적의 ":line 12" 앞에서 끊기 위해).
const WIN_SEGMENT: &str = r#"[^\\/:*?"<>|\r\n'`]"#;
const UNIX_SEGMENT: &str = r#"[^/\s'"`:]"#;

fn path_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        let w = WIN_SEGMENT;
        let u = UNIX_SEGMENT;
        // C# 판의 앞쪽 조건(lookbehind)은 regex 가 지원하지 않아 redact_paths 에서 따로 검사한다.
        Regex::new(&format!(
            r"[A-Za-z]:\\(?:{w}+\\)*{w}*|\\\\{w}+\\(?:{w}+\\)*{w}*|/(?:home|Users|tmp|var|mnt|media|run|private|Volumes|root|opt|srv|data)(?:/{u}+)+/?"
        ))
        .expect("경로 정규식")
    })
}

/// `text` 안의 전체 경로를 마지막 이름만 남긴 형태(`…\a.jpg`)로 바꾼다.
pub fn redact_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in path_pattern().find_iter(text) {
        let before = text[..m.start()].chars().next_back();
        let s = m.as_str();
        let allowed = if s.starts_with('/') {
            !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '~' | '-'))
        } else if s.starts_with(r"\\") {
            true
        } else {
            !before.is_some_and(|c| c.is_ascii_alphanumeric())
        };
        if !allowed {
            continue;
        }
        out.push_str(&text[last..m.start()]);
        out.push_str(&shorten(s));
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

fn shorten(matched: &str) -> String {
    let path = matched.trim_end_matches([' ', '.']);
    let trailing = &matched[path.len()..];
    let separator = if path.contains('\\') { '\\' } else { '/' };
    let trimmed = path.trim_end_matches(['\\', '/']);
    let name = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    // 드라이브 루트("D:\")처럼 이름이 없으면 경로 자체가 짧으므로 그대로 둔다.
    if name.is_empty() || name.ends_with(':') {
        return matched.to_owned();
    }
    format!("…{separator}{name}{trailing}")
}

fn level_name(level: Level) -> &'static str {
    // .NET LogLevel 이름의 앞 네 글자 (C# 판 로그와 같은 모양)
    match level {
        Level::Error => "ERRO",
        Level::Warn => "WARN",
        Level::Info => "INFO",
        Level::Debug => "DEBU",
        Level::Trace => "TRAC",
    }
}

/// 로그 한 줄. 경로는 이름만 남긴다. 여러 줄 메시지는 둘째 줄부터 들여 쓴다.
pub fn format_line(time: DateTime<Local>, target: &str, level: Level, message: &str) -> String {
    let category = target.rsplit("::").next().unwrap_or(target);
    let message = redact_paths(message);
    let mut lines = message.lines();
    let mut text = format!(
        "{} [{}] {}: {}\n",
        time.format("%Y-%m-%d %H:%M:%S%.3f"),
        level_name(level),
        category,
        lines.next().unwrap_or("")
    );
    for line in lines {
        text.push_str("    ");
        text.push_str(line.trim_end_matches('\r'));
        text.push('\n');
    }
    text
}

/// 파일 로거. 이 프로그램의 크레이트(`iv_*`, `imageviewer`)는 Info 이상, 다른 라이브러리는 Error 만 남긴다.
pub struct FileLogger {
    directory: PathBuf,
    lock: Mutex<()>,
    echo: bool,
}

impl FileLogger {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        cleanup(&directory);
        Self {
            directory,
            lock: Mutex::new(()),
            echo: cfg!(debug_assertions),
        }
    }

    /// 전역 로거로 등록한다 (한 번만, 실패하면 무시).
    pub fn install(self) {
        if log::set_boxed_logger(Box::new(self)).is_ok() {
            log::set_max_level(LevelFilter::Info);
        }
    }

    pub fn file_for(&self, time: DateTime<Local>) -> PathBuf {
        self.directory
            .join(format!("imageviewer-{}.log", time.format("%Y%m%d")))
    }

    fn write(&self, text: &str) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        // 다른 ImageViewer 창이 같은 파일에 쓰는 중이면(잠겨 있으면) 잠시 뒤 다시 시도한다.
        for attempt in 0..8u64 {
            let result = fs::create_dir_all(&self.directory)
                .and_then(|()| append_shared(&self.file_for(Local::now()), text.as_bytes()));
            match result {
                Ok(()) => return,
                Err(e) if is_sharing_violation(&e) => {
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
                Err(_) => return, // 로그 기록 실패는 무시한다.
            }
        }
    }
}

fn is_own_target(target: &str) -> bool {
    target.starts_with("iv_") || target.starts_with("imageviewer")
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        let max = if is_own_target(metadata.target()) {
            Level::Info
        } else {
            Level::Error
        };
        metadata.level() <= max
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = format_line(
            Local::now(),
            record.target(),
            record.level(),
            &record.args().to_string(),
        );
        if self.echo {
            eprint!("{text}");
        }
        self.write(&text);
    }

    fn flush(&self) {}
}

/// 쓰는 동안은 다른 프로세스가 쓰지 못하게 열고(읽기는 허용) 끝에 덧붙인다.
pub fn append_shared(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_DELETE: u32 = 0x4;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    }
    let mut f: File = options.open(file)?;
    f.write_all(bytes)
}

fn is_sharing_violation(e: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION(32) · ERROR_LOCK_VIOLATION(33)
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

fn cleanup(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let threshold = SystemTime::now() - Duration::from_secs(RETENTION_DAYS * 24 * 60 * 60);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("imageviewer-") && name.ends_with(".log")) {
            continue;
        }
        if entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < threshold)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn paths_are_reduced_to_file_names() {
        let cases = [
            (
                r"Could not find file 'D:\사진\가족 여행\a b.jpg'.",
                r"Could not find file '…\a b.jpg'.",
            ),
            (
                r"Access to the path 'C:\Users\kim\AppData\Local\Temp\ImageViewer-update\x.exe' is denied.",
                r"Access to the path '…\x.exe' is denied.",
            ),
            (
                r"   at ImageViewer.Foo.Bar() in D:\ImageViewer\src\Foo.cs:line 12",
                r"   at ImageViewer.Foo.Bar() in …\Foo.cs:line 12",
            ),
            (
                r"share \\nas\photos\2026\a.png failed",
                r"share …\a.png failed",
            ),
            (
                "Could not find file '/home/kim/Pictures/a.png'.",
                "Could not find file '…/a.png'.",
            ),
            ("/Users/kim/Desktop/b.webp", "…/b.webp"),
            (
                "이미지가 너무 큽니다. (15,000 × 15,000, 허용 한도 150 MP)",
                "이미지가 너무 큽니다. (15,000 × 15,000, 허용 한도 150 MP)",
            ),
            (
                "ImageViewer.Services.ImageLoaderService: a.jpg 18:30 ratio 1/2",
                "ImageViewer.Services.ImageLoaderService: a.jpg 18:30 ratio 1/2",
            ),
            (r"root 'D:\' is full", r"root 'D:\' is full"),
            ("x/home/kim/a.png", "x/home/kim/a.png"),
        ];
        for (input, expected) in cases {
            assert_eq!(redact_paths(input), expected, "{input}");
        }
    }

    #[test]
    fn lines_have_time_level_category_and_no_paths() {
        let time = Local.with_ymd_and_hms(2026, 11, 25, 9, 0, 0).unwrap();
        let text = format_line(
            time,
            "imageviewer::app",
            Level::Error,
            "열기 실패: C:\\Users\\kim\\b.png\n원인: D:\\비밀\\a.jpg",
        );
        assert!(text.starts_with("2026-11-25 09:00:00.000 [ERRO] app: 열기 실패: …\\b.png\n"));
        assert!(text.contains("    원인: …\\a.jpg\n"));
        assert!(!text.contains("kim") && !text.contains("비밀"));
    }

    #[test]
    fn lines_wait_for_another_writer_and_are_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let logger = FileLogger::new(dir.path());
        logger.write("first\n");
        let file = logger.file_for(Local::now());

        #[cfg(windows)]
        let release = {
            // 다른 창(프로세스)이 같은 파일에 쓰는 중이라 잠겨 있는 상황: 잠시 뒤 풀린다.
            use std::os::windows::fs::OpenOptionsExt;
            let mut other = OpenOptions::new()
                .append(true)
                .share_mode(0x1)
                .open(&file)
                .unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(40));
                other.write_all(b"other\n").unwrap();
            })
        };
        logger.write("second\n"); // 잠금이 풀릴 때까지 다시 시도한다
        #[cfg(windows)]
        release.join().unwrap();
        logger.write("third\n");

        let text = fs::read_to_string(&file).unwrap();
        for word in ["first", "second", "third"] {
            assert!(text.contains(word), "{word}: {text}");
        }
        #[cfg(windows)]
        assert!(text.contains("other"));
    }

    #[test]
    fn only_own_crates_log_info() {
        let logger = FileLogger::new(std::env::temp_dir().join("iv-log-unused"));
        let meta = |target, level| Metadata::builder().target(target).level(level).build();
        assert!(logger.enabled(&meta("iv_shell", Level::Info)));
        assert!(logger.enabled(&meta("imageviewer::app", Level::Warn)));
        assert!(!logger.enabled(&meta("wgpu_core", Level::Warn)));
        assert!(logger.enabled(&meta("wgpu_core", Level::Error)));
    }
}
