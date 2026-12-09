//! 파일 내용(시그니처)으로 형식을 판별한다. 내용으로 알 수 없는 형식(TGA · 일부 RAW · PCX 등)은 확장자를 힌트로 쓴다.
//! 허용 목록에 없는 형식은 확장자가 이미지라도 디코더에 넘기지 않는다 (C# `ImageFormatHelper.IsAllowedFormat`).

/// 디코딩할 수 있는 형식.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    WebP,
    Bmp,
    Ico,
    Cur,
    Tiff,
    Tga,
    Pnm,
    Dds,
    Hdr,
    Exr,
    Qoi,
    Jxl,
    Jp2,
    Psd,
    Pcx,
    Heif,
    Avif,
    Raw,
}

impl Kind {
    /// 정보 패널에 보여 주는 형식 이름 (C# 판의 MagickFormat 이름과 맞춘다).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Jpeg => "JPEG",
            Kind::Png => "PNG",
            Kind::Gif => "GIF",
            Kind::WebP => "WEBP",
            Kind::Bmp => "BMP",
            Kind::Ico => "ICO",
            Kind::Cur => "CUR",
            Kind::Tiff => "TIFF",
            Kind::Tga => "TGA",
            Kind::Pnm => "PNM",
            Kind::Dds => "DDS",
            Kind::Hdr => "HDR",
            Kind::Exr => "EXR",
            Kind::Qoi => "QOI",
            Kind::Jxl => "JXL",
            Kind::Jp2 => "JP2",
            Kind::Psd => "PSD",
            Kind::Pcx => "PCX",
            Kind::Heif => "HEIC",
            Kind::Avif => "AVIF",
            Kind::Raw => "RAW",
        }
    }

    /// GIF · WebP 는 애니메이션일 수 있다.
    pub fn may_be_animated(self) -> bool {
        matches!(self, Kind::Gif | Kind::WebP)
    }
}

/// 카메라 RAW 확장자 (TIFF 구조라 내용만으로는 TIFF 와 구별할 수 없다).
pub const RAW_EXTENSIONS: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "sr2", "srf", "srw", "orf", "rw2", "raf",
    "pef", "dcr", "kdc", "k25", "mef", "mrw", "erf", "3fr", "rmf", "raw",
];

pub(crate) fn extension(file_name: Option<&str>) -> Option<String> {
    let name = file_name?;
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let dot = file.rfind('.')?;
    let ext = &file[dot + 1..];
    (!ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

fn is_raw_extension(ext: Option<&str>) -> bool {
    ext.is_some_and(|e| RAW_EXTENSIONS.contains(&e))
}

/// ISO BMFF `ftyp` 상자의 브랜드로 HEIF · AVIF · CR3 를 나눈다.
fn sniff_ftyp(data: &[u8]) -> Option<Kind> {
    if data.len() < 16 || &data[4..8] != b"ftyp" {
        return None;
    }
    let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let end = size.clamp(16, data.len().min(256));
    let major = &data[8..12];
    let (compatible, _) = data[16..end].as_chunks::<4>();
    let has = |brand: &[u8]| major == brand || compatible.iter().any(|c| c == brand);
    if major == b"crx " {
        return Some(Kind::Raw);
    }
    if has(b"avif") || has(b"avis") {
        return Some(Kind::Avif);
    }
    if [
        &b"heic"[..],
        b"heix",
        b"hevc",
        b"hevx",
        b"heim",
        b"heis",
        b"mif1",
        b"msf1",
    ]
    .iter()
    .any(|b| has(b))
    {
        return Some(Kind::Heif);
    }
    None
}

/// 내용으로 형식을 판별한다. RAW 확장자인 TIFF 구조 파일은 RAW 로 본다.
pub fn sniff(data: &[u8], file_name: Option<&str>) -> Option<Kind> {
    let ext = extension(file_name);
    let ext = ext.as_deref();
    let starts = |sig: &[u8]| data.starts_with(sig);

    if starts(&[0xFF, 0xD8, 0xFF]) {
        return Some(Kind::Jpeg);
    }
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Some(Kind::Png);
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some(Kind::Gif);
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some(Kind::WebP);
    }
    if starts(b"II*\0") || starts(b"MM\0*") || starts(b"II+\0") || starts(b"MM\0+") {
        return Some(if is_raw_extension(ext) {
            Kind::Raw
        } else {
            Kind::Tiff
        });
    }
    // 카메라 RAW 고유 시그니처: Olympus ORF, Panasonic RW2, Fuji RAF, Canon CRW
    if starts(b"IIRO") || starts(b"IIRS") || starts(b"MMOR") || starts(b"IIU\0") {
        return Some(Kind::Raw);
    }
    if starts(b"FUJIFILMCCD-RAW") || (data.len() >= 14 && &data[6..14] == b"HEAPCCDR") {
        return Some(Kind::Raw);
    }
    if let Some(kind) = sniff_ftyp(data) {
        return Some(kind);
    }
    if starts(&[0xFF, 0x0A]) || starts(b"\0\0\0\x0CJXL \r\n\x87\n") {
        return Some(Kind::Jxl);
    }
    if starts(b"\0\0\0\x0CjP  \r\n\x87\n") || starts(&[0xFF, 0x4F, 0xFF, 0x51]) {
        return Some(Kind::Jp2);
    }
    if starts(b"8BPS") {
        return Some(Kind::Psd);
    }
    if starts(b"BM") && data.len() >= 26 {
        return Some(Kind::Bmp);
    }
    if starts(&[0, 0, 1, 0]) && data.len() >= 6 && data[4..6] != [0, 0] {
        return Some(Kind::Ico);
    }
    if starts(&[0, 0, 2, 0]) && data.len() >= 6 && data[4..6] != [0, 0] {
        return Some(Kind::Cur);
    }
    if starts(b"DDS ") {
        return Some(Kind::Dds);
    }
    if starts(b"#?RADIANCE") || starts(b"#?RGBE") {
        return Some(Kind::Hdr);
    }
    if starts(&[0x76, 0x2F, 0x31, 0x01]) {
        return Some(Kind::Exr);
    }
    if starts(b"qoif") {
        return Some(Kind::Qoi);
    }
    if data.len() >= 3
        && data[0] == b'P'
        && (b'1'..=b'7').contains(&data[1])
        && data[2].is_ascii_whitespace()
    {
        return Some(Kind::Pnm);
    }
    // 시그니처가 약한 형식은 확장자가 맞을 때만
    match ext {
        Some("pcx") if data.len() >= 128 && data[0] == 0x0A && data[2] == 1 => Some(Kind::Pcx),
        Some("tga") | Some("icb") | Some("vda") | Some("vst") if data.len() >= 18 => {
            Some(Kind::Tga)
        }
        _ if is_raw_extension(ext) => Some(Kind::Raw),
        _ => None,
    }
}
