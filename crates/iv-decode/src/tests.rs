//! iv-decode 테스트 (C# `ImageProcessingTests` · `ReducedDecodeTests` · `AnimationCanvasLimitTests` ·
//! `AnimationPlaybackTests` · `SharedLoadingTests` · `PriorityGateTests` 일부 이식 + 메타 정보).

use std::io::Cursor;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use image::{DynamicImage, ImageFormat, Rgb32FImage, Rgba32FImage, RgbaImage};
use iv_color::OutputColorProfile;
use iv_core::resize::DecodeTarget;
use iv_core::settings::FilterSettings;
use iv_core::transform::ImageTransform;
use iv_core::{CancelToken, DisplayMode, ImageFilter, ImageInfo};
use iv_sources::{FolderSource, ImageSource};
use tempfile::TempDir;

use crate::*;

const LIMIT: u64 = 150_000_000;

const FIT_WIDTH_1280: DecodeTarget = DecodeTarget {
    mode: DisplayMode::FitWidth,
    viewport_width: 1264.0,
    viewport_height: 800.0,
};

// ---------------------------------------------------------------- 테스트 이미지

fn solid(w: u32, h: u32, color: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, image::Rgba(color))
}

fn gradient(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([
            (x * 255 / w.max(1)) as u8,
            (y * 255 / h.max(1)) as u8,
            ((x + y) % 256) as u8,
            255,
        ])
    })
}

fn encode(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let dynamic = match format {
        ImageFormat::Jpeg | ImageFormat::Pnm => {
            DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(image.clone()).to_rgb8())
        }
        _ => DynamicImage::ImageRgba8(image.clone()),
    };
    dynamic.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// 큰 JPEG 은 만드는 데 시간이 걸리므로 한 번만 만든다.
fn big_jpeg() -> Arc<[u8]> {
    static DATA: OnceLock<Arc<[u8]>> = OnceLock::new();
    DATA.get_or_init(|| encode(&gradient(4000, 3000), ImageFormat::Jpeg).into())
        .clone()
}

/// 리틀 엔디언 TIFF(EXIF) 를 만든다. (태그, 형식, 개수, 값 바이트) 는 태그 순서로.
fn exif_tiff(entries: &[(u16, u16, u32, Vec<u8>)]) -> Vec<u8> {
    let n = entries.len();
    let data_start = 8 + 2 + n * 12 + 4;
    let mut out = b"II*\0".to_vec();
    out.extend(8u32.to_le_bytes());
    out.extend((n as u16).to_le_bytes());
    let mut data = Vec::new();
    for (tag, ty, count, value) in entries {
        out.extend(tag.to_le_bytes());
        out.extend(ty.to_le_bytes());
        out.extend(count.to_le_bytes());
        if value.len() <= 4 {
            let mut v = value.clone();
            v.resize(4, 0);
            out.extend(v);
        } else {
            out.extend(((data_start + data.len()) as u32).to_le_bytes());
            data.extend(value);
            if data.len() % 2 == 1 {
                data.push(0);
            }
        }
    }
    out.extend(0u32.to_le_bytes());
    out.extend(data);
    out
}

fn ascii(s: &str) -> (u32, Vec<u8>) {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    (v.len() as u32, v)
}

fn orientation_exif(o: u16) -> Vec<u8> {
    exif_tiff(&[(0x0112, 3, 1, o.to_le_bytes().to_vec())])
}

/// JPEG 의 SOI 바로 뒤에 마커를 넣는다.
fn insert_jpeg_segment(jpeg: &[u8], marker: u8, body: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, marker]);
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
    out.extend(&jpeg[2..]);
    out
}

fn with_exif(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    let mut body = b"Exif\0\0".to_vec();
    body.extend(tiff);
    insert_jpeg_segment(jpeg, 0xE1, &body)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// PNG 의 IHDR 뒤에 청크를 넣는다.
fn insert_png_chunk(png: &[u8], kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = (body.len() as u32).to_be_bytes().to_vec();
    let mut crc_input = kind.to_vec();
    crc_input.extend(body);
    chunk.extend(&crc_input);
    chunk.extend(crc32(&crc_input).to_be_bytes());
    let mut out = png[..33].to_vec();
    out.extend(chunk);
    out.extend(&png[33..]);
    out
}

/// 논리 화면이 w×h 이고 1×1 프레임 2개인 GIF (C# `GifWithCanvas`).
fn gif_with_canvas(w: u16, h: u16) -> Vec<u8> {
    let mut d = b"GIF89a".to_vec();
    d.extend(w.to_le_bytes());
    d.extend(h.to_le_bytes());
    d.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    d.extend([0x21, 0xFF, 0x0B]);
    d.extend(b"NETSCAPE2.0");
    d.extend([3, 1, 0, 0, 0]);
    for _ in 0..2 {
        d.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
        d.push(0x2C);
        d.extend([0, 0, 0, 0, 1, 0, 1, 0, 0]);
        d.extend([2, 2, 0x4C, 0x01, 0]);
    }
    d.push(0x3B);
    d
}

fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut c = id.to_vec();
    c.extend((body.len() as u32).to_le_bytes());
    c.extend(body);
    if body.len() % 2 == 1 {
        c.push(0);
    }
    c
}

fn u24(v: u32) -> [u8; 3] {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// 캔버스가 w×h 이고 1×1 프레임 2개(40ms)인 애니메이션 WebP.
fn webp_with_canvas(w: u32, h: u32) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    let mut vp8x = vec![0x12, 0, 0, 0];
    vp8x.extend(u24(w - 1));
    vp8x.extend(u24(h - 1));
    body.extend(riff_chunk(b"VP8X", &vp8x));
    body.extend(riff_chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]));
    for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        let still = encode(&solid(1, 1, color), ImageFormat::WebP);
        let frame = &still[12..]; // "VP8L" 청크
        let mut anmf = Vec::new();
        for v in [0, 0, 0, 0, 40] {
            anmf.extend(u24(v));
        }
        anmf.push(0);
        anmf.extend(frame);
        body.extend(riff_chunk(b"ANMF", &anmf));
    }
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

fn options(name: &str) -> DecodeOptions {
    let mut o = DecodeOptions::new(LIMIT);
    o.file_name = Some(name.to_owned());
    o
}

