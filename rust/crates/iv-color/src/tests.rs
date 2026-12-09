//! C# `ColorManagementTests` 를 옮긴 것.
//! 기준값: sRGB 빨강(255,0,0) = Display P3 (234,51,35), Adobe RGB (219,0,0).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use iv_core::ColorManagementMode;

use super::*;
use crate::display::{describe_advanced_color, describe_advanced_color2};

fn solid(r: u8, g: u8, b: u8) -> Vec<u8> {
    [r, g, b, 200].repeat(16)
}

fn assert_near(expected: (u8, u8, u8), pixels: &[u8], tolerance: i32) {
    let actual = (pixels[0], pixels[1], pixels[2]);
    let close = |a: u8, b: u8| (a as i32 - b as i32).abs() <= tolerance;
    assert!(
        close(expected.0, actual.0) && close(expected.1, actual.1) && close(expected.2, actual.2),
        "예상 {expected:?}, 실제 {actual:?}"
    );
}

fn monitor(icc: &[u8], file: &str, reason: Option<&str>) -> DisplayColorInfo {
    DisplayColorInfo {
        monitor_icc: Some(icc.into()),
        monitor_profile_file: Some(file.into()),
        os_managed_reason: reason.map(Into::into),
    }
}

#[test]
fn built_in_profiles_are_valid_rgb_icc() {
    let p3 = OutputColorProfile::display_p3();
    let icc = p3.icc().expect("P3 has ICC");
    assert_eq!(icc_description(icc).as_deref(), Some("Display P3"));
    let parsed = OutputColorProfile::from_icc(icc, "x").unwrap();
    assert_eq!(parsed.name(), "Display P3");
    assert_ne!(OutputColorProfile::srgb().key(), p3.key());
    assert!(OutputColorProfile::srgb().is_srgb());
    assert!(!OutputColorProfile::adobe_rgb().is_srgb());
    assert_eq!(OutputColorProfile::adobe_rgb().name(), "Adobe RGB (1998)");
}

#[test]
fn untagged_srgb_is_converted_to_the_output_space() {
    for (mode, expected) in [
        (ColorManagementMode::DisplayP3, (234, 51, 35)),
        (ColorManagementMode::AdobeRgb, (219, 0, 0)),
        (ColorManagementMode::Srgb, (255, 0, 0)),
    ] {
        let (output, _) = resolve(mode, &DisplayColorInfo::unknown());
        let mut pixels = solid(255, 0, 0);
        let outcome = convert_rgba8(&mut pixels, None, &output);
        assert_eq!(outcome.source_profile, None); // 프로필 없음 = sRGB 로 간주
        assert_near(expected, &pixels, 2);
        assert_eq!(pixels[3], 200, "알파는 그대로");
    }
}

#[test]
fn neutral_gray_stays_neutral_in_display_p3() {
    let mut pixels = solid(128, 128, 128);
    convert_rgba8(&mut pixels, None, &OutputColorProfile::display_p3());
    assert_near((128, 128, 128), &pixels, 2);
}

#[test]
fn wide_gamut_photo_keeps_its_colors_on_a_wide_gamut_output() {
    let p3 = OutputColorProfile::display_p3();
    let p3_icc = p3.icc().unwrap().clone();

    // 광색역 출력: 그대로 P3 빨강
    let mut on_p3 = solid(255, 0, 0);
    let outcome = convert_rgba8(&mut on_p3, Some(&p3_icc), &p3);
    assert_eq!(outcome.source_profile.as_deref(), Some("Display P3"));
    assert!(!outcome.converted);
    assert_near((255, 0, 0), &on_p3, 0);

    // sRGB 출력: sRGB 범위로 줄어든다
    let mut on_srgb = solid(255, 0, 0);
    convert_rgba8(&mut on_srgb, Some(&p3_icc), &OutputColorProfile::srgb());
    assert!(
        on_srgb[0] >= 250 && on_srgb[1] <= 10 && on_srgb[2] <= 10,
        "{on_srgb:?}"
    );

    // 같은 사진의 중간 빨강은 sRGB 에서 P3 보다 강한 값으로 바뀐다 (색역 차이)
    let mut mid = solid(200, 50, 50);
    convert_rgba8(&mut mid, Some(&p3_icc), &OutputColorProfile::srgb());
    assert!(mid[0] > 200, "{mid:?}");
}

