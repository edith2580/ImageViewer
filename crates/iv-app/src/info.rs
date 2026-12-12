//! 화면에 쓰는 글 (C# `MainViewModel` 의 정보 패널 · 위치 · 제목 · 프레임 정보).

use iv_core::transform::ImageTransform;
use iv_core::{
    CivilDateTime, ColorManagementMode, ComicReadingDirection, DisplayMode, ImageFilter, ImageInfo,
    MetadataItem, Timestamp, file_size,
};
use iv_core::{t, tf};
use iv_decode::DecodedImage;

/// 이미지가 없을 때의 안내.
pub fn placeholder_text() -> &'static str {
    t!("viewer.placeholder")
}

/// 천 단위 쉼표 (C# `N0`).
pub fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn display_mode_name(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Original => t!("display_mode.original"),
        DisplayMode::FitWidth => t!("display_mode.fit_width"),
        DisplayMode::FitHeight => t!("display_mode.fit_height"),
        DisplayMode::Fill => t!("display_mode.fill"),
    }
}

pub fn filter_name(filter: ImageFilter) -> &'static str {
    iv_decode::filter_display_name(filter)
}

pub fn color_mode_name(mode: ColorManagementMode) -> &'static str {
    match mode {
        ColorManagementMode::Srgb => "sRGB",
        ColorManagementMode::DisplayP3 => t!("color_mode.display_p3"),
        ColorManagementMode::AdobeRgb => t!("color_mode.adobe_rgb"),
        ColorManagementMode::Auto => t!("color_mode.auto"),
    }
}

pub fn comic_direction_text(direction: ComicReadingDirection) -> &'static str {
    match direction {
        ComicReadingDirection::RightToLeft => t!("comic.right_to_left"),
        ComicReadingDirection::LeftToRight => t!("comic.left_to_right"),
    }
}

/// 하단 바의 위치 글.
pub fn position_text(
    index: Option<usize>,
    count: usize,
    page: Option<(usize, usize)>,
    comic: Option<(usize, Option<usize>)>,
) -> String {
    let Some(index) = index else {
        return String::new();
    };
    if let Some((first, second)) = comic {
        return match second {
            Some(second) => format!(
                "{}-{} / {}",
                group(first as u64 + 1),
                group(second as u64 + 1),
                group(count as u64)
            ),
            None => format!("{} / {}", group(first as u64 + 1), group(count as u64)),
        };
    }
    let mut text = format!("{} / {}", group(index as u64 + 1), group(count as u64));
    if let Some((p, n)) = page
        && n > 1
    {
        text.push_str(&tf!("info.page_suffix", page = p + 1, count = n));
    }
    text
}

/// 창 제목: "{이름} - {소스} - ImageViewer".
pub fn window_title(names: &[&str], source_name: Option<&str>) -> String {
    match (names.is_empty(), source_name) {
        (false, Some(source)) => format!("{} - {} - ImageViewer", names.join(" · "), source),
        (true, Some(source)) => format!("{source} - ImageViewer"),
        _ => "ImageViewer".to_owned(),
    }
}

