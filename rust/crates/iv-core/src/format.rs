//! 지원 확장자 목록과 파일 헤더 검사 (C# `ImageFormatHelper` 의 형식과 무관한 부분).

use std::path::Path;

/// 목록에 넣는 이미지 확장자 (소문자, 점 없이). SVG/PDF/PS 계열은 보안 · 렌더링 일관성 때문에 뺀다.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "bmp", "dib", "gif", "tif", "tiff", "webp",
    "heic", "heif", "avif", "ico", "cur", "jxl", "jp2", "j2k", "tga", "psd", "dds", "pcx", "qoi",
    "ppm", "pgm", "pbm", "pnm", "hdr", "exr", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2",
    "raf",
];

/// 압축 파일로 여는 확장자 (만화책 형식 CBZ · CB7 · CBR · CBT 포함). 실제 형식은 파일 내용으로 판별한다.
pub const ARCHIVE_EXTENSIONS: &[&str] = &["zip", "cbz", "7z", "cb7", "rar", "cbr", "tar", "cbt"];

fn extension_of(name: &str) -> Option<String> {
    // C# Path.GetExtension 처럼 마지막 경로 요소의 마지막 '.' 뒤 (점으로 끝나면 없음)
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let dot = file.rfind('.')?;
    let ext = &file[dot + 1..];
    (!ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

pub fn is_supported_extension(file_name: &str) -> bool {
    extension_of(file_name).is_some_and(|e| SUPPORTED_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_supported_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| is_supported_extension(&n.to_string_lossy()))
}

/// 압축 파일(ZIP · 7z · RAR · TAR 와 만화책 형식)로 여는 경로인지.
pub fn is_archive_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| extension_of(&n.to_string_lossy()))
        .is_some_and(|e| ARCHIVE_EXTENSIONS.contains(&e.as_str()))
}

/// 텍스트(XML/SVG/MSL), PostScript, PDF 로 보이는 헤더를 감지한다. 확장자가 이미지라도 이런 내용이면 디코더에 넘기지 않는다.
pub fn looks_like_script_or_document(header: &[u8]) -> bool {
    let mut span = header.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(header);
    while let [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] = span {
        span = rest;
    }
    if span.is_empty() {
        return false;
    }
    span[0] == b'<'
        || span.starts_with(b"%!")
        || span.starts_with(b"%PDF")
        || span.starts_with(b"push ")
        || span.starts_with(b"viewbox")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_filter() {
        for (name, expected) in [
            ("a.JPG", true),
            ("b.webp", true),
            ("c.heic", true),
            ("d.svg", false),
            ("e.txt", false),
            ("noext", false),
            ("dir.jpg/x", false),
            ("x.", false),
        ] {
            assert_eq!(is_supported_extension(name), expected, "{name}");
        }
    }

    #[test]
    fn archive_detection_by_extension() {
        assert!(is_archive_file(Path::new("a/b.CBZ")));
        assert!(is_archive_file(Path::new("b.7z")));
        assert!(is_archive_file(Path::new("c.cbt")));
        assert!(!is_archive_file(Path::new("d.tar.gz")));
        assert!(!is_archive_file(Path::new("e.png")));
    }

    #[test]
    fn detects_script_or_document_headers() {
        for header in [
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            "  \r\n<?xml version=\"1.0\"?>",
            "%!PS-Adobe-3.0",
            "%PDF-1.7",
            "\u{feff}<x>",
        ] {
            assert!(looks_like_script_or_document(header.as_bytes()), "{header}");
        }
        assert!(!looks_like_script_or_document(&[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A
        ]));
        assert!(!looks_like_script_or_document(b"   "));
    }
}