#[test]
fn large_images_are_converted_in_parallel_chunks() {
    let mut pixels = [255u8, 0, 0, 255].repeat(300_000);
    convert_rgba8(&mut pixels, None, &OutputColorProfile::display_p3());
    for px in pixels.as_chunks::<4>().0.iter().step_by(9_973) {
        assert_near((234, 51, 35), px, 2);
    }
}

#[test]
fn broken_source_profiles_are_reported_but_not_applied() {
    let mut pixels = solid(10, 20, 30);
    let outcome = convert_rgba8(&mut pixels, Some(&[1, 2, 3]), &OutputColorProfile::srgb());
    assert_eq!(
        outcome.source_profile.as_deref(),
        Some("(읽을 수 없는 프로필)")
    );
    assert_near((10, 20, 30), &pixels, 0);
}

#[test]
fn cmyk_without_profile_uses_the_simple_formula() {
    // C=0 M=255 Y=255 K=0 → 빨강
    let (rgba, outcome) =
        cmyk_to_rgba8(&[0, 255, 255, 0], None, false, &OutputColorProfile::srgb());
    assert_eq!(rgba, vec![255, 0, 0, 255]);
    assert!(outcome.source_profile.is_none());
    // Adobe JPEG 처럼 반전된 값
    let (rgba, _) = cmyk_to_rgba8(&[255, 0, 0, 255], None, true, &OutputColorProfile::srgb());
    assert_eq!(rgba, vec![255, 0, 0, 255]);
    // 50% 검정
    let (rgba, _) = cmyk_to_rgba8(&[0, 0, 0, 128], None, false, &OutputColorProfile::srgb());
    assert_eq!(&rgba[..3], &[127, 127, 127]);
}