fn decode_bytes(data: Vec<u8>, name: &str) -> Result<DecodeResult> {
    decode(data.into(), &options(name))
}

struct Folder {
    _dir: TempDir,
    source: Arc<dyn ImageSource>,
    images: Vec<ImageInfo>,
}

fn folder(files: &[(&str, &[u8])]) -> Folder {
    let dir = TempDir::new().unwrap();
    for (name, data) in files {
        std::fs::write(dir.path().join(name), data).unwrap();
    }
    let source: Arc<dyn ImageSource> = Arc::new(FolderSource::new(dir.path()));
    let images = source.list_images(&CancelToken::none()).unwrap();
    Folder {
        _dir: dir,
        source,
        images,
    }
}

fn load(
    loader: &ImageLoader,
    f: &Folder,
    index: usize,
    target: Option<DecodeTarget>,
) -> Result<Arc<DecodedImage>> {
    loader.load(
        &f.source,
        &f.images[index],
        0,
        target,
        &CancelToken::none(),
        false,
    )
}

// ---------------------------------------------------------------- 형식 판별 · 디코딩

#[test]
fn decodes_common_formats() {
    for (name, format) in [
        ("x.jpg", ImageFormat::Jpeg),
        ("x.png", ImageFormat::Png),
        ("x.bmp", ImageFormat::Bmp),
        ("x.gif", ImageFormat::Gif),
        ("x.tif", ImageFormat::Tiff),
        ("x.webp", ImageFormat::WebP),
        ("x.ico", ImageFormat::Ico),
        ("x.tga", ImageFormat::Tga),
        ("x.ppm", ImageFormat::Pnm),
        ("x.qoi", ImageFormat::Qoi),
    ] {
        let result = decode_bytes(encode(&gradient(32, 16), format), name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(result.image.dimensions(), (32, 16), "{name}");
        assert_eq!(
            (result.original_width, result.original_height),
            (32, 16),
            "{name}"
        );
    }
}

#[test]
fn decodes_through_the_loader() {
    let f = folder(&[("a.png", &encode(&gradient(32, 16), ImageFormat::Png))]);
    let loader = ImageLoader::new(LIMIT, None);
    let decoded = load(&loader, &f, 0, None).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (32, 16));
    assert_eq!(decoded.format, "PNG");
    assert!(!decoded.is_reduced());
    assert_eq!(loader.cached_count(), 1);
    // 같은 요청은 캐시에서
    let again = load(&loader, &f, 0, None).unwrap();
    assert!(Arc::ptr_eq(&decoded, &again));
}

