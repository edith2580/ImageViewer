//! 정보 패널의 "메타 정보" 구역 (C# `MetadataReader`): 이미지에 들어 있는 설명 · 주석.
//! - 텍스트 속성: PNG 텍스트 청크, JPEG · GIF 주석 (키에 ':' 가 있으면 디코더 내부 정보라 건너뛴다)
//! - EXIF 의 설명 · 주석과 Windows 탐색기 속성(제목 · 주석 · 작성자 · 태그 · 주제)
//! - IPTC (Photoshop APP13 의 IIM)
//! - XMP (Dublin Core · Photoshop · XMP Rights · 별점)

use iv_core::t;
use std::collections::HashSet;

use exif::{Exif, Tag};
use iv_core::MetadataItem;

use crate::exif_items::{self, XP_AUTHOR, XP_COMMENT, XP_KEYWORDS, XP_SUBJECT, XP_TITLE};

/// 한 항목에 표시할 최대 글자 수 (워크플로 JSON 처럼 아주 긴 값이 패널을 덮지 않게).
pub const MAX_VALUE_LENGTH: usize = 600;
/// 한 항목에 표시할 최대 줄 수.
pub const MAX_VALUE_LINES: usize = 12;

/// 메타 정보 원본.
#[derive(Default, Debug, Clone)]
pub(crate) struct MetaSources {
    /// (키, 값). PNG tEXt/zTXt/iTXt 의 키워드, JPEG · GIF 주석은 "comment".
    pub texts: Vec<(String, String)>,
    pub iptc: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
}

fn attribute_label(name: &str) -> &str {
    match name {
        "comment" | "Comment" => t!("metadata.comment"),
        "Title" => t!("metadata.title"),
        "Author" => t!("metadata.author"),
        "Description" => t!("metadata.description"),
        "Copyright" => t!("metadata.copyright"),
        "Creation Time" => t!("metadata.creation_time"),
        "Software" => t!("metadata.software"),
        "Source" => t!("metadata.source"),
        "Disclaimer" => t!("metadata.disclaimer"),
        "Warning" => t!("metadata.warning"),
        "label" => t!("metadata.label"),
        "caption" => t!("metadata.caption"),
        "parameters" => t!("metadata.parameters"),
        "prompt" => t!("metadata.prompt"),
        "workflow" => t!("metadata.workflow"),
        other => other,
    }
}

fn normalize(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .trim_matches('\0')
        .trim()
        .to_owned()
}

/// 긴 값은 [`MAX_VALUE_LENGTH`] 글자 · [`MAX_VALUE_LINES`] 줄까지만 보여 준다.
pub fn truncate(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut cut = (chars.len() > MAX_VALUE_LENGTH).then_some(MAX_VALUE_LENGTH);
    let mut lines = 0;
    for (i, &c) in chars.iter().enumerate() {
        if cut.is_some_and(|limit| i >= limit) {
            break;
        }
        if c == '\n' {
            lines += 1;
            if lines >= MAX_VALUE_LINES {
                cut = Some(i);
                break;
            }
        }
    }
    match cut {
        None => value.to_owned(),
        Some(at) => {
            let head: String = chars[..at].iter().collect();
            format!("{} …", head.trim_end())
        }
    }
}