#[test]
fn auto_follows_the_monitor_profile_unless_the_os_manages_color() {
    let adobe = OutputColorProfile::adobe_rgb().icc().unwrap().clone();
    let (wide, status) = resolve(
        ColorManagementMode::Auto,
        &monitor(&adobe, "Monitor.icm", None),
    );
    assert!(!wide.is_srgb());
    assert!(status.contains("모니터 프로필"), "{status}");
    assert_eq!(status, "모니터 프로필: Adobe RGB (1998)");

    let (managed, managed_status) = resolve(
        ColorManagementMode::Auto,
        &monitor(&adobe, "Monitor.icm", Some("Windows 자동 색 관리")),
    );
    assert!(managed.is_srgb());
    assert_eq!(managed_status, "sRGB (Windows 자동 색 관리 켜짐)");

    // 이름이 sRGB 인 모니터 프로필은 변환하지 않는다
    let (srgb_monitor, status) = resolve(
        ColorManagementMode::Auto,
        &monitor(&adobe, "sRGB Color Space Profile.icm", None),
    );
    assert!(srgb_monitor.is_srgb());
    assert!(status.starts_with("sRGB (모니터 프로필"), "{status}");

    assert_eq!(
        resolve(ColorManagementMode::Auto, &DisplayColorInfo::unknown()).1,
        "sRGB (모니터 색 프로필 없음)"
    );
    let (broken, status) = resolve(
        ColorManagementMode::Auto,
        &monitor(&[1, 2, 3], "broken.icm", None),
    );
    assert!(broken.is_srgb());
    assert_eq!(status, "sRGB (모니터 색 프로필을 읽을 수 없음)");

    // 직접 고른 방식은 모니터 정보와 관계없다
    let hdr = DisplayColorInfo {
        os_managed_reason: Some("Windows HDR".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve(ColorManagementMode::DisplayP3, &hdr).0.key(),
        OutputColorProfile::display_p3().key()
    );
}

#[test]
fn monitor_profile_without_description_uses_the_file_name() {
    // 설명 태그 없는 RGB 프로필
    let curve = lcms2::ToneCurve::new(2.2);
    let profile = lcms2::Profile::new_rgb(
        &lcms2::CIExyY {
            x: 0.3127,
            y: 0.329,
            Y: 1.0,
        },
        &lcms2::CIExyYTRIPLE {
            Red: lcms2::CIExyY {
                x: 0.7,
                y: 0.29,
                Y: 1.0,
            },
            Green: lcms2::CIExyY {
                x: 0.17,
                y: 0.79,
                Y: 1.0,
            },
            Blue: lcms2::CIExyY {
                x: 0.13,
                y: 0.05,
                Y: 1.0,
            },
        },
        &[&curve, &curve, &curve],
    )
    .unwrap();
    let mut profile = profile;
    profile.remove_tag(lcms2::TagSignature::ProfileDescriptionTag);
    let icc = profile.icc().unwrap();
    let (output, status) = resolve(
        ColorManagementMode::Auto,
        &monitor(
            &icc,
            "C:/Windows/System32/spool/drivers/color/WideMonitor.icm",
            None,
        ),
    );
    assert_eq!(output.name(), "WideMonitor");
    assert_eq!(status, "모니터 프로필: WideMonitor");
    assert!(output.key().starts_with("icc:"));
}

#[test]
fn changed_is_raised_only_when_the_output_changes() {
    let manager = ColorManager::new();
    let changes = Arc::new(AtomicUsize::new(0));
    let counter = changes.clone();
    manager.on_changed(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });

    manager.set_mode(ColorManagementMode::Auto);
    manager.set_display(DisplayColorInfo::unknown());
    assert_eq!(changes.load(Ordering::SeqCst), 0); // 계속 sRGB

    let adobe = OutputColorProfile::adobe_rgb().icc().unwrap().clone();
    assert!(manager.set_display(monitor(&adobe, "Monitor.icm", None)));
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    assert!(!manager.set_display(monitor(&adobe, "Monitor.icm", None))); // 같은 모니터
    assert_eq!(changes.load(Ordering::SeqCst), 1);

    assert!(manager.set_mode(ColorManagementMode::Srgb));
    assert_eq!(changes.load(Ordering::SeqCst), 2);
    assert!(manager.current().is_srgb());
    assert_eq!(manager.generation(), 2);
    assert_eq!(manager.status_text(), "sRGB");
}

#[test]
fn windows_manages_color_only_when_advanced_color_is_on() {
    for (value, managed) in [
        (0b0000, false),
        (0b0001, false), // 지원만 함
        (0b0101, false), // 지원 + 광색역 강제지만 꺼져 있음
        (0b0011, true),
        (0b0111, true),
    ] {
        assert_eq!(
            describe_advanced_color(value).is_some(),
            managed,
            "{value:#b}"
        );
    }
}

#[test]
fn windows_11_color_mode_is_described() {
    assert_eq!(describe_advanced_color2(0b01, 1), None); // 작동 중이 아님
    assert_eq!(describe_advanced_color2(0b11, 0), None); // SDR
    assert_eq!(
        describe_advanced_color2(0b11, 1),
        Some("Windows 자동 색 관리")
    );
    assert_eq!(describe_advanced_color2(0b11, 2), Some("Windows HDR"));
}

#[test]
fn srgb_name_check_matches_description_or_file_name() {
    assert!(looks_like_srgb(Some("sRGB IEC61966-2.1"), None));
    assert!(looks_like_srgb(
        None,
        Some(r"C:\color\sRGB Color Space Profile.icm")
    ));
    assert!(!looks_like_srgb(Some("DELL U2723QE"), Some("U2723QE.icm")));
    assert!(!looks_like_srgb(None, None));
}

#[cfg(windows)]
#[test]
fn reading_the_desktop_window_monitor_does_not_fail() {
    // 실제 값은 PC 마다 다르다. 호출이 안전하게 끝나는지만 본다.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDesktopWindow() -> isize;
    }
    // SAFETY: 인자 없는 Win32 함수.
    let hwnd = unsafe { GetDesktopWindow() };
    let _ = display::read_for_window(hwnd);
}