#[test]
fn decodes_float_formats_as_srgb() {
    let hdr = Rgb32FImage::from_pixel(8, 4, image::Rgb([0.2140, 0.2140, 0.2140]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb32F(hdr)
        .write_to(&mut out, ImageFormat::Hdr)
        .unwrap();
    let result = decode_bytes(out.into_inner(), "x.hdr").unwrap();
    assert_eq!(result.image.dimensions(), (8, 4));
    // 선형 0.214 ≈ sRGB 128
    let v = result.image.get_pixel(0, 0)[0];
    assert!((v as i32 - 128).abs() <= 2, "{v}");

    let exr = Rgba32FImage::from_pixel(8, 4, image::Rgba([1.0, 0.0, 0.0, 1.0]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba32F(exr)
        .write_to(&mut out, ImageFormat::OpenExr)
        .unwrap();
    let result = decode_bytes(out.into_inner(), "x.exr").unwrap();
    assert_eq!(result.image.get_pixel(1, 1).0, [255, 0, 0, 255]);
}

#[test]
fn cur_is_decoded_as_ico() {
    let mut data = encode(&gradient(16, 16), ImageFormat::Ico);
    data[2] = 2;
    let result = decode_bytes(data, "x.cur").unwrap();
    assert_eq!(result.format, "CUR");
    assert_eq!(result.image.dimensions(), (16, 16));
}

#[test]
fn sniffs_formats_by_content_and_extension_hint() {
    assert_eq!(sniff(b"\xFF\x0A\x00\x00", None), Some(Kind::Jxl));
    assert_eq!(
        sniff(b"\0\0\0\x0CjP  \r\n\x87\n\0\0", None),
        Some(Kind::Jp2)
    );
    assert_eq!(sniff(b"8BPS\0\x01", None), Some(Kind::Psd));
    assert_eq!(
        sniff(b"\0\0\0\x18ftypavif\0\0\0\0mif1", None),
        Some(Kind::Avif)
    );
    assert_eq!(
        sniff(b"\0\0\0\x18ftypheic\0\0\0\0mif1", None),
        Some(Kind::Heif)
    );
    assert_eq!(sniff(b"II*\0\x08\0\0\0", Some("a.cr2")), Some(Kind::Raw));
    assert_eq!(sniff(b"II*\0\x08\0\0\0", Some("a.tif")), Some(Kind::Tiff));
    assert_eq!(sniff(b"hello world", Some("a.png")), None);
}

#[test]
fn applies_exif_orientation() {
    let jpeg = with_exif(
        &encode(&gradient(40, 20), ImageFormat::Jpeg),
        &orientation_exif(6),
    );
    let f = folder(&[("rotated.jpg", &jpeg)]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, None).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (20, 40));
    assert_eq!((decoded.original_width, decoded.original_height), (20, 40));
}

#[test]
fn corrupt_images_report_errors() {
    let jpeg = encode(&gradient(64, 64), ImageFormat::Jpeg);
    let random: Vec<u8> = (0..500).map(|i| (i * 7) as u8).collect();
    let f = folder(&[
        ("broken.jpg", &jpeg[..20]),
        ("random.png", &random),
        ("empty.gif", &[]),
    ]);
    let loader = ImageLoader::new(LIMIT, None);
    for (i, info) in f.images.iter().enumerate() {
        let error = load(&loader, &f, i, None).expect_err(&info.name);
        assert!(
            matches!(error, DecodeError::Failed(_)),
            "{}: {error:?}",
            info.name
        );
    }
    assert_eq!(
        decode_bytes(Vec::new(), "e.png").unwrap_err().message(),
        "빈 파일입니다."
    );
    assert_eq!(
        decode_bytes(random, "r.png").unwrap_err().message(),
        msg_no_codec()
    );
}

#[test]
fn svg_disguised_as_png_is_rejected() {
    let error = decode_bytes(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#.to_vec(),
        "fake.png",
    )
    .unwrap_err();
    assert!(error.message().contains("텍스트/벡터/문서"), "{error}");
}

#[test]
fn mismatched_extension_is_decoded_by_content() {
    let result = decode_bytes(
        encode(&gradient(9, 7), ImageFormat::Png),
        "actually-png.jpg",
    )
    .unwrap();
    assert_eq!(result.format, "PNG");
}

#[test]
fn pixel_limit_is_enforced_before_decoding() {
    let mut o = options("big.png");
    o.max_pixels = 5_000;
    let error = decode(encode(&gradient(100, 100), ImageFormat::Png).into(), &o).unwrap_err();
    assert_eq!(
        error.message(),
        "이미지가 너무 큽니다. (100 × 100, 허용 한도 0 MP)"
    );
    assert_eq!(group_digits(1234567), "1,234,567");
    assert_eq!(group_digits(15000), "15,000");
    assert_eq!(group_digits(999), "999");
}

#[test]
fn cached_image_survives_eviction_while_held() {
    let png = encode(&gradient(8, 8), ImageFormat::Png);
    let names: Vec<String> = (0..12).map(|i| format!("{i:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), png.as_slice())).collect();
    let f = folder(&files);
    let loader = ImageLoader::new(LIMIT, None);
    let first = load(&loader, &f, 0, None).unwrap();
    for i in 1..12 {
        load(&loader, &f, i, None).unwrap();
    }
    assert_eq!(loader.cached_count(), 8);
    // 캐시에서 밀려났어도 가진 동안에는 쓸 수 있다.
    assert_eq!(first.image.dimensions(), (8, 8));
    let reloaded = load(&loader, &f, 0, None).unwrap();
    assert!(!Arc::ptr_eq(&first, &reloaded));
}

#[test]
fn multi_page_tiff_pages_are_counted_and_selectable() {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut enc = tiff::encoder::TiffEncoder::new(&mut buf).unwrap();
        enc.write_image::<tiff::encoder::colortype::RGB8>(20, 10, &[200u8; 600])
            .unwrap();
        enc.write_image::<tiff::encoder::colortype::Gray8>(7, 5, &[128u8; 35])
            .unwrap();
    }
    let data: Arc<[u8]> = buf.into_inner().into();
    let mut o = options("pages.tif");
    let first = decode(data.clone(), &o).unwrap();
    assert_eq!((first.page_index, first.page_count), (0, 2));
    assert_eq!(first.image.dimensions(), (20, 10));

    o.page = 1;
    let second = decode(data.clone(), &o).unwrap();
    assert_eq!(second.image.dimensions(), (7, 5));
    assert_eq!(second.image.get_pixel(0, 0).0, [128, 128, 128, 255]);

    o.page = 9; // 범위를 벗어나면 마지막 페이지
    assert_eq!(decode(data.clone(), &o).unwrap().page_index, 1);

    o.thumbnail_hint = Some(64); // 썸네일은 페이지 수를 세지 않는다
    o.page = 0;
    assert_eq!(decode(data, &o).unwrap().page_count, 1);
}

// ---------------------------------------------------------------- 축소 디코딩

#[test]
fn jpeg_scale_hint_rounds_up_to_next_eighth() {
    assert_eq!(jpeg_scale_hint(1920, 1080, (1280, 720)), Some((1441, 811)));
    assert_eq!(jpeg_scale_hint(1000, 800, (950, 760)), None);
    assert!(!needs_cpu_resize(1440, 810, 1280, 720));
    assert!(needs_cpu_resize(4000, 3000, 1264, 948));
    assert_eq!(crate::jpeg::scaled_size(1920, 1080, 6), (1440, 810));
}

#[test]
fn large_jpeg_is_decoded_at_screen_size_then_full_on_request() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let loader = ImageLoader::new(LIMIT, None);

    let reduced = load(&loader, &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    assert!(reduced.is_reduced());
    assert_eq!(
        (reduced.original_width, reduced.original_height),
        (4000, 3000)
    );
    assert!(
        reduced.width() >= 1264 && reduced.width() < 4000,
        "{}",
        reduced.width()
    );
    assert!(FIT_WIDTH_1280.is_satisfied_by(
        (reduced.width(), reduced.height()),
        (reduced.original_width, reduced.original_height)
    ));

    let again = load(&loader, &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    assert!(Arc::ptr_eq(&reduced, &again));

    let full = load(&loader, &f, 0, None).unwrap();
    assert!(!full.is_reduced());
    assert_eq!(full.width(), 4000);
    assert_ne!(reduced.key(), full.key());

    let after_full = load(&loader, &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    assert!(Arc::ptr_eq(&full, &after_full));
}

#[test]
fn larger_viewport_needs_a_new_decode() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let loader = ImageLoader::new(LIMIT, None);
    let small_target = DecodeTarget {
        mode: DisplayMode::FitWidth,
        viewport_width: 600.0,
        viewport_height: 400.0,
    };
    let small = load(&loader, &f, 0, Some(small_target)).unwrap();
    let bigger = DecodeTarget {
        mode: DisplayMode::FitWidth,
        viewport_width: 2400.0,
        viewport_height: 1600.0,
    };
    assert!(!bigger.is_satisfied_by((small.width(), small.height()), (4000, 3000)));
    let large = load(&loader, &f, 0, Some(bigger)).unwrap();
    assert!(large.width() >= 2400);
}

#[test]
fn exif_rotated_jpeg_keeps_oriented_original_size() {
    let jpeg = with_exif(
        &encode(&gradient(4000, 2000), ImageFormat::Jpeg),
        &orientation_exif(6),
    );
    let f = folder(&[("rotated.jpg", &jpeg)]);
    let target = DecodeTarget {
        mode: DisplayMode::FitHeight,
        viewport_width: 1000.0,
        viewport_height: 800.0,
    };
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, Some(target)).unwrap();
    assert_eq!(
        (decoded.original_width, decoded.original_height),
        (2000, 4000)
    );
    assert!(decoded.is_reduced());
    assert!(
        decoded.height() >= 800,
        "{}x{}",
        decoded.width(),
        decoded.height()
    );
    assert!(decoded.height() > decoded.width());
}

#[test]
fn non_jpeg_and_small_images_are_not_reduced() {
    let f = folder(&[("big.png", &encode(&gradient(3000, 2000), ImageFormat::Png))]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    assert!(!decoded.is_reduced());
    assert_eq!(decoded.width(), 3000);
}

#[test]
fn reduced_decode_is_never_smaller_than_required() {
    for (w, h, rw, rh) in [
        (1920, 1080, 1280, 720),
        (2560, 1707, 1280, 854),
        (4000, 3000, 1264, 948),
        (2592, 1728, 1280, 854),
        (6000, 4000, 700, 467),
    ] {
        let jpeg = encode(&gradient(w, h), ImageFormat::Jpeg);
        let target = DecodeTarget {
            mode: DisplayMode::FitWidth,
            viewport_width: rw as f64,
            viewport_height: rw as f64 * 2.0,
        };
        let mut o = options("photo.jpg");
        o.target = Some(target);
        let result = decode(jpeg.into(), &o).unwrap();
        let (dw, dh) = result.image.dimensions();
        assert!(dw >= rw && dh >= rh - 1, "{w}x{h}: {dw}x{dh} < {rw}x{rh}");
        assert!(target.is_satisfied_by((dw, dh), (result.original_width, result.original_height)));
    }
}

#[test]
fn thumbnail_hint_reduces_jpeg_decoding() {
    let mut o = options("big.jpg");
    o.thumbnail_hint = Some(192);
    let result = decode(big_jpeg(), &o).unwrap();
    let (w, h) = result.image.dimensions();
    assert!((192..=500).contains(&w), "{w}x{h}");
    assert!(result.exif.is_empty() && result.metadata.is_empty());
}

// ---------------------------------------------------------------- 렌더링 · 필터

/// 검은색 | 흰색 경계에서 흐림이 번진 정도 (경계 옆 픽셀이 원래 값에서 벗어난 양, 0~1).
fn edge_spread(display_scale: f64) -> f64 {
    let mut image = RgbaImage::from_fn(40, 10, |x, _| {
        if x >= 20 {
            image::Rgba([255, 255, 255, 255])
        } else {
            image::Rgba([0, 0, 0, 255])
        }
    });
    apply_filter(
        &mut image,
        ImageFilter::Smooth,
        &FilterSettings::default(),
        display_scale,
    );
    image.get_pixel(19, 5)[0] as f64 / 255.0
}

#[test]
fn smooth_strength_follows_screen_pixels() {
    let actual = edge_spread(1.0);
    let enlarged = edge_spread(4.0);
    let reduced = edge_spread(0.5);
    assert!(actual > 0.01, "{actual}");
    assert!(enlarged < actual, "{enlarged} < {actual}");
    assert!(reduced > actual, "{reduced} > {actual}");
    assert_eq!(
        filter_display_name(ImageFilter::SmoothSharpen),
        "부드럽게 + 선명하게"
    );
}

#[test]
fn sharpen_increases_edge_contrast() {
    let mut image = RgbaImage::from_fn(40, 10, |x, _| {
        let v = if x >= 20 { 200 } else { 50 };
        image::Rgba([v, v, v, 255])
    });
    let settings = FilterSettings {
        smooth_sigma: 0.0,
        ..FilterSettings::default()
    };
    apply_filter(&mut image, ImageFilter::SmoothSharpen, &settings, 1.0);
    assert!(
        image.get_pixel(19, 5)[0] < 50,
        "{:?}",
        image.get_pixel(19, 5)
    );
    assert!(
        image.get_pixel(20, 5)[0] > 200,
        "{:?}",
        image.get_pixel(20, 5)
    );
    assert_eq!(image.get_pixel(0, 5)[0], 50); // 평평한 곳은 그대로
    assert_eq!(image.get_pixel(20, 5)[3], 255);
}

#[test]
fn renders_display_size_with_filters() {
    let f = folder(&[(
        "a.png",
        &encode(&solid(400, 200, [0x33, 0x66, 0xcc, 255]), ImageFormat::Png),
    )]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, None).unwrap();
    let renderer = Renderer::new(FilterSettings::default());
    let none = CancelToken::none();
    for filter in [
        ImageFilter::None,
        ImageFilter::Smooth,
        ImageFilter::SmoothSharpen,
    ] {
        let bitmap = renderer
            .render(
                &decoded,
                100,
                50,
                filter,
                ImageTransform::IDENTITY,
                &none,
                false,
            )
            .unwrap();
        assert_eq!(bitmap.dimensions(), (100, 50), "{filter:?}");
        assert_eq!(decoded.width(), 400);
        let again = renderer
            .render(
                &decoded,
                100,
                50,
                filter,
                ImageTransform::IDENTITY,
                &none,
                false,
            )
            .unwrap();
        assert!(Arc::ptr_eq(&bitmap, &again));
        let center = bitmap.get_pixel(50, 25).0;
        assert!(
            center[0].abs_diff(0x33) <= 1 && center[2].abs_diff(0xcc) <= 1,
            "{center:?}"
        );
    }
}

#[test]
fn render_applies_rotation_and_flip() {
    let mut image = solid(40, 20, [0, 0, 0, 255]);
    image.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    let f = folder(&[("a.png", &encode(&image, ImageFormat::Png))]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, None).unwrap();
    let renderer = Renderer::new(FilterSettings::default());
    let transform = ImageTransform::IDENTITY.rotate_clockwise();
    let rotated = renderer
        .render(
            &decoded,
            20,
            40,
            ImageFilter::None,
            transform,
            &CancelToken::none(),
            false,
        )
        .unwrap();
    assert_eq!(rotated.dimensions(), (20, 40));
    // 시계 방향 90°: 왼쪽 위 → 오른쪽 위
    assert_eq!(rotated.get_pixel(19, 0).0, [255, 0, 0, 255]);

    let flipped = apply_transform(image.clone(), ImageTransform::IDENTITY.flip_horizontally());
    assert_eq!(flipped.get_pixel(39, 0).0, [255, 0, 0, 255]);
    let vertical = apply_transform(image, ImageTransform::IDENTITY.flip_vertically());
    assert_eq!(vertical.get_pixel(0, 19).0, [255, 0, 0, 255]);
}

#[test]
fn preserves_transparency() {
    let f = folder(&[(
        "t.png",
        &encode(&solid(10, 10, [0, 0, 0, 0]), ImageFormat::Png),
    )]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, None).unwrap();
    let renderer = Renderer::new(FilterSettings::default());
    let bitmap = renderer
        .render(
            &decoded,
            10,
            10,
            ImageFilter::None,
            ImageTransform::IDENTITY,
            &CancelToken::none(),
            false,
        )
        .unwrap();
    assert_eq!(bitmap.get_pixel(5, 5)[3], 0);

    // 축소할 때 투명한 곳의 색이 번지지 않는다.
    let mut half = solid(100, 10, [255, 0, 0, 255]);
    for x in 50..100 {
        for y in 0..10 {
            half.put_pixel(x, y, image::Rgba([0, 255, 0, 0]));
        }
    }
    let small = resize_rgba(&half, 10, 1);
    let edge = small.get_pixel(4, 0).0;
    assert!(edge[1] < 10, "{edge:?}");
}

#[test]
fn rendering_reduced_image_leaves_mild_downscale_to_screen() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    let bitmap = Renderer::new(FilterSettings::default())
        .render(
            &decoded,
            1264,
            948,
            ImageFilter::None,
            ImageTransform::IDENTITY,
            &CancelToken::none(),
            false,
        )
        .unwrap();
    assert_eq!(bitmap.width(), decoded.width());
    assert!(bitmap.width() >= 1264 && bitmap.height() >= 948);
}

#[test]
fn creates_small_thumbnail() {
    let f = folder(&[("a.jpg", &encode(&gradient(800, 400), ImageFormat::Jpeg))]);
    let thumb = create_thumbnail(
        f.source.as_ref(),
        &f.images[0],
        96,
        LIMIT,
        &OutputColorProfile::srgb(),
    )
    .unwrap();
    assert_eq!(thumb.dimensions(), (96, 48));

    let service = ThumbnailService::new(LIMIT, None);
    let (tx, rx) = mpsc::channel();
    service.request(
        f.source.clone(),
        f.images[0].clone(),
        64,
        Box::new(move |image, done| tx.send((image.map(|i| i.dimensions()), done)).unwrap()),
    );
    let (size, done) = rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(done);
    assert_eq!(size, Some((64, 32)));
}

#[test]
fn thumbnail_queue_drops_oldest_and_cancels() {
    let png = encode(&gradient(8, 8), ImageFormat::Png);
    let f = folder(&[("a.png", &png)]);
    let service = ThumbnailService::new(LIMIT, None);
    let (tx, rx) = mpsc::channel::<bool>();
    for _ in 0..420 {
        let tx = tx.clone();
        service.request(
            f.source.clone(),
            f.images[0].clone(),
            16,
            Box::new(move |_, done| {
                let _ = tx.send(done);
            }),
        );
    }
    service.cancel_all();
    assert_eq!(service.pending_count(), 0);
    drop(tx);
    // 작업자가 가져간 요청은 처리되고(true), 넘친 요청은 (None, false) 로 돌려받고, 취소된 요청은 콜백이 없다.
    let results: Vec<bool> = rx.iter().collect();
    assert!(
        results.iter().filter(|done| !**done).count() >= 1,
        "{}",
        results.len()
    );
    assert!(results.len() < 420);
}

// ---------------------------------------------------------------- 애니메이션

#[test]
fn frame_delays_are_normalized_per_format() {
    assert_eq!(
        normalize_delays(&[0, 5, 10, 20, 40], "GIF"),
        [100, 100, 100, 20, 40]
    );
    assert_eq!(
        normalize_delays(&[40, 40, 40, 40, 1, 39], "WEBP"),
        [40, 40, 40, 40, 1, 39]
    );
    assert_eq!(normalize_delays(&[40, 0, 40], "WEBP"), [40, 1, 40]);
    assert_eq!(normalize_delays(&[0, 0, 0], "WEBP"), [100, 100, 100]);
}

#[test]
fn gif_canvas_over_the_limit_is_rejected_even_when_frames_are_tiny() {
    let data = gif_with_canvas(15000, 15000);
    let error = decode_bytes(data.clone(), "big.gif").unwrap_err();
    assert!(error.message().contains("너무 큽니다"), "{error}");
    assert!(error.message().contains("15,000 × 15,000"), "{error}");
    let mut o = options("big.gif");
    o.thumbnail_hint = Some(96);
    assert!(decode(data.into(), &o).is_err());
}

#[test]
fn gif_canvas_within_the_limit_still_plays() {
    let result = decode_bytes(gif_with_canvas(200, 100), "ok.gif").unwrap();
    assert_eq!(result.image.dimensions(), (200, 100));
    let animation = result.animation.expect("animation");
    assert_eq!(animation.frame_count(), 2);
    assert_eq!(animation.delays_ms(), [100, 100]);
    let frames: Vec<_> = animation.frames().unwrap().collect::<Result<_>>().unwrap();
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|f| f.dimensions() == (200, 100)));
}

#[test]
fn webp_canvas_limit_and_playback() {
    let ok = decode_bytes(webp_with_canvas(300, 200), "ok.webp").unwrap();
    assert_eq!(ok.image.dimensions(), (300, 200));
    let animation = ok.animation.expect("animation");
    assert_eq!(animation.frame_count(), 2);
    assert_eq!(animation.delays_ms(), [40, 40]);
    assert_eq!(animation.format(), "WEBP");

    let error = decode_bytes(webp_with_canvas(16000, 16000), "big.webp").unwrap_err();
    assert!(error.message().contains("너무 큽니다"), "{error}");
}

/// 프레임마다 (x, y, 이미지, ANMF 플래그: 1 = 표시 후 지움, 2 = 겹치지 않고 덮어씀) 를 받는 무손실 애니메이션.
fn webp_animation(
    (w, h): (u32, u32),
    has_alpha: bool,
    frames: &[(u32, u32, RgbaImage, u8)],
) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    let mut vp8x = vec![if has_alpha { 0x12 } else { 0x02 }, 0, 0, 0];
    vp8x.extend(u24(w - 1));
    vp8x.extend(u24(h - 1));
    body.extend(riff_chunk(b"VP8X", &vp8x));
    body.extend(riff_chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]));
    for (x, y, image, flags) in frames {
        let mut anmf = Vec::new();
        for v in [x / 2, y / 2, image.width() - 1, image.height() - 1, 40] {
            anmf.extend(u24(v));
        }
        anmf.push(*flags);
        anmf.extend(&encode(image, ImageFormat::WebP)[12..]);
        body.extend(riff_chunk(b"ANMF", &anmf));
    }
    riff_chunk(b"RIFF", &body)
}

