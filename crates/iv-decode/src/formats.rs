//! 형식별 디코더 → 공통 [`Raster`] (8bit RGBA + 색 프로필 + 메타 정보 원본).
//! 디코더 안의 패닉(손상된 파일에 대한 일부 크레이트의 반응)은 [`decode_kind`] 가 받아 "손상됨"으로 바꾼다.

use iv_core::t;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::codecs::bmp::BmpDecoder;
use image::codecs::dds::DdsDecoder;
use image::codecs::gif::GifDecoder;
use image::codecs::hdr::HdrDecoder;
use image::codecs::ico::IcoDecoder;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::openexr::OpenExrDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::pnm::PnmDecoder;
use image::codecs::qoi::QoiDecoder;
use image::codecs::tga::TgaDecoder;
use image::codecs::tiff::TiffDecoder;
use image::codecs::webp::WebPDecoder;
use image::{ColorType, DynamicImage, ImageDecoder, RgbaImage};
use iv_color::{ColorOutcome, OutputColorProfile};

use crate::detect::Kind;
use crate::jpeg::{self, MozPixels};
use crate::metadata::MetaSources;
use crate::{DecodeError, Result, describe_image_error, msg_corrupt, msg_no_codec};

/// 디코딩한 픽셀과 그에 딸린 정보.
pub(crate) struct Raster {
    pub image: RgbaImage,
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
    pub meta: MetaSources,
    /// EXIF 방향을 적용할지 (HEIF · AVIF · JXL 은 디코더가 컨테이너의 회전을 이미 적용한다).
    pub use_exif_orientation: bool,
    /// EXIF 대신 쓸 방향 (RAW).
    pub orientation: Option<u8>,
    /// 회색조 원본 (색 변환하지 않는다).
    pub gray: bool,
    /// 이미 출력 색 공간으로 바꿨으면 그 결과 (CMYK).
    pub color_done: Option<ColorOutcome>,
    /// 저장된(방향 적용 전) 원본 크기. 축소 디코딩했으면 디코딩 크기보다 크다.
    pub stored_width: u32,
    pub stored_height: u32,
}

impl Raster {
    fn new(image: RgbaImage) -> Self {
        let (w, h) = image.dimensions();
        Self {
            image,
            icc: None,
            exif: None,
            meta: MetaSources::default(),
            use_exif_orientation: true,
            orientation: None,
            gray: false,
            color_done: None,
            stored_width: w,
            stored_height: h,
        }
    }
}

/// 디코딩 조건.
pub(crate) struct Request<'a> {
    pub data: &'a [u8],
    pub page: usize,
    /// 크기 검사 (픽셀 한도). 디코딩 전에 부른다.
    pub check: &'a dyn Fn(u32, u32) -> Result<()>,
    /// JPEG 축소 디코딩: (방향 적용 전 크기, EXIF 방향) → 필요한 n/8.
    pub jpeg_scale: &'a dyn Fn(u32, u32, u8) -> Option<u8>,
    /// 썸네일: RAW 는 내장 미리보기를 쓴다.
    pub thumbnail: bool,
    pub output: &'a OutputColorProfile,
}

fn img_err(e: image::ImageError) -> DecodeError {
    describe_image_error(&e)
}

fn is_gray(color: ColorType) -> bool {
    matches!(
        color,
        ColorType::L8 | ColorType::La8 | ColorType::L16 | ColorType::La16
    )
}

/// 선형 실수(HDR · EXR) → sRGB 8bit.
fn linear_float_to_srgb8(image: DynamicImage) -> RgbaImage {
    let float = image.into_rgba32f();
    let (w, h) = float.dimensions();
    let encode = |v: f32| -> u8 {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    let data = float
        .pixels()
        .flat_map(|p| {
            [
                encode(p[0]),
                encode(p[1]),
                encode(p[2]),
                (p[3].clamp(0.0, 1.0) * 255.0).round() as u8,
            ]
        })
        .collect();
    RgbaImage::from_raw(w, h, data).expect("size matches")
}

/// `image` 크레이트 디코더 공통 경로.
fn decode_generic(
    mut decoder: impl ImageDecoder,
    req: &Request<'_>,
    linear: bool,
) -> Result<Raster> {
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(DecodeError::failed(t!("error.no_image_size")));
    }
    (req.check)(w, h)?;
    let icc = decoder.icc_profile().ok().flatten();
    let exif = decoder.exif_metadata().ok().flatten();
    let xmp = decoder.xmp_metadata().ok().flatten();
    let iptc = decoder.iptc_metadata().ok().flatten();
    let gray = is_gray(decoder.color_type());
    let float = matches!(decoder.color_type(), ColorType::Rgb32F | ColorType::Rgba32F);
    let image = DynamicImage::from_decoder(decoder).map_err(img_err)?;
    let image = if linear && float {
        linear_float_to_srgb8(image)
    } else {
        image.into_rgba8()
    };
    let mut raster = Raster::new(image);
    raster.icc = icc;
    raster.exif = exif;
    raster.meta.xmp = xmp;
    raster.meta.iptc = iptc;
    raster.gray = gray;
    Ok(raster)
}

