//! 정보 패널에 보여 줄 EXIF 항목 (C# `ExifReader`). 값이 없는 항목은 건너뛴다.

use exif::{Context, Exif, Field, In, Tag, Value};
use iv_core::MetadataItem;
use iv_core::{t, tf};

/// TIFF 헤더(II* / MM*)로 시작하는 EXIF 데이터를 읽는다. JPEG APP1 처럼 "Exif\0\0" 이 앞에 있어도 된다.
pub(crate) fn parse(raw: &[u8]) -> Option<Exif> {
    let body = raw.strip_prefix(b"Exif\0\0").unwrap_or(raw);
    exif::Reader::new().read_raw(body.to_vec()).ok()
}

/// EXIF 방향 (1 ~ 8). 없거나 이상하면 1.
pub(crate) fn orientation(exif: &Exif) -> u8 {
    exif.get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|v| (1..=8).contains(v))
        .map_or(1, |v| v as u8)
}

pub(crate) fn field(exif: &Exif, tag: Tag) -> Option<&Field> {
    exif.get_field(tag, In::PRIMARY)
}

/// ASCII 값 (여러 개면 첫 번째). 끝의 NUL · 공백은 뗀다.
pub(crate) fn ascii(exif: &Exif, tag: Tag) -> Option<String> {
    match &field(exif, tag)?.value {
        Value::Ascii(parts) => parts.first().map(|p| {
            String::from_utf8(p.clone())
                .unwrap_or_else(|e| e.into_bytes().iter().map(|&b| b as char).collect())
                .trim_end_matches(['\0', ' '])
                .trim()
                .to_owned()
        }),
        Value::Undefined(bytes, _) | Value::Byte(bytes) => {
            Some(crate::jpeg::decode_text(bytes).trim().to_owned())
        }
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

pub(crate) fn bytes(exif: &Exif, tag: Tag) -> Option<Vec<u8>> {
    match &field(exif, tag)?.value {
        Value::Undefined(b, _) | Value::Byte(b) => Some(b.clone()),
        Value::Ascii(parts) => parts.first().cloned(),
        _ => None,
    }
}

fn rational(exif: &Exif, tag: Tag) -> Option<(f64, bool)> {
    match &field(exif, tag)?.value {
        Value::Rational(v) => v.first().map(|r| (r.to_f64(), r.denom != 0)),
        Value::SRational(v) => v.first().map(|r| (r.to_f64(), r.denom != 0)),
        _ => None,
    }
}

fn rationals(exif: &Exif, tag: Tag) -> Option<Vec<f64>> {
    match &field(exif, tag)?.value {
        Value::Rational(v) => Some(
            v.iter()
                .map(|r| if r.denom == 0 { 0.0 } else { r.to_f64() })
                .collect(),
        ),
        _ => None,
    }
}

fn uint(exif: &Exif, tag: Tag) -> Option<u32> {
    field(exif, tag)?.value.get_uint(0)
}

/// 소수 자릿수를 최대 `digits` 자리까지, 뒤의 0 은 뗀다 (C# "0.#").
pub(crate) fn trim_decimal(value: f64, digits: usize) -> String {
    let s = format!("{value:.digits$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// EXIF 날짜 "yyyy:MM:dd HH:mm:ss" → "yyyy-MM-dd HH:mm:ss". 형식이 다르면 그대로.
pub fn format_exif_date(value: &str) -> String {
    let v = value.trim().trim_end_matches('\0');
    let b = v.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() == 19
        && digits(0..4)
        && b[4] == b':'
        && digits(5..7)
        && b[7] == b':'
        && digits(8..10)
        && b[10] == b' '
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
    {
        let month: u32 = v[5..7].parse().unwrap_or(0);
        let day: u32 = v[8..10].parse().unwrap_or(0);
        let hour: u32 = v[11..13].parse().unwrap_or(99);
        let minute: u32 = v[14..16].parse().unwrap_or(99);
        let second: u32 = v[17..19].parse().unwrap_or(99);
        if (1..=12).contains(&month)
            && (1..=31).contains(&day)
            && hour < 24
            && minute < 60
            && second < 60
        {
            return format!("{}-{}-{} {}", &v[0..4], &v[5..7], &v[8..10], &v[11..19]);
        }
    }
    value.to_owned()
}

/// 노출 시간: 1초 이상은 "2.5 초", 미만은 "1/250 초".
pub fn format_exposure(seconds: f64, valid: bool) -> String {
    if !valid {
        return "-".into();
    }
    if seconds >= 1.0 || seconds <= 0.0 {
        return tf!(
            "metadata.exposure_seconds",
            seconds = trim_decimal(seconds, 1)
        );
    }
    tf!(
        "metadata.exposure_fraction",
        denominator = format!("{:.0}", (1.0 / seconds).round())
    )
}

fn join_camera(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (make, None) => make,
        (None, Some(model)) => Some(model),
        (Some(make), Some(model)) => {
            if model.to_lowercase().starts_with(&make.to_lowercase()) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
    }
}

fn gps(exif: &Exif) -> Option<String> {
    let lat = rationals(exif, Tag::GPSLatitude)?;
    let lon = rationals(exif, Tag::GPSLongitude)?;
    if lat.len() != 3 || lon.len() != 3 {
        return None;
    }
    let degrees = |v: &[f64]| v[0] + v[1] / 60.0 + v[2] / 3600.0;
    let sign = |tag: Tag, negative: &str| {
        if ascii(exif, tag).is_some_and(|r| r.eq_ignore_ascii_case(negative)) {
            -1.0
        } else {
            1.0
        }
    };
    let latitude = degrees(&lat) * sign(Tag::GPSLatitudeRef, "S");
    let longitude = degrees(&lon) * sign(Tag::GPSLongitudeRef, "W");
    Some(format!("{latitude:.6}, {longitude:.6}"))
}

/// Windows XP 속성 태그 (UTF-16LE).
pub(crate) const XP_TITLE: Tag = Tag(Context::Tiff, 0x9C9B);
pub(crate) const XP_COMMENT: Tag = Tag(Context::Tiff, 0x9C9C);
pub(crate) const XP_AUTHOR: Tag = Tag(Context::Tiff, 0x9C9D);
pub(crate) const XP_KEYWORDS: Tag = Tag(Context::Tiff, 0x9C9E);
pub(crate) const XP_SUBJECT: Tag = Tag(Context::Tiff, 0x9C9F);

/// 정보 패널의 "EXIF" 구역.
pub(crate) fn read(exif: &Exif) -> Vec<MetadataItem> {
    let mut items = Vec::new();
    let mut add = |label: &str, value: Option<String>| {
        if let Some(v) = value {
            let v = v.trim().trim_end_matches('\0').to_owned();
            if !v.is_empty() {
                items.push(MetadataItem::new(label, v));
            }
        }
    };

    add(
        t!("metadata.camera"),
        join_camera(ascii(exif, Tag::Make), ascii(exif, Tag::Model)),
    );
    add(t!("metadata.lens"), ascii(exif, Tag::LensModel));
    add(
        t!("metadata.date_taken"),
        ascii(exif, Tag::DateTimeOriginal)
            .or_else(|| ascii(exif, Tag::DateTime))
            .map(|d| format_exif_date(&d)),
    );
    if let Some((seconds, valid)) = rational(exif, Tag::ExposureTime) {
        add(
            t!("metadata.exposure_time"),
            Some(format_exposure(seconds, valid)),
        );
    }
    if let Some((f, true)) = rational(exif, Tag::FNumber) {
        add(
            t!("metadata.aperture"),
            Some(format!("f/{}", trim_decimal(f, 1))),
        );
    }
    add(
        "ISO",
        uint(exif, Tag::PhotographicSensitivity).map(|v| v.to_string()),
    );
    if let Some((focal, true)) = rational(exif, Tag::FocalLength) {
        let mut text = format!("{} mm", trim_decimal(focal, 1));
        if let Some(f35) = uint(exif, Tag::FocalLengthIn35mmFilm).filter(|&v| v > 0) {
            text.push_str(&tf!("metadata.focal_35mm", focal = f35));
        }
        add(t!("metadata.focal_length"), Some(text));
    }
    if let Some((bias, true)) = rational(exif, Tag::ExposureBiasValue) {
        let text = if bias == 0.0 {
            "0".to_owned()
        } else if bias > 0.0 {
            format!("+{bias:.1}")
        } else {
            format!("{bias:.1}")
        };
        add(t!("metadata.exposure_bias"), Some(format!("{text} EV")));
    }
    if let Some(flash) = uint(exif, Tag::Flash) {
        add(
            t!("metadata.flash"),
            Some(
                if flash & 1 != 0 {
                    t!("metadata.flash_fired")
                } else {
                    t!("metadata.flash_not_fired")
                }
                .to_owned(),
            ),
        );
    }
    add("GPS", gps(exif));
    add(t!("metadata.software"), ascii(exif, Tag::Software));
    add(t!("metadata.author"), ascii(exif, Tag::Artist));
    add(t!("metadata.copyright"), ascii(exif, Tag::Copyright));
    items
}