/// 전체 · 부분 프레임, 겹치기 · 덮어쓰기, 지우기, 반투명을 섞은 프레임들.
fn mixed_frames(count: u32) -> Vec<(u32, u32, RgbaImage, u8)> {
    (0..count)
        .map(|i| {
            let (x, y, w, h) = match i % 5 {
                0 | 3 => (0, 0, 40, 30),
                1 => (6, 4, 21, 13),
                2 => (18, 10, 22, 20),
                _ => (0, 8, 9, 7),
            };
            let image = RgbaImage::from_fn(w, h, |px, py| {
                let alpha = [255, 0, 90, 200][((px / 3 + py / 2 + i) % 4) as usize];
                image::Rgba([(px * 6) as u8, (py * 8) as u8, (i * 11) as u8, alpha])
            });
            (x, y, image, (i / 2 % 4) as u8)
        })
        .collect()
}

fn animation_of(data: Vec<u8>) -> AnimationSource {
    let output = OutputColorProfile::srgb();
    AnimationSource::try_create(data.into(), Kind::WebP, output).expect("animation")
}

#[test]
fn parallel_webp_frames_match_sequential_decoding() {
    for has_alpha in [true, false] {
        let animation = animation_of(webp_animation((40, 30), has_alpha, &mixed_frames(43)));
        let expected: Vec<_> = animation.frames().unwrap().map(Result::unwrap).collect();
        let actual: Vec<_> = animation
            .map_frames(|f| f)
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(expected.len(), 43);
        assert_eq!(actual.len(), 43);
        for (i, (a, e)) in actual.iter().zip(&expected).enumerate() {
            assert!(a == e, "frame {i} differs (alpha: {has_alpha})");
        }
    }
}