/// PNG 텍스트 청크 (tEXt · zTXt · iTXt).
fn png_texts(data: &[u8]) -> Vec<(String, String)> {
    let mut texts = Vec::new();
    let mut pos = 8;
    let latin1 = |b: &[u8]| -> String { b.iter().map(|&c| c as char).collect() };
    let inflate =
        |b: &[u8]| miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(b, 1 << 20).ok();
    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let Some(body) = data.get(pos + 8..pos + 8 + len) else {
            break;
        };
        let split = |b: &[u8]| -> Option<(String, usize)> {
            let nul = b.iter().position(|&c| c == 0)?;
            Some((latin1(&b[..nul]), nul + 1))
        };
        match kind {
            b"tEXt" => {
                if let Some((key, at)) = split(body) {
                    texts.push((key, latin1(&body[at..])));
                }
            }
            b"zTXt" => {
                if let Some((key, at)) = split(body)
                    && let Some(text) = body.get(at + 1..).and_then(inflate)
                {
                    texts.push((key, latin1(&text)));
                }
            }
            b"iTXt" => {
                if let Some((key, at)) = split(body) {
                    let rest = &body[at..];
                    if rest.len() >= 2 {
                        let compressed = rest[0] == 1;
                        let rest = &rest[2..];
                        // 언어 태그 \0 번역된 키워드 \0 본문
                        if let Some(lang_end) = rest.iter().position(|&c| c == 0) {
                            let rest = &rest[lang_end + 1..];
                            if let Some(tk_end) = rest.iter().position(|&c| c == 0) {
                                let body = &rest[tk_end + 1..];
                                let text = if compressed {
                                    inflate(body)
                                } else {
                                    Some(body.to_vec())
                                };
                                if let Some(text) = text {
                                    texts.push((key, String::from_utf8_lossy(&text).into_owned()));
                                }
                            }
                        }
                    }
                }
            }
            // 텍스트는 IDAT 뒤에도 올 수 있다: IEND 까지 읽는다.
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    texts
}

/// GIF 주석 확장 블록.
fn gif_comments(data: &[u8]) -> Vec<String> {
    let mut comments = Vec::new();
    if data.len() < 13 {
        return comments;
    }
    let mut pos = 13;
    let flags = data[10];
    if flags & 0x80 != 0 {
        pos += 3 * (1 << ((flags & 7) + 1));
    }
    let skip_blocks = |mut p: usize, out: Option<&mut Vec<u8>>| -> usize {
        let mut out = out;
        while p < data.len() {
            let n = data[p] as usize;
            p += 1;
            if n == 0 {
                break;
            }
            if let Some(o) = out.as_deref_mut() {
                o.extend_from_slice(&data[p..(p + n).min(data.len())]);
            }
            p += n;
        }
        p
    };
    while pos < data.len() {
        match data[pos] {
            0x21 if pos + 1 < data.len() => {
                if data[pos + 1] == 0xFE {
                    let mut text = Vec::new();
                    pos = skip_blocks(pos + 2, Some(&mut text));
                    let t = jpeg::decode_text(&text);
                    if !t.trim().is_empty() {
                        comments.push(t);
                    }
                } else {
                    pos = skip_blocks(pos + 2, None);
                }
            }
            0x2C if pos + 10 <= data.len() => {
                let flags = data[pos + 9];
                pos += 10;
                if flags & 0x80 != 0 {
                    pos += 3 * (1 << ((flags & 7) + 1));
                }
                pos = skip_blocks(pos + 1, None); // LZW 최소 코드 크기 다음 데이터 블록
            }
            _ => break,
        }
    }
    comments
}

fn decode_jpeg(req: &Request<'_>) -> Result<Raster> {
    let mut decoder = JpegDecoder::new(Cursor::new(req.data)).map_err(img_err)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(DecodeError::failed(t!("error.no_image_size")));
    }
    (req.check)(w, h)?;
    let icc = decoder.icc_profile().ok().flatten();
    let exif = decoder.exif_metadata().ok().flatten();
    let xmp = decoder.xmp_metadata().ok().flatten();
    let iptc = decoder.iptc_metadata().ok().flatten();
    let markers = jpeg::scan_markers(req.data);
    let orientation = exif
        .as_deref()
        .and_then(crate::exif_items::parse)
        .map_or(1, |e| crate::exif_items::orientation(&e));
    let numerator = (req.jpeg_scale)(w, h, orientation);
    let cmyk = markers.components == 4;
    let gray = markers.components == 1;

    let mut raster = if cmyk || numerator.is_some() {
        let decoded = jpeg::decode_moz(req.data, numerator.unwrap_or(8))?;
        match decoded.pixels {
            MozPixels::Rgba(pixels) => Raster::new(
                RgbaImage::from_raw(decoded.width, decoded.height, pixels)
                    .ok_or_else(|| DecodeError::failed(msg_corrupt()))?,
            ),
            MozPixels::Cmyk(pixels) => {
                let (rgba, outcome) =
                    iv_color::cmyk_to_rgba8(&pixels, icc.as_deref(), markers.adobe, req.output);
                let mut r = Raster::new(
                    RgbaImage::from_raw(decoded.width, decoded.height, rgba)
                        .ok_or_else(|| DecodeError::failed(msg_corrupt()))?,
                );
                r.color_done = Some(outcome);
                r
            }
        }
    } else {
        Raster::new(
            DynamicImage::from_decoder(decoder)
                .map_err(img_err)?
                .into_rgba8(),
        )
    };
    raster.stored_width = w;
    raster.stored_height = h;
    raster.icc = icc;
    raster.exif = exif;
    raster.meta.xmp = xmp;
    raster.meta.iptc = iptc;
    raster.meta.texts = markers
        .comments
        .into_iter()
        .map(|c| ("comment".to_owned(), c))
        .collect();
    raster.gray = gray;
    Ok(raster)
}