pub fn format_civil(t: &CivilDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 수정 날짜를 지역 시각으로.
pub fn format_timestamp(t: &Timestamp) -> String {
    match t {
        Timestamp::Local(civil) => format_civil(civil),
        Timestamp::System(time) => {
            let local: chrono::DateTime<chrono::Local> = (*time).into();
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        }
    }
}

/// 정보 패널의 "색 관리" 내용.
#[derive(Clone, Debug)]
pub struct ColorPanelInfo {
    pub mode: String,
    pub status: String,
}

pub fn build_info_items(
    info: &ImageInfo,
    decoded: Option<&DecodedImage>,
    transform: ImageTransform,
    color: Option<&ColorPanelInfo>,
) -> Vec<MetadataItem> {
    let mut items = vec![
        MetadataItem::header(t!("menu.file")),
        MetadataItem::new(t!("info.name"), info.display_path()),
    ];
    items.push(MetadataItem::new(
        t!("common.size"),
        tf!(
            "info.file_size",
            size = file_size::format(info.size as i64),
            bytes = group(info.size)
        ),
    ));
    if let Some(modified) = &info.modified_at {
        items.push(MetadataItem::new(
            t!("info.modified"),
            format_timestamp(modified),
        ));
    }
    let Some(decoded) = decoded else {
        return items;
    };

    items.push(MetadataItem::header(t!("info.image")));
    items.push(MetadataItem::new(
        t!("info.resolution"),
        format!(
            "{} × {}",
            group(decoded.original_width as u64),
            group(decoded.original_height as u64)
        ),
    ));
    items.push(MetadataItem::new(t!("info.format"), decoded.format));
    if decoded.page_count > 1 {
        items.push(MetadataItem::new(
            t!("info.page"),
            format!("{} / {}", decoded.page_index + 1, decoded.page_count),
        ));
    }
    if decoded.is_animated() {
        items.push(MetadataItem::new(
            t!("info.frames"),
            tf!("info.frame_count", count = decoded.frame_count()),
        ));
    }
    if !transform.is_identity() {
        items.push(MetadataItem::new(
            t!("info.transform"),
            transform.describe(),
        ));
    }

    items.push(MetadataItem::header(t!("menu.view.color_management")));
    if let Some(color) = color {
        items.push(MetadataItem::new(t!("info.color_mode"), color.mode.clone()));
    }
    items.push(MetadataItem::new(
        t!("info.output_profile"),
        color.map_or_else(|| decoded.output.name().to_owned(), |c| c.status.clone()),
    ));
    items.push(MetadataItem::new(
        t!("info.image_profile"),
        decoded
            .source_color_profile
            .clone()
            .unwrap_or_else(|| t!("info.no_profile").to_owned()),
    ));

    if !decoded.exif.is_empty() {
        items.push(MetadataItem::header("EXIF"));
        items.extend(decoded.exif.iter().cloned());
    }
    if !decoded.metadata.is_empty() {
        let mut header = MetadataItem::header(t!("info.metadata"));
        header.is_copyable = true;
        items.push(header);
        items.extend(decoded.metadata.iter().cloned());
    }
    items
}

/// 정보 패널의 메타 정보 항목을 클릭했을 때 복사할 글. 제목이면 구역 전체. 복사할 수 없으면 None.
pub fn metadata_copy_text(items: &[MetadataItem], clicked: &MetadataItem) -> Option<String> {
    if !clicked.is_copyable {
        return None;
    }
    let text = if clicked.is_header {
        items
            .iter()
            .filter(|i| i.is_copyable && !i.is_header)
            .map(|i| format!("{}: {}", i.label, i.copy_value()))
            .collect::<Vec<_>>()
            .join("\n\n")
    } else {
        clicked.copy_value().to_owned()
    };
    if text.is_empty() {
        None
    } else if cfg!(windows) {
        Some(text.replace('\n', "\r\n"))
    } else {
        Some(text)
    }
}

/// 애니메이션 프레임 정보 (왼쪽 아래 표시).
pub fn format_animation_info(
    index: usize,
    delays_ms: &[u32],
    width: u32,
    height: u32,
    format: &str,
) -> String {
    let count = delays_ms.len();
    let elapsed: u64 = delays_ms.iter().take(index).map(|&d| d as u64).sum();
    let total: u64 = delays_ms.iter().map(|&d| d as u64).sum();
    let delay = delays_ms.get(index).copied().unwrap_or(0);
    tf!(
        "info.animation_status",
        frame = index + 1,
        count = count,
        time = format!("{:.2}", elapsed as f64 / 1000.0),
        total = format!("{:.2}", total as f64 / 1000.0),
        delay = delay,
        width = group(width as u64),
        height = group(height as u64),
        format = format
    )
}

/// 정지 이미지로 그렸을 때의 프레임 정보 (재생을 끈 애니메이션 · 다중 페이지). 해당 없으면 None.
pub fn static_frame_info(decoded: &DecodedImage) -> Option<String> {
    if decoded.is_animated() {
        Some(format_animation_info(
            0,
            decoded.frame_delays_ms(),
            decoded.width(),
            decoded.height(),
            decoded.format,
        ))
    } else if decoded.page_count > 1 {
        Some(tf!(
            "info.page_status",
            page = decoded.page_index + 1,
            count = decoded.page_count,
            width = group(decoded.width() as u64),
            height = group(decoded.height() as u64),
            format = decoded.format
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(1234567), "1,234,567");
    }

    #[test]
    fn position_texts() {
        assert_eq!(position_text(None, 0, None, None), "");
        assert_eq!(position_text(Some(0), 1200, None, None), "1 / 1,200");
        assert_eq!(
            position_text(Some(4), 10, Some((1, 3)), None),
            "5 / 10  ·  2/3쪽"
        );
        assert_eq!(position_text(Some(4), 10, Some((0, 1)), None), "5 / 10");
        assert_eq!(
            position_text(Some(2), 10, None, Some((2, Some(3)))),
            "3-4 / 10"
        );
        assert_eq!(position_text(Some(9), 10, None, Some((9, None))), "10 / 10");
    }

    #[test]
    fn titles() {
        assert_eq!(window_title(&[], None), "ImageViewer");
        assert_eq!(
            window_title(&["a.jpg"], Some("folder")),
            "a.jpg - folder - ImageViewer"
        );
        assert_eq!(
            window_title(&["2.jpg", "1.jpg"], Some("book.zip")),
            "2.jpg · 1.jpg - book.zip - ImageViewer"
        );
    }

    #[test]
    fn animation_info() {
        assert_eq!(
            format_animation_info(1, &[100, 200, 300], 1920, 1080, "GIF"),
            "프레임 2 / 3 \n0.10 / 0.60초  ·  지연 200ms\n1,920 × 1,080  ·  GIF"
        );
    }

    #[test]
    fn metadata_copy() {
        let mut header = MetadataItem::header("메타 정보");
        header.is_copyable = true;
        let mut a = MetadataItem::new("XMP", "짧게…");
        a.is_copyable = true;
        a.full_value = Some("길게 전체".into());
        let mut b = MetadataItem::new("Comment", "x");
        b.is_copyable = true;
        let other = MetadataItem::new("이름", "a.jpg");
        let items = vec![other.clone(), header.clone(), a.clone(), b];
        assert_eq!(metadata_copy_text(&items, &other), None);
        assert_eq!(metadata_copy_text(&items, &a).as_deref(), Some("길게 전체"));
        let all = metadata_copy_text(&items, &header).unwrap();
        let nl = if cfg!(windows) { "\r\n" } else { "\n" };
        assert_eq!(all, format!("XMP: 길게 전체{nl}{nl}Comment: x"));
    }

    #[test]
    fn civil_time() {
        let t = CivilDateTime {
            year: 2024,
            month: 3,
            day: 5,
            hour: 7,
            minute: 8,
            second: 9,
        };
        assert_eq!(format_civil(&t), "2024-03-05 07:08:09");
    }
}
