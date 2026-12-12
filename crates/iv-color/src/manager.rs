//! 화면 색 관리 (C# `ColorManagementService`): 설정과 모니터 정보로 출력 색 공간을 정한다.
//! 바뀌면 [`ColorManager::generation`] 이 올라가고 등록한 알림이 불린다
//! (디코딩 캐시 · 렌더링 · 썸네일을 새 색 공간으로 다시 만들게 한다).

use iv_core::{t, tf};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use iv_core::ColorManagementMode;

use crate::profile::{OutputColorProfile, looks_like_srgb};

/// 창이 있는 모니터의 색 정보.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayColorInfo {
    /// 모니터에 지정된 ICC 프로필 데이터 (없으면 None).
    pub monitor_icc: Option<Arc<[u8]>>,
    /// 프로필 파일 이름 (Windows).
    pub monitor_profile_file: Option<String>,
    /// 운영체제가 앱 화면을 sRGB 로 보고 색을 맞추는 중이면 그 이유 (Windows 자동 색 관리 · HDR).
    pub os_managed_reason: Option<String>,
}

impl DisplayColorInfo {
    pub fn unknown() -> Self {
        Self::default()
    }
}

/// 설정과 모니터 정보로 출력 색 공간과 설명을 정한다.
pub fn resolve(
    mode: ColorManagementMode,
    display: &DisplayColorInfo,
) -> (OutputColorProfile, String) {
    match mode {
        ColorManagementMode::Srgb => return (OutputColorProfile::srgb(), "sRGB".into()),
        ColorManagementMode::DisplayP3 => {
            return (
                OutputColorProfile::display_p3(),
                t!("color.display_p3_manual").into(),
            );
        }
        ColorManagementMode::AdobeRgb => {
            return (
                OutputColorProfile::adobe_rgb(),
                t!("color.adobe_rgb_manual").into(),
            );
        }
        ColorManagementMode::Auto => {}
    }

    if let Some(reason) = &display.os_managed_reason {
        // 이유 문구 뒤에 조사를 붙이지 않도록 "… 켜짐" 으로 쓴다 (예: "sRGB (Windows 자동 색 관리 켜짐)").
        return (
            OutputColorProfile::srgb(),
            tf!("color.srgb_reason_on", reason = reason),
        );
    }
    let Some(icc) = &display.monitor_icc else {
        return (
            OutputColorProfile::srgb(),
            t!("color.srgb_no_monitor_profile").into(),
        );
    };
    let fallback = display
        .monitor_profile_file
        .as_deref()
        .and_then(|f| Path::new(f).file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| t!("color.monitor").into());
    let Some(monitor) = OutputColorProfile::from_icc(icc, &fallback) else {
        return (
            OutputColorProfile::srgb(),
            t!("color.srgb_unreadable_monitor_profile").into(),
        );
    };
    if looks_like_srgb(
        Some(monitor.name()),
        display.monitor_profile_file.as_deref(),
    ) {
        let status = tf!("color.srgb_monitor_profile", name = monitor.name());
        return (OutputColorProfile::srgb(), status);
    }
    let status = tf!("color.monitor_profile", name = monitor.name());
    (monitor, status)
}

type Listener = Box<dyn Fn() + Send + Sync>;

struct State {
    mode: ColorManagementMode,
    display: DisplayColorInfo,
    current: OutputColorProfile,
    status: String,
}

/// 출력 색 공간을 관리한다. 여러 스레드에서 읽는다 (디코딩 · 썸네일).
pub struct ColorManager {
    state: Mutex<State>,
    generation: AtomicU64,
    listeners: Mutex<Vec<Listener>>,
}

impl Default for ColorManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorManager {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                mode: ColorManagementMode::Auto,
                display: DisplayColorInfo::unknown(),
                current: OutputColorProfile::srgb(),
                status: "sRGB".into(),
            }),
            generation: AtomicU64::new(0),
            listeners: Mutex::new(Vec::new()),
        }
    }

    /// 지금 이미지를 변환할 색 공간.
    pub fn current(&self) -> OutputColorProfile {
        self.state.lock().unwrap().current.clone()
    }

    /// 메뉴 · 정보 패널에 보여 줄 설명 (예: "모니터 프로필: DELL U2723QE").
    pub fn status_text(&self) -> String {
        self.state.lock().unwrap().status.clone()
    }

    pub fn mode(&self) -> ColorManagementMode {
        self.state.lock().unwrap().mode
    }

    /// 출력 색 공간이 바뀔 때마다 1 씩 오른다.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// 출력 색 공간이 바뀌면 불린다 (UI 스레드가 아닐 수 있다).
    pub fn on_changed(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.listeners.lock().unwrap().push(Box::new(listener));
    }

    /// 방식을 바꾼다. 출력 색 공간이 바뀌었으면 true.
    pub fn set_mode(&self, mode: ColorManagementMode) -> bool {
        let changed = {
            let mut state = self.state.lock().unwrap();
            state.mode = mode;
            Self::apply(&mut state)
        };
        self.notify(changed)
    }

    /// 창이 있는 모니터 정보를 바꾼다 (창 이동 · 활성화마다 불린다). 출력 색 공간이 바뀌었으면 true.
    pub fn set_display(&self, display: DisplayColorInfo) -> bool {
        let changed = {
            let mut state = self.state.lock().unwrap();
            // 같은 모니터 정보면 다시 계산하지 않는다.
            if state.display == display {
                return false;
            }
            state.display = display;
            Self::apply(&mut state)
        };
        self.notify(changed)
    }

    fn apply(state: &mut State) -> bool {
        let (profile, status) = resolve(state.mode, &state.display);
        let changed = profile.key() != state.current.key();
        state.current = profile;
        state.status = status;
        changed
    }

    fn notify(&self, changed: bool) -> bool {
        if changed {
            self.generation.fetch_add(1, Ordering::AcqRel);
            for listener in self.listeners.lock().unwrap().iter() {
                listener();
            }
        }
        changed
    }
}