fn decode_tiff(req: &Request<'_>) -> Result<Raster> {
    if req.page == 0 {
        return decode_generic(
            TiffDecoder::new(Cursor::new(req.data)).map_err(img_err)?,
            req,
            false,
        );
    }
    let page = crate::tiff_pages::decode_page(req.data, req.page, req.check)?;
    let mut raster = match page.cmyk {
        Some(cmyk) => {
            let (w, h) = page.image.dimensions();
            let (rgba, outcome) =
                iv_color::cmyk_to_rgba8(&cmyk, page.icc.as_deref(), false, req.output);
            let mut r = Raster::new(
                RgbaImage::from_raw(w, h, rgba)
                    .ok_or_else(|| DecodeError::failed(msg_corrupt()))?,
            );
            r.color_done = Some(outcome);
            r
        }
        None => Raster::new(page.image),
    };
    raster.gray = page.gray;
    raster.icc = page.icc;
    Ok(raster)
}

/// CUR 은 ICO 와 구조가 같다 (형식 번호만 2). ICO 로 바꿔 읽는다.
fn decode_cur(req: &Request<'_>) -> Result<Raster> {
    let mut patched = req.data.to_vec();
    patched[2] = 1;
    decode_generic(
        IcoDecoder::new(Cursor::new(&patched[..])).map_err(img_err)?,
        req,
        false,
    )
}

fn decode_psd(req: &Request<'_>) -> Result<Raster> {
    let data = req.data;
    if data.len() < 26 {
        return Err(DecodeError::failed(msg_corrupt()));
    }
    let height = u32::from_be_bytes([data[14], data[15], data[16], data[17]]);
    let width = u32::from_be_bytes([data[18], data[19], data[20], data[21]]);
    (req.check)(width, height)?;
    let psd = psd::Psd::from_bytes(data).map_err(|_| DecodeError::failed(msg_corrupt()))?;
    let image = RgbaImage::from_raw(psd.width(), psd.height(), psd.rgba())
        .ok_or_else(|| DecodeError::failed(msg_corrupt()))?;
    Ok(Raster::new(image))
}

