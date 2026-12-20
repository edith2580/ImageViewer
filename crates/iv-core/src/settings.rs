//! 사용자 설정 (C# `Models/ViewerSettings.cs`, `Services/SettingsService.cs`).
//!
//! C# 판과 같은 파일(`settings.json`)과 같은 JSON 형식(camelCase, 열거형은 이름 문자열)을 쓴다.
//! 파일이 없거나 손상되었으면 기본값을 쓴다.
//!
//! 창(프로세스)을 여러 개 띄울 수 있으므로 저장할 때 파일을 통째로 덮어쓰지 않는다:
//! 마지막으로 읽거나 저장한 뒤 이 창에서 바뀐 값만 지금 파일 내용 위에 반영한다 (3방향 병합).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::json_lenient;
use crate::models::*;

/// `null` 이면 기본값으로 읽는다 (C# `Normalize` 의 `Window ??= new()` 대응).
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
pub struct ViewerSettings {
    /// 설정 파일 형식 버전. 파일에 없으면 0 (버전 관리 이전에 저장된 설정).
    pub version: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub window: WindowSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub display: DisplaySettings,
    #[serde(deserialize_with = "null_as_default")]
    pub navigation: NavigationSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub slideshow: SlideShowSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub thumbnail: ThumbnailSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub filter: FilterSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub limits: LimitSettings,
    #[serde(deserialize_with = "null_as_default")]
    pub update: UpdateSettings,
    /// 화면 언어 코드 (언어 파일의 `meta.code`). 비어 있으면 시스템 언어.
    #[serde(deserialize_with = "null_as_default")]
    pub language: String,
}

impl ViewerSettings {
    /// 설정 파일 형식 버전. 기본값이 바뀐 항목을 이전 설정에서 옮길 때 쓴다.
    pub const CURRENT_VERSION: i32 = 3;

    /// 읽어 들인 값의 범위를 보정하고, 이전 버전 설정을 옮긴다.
    pub fn normalize(mut self) -> Self {
        if self.version < 2 {
            // v2: 마우스 휠 기본 동작을 확대/축소 → 이전/다음 이미지로 변경
            self.display.mouse_wheel = MouseWheelAction::Navigate;
        }

        if self.version < 3 && (self.filter.smooth_sigma - 0.8).abs() < 0.001 {
            // v3: 부드럽게 강도 기본값을 0.8 → 0.5 로 낮춤 (직접 바꾼 값은 유지)
            self.filter.smooth_sigma = FilterSettings::DEFAULT_SMOOTH_SIGMA;
        }

        self.version = Self::CURRENT_VERSION;

        self.window.width = clamp_f64(self.window.width, 320.0, 20000.0);
        self.window.height = clamp_f64(self.window.height, 240.0, 20000.0);
        self.slideshow.interval_seconds =
            SlideShowSettings::clamp_interval(self.slideshow.interval_seconds);
        self.slideshow.transition_ms =
            SlideShowSettings::clamp_transition_ms(self.slideshow.transition_ms);
        self.thumbnail.size = self.thumbnail.size.clamp(48, 256);
        if self.thumbnail.pin_scroll_bar {
            self.thumbnail.show_scroll_bar = true;
        }
        self.filter.smooth_sigma = clamp_f64(self.filter.smooth_sigma, 0.1, 3.0);
        self.filter.sharpen_sigma = clamp_f64(self.filter.sharpen_sigma, 0.1, 5.0);
        self.filter.sharpen_amount = clamp_f64(self.filter.sharpen_amount, 0.1, 5.0);
        self.limits.max_image_megapixels = self.limits.max_image_megapixels.clamp(10, 1000);
        self.limits.max_zip_entry_megabytes = self
            .limits
            .max_zip_entry_megabytes
            .clamp(10, LimitSettings::MAX_ZIP_ENTRY_MEGABYTES_LIMIT);
        self
    }
}