#[test]
fn parallel_webp_frames_stop_at_a_corrupt_frame() {
    let mut data = webp_animation((40, 30), true, &mixed_frames(20));
    // 13번째 프레임의 VP8L 서명을 망가뜨린다.
    let mut seen = 0;
    let at = (0..data.len() - 4)
        .find(|&i| {
            seen += (&data[i..i + 4] == b"VP8L") as usize;
            seen == 13
        })
        .unwrap();
    data[at + 8] = 0;
    let frames: Vec<_> = animation_of(data).map_frames(|f| f).unwrap().collect();
    assert_eq!(frames.len(), 13);
    assert!(frames[..12].iter().all(Result::is_ok));
    assert!(frames[12].is_err());
}

#[test]
fn map_frames_handles_gif() {
    let result = decode_bytes(gif_with_canvas(200, 100), "ok.gif").unwrap();
    let animation = result.animation.expect("animation");
    let sizes: Vec<_> = animation
        .map_frames(|f| f.dimensions())
        .unwrap()
        .collect::<Result<_>>()
        .unwrap();
    assert_eq!(sizes, [(200, 100), (200, 100)]);
}

#[test]
fn thumbnail_decode_reads_only_the_first_frame() {
    let mut o = options("ok.gif");
    o.thumbnail_hint = Some(96);
    let result = decode(gif_with_canvas(200, 100).into(), &o).unwrap();
    assert!(result.animation.is_none());
    assert_eq!(result.image.dimensions(), (200, 100));
}