/// EXIF UserComment: 앞 8바이트가 문자 코드("ASCII", "UNICODE", "JIS", 0 = 정의 안 됨), 나머지가 본문.
pub fn decode_user_comment(data: &[u8]) -> Option<String> {
    if data.len() <= 8 {
        return None;
    }
    let code: String = data[..8].iter().map(|&b| b as char).collect();
    let code = code.trim_end_matches(['\0', ' ']);
    let body = &data[8..];
    let text = if code.eq_ignore_ascii_case("UNICODE") {
        // 바이트 순서가 표시되지 않는다. ASCII 범위 글자가 많은 쪽(0 바이트 위치)으로 판단한다.
        let (mut even, mut odd) = (0, 0);
        let (pairs, _) = body.as_chunks::<2>();
        for pair in pairs {
            even += (pair[0] == 0) as usize;
            odd += (pair[1] == 0) as usize;
        }
        let units: Vec<u16> = pairs
            .iter()
            .map(|&p| {
                if even > odd {
                    u16::from_be_bytes(p)
                } else {
                    u16::from_le_bytes(p)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(body).into_owned()
    };
    let text = text.trim_end_matches(['\0', ' ']).to_owned();
    // 일부 카메라는 빈 주석을 공백 · 0 으로 채워 둔다.
    (!text.trim().is_empty()).then_some(text)
}

/// Windows XP 속성(XPTitle 등)은 UTF-16LE 문자열이다.
pub fn decode_xp(data: &[u8]) -> Option<String> {
    if data.len() < 2 {
        return None;
    }
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| u16::from_le_bytes(p))
        .collect();
    Some(
        String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

fn join_distinct<'a>(values: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    let mut seen = Vec::<String>::new();
    for v in values.into_iter().flatten() {
        let v = v.trim().trim_end_matches('\0').to_owned();
        if !v.is_empty() && !seen.contains(&v) {
            seen.push(v);
        }
    }
    (!seen.is_empty()).then(|| seen.join(", "))
}

/// IPTC 날짜 "yyyyMMdd" → "yyyy-MM-dd".
fn format_iptc_date(value: &str) -> String {
    let v = value.trim();
    if v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()) {
        let month: u32 = v[4..6].parse().unwrap_or(0);
        let day: u32 = v[6..8].parse().unwrap_or(0);
        if (1..=12).contains(&month) && (1..=31).contains(&day) {
            return format!("{}-{}-{}", &v[0..4], &v[4..6], &v[6..8]);
        }
    }
    value.to_owned()
}

/// IPTC-IIM 데이터셋 (record 2). Photoshop 8BIM 리소스(0x0404)나 IIM 자체를 받는다.
pub(crate) fn parse_iptc(data: &[u8]) -> Vec<(u8, String)> {
    let iim = find_8bim_iptc(data).unwrap_or(data);
    let mut raw = Vec::new();
    let mut utf8 = false;
    let mut pos = 0;
    while pos + 5 <= iim.len() {
        if iim[pos] != 0x1C {
            pos += 1;
            continue;
        }
        let record = iim[pos + 1];
        let dataset = iim[pos + 2];
        let mut len = u16::from_be_bytes([iim[pos + 3], iim[pos + 4]]) as usize;
        let mut start = pos + 5;
        if len & 0x8000 != 0 {
            // 확장 길이
            let n = len & 0x7FFF;
            if n == 0 || n > 4 || start + n > iim.len() {
                break;
            }
            len = iim[start..start + n]
                .iter()
                .fold(0usize, |a, &b| (a << 8) | b as usize);
            start += n;
        }
        if start + len > iim.len() {
            break;
        }
        let value = &iim[start..start + len];
        if record == 1 && dataset == 90 && value == b"\x1B%G" {
            utf8 = true;
        }
        if record == 2 {
            raw.push((dataset, value.to_vec()));
        }
        pos = start + len;
    }
    raw.into_iter()
        .map(|(ds, v)| {
            let text = match std::str::from_utf8(&v) {
                Ok(s) => s.to_owned(),
                Err(_) if !utf8 => v.iter().map(|&b| b as char).collect(),
                Err(_) => String::from_utf8_lossy(&v).into_owned(),
            };
            (ds, text)
        })
        .collect()
}

fn find_8bim_iptc(data: &[u8]) -> Option<&[u8]> {
    let mut body = data.strip_prefix(b"Photoshop 3.0\0").unwrap_or(data);
    if !body.starts_with(b"8BIM") {
        return None;
    }
    while body.len() >= 12 && body.starts_with(b"8BIM") {
        let id = u16::from_be_bytes([body[4], body[5]]);
        let name_len = body[6] as usize;
        // 이름(파스칼 문자열)은 짝수 길이로 채운다
        let name_total = (1 + name_len + 1) & !1;
        let size_at = 6 + name_total;
        if size_at + 4 > body.len() {
            return None;
        }
        let size = u32::from_be_bytes([
            body[size_at],
            body[size_at + 1],
            body[size_at + 2],
            body[size_at + 3],
        ]) as usize;
        let start = size_at + 4;
        if start + size > body.len() {
            return None;
        }
        if id == 0x0404 {
            return Some(&body[start..start + size]);
        }
        let next = start + ((size + 1) & !1);
        body = body.get(next..)?;
    }
    None
}

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
const XMP_RIGHTS: &str = "http://ns.adobe.com/xap/1.0/rights/";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// XMP 속성 값. rdf:Description 의 속성 또는 자식 요소로 들어 있고,
/// 요소면 rdf:Alt(언어별 - x-default 우선) · rdf:Seq / rdf:Bag(목록)일 수 있다.
fn xmp_value(doc: &roxmltree::Document<'_>, ns: &str, name: &str) -> Option<String> {
    for node in doc.descendants() {
        if node.tag_name().namespace() == Some(RDF)
            && node.tag_name().name() == "Description"
            && let Some(attr) = node
                .attributes()
                .find(|a| a.namespace() == Some(ns) && a.name() == name)
                .filter(|a| !a.value().is_empty())
        {
            return Some(attr.value().to_owned());
        }
    }
    let element = doc
        .descendants()
        .find(|n| n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name)?;
    let text_of = |n: roxmltree::Node<'_, '_>| -> String {
        n.descendants()
            .filter(|d| d.is_text())
            .filter_map(|d| d.text())
            .collect::<String>()
    };
    let Some(list) = element
        .children()
        .find(|c| c.is_element() && c.tag_name().namespace() == Some(RDF))
    else {
        return Some(text_of(element));
    };
    let entries: Vec<_> = list
        .children()
        .filter(|c| {
            c.is_element() && c.tag_name().namespace() == Some(RDF) && c.tag_name().name() == "li"
        })
        .collect();
    if list.tag_name().name() == "Alt" {
        let preferred = entries.iter().find(|li| {
            li.attribute((XML_NS, "lang"))
                .is_some_and(|l| l.eq_ignore_ascii_case("x-default"))
        });
        return preferred.or(entries.first()).map(|li| text_of(*li));
    }
    let texts: Vec<String> = entries.iter().map(|li| text_of(*li)).collect();
    join_distinct(texts.iter().map(|s| Some(s.as_str())))
}

fn read_xmp(xml: &str, add: &mut dyn FnMut(&str, Option<String>)) {
    // XMP 패킷 앞뒤의 처리 지시 · 공백은 roxmltree 가 처리한다. 앞의 BOM · NUL 은 뗀다.
    let xml = xml
        .trim_start_matches(['\u{feff}', '\0'])
        .trim_end_matches('\0');
    let Ok(doc) = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        },
    ) else {
        return;
    };
    add(t!("metadata.title"), xmp_value(&doc, DC, "title"));
    add(
        t!("metadata.headline"),
        xmp_value(&doc, PHOTOSHOP, "Headline"),
    );
    add(
        t!("metadata.description"),
        xmp_value(&doc, DC, "description"),
    );
    add(t!("metadata.author"), xmp_value(&doc, DC, "creator"));
    add(t!("metadata.keywords"), xmp_value(&doc, DC, "subject"));
    add(t!("metadata.copyright"), xmp_value(&doc, DC, "rights"));
    add(
        t!("metadata.usage_terms"),
        xmp_value(&doc, XMP_RIGHTS, "UsageTerms"),
    );
    add(t!("metadata.credit"), xmp_value(&doc, PHOTOSHOP, "Credit"));
    add(t!("metadata.source"), xmp_value(&doc, PHOTOSHOP, "Source"));
    add(
        t!("metadata.creator_tool"),
        xmp_value(&doc, XMP, "CreatorTool"),
    );
    if let Some(rating) =
        xmp_value(&doc, XMP, "Rating").and_then(|r| r.trim().parse::<usize>().ok())
        && (1..=5).contains(&rating)
    {
        add(
            t!("metadata.rating"),
            Some("★".repeat(rating) + &"☆".repeat(5 - rating)),
        );
    }
}