/// `f64::clamp` 와 같지만 NaN 은 최솟값으로 본다.
fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if value.is_nan() {
        min
    } else {
        value.clamp(min, max)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowSettings {
    pub width: f64,
    pub height: f64,
    pub left: Option<f64>,
    pub top: Option<f64>,
    pub is_maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
            left: None,
            top: None,
            is_maximized: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DisplaySettings {
    /// 보기 모드. 기본은 꽉 차게 (이미지 전체가 창에 들어오게).
    pub mode: DisplayMode,
    /// 상단 바 고정(항상 표시). 해제하면 마우스를 올렸을 때만 표시.
    pub top_bar_pinned: bool,
    /// 하단 바 고정(항상 표시).
    pub bottom_bar_pinned: bool,
    /// Tab 으로 여닫는 이미지 정보 패널 표시 여부.
    pub info_panel_visible: bool,
    /// GIF / WebP 애니메이션 재생 여부.
    pub play_animations: bool,
    pub background: ViewerBackground,
    pub filter: ImageFilter,
    /// 색 관리: 자동이면 모니터 색 프로필(광색역 포함)에 맞춰 표시한다.
    pub color_mode: ColorManagementMode,
    /// 휠: 기본은 위 = 이전, 아래 = 다음 (Ctrl+휠은 확대/축소).
    pub mouse_wheel: MouseWheelAction,
    /// 코믹 뷰어(2페이지 보기).
    pub comic_mode: bool,
    pub comic_direction: ComicReadingDirection,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            mode: DisplayMode::Fill,
            top_bar_pinned: true,
            bottom_bar_pinned: true,
            info_panel_visible: false,
            play_animations: true,
            background: ViewerBackground::Black,
            filter: ImageFilter::None,
            color_mode: ColorManagementMode::Auto,
            mouse_wheel: MouseWheelAction::Navigate,
            comic_mode: false,
            comic_direction: ComicReadingDirection::LeftToRight,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NavigationSettings {
    /// 이전 · 다음 탐색 시 처음과 끝을 연결할지 여부.
    pub wrap_around: bool,
    /// 폴더의 이미지 추가 · 삭제 · 변경을 감시해 목록을 자동으로 갱신한다.
    pub watch_folder: bool,
}

impl Default for NavigationSettings {
    fn default() -> Self {
        Self {
            wrap_around: true,
            watch_folder: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideShowSettings {
    pub interval_seconds: i32,
    pub mode: SlideShowMode,
    /// 마지막 이미지 이후 처음으로 돌아가 계속 재생할지 여부.
    pub repeat: bool,
    /// 다음 이미지로 넘어갈 때의 전환 효과 (v2.0 에서 추가, v1.x 는 이 항목을 무시한다).
    pub transition: SlideTransition,
    /// 전환 효과에 걸리는 시간 (밀리초).
    pub transition_ms: i32,
}

impl SlideShowSettings {
    pub const MIN_INTERVAL_SECONDS: i32 = 1;
    pub const MAX_INTERVAL_SECONDS: i32 = 90;
    pub const DEFAULT_INTERVAL_SECONDS: i32 = 5;

    pub const MIN_TRANSITION_MS: i32 = 200;
    pub const MAX_TRANSITION_MS: i32 = 2000;
    pub const DEFAULT_TRANSITION_MS: i32 = 600;

    pub fn clamp_interval(seconds: i32) -> i32 {
        seconds.clamp(Self::MIN_INTERVAL_SECONDS, Self::MAX_INTERVAL_SECONDS)
    }

    pub fn clamp_transition_ms(ms: i32) -> i32 {
        ms.clamp(Self::MIN_TRANSITION_MS, Self::MAX_TRANSITION_MS)
    }
}

impl Default for SlideShowSettings {
    fn default() -> Self {
        Self {
            interval_seconds: Self::DEFAULT_INTERVAL_SECONDS,
            mode: SlideShowMode::Sequential,
            repeat: true,
            transition: SlideTransition::Fade,
            transition_ms: Self::DEFAULT_TRANSITION_MS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThumbnailSettings {
    pub visible: bool,
    pub size: i32,
    /// 하단 썸네일 목록 아래에 가로 스크롤바를 표시한다.
    pub show_scroll_bar: bool,
    /// 가로 스크롤바를 자동으로 숨기지 않고 항상 고정 표시한다.
    pub pin_scroll_bar: bool,
}

impl Default for ThumbnailSettings {
    fn default() -> Self {
        Self {
            visible: true,
            size: 96,
            show_scroll_bar: false,
            pin_scroll_bar: false,
        }
    }
}

/// 필터 강도 (sigma 는 화면 픽셀 기준).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterSettings {
    pub smooth_sigma: f64,
    pub sharpen_sigma: f64,
    pub sharpen_amount: f64,
}

impl FilterSettings {
    pub const DEFAULT_SMOOTH_SIGMA: f64 = 0.5;
}

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            smooth_sigma: Self::DEFAULT_SMOOTH_SIGMA,
            sharpen_sigma: 1.0,
            sharpen_amount: 1.0,
        }
    }
}

/// 과도한 메모리 사용을 막기 위한 상한.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LimitSettings {
    pub max_image_megapixels: i32,
    pub max_zip_entry_megabytes: i32,
}

impl LimitSettings {
    /// 압축 파일 항목은 메모리에 통째로 읽으므로 상한을 둔다 (C# 배열 한도와 같은 값을 유지).
    pub const MAX_ZIP_ENTRY_MEGABYTES_LIMIT: i32 = 2047;

    /// 압축 파일 항목 하나의 최대 크기 (바이트).
    pub fn max_entry_bytes(&self) -> u64 {
        self.max_zip_entry_megabytes.max(1) as u64 * 1024 * 1024
    }
}

impl Default for LimitSettings {
    fn default() -> Self {
        Self {
            max_image_megapixels: 150,
            max_zip_entry_megabytes: 512,
        }
    }
}

/// 자동 업데이트 (GitHub 릴리스).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateSettings {
    /// 시작할 때 새 버전을 확인한다 (하루 한 번).
    pub auto_check: bool,
    /// 마지막으로 자동 확인한 시각 (UTC, C# `DateTimeOffset` 의 ISO 8601 문자열 그대로).
    pub last_check_utc: Option<String>,
    /// "이 버전 건너뛰기" 로 알림을 끈 버전 (예: 1.0.6).
    pub skipped_version: Option<String>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto_check: true,
            last_check_utc: None,
            skipped_version: None,
        }
    }
}

/// `settings.json` 을 읽고 저장한다.
pub struct SettingsStore {
    path: PathBuf,
    current: ViewerSettings,
    /// 마지막으로 읽거나 저장했을 때의 이 창의 설정 (바뀐 값을 찾는 기준).
    baseline: Option<Map<String, Value>>,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            current: ViewerSettings::default(),
            baseline: None,
        }
    }

    /// 기본 위치(`paths::settings_file`)를 쓰는 저장소.
    pub fn at_default_location() -> Self {
        Self::new(crate::paths::settings_file())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> &ViewerSettings {
        &self.current
    }

    pub fn current_mut(&mut self) -> &mut ViewerSettings {
        &mut self.current
    }

    /// 파일에서 읽는다. 없거나 읽을 수 없으면 기본값.
    pub fn load(&mut self) -> &ViewerSettings {
        let loaded = fs::read_to_string(&self.path).ok().and_then(|text| {
            serde_json::from_str::<ViewerSettings>(&json_lenient::clean(&text)).ok()
        });
        self.current = loaded.unwrap_or_default().normalize();
        self.baseline = Some(to_json(&self.current));
        &self.current
    }

    /// 저장한다. 다른 창이 그사이 저장한 내용 위에, 이 창에서 바뀐 값만 반영한다.
    pub fn save(&mut self) -> io::Result<()> {
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }

        let mine = to_json(&self.current);
        {
            let _lock = CrossProcessLock::acquire(&self.path);
            let merged = match self.read_file_json() {
                Some(theirs) => merge(self.baseline.as_ref(), &mine, &theirs),
                None => mine.clone(),
            };

            // 저장 도중 종료되어도 기존 파일이 깨지지 않도록 임시 파일에 쓴 뒤 교체한다.
            let temp = PathBuf::from(format!(
                "{}.{}.tmp",
                self.path.display(),
                std::process::id()
            ));
            let text =
                serde_json::to_string_pretty(&Value::Object(merged)).map_err(io::Error::other)?;
            fs::write(&temp, text)?;
            if let Err(e) = fs::rename(&temp, &self.path) {
                let _ = fs::remove_file(&temp);
                return Err(e);
            }
        }

        self.baseline = Some(mine);
        Ok(())
    }

    fn read_file_json(&self) -> Option<Map<String, Value>> {
        let text = fs::read_to_string(&self.path).ok()?;
        match serde_json::from_str::<Value>(&json_lenient::clean(&text)).ok()? {
            Value::Object(map) => Some(map),
            _ => None, // 손상된 파일은 이 창의 설정으로 덮어쓴다
        }
    }
}