#[test]
fn loader_reports_oversized_canvas_as_an_error_message() {
    let f = folder(&[("bomb.gif", &gif_with_canvas(20000, 20000))]);
    let error = load(&ImageLoader::new(LIMIT, None), &f, 0, None).unwrap_err();
    assert!(error.message().contains("너무 큽니다"), "{error}");
}

// ---------------------------------------------------------------- 공유 · 대기열

#[test]
fn concurrent_requests_share_one_decode() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let loader = ImageLoader::new(LIMIT, None);
    let none = CancelToken::none();
    let (a, b) = std::thread::scope(|s| {
        let bg = s.spawn(|| {
            loader.load(
                &f.source,
                &f.images[0],
                0,
                Some(FIT_WIDTH_1280),
                &none,
                true,
            )
        });
        let fg = s.spawn(|| {
            loader.load(
                &f.source,
                &f.images[0],
                0,
                Some(FIT_WIDTH_1280),
                &none,
                false,
            )
        });
        (bg.join().unwrap().unwrap(), fg.join().unwrap().unwrap())
    });
    assert!(Arc::ptr_eq(&a, &b));
}

#[test]
fn foreground_gets_result_when_prefetch_requester_cancels() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let loader = ImageLoader::new(LIMIT, None);
    let prefetch_cancel = CancelToken::new();
    let none = CancelToken::none();
    std::thread::scope(|s| {
        let prefetch = s.spawn(|| {
            loader.load(
                &f.source,
                &f.images[0],
                0,
                Some(FIT_WIDTH_1280),
                &prefetch_cancel,
                true,
            )
        });
        let foreground = s.spawn(|| {
            loader.load(
                &f.source,
                &f.images[0],
                0,
                Some(FIT_WIDTH_1280),
                &none,
                false,
            )
        });
        prefetch_cancel.cancel();
        let decoded = foreground.join().unwrap().unwrap();
        assert_eq!(decoded.original_width, 4000);
        // 미리 읽기 쪽은 취소되어도 된다.
        match prefetch.join().unwrap() {
            Ok(_) | Err(DecodeError::Cancelled) => {}
            Err(e) => panic!("{e}"),
        }
    });
}

