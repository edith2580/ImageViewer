//! 앱 데이터 경로 (C# `AppPaths`: `Environment.SpecialFolder.LocalApplicationData` + "ImageViewer").
//!
//! Windows `%LOCALAPPDATA%\ImageViewer`, macOS `~/Library/Application Support/ImageViewer`,
//! Linux `$XDG_DATA_HOME/ImageViewer` (보통 `~/.local/share/ImageViewer`) — .NET 8 이후와 같은 위치라 C# 판과 설정을 함께 쓴다.

use std::path::PathBuf;

pub const APP_DIR_NAME: &str = "ImageViewer";

pub fn data_directory() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_DIR_NAME)
}

pub fn log_directory() -> PathBuf {
    data_directory().join("logs")
}

pub fn settings_file() -> PathBuf {
    data_directory().join("settings.json")
}