fn to_json(settings: &ViewerSettings) -> Map<String, Value> {
    match serde_json::to_value(settings) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// 3방향 병합: `theirs`(지금 파일) 위에, `baseline` 이후 `mine` 에서 바뀐 값만 덮어쓴다.
/// 객체는 속성별로 내려가며 비교하고, 그 밖의 값(배열 포함)은 통째로 비교한다.
pub fn merge(
    baseline: Option<&Map<String, Value>>,
    mine: &Map<String, Value>,
    theirs: &Map<String, Value>,
) -> Map<String, Value> {
    let mut result = theirs.clone();
    for (key, mine_value) in mine {
        let base_value = baseline.and_then(|b| b.get(key));
        match (mine_value, result.get(key)) {
            (Value::Object(mine_obj), Some(Value::Object(their_obj))) => {
                let base_obj = match base_value {
                    Some(Value::Object(o)) => Some(o),
                    _ => None,
                };
                let merged = merge(base_obj, mine_obj, their_obj);
                result.insert(key.clone(), Value::Object(merged));
            }
            _ => {
                if !result.contains_key(key) || Some(mine_value) != base_value {
                    result.insert(key.clone(), mine_value.clone());
                }
            }
        }
    }
    result
}

/// 여러 창이 동시에 저장할 때 읽기 · 병합 · 쓰기가 섞이지 않게 하는 프로세스 간 잠금 (`settings.json.lock` 파일 잠금).
/// 잠그지 못하면(3초 대기) 잠금 없이 저장한다 (최악의 경우 마지막 저장이 남는다).
struct CrossProcessLock(Option<File>);

impl CrossProcessLock {
    fn acquire(settings_path: &Path) -> Self {
        let lock_path = PathBuf::from(format!("{}.lock", settings_path.display()));
        let Ok(file) = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)
        else {
            return Self(None);
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match file.try_lock() {
                Ok(()) => return Self(Some(file)),
                Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return Self(None),
            }
        }
    }
}