#[test]
fn concurrent_renders_share_one_result() {
    let f = folder(&[("big.jpg", &big_jpeg())]);
    let decoded = load(&ImageLoader::new(LIMIT, None), &f, 0, Some(FIT_WIDTH_1280)).unwrap();
    let renderer = Renderer::new(FilterSettings::default());
    let none = CancelToken::none();
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| {
            renderer.render(
                &decoded,
                632,
                474,
                ImageFilter::Smooth,
                ImageTransform::IDENTITY,
                &none,
                true,
            )
        });
        let b = s.spawn(|| {
            renderer.render(
                &decoded,
                632,
                474,
                ImageFilter::Smooth,
                ImageTransform::IDENTITY,
                &none,
                false,
            )
        });
        (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
    });
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(a.dimensions(), (632, 474));
}

#[test]
fn priority_gate_lets_new_work_pass_cancelled_work() {
    let gate = PriorityGate::new(1, 2);
    let first = CancelToken::new();
    let slot = gate.enter(&first).unwrap();
    let second = CancelToken::new();
    std::thread::scope(|s| {
        let waiter = s.spawn(|| gate.enter(&second).map(|_| ()));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waiter.is_finished(), "자리가 없으면 기다린다");
        first.cancel(); // 첫 작업은 이제 "지나간 작업"
        assert!(waiter.join().unwrap().is_ok());
    });
    drop(slot);
    assert_eq!(gate.running_count(), 0);

    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert_eq!(
        gate.enter(&cancelled).err().map(|e| e.to_string()),
        Some("취소되었습니다.".to_owned())
    );
}

#[test]
fn shared_work_retries_when_the_starter_was_cancelled_before_starting() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let work: SharedWork<u32, u32> = SharedWork::new();
    let calls = Arc::new(AtomicU32::new(0));
    let none = CancelToken::none();
    let result = work.run(1, &none, || {
        let calls = calls.clone();
        move || {
            // 첫 시도는 시작 전에 취소된 것처럼
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(DecodeError::Cancelled)
            } else {
                Ok(42)
            }
        }
    });
    assert_eq!(result, Ok(42));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // 작업 스레드가 목록에서 빠지는 것은 결과를 알린 직후다.
    for _ in 0..100 {
        if work.running_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(work.running_count(), 0);
}

// ---------------------------------------------------------------- 색 관리

#[test]
fn untagged_rgb_is_converted_to_the_display_space() {
    let mut o = options("red.png");
    o.output = OutputColorProfile::display_p3();
    let result = decode(
        encode(&solid(4, 4, [255, 0, 0, 255]), ImageFormat::Png).into(),
        &o,
    )
    .unwrap();
    let p = result.image.get_pixel(0, 0).0;
    assert!(
        p[0].abs_diff(234) <= 2 && p[1].abs_diff(51) <= 2 && p[2].abs_diff(35) <= 2,
        "{p:?}"
    );
    assert_eq!(result.source_color_profile, None);

    // 회색조는 바꾸지 않는다.
    let gray = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 4, image::Luma([128])));
    let mut out = Cursor::new(Vec::new());
    gray.write_to(&mut out, ImageFormat::Png).unwrap();
    let result = decode(out.into_inner().into(), &o).unwrap();
    assert_eq!(result.image.get_pixel(0, 0).0, [128, 128, 128, 255]);
}

#[test]
fn embedded_profile_is_converted_and_reported() {
    let p3 = OutputColorProfile::display_p3();
    let icc = p3.icc().unwrap();
    let mut iccp = b"P3\0\0".to_vec();
    iccp.extend(miniz_oxide::deflate::compress_to_vec_zlib(icc, 6));
    let png = insert_png_chunk(
        &encode(&solid(4, 4, [234, 51, 35, 255]), ImageFormat::Png),
        b"iCCP",
        &iccp,
    );
    let result = decode_bytes(png, "p3.png").unwrap();
    let p = result.image.get_pixel(0, 0).0;
    assert!(p[0] >= 250 && p[1] <= 6 && p[2] <= 6, "{p:?}");
    assert!(result.source_color_profile.is_some());
}

// ---------------------------------------------------------------- EXIF · 메타 정보

#[test]
fn exif_items_are_formatted() {
    let (make_n, make) = ascii("Canon");
    let (model_n, model) = ascii("Canon EOS R5");
    let (date_n, date) = ascii("2024:05:06 07:08:09");
    let title: Vec<u8> = "제목입니다\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let tiff = exif_tiff(&[
        (0x010F, 2, make_n, make),
        (0x0110, 2, model_n, model),
        (0x0132, 2, date_n, date),
        (0x9C9B, 1, title.len() as u32, title),
    ]);
    let jpeg = with_exif(&encode(&gradient(16, 16), ImageFormat::Jpeg), &tiff);
    let result = decode_bytes(jpeg, "x.jpg").unwrap();
    let find = |items: &[iv_core::MetadataItem], label: &str| {
        items
            .iter()
            .find(|i| i.label == label)
            .map(|i| i.value.clone())
    };
    assert_eq!(
        find(&result.exif, "카메라").as_deref(),
        Some("Canon EOS R5")
    );
    assert_eq!(
        find(&result.exif, "촬영 일시").as_deref(),
        Some("2024-05-06 07:08:09")
    );
    assert_eq!(
        find(&result.metadata, "제목").as_deref(),
        Some("제목입니다")
    );
}

#[test]
fn exif_values_are_formatted() {
    assert_eq!(format_exposure(1.0 / 250.0, true), "1/250 초");
    assert_eq!(format_exposure(2.5, true), "2.5 초");
    assert_eq!(format_exposure(0.0, false), "-");
    assert_eq!(
        format_exif_date("2024:01:02 03:04:05"),
        "2024-01-02 03:04:05"
    );
    assert_eq!(
        format_exif_date("2024:13:02 03:04:05"),
        "2024:13:02 03:04:05"
    );
    assert_eq!(crate::exif_items::trim_decimal(2.80, 1), "2.8");
    assert_eq!(crate::exif_items::trim_decimal(4.0, 1), "4");
}