/// "메타 정보" 구역. `shown` 은 이미 다른 구역(EXIF)에 나온 항목 (같은 값은 다시 보여 주지 않는다).
pub(crate) fn read(
    sources: &MetaSources,
    exif: Option<&Exif>,
    shown: &[MetadataItem],
) -> Vec<MetadataItem> {
    let mut items = Vec::new();
    let mut seen: HashSet<String> = shown.iter().map(|i| normalize(&i.value)).collect();
    let mut add = |label: &str, value: Option<String>| {
        let Some(value) = value else { return };
        let normalized = normalize(&value);
        if normalized.is_empty() || !seen.insert(normalized.clone()) {
            return;
        }
        let mut item = MetadataItem::new(label, truncate(&normalized));
        item.is_copyable = true;
        item.full_value = Some(normalized);
        items.push(item);
    };

    // 텍스트 속성
    for (key, value) in &sources.texts {
        if key.contains(':')
            || key.eq_ignore_ascii_case("signature")
            || key.to_ascii_lowercase().starts_with("raw profile type")
        {
            continue;
        }
        add(attribute_label(key), Some(value.clone()));
    }

    // EXIF 의 설명 · 주석과 Windows 탐색기 속성
    if let Some(exif) = exif {
        add(
            t!("metadata.description"),
            exif_items::ascii(exif, Tag::ImageDescription),
        );
        add(
            t!("metadata.user_comment"),
            exif_items::bytes(exif, Tag::UserComment).and_then(|b| decode_user_comment(&b)),
        );
        for (label, tag) in [
            (t!("metadata.title"), XP_TITLE),
            (t!("metadata.subject"), XP_SUBJECT),
            (t!("metadata.comment"), XP_COMMENT),
            (t!("metadata.author"), XP_AUTHOR),
            (t!("metadata.tags"), XP_KEYWORDS),
        ] {
            add(
                label,
                exif_items::bytes(exif, tag).and_then(|b| decode_xp(&b)),
            );
        }
    }

    // IPTC
    if let Some(iptc) = &sources.iptc {
        let sets = parse_iptc(iptc);
        let get = |ds: u8| sets.iter().find(|(d, _)| *d == ds).map(|(_, v)| v.as_str());
        add(t!("metadata.title"), get(5).map(Into::into));
        add(t!("metadata.headline"), get(105).map(Into::into));
        add(t!("metadata.description"), get(120).map(Into::into));
        add(t!("metadata.author"), get(80).map(Into::into));
        add(
            t!("metadata.keywords"),
            join_distinct(
                sets.iter()
                    .filter(|(d, _)| *d == 25)
                    .map(|(_, v)| Some(v.as_str())),
            ),
        );
        add(t!("metadata.copyright"), get(116).map(Into::into));
        add(t!("metadata.credit"), get(110).map(Into::into));
        add(t!("metadata.source"), get(115).map(Into::into));
        add(
            t!("metadata.location"),
            join_distinct([get(92), get(90), get(95), get(101)]),
        );
        add(t!("metadata.date_created"), get(55).map(format_iptc_date));
    }

    // XMP
    if let Some(xmp) = &sources.xmp {
        let text = String::from_utf8_lossy(xmp);
        read_xmp(&text, &mut add);
    }
    items
}