impl Drop for CrossProcessLock {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store(dir: &tempfile::TempDir) -> SettingsStore {
        SettingsStore::new(dir.path().join("settings.json"))
    }

    fn write(dir: &tempfile::TempDir, text: &str) {
        fs::write(dir.path().join("settings.json"), text).unwrap();
    }

    #[test]
    fn missing_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        let settings = s.load();
        assert_eq!(settings.display.mode, DisplayMode::Fill);
        assert_eq!(settings.display.filter, ImageFilter::None);
        assert_eq!(settings.slideshow.interval_seconds, 5);
        assert!(settings.navigation.wrap_around);
        assert_eq!(settings.version, ViewerSettings::CURRENT_VERSION);
    }

    #[test]
    fn corrupt_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir, "{ this is not json");
        assert_eq!(store(&dir).load().thumbnail.size, 96);
    }

    #[test]
    fn round_trips_and_normalizes() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        s.load();
        s.current_mut().display.mode = DisplayMode::Fill;
        s.current_mut().slideshow.mode = SlideShowMode::Random;
        s.current_mut().slideshow.interval_seconds = 30;
        s.save().unwrap();

        let text = fs::read_to_string(s.path()).unwrap();
        assert!(text.contains("\"mode\": \"Fill\""), "{text}");

        write(
            &dir,
            &text.replace("\"intervalSeconds\": 30", "\"intervalSeconds\": 500"),
        );
        let mut reloaded = store(&dir);
        let r = reloaded.load();
        assert_eq!(r.display.mode, DisplayMode::Fill);
        assert_eq!(r.slideshow.mode, SlideShowMode::Random);
        assert_eq!(r.slideshow.interval_seconds, 90);
    }

    #[test]
    fn reads_plan_sample_format_with_unknown_properties() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            r#"{
              "window": { "width": 1280, "height": 800, "left": 100, "top": 100, "isMaximized": false },
              "display": { "mode": "FitWidth", "upscaleSmallImages": false, "background": "Black" },
              "navigation": { "wrapAround": true },
              "slideshow": { "intervalSeconds": 5, "mode": "Sequential", "repeat": true },
              "thumbnail": { "visible": true, "size": 96 }
            }"#,
        );
        let mut s = store(&dir);
        let r = s.load();
        assert_eq!(r.window.left, Some(100.0));
        assert_eq!(r.display.mode, DisplayMode::FitWidth);
        assert_eq!(r.display.background, ViewerBackground::Black);
        assert!(!r.thumbnail.show_scroll_bar);
    }

    /// 전환 효과 항목이 없는 v1.x 설정은 기본값(크로스페이드 · 0.6초)으로, 있으면 그 값으로 읽고 시간은 범위 안으로 맞춘다.
    #[test]
    fn slideshow_transition_defaults_and_clamps() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            r#"{ "slideshow": { "intervalSeconds": 5, "mode": "Sequential", "repeat": true } }"#,
        );
        let mut s = store(&dir);
        let r = s.load().clone();
        assert_eq!(r.slideshow.transition, SlideTransition::Fade);
        assert_eq!(
            r.slideshow.transition_ms,
            SlideShowSettings::DEFAULT_TRANSITION_MS
        );

        write(
            &dir,
            r#"{ "slideshow": { "transition": "zoomFade", "transitionMs": 99999 } }"#,
        );
        let mut s = store(&dir);
        let r = s.load().clone();
        assert_eq!(r.slideshow.transition, SlideTransition::ZoomFade);
        assert_eq!(
            r.slideshow.transition_ms,
            SlideShowSettings::MAX_TRANSITION_MS
        );
    }

    /// C# 판(System.Text.Json)이 실제로 저장하는 형식을 읽는다.
    #[test]
    fn reads_file_written_by_csharp_version() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            r#"{
  "version": 3,
  "window": { "width": 1600, "height": 900, "left": null, "top": null, "isMaximized": true },
  "display": {
    "mode": "Fill", "topBarPinned": false, "bottomBarPinned": true, "infoPanelVisible": true,
    "playAnimations": true, "background": "Checkerboard", "filter": "SmoothSharpen",
    "colorMode": "DisplayP3", "mouseWheel": "Zoom", "comicMode": true, "comicDirection": "RightToLeft"
  },
  "navigation": { "wrapAround": false, "watchFolder": true },
  "slideshow": { "intervalSeconds": 12, "mode": "Random", "repeat": false },
  "thumbnail": { "visible": true, "size": 128, "showScrollBar": true },
  "filter": { "smoothSigma": 0.5, "sharpenSigma": 1.5, "sharpenAmount": 2 },
  "limits": { "maxImageMegapixels": 300, "maxZipEntryMegabytes": 1024 },
  "update": { "autoCheck": true, "lastCheckUtc": "2026-12-01T09:30:00+00:00", "skippedVersion": "1.1.8" }
}"#,
        );
        let mut s = store(&dir);
        let r = s.load().clone();
        assert!(r.window.is_maximized);
        assert_eq!(r.display.filter, ImageFilter::SmoothSharpen);
        assert_eq!(r.display.color_mode, ColorManagementMode::DisplayP3);
        assert_eq!(r.display.mouse_wheel, MouseWheelAction::Zoom);
        assert_eq!(
            r.display.comic_direction,
            ComicReadingDirection::RightToLeft
        );
        assert_eq!(r.slideshow.interval_seconds, 12);
        assert_eq!(r.filter.sharpen_amount, 2.0);
        assert_eq!(r.limits.max_entry_bytes(), 1024 * 1024 * 1024);
        assert_eq!(
            r.update.last_check_utc.as_deref(),
            Some("2026-12-01T09:30:00+00:00")
        );
        assert_eq!(r.update.skipped_version.as_deref(), Some("1.1.8"));
    }

    #[test]
    fn thumbnail_scroll_bar_option_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        s.load();
        assert!(!s.current().thumbnail.pin_scroll_bar);
        s.current_mut().thumbnail.show_scroll_bar = true;
        s.current_mut().thumbnail.pin_scroll_bar = true;
        s.save().unwrap();
        let text = fs::read_to_string(s.path()).unwrap();
        assert!(text.contains("\"showScrollBar\": true"));
        assert!(text.contains("\"pinScrollBar\": true"));
        let reloaded = store(&dir).load().clone();
        assert!(reloaded.thumbnail.show_scroll_bar);
        assert!(reloaded.thumbnail.pin_scroll_bar);

        // pinScrollBar 만 켜져 있어도 normalize 시 showScrollBar 가 함께 켜진다.
        write(
            &dir,
            r#"{ "thumbnail": { "showScrollBar": false, "pinScrollBar": true } }"#,
        );
        let normalized = store(&dir).load().clone();
        assert!(normalized.thumbnail.pin_scroll_bar);
        assert!(normalized.thumbnail.show_scroll_bar);
    }

    #[test]
    fn old_settings_switch_wheel_to_navigation_once() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir, r#"{ "display": { "mouseWheel": "Zoom" } }"#);
        let migrated = store(&dir).load().clone();
        assert_eq!(migrated.display.mouse_wheel, MouseWheelAction::Navigate);
        assert_eq!(migrated.version, ViewerSettings::CURRENT_VERSION);

        write(
            &dir,
            r#"{ "version": 2, "display": { "mouseWheel": "Zoom" } }"#,
        );
        assert_eq!(
            store(&dir).load().display.mouse_wheel,
            MouseWheelAction::Zoom
        );
    }

    #[test]
    fn old_default_smooth_strength_is_lowered_once() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            r#"{ "version": 2, "filter": { "smoothSigma": 0.8 } }"#,
        );
        assert_eq!(
            store(&dir).load().filter.smooth_sigma,
            FilterSettings::DEFAULT_SMOOTH_SIGMA
        );

        write(
            &dir,
            r#"{ "version": 2, "filter": { "smoothSigma": 1.2 } }"#,
        );
        assert_eq!(store(&dir).load().filter.smooth_sigma, 1.2);

        write(
            &dir,
            r#"{ "version": 3, "filter": { "smoothSigma": 0.8 } }"#,
        );
        assert_eq!(store(&dir).load().filter.smooth_sigma, 0.8);
    }

    #[test]
    fn null_sections_comments_and_trailing_commas_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            "{ // 주석\n \"window\": null, \"thumbnail\": { \"size\": 1000, }, }",
        );
        let r = store(&dir).load().clone();
        assert_eq!(r.window, WindowSettings::default());
        assert_eq!(r.thumbnail.size, 256);
    }

    #[test]
    fn save_keeps_values_changed_by_another_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir);
        let mut b = store(&dir);
        a.load();
        b.load();

        a.current_mut().thumbnail.size = 200;
        a.save().unwrap();

        // B 는 다른 값만 바꿨다: A 가 바꾼 썸네일 크기를 지우지 않는다.
        b.current_mut().display.background = ViewerBackground::White;
        b.save().unwrap();

        let r = store(&dir).load().clone();
        assert_eq!(r.thumbnail.size, 200);
        assert_eq!(r.display.background, ViewerBackground::White);
    }

    #[test]
    fn save_preserves_unknown_properties_in_file() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir,
            r#"{ "version": 3, "display": { "futureOption": 7 }, "other": [1] }"#,
        );
        let mut s = store(&dir);
        s.load();
        s.current_mut().display.comic_mode = true;
        s.save().unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(s.path()).unwrap()).unwrap();
        assert_eq!(v["display"]["futureOption"], 7);
        assert_eq!(v["display"]["comicMode"], true);
        assert_eq!(v["other"], json!([1]));
    }

    #[test]
    fn merge_applies_only_my_changes() {
        let base = json!({ "a": 1, "o": { "x": 1, "y": 1 }, "arr": [1] });
        let mine = json!({ "a": 1, "o": { "x": 2, "y": 1 }, "arr": [1], "n": 5 });
        let theirs = json!({ "a": 9, "o": { "x": 1, "y": 3 }, "arr": [2] });
        let merged = merge(
            base.as_object(),
            mine.as_object().unwrap(),
            theirs.as_object().unwrap(),
        );
        assert_eq!(
            Value::Object(merged),
            json!({ "a": 9, "o": { "x": 2, "y": 3 }, "arr": [2], "n": 5 })
        );
    }
}