#[test]
fn png_text_and_jpeg_comments_are_metadata() {
    let mut text = b"parameters\0".to_vec();
    text.extend(b"masterpiece, 1girl\nSteps: 20");
    let png = encode(&gradient(8, 8), ImageFormat::Png);
    let png = insert_png_chunk(&png, b"tEXt", &text);
    let png = insert_png_chunk(&png, b"tEXt", b"date:create\x002024-01-01");
    let mut itxt = b"Comment\0\0\0ko\0\0".to_vec();
    itxt.extend("한글 주석".as_bytes());
    let png = insert_png_chunk(&png, b"iTXt", &itxt);
    let result = decode_bytes(png, "ai.png").unwrap();
    let labels: Vec<_> = result
        .metadata
        .iter()
        .map(|i| (i.label.as_str(), i.value.as_str()))
        .collect();
    assert!(
        labels.contains(&("생성 정보", "masterpiece, 1girl\nSteps: 20")),
        "{labels:?}"
    );
    assert!(labels.contains(&("주석", "한글 주석")), "{labels:?}");
    assert!(
        !labels.iter().any(|(_, v)| v.contains("2024-01-01")),
        "{labels:?}"
    );
    assert!(result.metadata.iter().all(|i| i.is_copyable));

    let jpeg = insert_jpeg_segment(
        &encode(&gradient(8, 8), ImageFormat::Jpeg),
        0xFE,
        b"hello comment",
    );
    let result = decode_bytes(jpeg, "c.jpg").unwrap();
    assert_eq!(result.metadata[0].label, "주석");
    assert_eq!(result.metadata[0].value, "hello comment");
}

#[test]
fn iptc_and_xmp_are_read() {
    let mut iim = Vec::new();
    for (ds, value) in [
        (120u8, "캡션".as_bytes()),
        (25, b"a".as_slice()),
        (25, b"b".as_slice()),
        (55, b"20240102".as_slice()),
    ] {
        iim.extend([0x1C, 2, ds]);
        iim.extend((value.len() as u16).to_be_bytes());
        iim.extend(value);
    }
    let mut ps = b"Photoshop 3.0\08BIM\x04\x04\0\0".to_vec();
    ps.extend((iim.len() as u32).to_be_bytes());
    ps.extend(&iim);

    let xmp = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="3">
<dc:title><rdf:Alt><rdf:li xml:lang="en">English</rdf:li><rdf:li xml:lang="x-default">기본 제목</rdf:li></rdf:Alt></dc:title>
<dc:subject><rdf:Bag><rdf:li>a</rdf:li><rdf:li>c</rdf:li></rdf:Bag></dc:subject>
</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;
    let sources = crate::metadata::MetaSources {
        texts: Vec::new(),
        iptc: Some(ps),
        xmp: Some(xmp.as_bytes().to_vec()),
    };
    let items = crate::metadata::read(&sources, None, &[]);
    let get = |label: &str| {
        items
            .iter()
            .filter(|i| i.label == label)
            .map(|i| i.value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(get("설명"), ["캡션"]);
    // 같은 값은 한 번만 (IPTC 키워드 "a, b" 와 XMP "a, c" 는 다르다)
    assert_eq!(get("키워드"), ["a, b", "a, c"]);
    assert_eq!(get("생성 날짜"), ["2024-01-02"]);
    assert_eq!(get("제목"), ["기본 제목"]);
    assert_eq!(get("별점"), ["★★★☆☆"]);
}

#[test]
fn long_values_are_truncated() {
    let long = "가".repeat(700);
    let t = truncate(&long);
    assert!(t.ends_with(" …"));
    assert_eq!(t.chars().count(), MAX_VALUE_LENGTH + 2);
    let lines = (0..20)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let t = truncate(&lines);
    assert_eq!(t.lines().count(), MAX_VALUE_LINES);
    assert_eq!(truncate("short"), "short");
}

#[test]
fn user_comment_and_xp_strings_are_decoded() {
    assert_eq!(
        decode_user_comment(b"ASCII\0\0\0hello  ").as_deref(),
        Some("hello")
    );
    let mut unicode = b"UNICODE\0".to_vec();
    unicode.extend("hi".encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(decode_user_comment(&unicode).as_deref(), Some("hi"));
    let mut be = b"UNICODE\0".to_vec();
    be.extend("hi".encode_utf16().flat_map(u16::to_be_bytes));
    assert_eq!(decode_user_comment(&be).as_deref(), Some("hi"));
    assert_eq!(decode_user_comment(b"\0\0\0\0\0\0\0\0        "), None);
    let xp: Vec<u8> = "태그\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(decode_xp(&xp).as_deref(), Some("태그"));
}

/// Photoshop 처럼 Adobe 마커가 있는(값이 반전된) CMYK JPEG.
fn cmyk_jpeg(w: usize, h: usize, inverted_cmyk: [u8; 4]) -> Vec<u8> {
    let mut comp = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_CMYK);
    comp.set_size(w, h);
    comp.set_quality(95.0);
    let mut started = comp.start_compress(Vec::new()).unwrap();
    let pixels: Vec<u8> = (0..w * h).flat_map(|_| inverted_cmyk).collect();
    started.write_scanlines(&pixels).unwrap();
    started.finish().unwrap()
}

#[test]
fn cmyk_jpeg_is_converted_to_rgb() {
    // 반전 저장: 잉크 없음 = 255. 빨강 = C 0 · M 100% · Y 100% · K 0
    let jpeg = cmyk_jpeg(64, 48, [255, 0, 0, 255]);
    assert!(crate::jpeg::scan_markers(&jpeg).adobe);
    let result = decode_bytes(jpeg.clone(), "cmyk.jpg").unwrap();
    assert_eq!(result.image.dimensions(), (64, 48));
    let p = result.image.get_pixel(10, 10).0;
    assert!(p[0] >= 240 && p[1] <= 15 && p[2] <= 15, "{p:?}");

    // 축소 디코딩도 같은 경로로
    let mut o = options("cmyk.jpg");
    o.thumbnail_hint = Some(16);
    let small = decode(jpeg.into(), &o).unwrap();
    assert!(
        small.image.width() < 64 && small.image.width() >= 16,
        "{:?}",
        small.image.dimensions()
    );
}