fn decode_heif(req: &Request<'_>) -> Result<Raster> {
    let info = heic_decoder::probe(req.data).map_err(|_| DecodeError::failed(msg_corrupt()))?;
    (req.check)(info.width as u32, info.height as u32)?;
    let decoded = heic_decoder::decode(req.data).map_err(|_| DecodeError::failed(msg_corrupt()))?;
    let rgba = decoded
        .to_rgba8()
        .map_err(|_| DecodeError::failed(msg_no_codec()))?;
    let image = RgbaImage::from_raw(rgba.width as u32, rgba.height as u32, rgba.data)
        .ok_or_else(|| DecodeError::failed(msg_corrupt()))?;
    let mut raster = Raster::new(image);
    raster.icc = decoded.metadata.icc_profile;
    raster.exif = decoded.metadata.exif;
    raster.meta.xmp = decoded.metadata.xmp;
    raster.use_exif_orientation = false; // irot · imir 를 디코더가 적용했다
    raster.gray = decoded.chroma_format_idc == 0;
    Ok(raster)
}

fn decode_avif(req: &Request<'_>) -> Result<Raster> {
    use avif_decode::Image;
    let decoder = avif_decode::Decoder::from_avif(req.data)
        .map_err(|_| DecodeError::failed(msg_corrupt()))?;
    let image = decoder
        .to_image()
        .map_err(|_| DecodeError::failed(msg_corrupt()))?;
    let (w, h, gray, rgba): (usize, usize, bool, Vec<u8>) = match image {
        Image::Rgb8(img) => (
            img.width(),
            img.height(),
            false,
            img.pixels().flat_map(|p| [p.r, p.g, p.b, 255]).collect(),
        ),
        Image::Rgba8(img) => (
            img.width(),
            img.height(),
            false,
            img.pixels().flat_map(|p| [p.r, p.g, p.b, p.a]).collect(),
        ),
        Image::Rgb16(img) => (
            img.width(),
            img.height(),
            false,
            img.pixels()
                .flat_map(|p| [(p.r >> 8) as u8, (p.g >> 8) as u8, (p.b >> 8) as u8, 255])
                .collect(),
        ),
        Image::Rgba16(img) => (
            img.width(),
            img.height(),
            false,
            img.pixels()
                .flat_map(|p| {
                    [
                        (p.r >> 8) as u8,
                        (p.g >> 8) as u8,
                        (p.b >> 8) as u8,
                        (p.a >> 8) as u8,
                    ]
                })
                .collect(),
        ),
        Image::Gray8(img) => (
            img.width(),
            img.height(),
            true,
            img.pixels()
                .flat_map(|p| [p.value(), p.value(), p.value(), 255])
                .collect(),
        ),
        Image::Gray16(img) => (
            img.width(),
            img.height(),
            true,
            img.pixels()
                .flat_map(|p| {
                    let v = (p.value() >> 8) as u8;
                    [v, v, v, 255]
                })
                .collect(),
        ),
    };
    (req.check)(w as u32, h as u32)?;
    let image = RgbaImage::from_raw(w as u32, h as u32, rgba)
        .ok_or_else(|| DecodeError::failed(msg_corrupt()))?;
    let mut raster = Raster::new(image);
    raster.gray = gray;
    raster.use_exif_orientation = false;
    Ok(raster)
}

fn raw_orientation(o: rawler::Orientation) -> u8 {
    use rawler::Orientation as O;
    match o {
        O::HorizontalFlip => 2,
        O::Rotate180 => 3,
        O::VerticalFlip => 4,
        O::Transpose => 5,
        O::Rotate90 => 6,
        O::Transverse => 7,
        O::Rotate270 => 8,
        _ => 1,
    }
}

