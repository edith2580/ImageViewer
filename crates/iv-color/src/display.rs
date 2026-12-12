//! 창이 있는 모니터의 색 프로필을 읽는다 (C# `DisplayColorReader`).
//! - Windows: 모니터에 지정된 ICC 프로필. 자동 색 관리(ACM) 나 HDR 이 켜져 있으면
//!   Windows 가 앱 화면을 sRGB 로 보고 직접 색을 맞추므로 그 사실도 알려 준다.
//! - macOS: 창이 있는 화면의 색 공간 ICC. 창 핸들이 필요해 UI(3단계)에서 붙인다.
//! - 그 밖(Linux): 알 수 없음 (sRGB 로 표시).

use crate::manager::DisplayColorInfo;
use iv_core::t;

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO.value` 비트: 0 지원, 1 켜짐, 2 광색역 강제, 3 정책으로 꺼짐.
/// "켜짐"일 때만 Windows 가 색을 맞춘다 (광색역 강제 비트는 켜졌을 때의 방식일 뿐이다).
pub fn describe_advanced_color(value: u32) -> Option<&'static str> {
    (value & 0b10 != 0).then_some(t!("color.windows_advanced_color"))
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` (Windows 11 24H2 이상):
/// value 비트 1 = 고급 색 작동 중, activeColorMode 0 SDR · 1 광색역(WCG) · 2 HDR.
pub fn describe_advanced_color2(value: u32, active_color_mode: i32) -> Option<&'static str> {
    if value & 0b10 == 0 {
        return None;
    }
    match active_color_mode {
        1 => Some(t!("color.windows_auto_color")),
        2 => Some("Windows HDR"),
        _ => None,
    }
}

/// 창(HWND)이 있는 모니터의 색 정보. 읽지 못하면 [`DisplayColorInfo::unknown`].
#[cfg(windows)]
pub fn read_for_window(hwnd: isize) -> DisplayColorInfo {
    windows::read(hwnd as _).unwrap_or_default()
}

#[cfg(not(windows))]
pub fn read_for_window(_hwnd: isize) -> DisplayColorInfo {
    DisplayColorInfo::unknown()
}

#[cfg(windows)]
mod windows {
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr::null;

    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::{HWND, LUID};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateDCW, DeleteDC, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
        MonitorFromWindow,
    };
    use windows_sys::Win32::UI::ColorSystem::GetICMProfileW;

    use super::{DisplayColorInfo, describe_advanced_color, describe_advanced_color2};

    /// `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2` (windows-sys 에 아직 없다).
    const GET_ADVANCED_COLOR_INFO_2: i32 = 15;

    #[repr(C)]
    struct AdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
        color_encoding: u32,
        bits_per_color_channel: u32,
        active_color_mode: i32,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    pub(super) fn read(hwnd: HWND) -> Option<DisplayColorInfo> {
        // SAFETY: 운영체제 함수에 올바른 크기의 구조체를 넘긴다.
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if monitor.is_null() {
                return None;
            }
            let mut info: MONITORINFOEXW = zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, &mut info as *mut _ as *mut _) == 0 {
                return None;
            }
            let device = from_wide(&info.szDevice);
            let profile_path = monitor_profile_path(&device);
            let icc = profile_path
                .as_deref()
                .and_then(|p| std::fs::read(p).ok())
                .map(Into::into);
            Some(DisplayColorInfo {
                monitor_icc: icc,
                monitor_profile_file: profile_path.as_deref().and_then(|p| {
                    Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                }),
                os_managed_reason: advanced_color_state(&device).map(str::to_owned),
            })
        }
    }

    /// 모니터(\\.\DISPLAYn)에 지정된 기본 ICC 프로필 경로.
    unsafe fn monitor_profile_path(device: &str) -> Option<String> {
        // SAFETY: 만든 DC 는 이 함수 안에서 지운다.
        unsafe {
            let driver = wide("DISPLAY");
            let device_w = wide(device);
            let dc = CreateDCW(driver.as_ptr(), device_w.as_ptr(), null(), null());
            if dc.is_null() {
                return None;
            }
            let mut size: u32 = 260;
            let mut name = vec![0u16; size as usize];
            let mut ok = GetICMProfileW(dc, &mut size, name.as_mut_ptr()) != 0;
            if !ok && size as usize > name.len() {
                name = vec![0u16; size as usize];
                ok = GetICMProfileW(dc, &mut size, name.as_mut_ptr()) != 0;
            }
            DeleteDC(dc);
            ok.then(|| from_wide(&name))
        }
    }

    fn header(kind: i32, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: kind,
            size: size as u32,
            adapterId: adapter,
            id,
        }
    }

    /// 이 모니터에서 Windows 가 앱 화면의 색을 맞추는 중이면 그 이름.
    unsafe fn advanced_color_state(device: &str) -> Option<&'static str> {
        // SAFETY: 각 요청 구조체의 header.size 를 실제 크기로 채운다.
        unsafe {
            let (adapter, id) = find_target(device)?;
            let mut info2 = AdvancedColorInfo2 {
                header: header(
                    GET_ADVANCED_COLOR_INFO_2,
                    size_of::<AdvancedColorInfo2>(),
                    adapter,
                    id,
                ),
                value: 0,
                color_encoding: 0,
                bits_per_color_channel: 0,
                active_color_mode: 0,
            };
            if DisplayConfigGetDeviceInfo(&mut info2.header) == 0 {
                return describe_advanced_color2(info2.value, info2.active_color_mode);
            }
            let mut info: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = zeroed();
            info.header = header(
                DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(),
                adapter,
                id,
            );
            if DisplayConfigGetDeviceInfo(&mut info.header) == 0 {
                return describe_advanced_color(info.Anonymous.value);
            }
            None
        }
    }

    /// 모니터(\\.\DISPLAYn)를 출력하는 디스플레이 경로의 대상(어댑터, ID).
    unsafe fn find_target(device: &str) -> Option<(LUID, u32)> {
        // SAFETY: 버퍼 크기를 먼저 묻고 그만큼 할당한다.
        unsafe {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
                != 0
            {
                return None;
            }
            let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> =
                (0..path_count).map(|_| zeroed()).collect();
            let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> =
                (0..mode_count).map(|_| zeroed()).collect();
            if QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            ) != 0
            {
                return None;
            }
            for path in paths.iter().take(path_count as usize) {
                let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = zeroed();
                source.header = header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                    path.sourceInfo.adapterId,
                    path.sourceInfo.id,
                );
                if DisplayConfigGetDeviceInfo(&mut source.header) == 0
                    && from_wide(&source.viewGdiDeviceName).eq_ignore_ascii_case(device)
                {
                    return Some((path.targetInfo.adapterId, path.targetInfo.id));
                }
            }
            None
        }
    }
}