fn decode_raw(req: &Request<'_>) -> Result<Raster> {
    use rawler::decoders::RawDecodeParams;
    use rawler::imgop::develop::RawDevelop;
    use rawler::rawsource::RawSource;

    let fail = |_| DecodeError::failed(msg_no_codec());
    let source = RawSource::new_from_slice(req.data);
    let decoder = rawler::get_decoder(&source).map_err(fail)?;
    let params = RawDecodeParams::default();
    // 크기 · 방향만 먼저 읽는다 (픽셀은 풀지 않는다)
    let probe = decoder.raw_image(&source, &params, true).map_err(fail)?;
    (req.check)(probe.width as u32, probe.height as u32)?;
    let orientation = raw_orientation(probe.orientation);

    let image = if req.thumbnail {
        // 썸네일은 내장 미리보기(JPEG)로 빠르게
        decoder
            .preview_image(&source, &params)
            .ok()
            .flatten()
            .or_else(|| decoder.thumbnail_image(&source, &params).ok().flatten())
    } else {
        None
    };
    let image = match image {
        Some(image) => image.into_rgba8(),
        None => {
            let raw = decoder.raw_image(&source, &params, false).map_err(fail)?;
            let developed = RawDevelop::default()
                .develop_intermediate(&raw)
                .map_err(fail)?
                .to_dynamic_image()
                .ok_or_else(|| DecodeError::failed(msg_corrupt()))?;
            developed.into_rgba8()
        }
    };
    let mut raster = Raster::new(image);
    raster.orientation = Some(orientation);
    raster.use_exif_orientation = false;
    // TIFF 구조 RAW 의 EXIF (카메라 · 렌즈 · 노출 정보)
    raster.exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(req.data))
        .ok()
        .map(|e| e.buf().to_vec());
    Ok(raster)
}

fn decode_inner(kind: Kind, req: &Request<'_>) -> Result<Raster> {
    let cursor = || Cursor::new(req.data);
    match kind {
        Kind::Jpeg => decode_jpeg(req),
        Kind::Png => {
            let mut raster =
                decode_generic(PngDecoder::new(cursor()).map_err(img_err)?, req, false)?;
            raster.meta.texts = png_texts(req.data);
            Ok(raster)
        }
        Kind::Gif => {
            let mut raster =
                decode_generic(GifDecoder::new(cursor()).map_err(img_err)?, req, false)?;
            raster.meta.texts = gif_comments(req.data)
                .into_iter()
                .map(|c| ("comment".to_owned(), c))
                .collect();
            Ok(raster)
        }
        Kind::WebP => decode_generic(WebPDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Bmp => decode_generic(BmpDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Ico => decode_generic(IcoDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Cur => decode_cur(req),
        Kind::Tiff => decode_tiff(req),
        Kind::Tga => decode_generic(TgaDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Pnm => decode_generic(PnmDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Dds => decode_generic(DdsDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Hdr => decode_generic(HdrDecoder::new(cursor()).map_err(img_err)?, req, true),
        Kind::Exr => decode_generic(OpenExrDecoder::new(cursor()).map_err(img_err)?, req, true),
        Kind::Qoi => decode_generic(QoiDecoder::new(cursor()).map_err(img_err)?, req, false),
        Kind::Jxl => {
            let decoder = jxl_oxide::integration::JxlDecoder::new(cursor()).map_err(img_err)?;
            let mut raster = decode_generic(decoder, req, false)?;
            raster.use_exif_orientation = false; // 코드스트림의 방향을 디코더가 적용한다
            Ok(raster)
        }
        Kind::Jp2 => {
            let settings = hayro_jpeg2000::DecodeSettings::default();
            let image = hayro_jpeg2000::Image::new(req.data, &settings)
                .map_err(|_| DecodeError::failed(msg_corrupt()))?;
            decode_generic(image, req, false)
        }
        Kind::Psd => decode_psd(req),
        Kind::Pcx => decode_generic(
            image_extras::pcx::PCXDecoder::new(cursor()).map_err(img_err)?,
            req,
            false,
        ),
        Kind::Heif => decode_heif(req),
        Kind::Avif => decode_avif(req),
        Kind::Raw => decode_raw(req),
    }
}

/// 형식별로 디코딩한다. 디코더가 패닉하면 손상된 파일로 본다.
pub(crate) fn decode_kind(kind: Kind, req: &Request<'_>) -> Result<Raster> {
    match catch_unwind(AssertUnwindSafe(|| decode_inner(kind, req))) {
        Ok(result) => result,
        Err(_) => Err(DecodeError::failed(msg_corrupt())),
    }
}
