//! WebP 애니메이션의 병렬 디코딩.
//! 프레임마다 따로 압축되어 있으므로 여러 프레임을 동시에 풀고, 앞 프레임에 의존하는 캔버스 합성만 차례로 한다.
//! 합성 결과는 `image-webp` 가 차례로 디코딩한 것과 같다.

use std::collections::VecDeque;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::codecs::webp::WebPDecoder;
use image::{DynamicImage, ImageDecoder, RgbaImage};
use rayon::prelude::*;

use crate::{DecodeError, MAX_FRAMES, Result, describe_image_error, msg_corrupt};

/// 한 번에 푸는 프레임 수의 상한.
const MAX_BATCH: usize = 8;
/// 한 번에 푸는 프레임들이 차지할 메모리 한도 (캔버스 크기 기준).
const BATCH_BYTES: u64 = 256 * 1024 * 1024;

const VP8X_ALPHA: u8 = 0x10;

pub(crate) fn u24(b: &[u8]) -> u32 {
    b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16
}

/// RIFF 청크 (이름, 본문). 잘린 청크는 남은 만큼만 준다.
pub(crate) fn riff_chunks(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut pos = 12usize;
    std::iter::from_fn(move || {
        let header = data.get(pos..pos.checked_add(8)?)?;
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let start = pos + 8;
        let end = start.checked_add(size)?;
        pos = end.checked_add(size & 1)?;
        Some((&header[..4], &data[start..end.min(data.len())]))
    })
}

/// ANMF 청크 하나.
struct Frame<'a> {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// 캔버스 위에 알파로 겹친다 (아니면 덮어쓴다).
    blend: bool,
    /// 다음 프레임을 그리기 전에 이 프레임 영역을 지운다.
    dispose: bool,
    /// 프레임 이미지 청크들 (`VP8 ` · `VP8L` · `ALPH` + `VP8 `).
    image: &'a [u8],
}

impl<'a> Frame<'a> {
    fn parse(body: &'a [u8]) -> Option<Self> {
        if body.len() < 24 {
            return None;
        }
        Some(Self {
            x: u24(&body[0..]) * 2,
            y: u24(&body[3..]) * 2,
            width: u24(&body[6..]) + 1,
            height: u24(&body[9..]) + 1,
            blend: body[15] & 0b10 == 0,
            dispose: body[15] & 0b01 != 0,
            image: &body[16..],
        })
    }

    fn fits(&self, (width, height): (u32, u32)) -> bool {
        self.x + self.width <= width && self.y + self.height <= height
    }

    fn covers(&self, canvas: (u32, u32)) -> bool {
        (self.x, self.y) == (0, 0) && (self.width, self.height) == canvas
    }

    fn is_opaque(&self) -> bool {
        self.image.starts_with(b"VP8 ")
    }

    /// 앞 프레임과 관계없이 캔버스 전체를 덮는지.
    fn is_independent(&self, canvas: (u32, u32)) -> bool {
        self.covers(canvas) && (!self.blend || self.is_opaque())
    }

    /// 프레임 이미지를 정지 WebP 파일로 싸서 디코딩한다.
    fn decode(&self) -> Result<RgbaImage> {
        let mut file = Vec::with_capacity(self.image.len() + 32);
        file.extend_from_slice(b"RIFF\0\0\0\0WEBP");
        if !self.is_opaque() {
            file.extend_from_slice(b"VP8X");
            file.extend_from_slice(&10u32.to_le_bytes());
            file.extend_from_slice(&[VP8X_ALPHA, 0, 0, 0]);
            file.extend_from_slice(&(self.width - 1).to_le_bytes()[..3]);
            file.extend_from_slice(&(self.height - 1).to_le_bytes()[..3]);
        }
        file.extend_from_slice(self.image);
        let size = (file.len() - 8) as u32;
        file[4..8].copy_from_slice(&size.to_le_bytes());

        let decoded = catch_unwind(AssertUnwindSafe(|| {
            let decoder =
                WebPDecoder::new(Cursor::new(&file[..])).map_err(|e| describe_image_error(&e))?;
            if decoder.dimensions() != (self.width, self.height) {
                return Err(DecodeError::failed(msg_corrupt()));
            }
            DynamicImage::from_decoder(decoder).map_err(|e| describe_image_error(&e))
        }));
        match decoded {
            Ok(image) => image.map(DynamicImage::into_rgba8),
            Err(_) => Err(DecodeError::failed(msg_corrupt())),
        }
    }
}

/// 알파를 곱하지 않은 색끼리 겹친다 (`image-webp` · libwebp 와 같은 정수 근사).
fn blend(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_a = src[3] as u32;
    match src_a {
        255 => return src,
        0 => return dst,
        _ => {}
    }
    let v = dst[3] as u32 * (255 - src_a);
    let dst_a = (((v + 0x80) >> 8) + v + 0x80) >> 8; // v / 255 반올림
    let out_a = src_a + dst_a;
    let scale = (1u32 << 24) / out_a + 1;
    let channel =
        |i: usize| (((src[i] as u32 * src_a + dst[i] as u32 * dst_a) * scale) >> 24) as u8;
    [channel(0), channel(1), channel(2), out_a as u8]
}

/// 프레임을 차례로 겹쳐 그리는 화면.
struct Canvas {
    image: RgbaImage,
    /// 다음 프레임을 그리기 전에 지울 영역 (x, y, 폭, 높이).
    clear: Option<(u32, u32, u32, u32)>,
}

impl Canvas {
    fn draw(&mut self, frame: &Frame<'_>, pixels: &RgbaImage) {
        let canvas = self.image.dimensions();
        let stride = canvas.0 as usize * 4;
        let output: &mut [u8] = &mut self.image;
        if let Some((x, y, w, h)) = self.clear.take() {
            // 캔버스 전체를 덮는 프레임 앞에서는 전체를 지운다 (image-webp 와 같게).
            let (x, y, w, h) = if frame.covers(canvas) {
                (0, 0, canvas.0, canvas.1)
            } else {
                (x, y, w, h)
            };
            for row in y as usize..(y + h) as usize {
                let start = row * stride + x as usize * 4;
                output[start..start + w as usize * 4].fill(0);
            }
        }
        let line = frame.width as usize * 4;
        for (row, src) in pixels.as_raw().chunks_exact(line).enumerate() {
            let start = (frame.y as usize + row) * stride + frame.x as usize * 4;
            let dst = &mut output[start..start + line];
            if frame.blend && !frame.is_opaque() {
                let (dst, _) = dst.as_chunks_mut::<4>();
                for (d, s) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
                    *d = blend(*s, *d);
                }
            } else {
                dst.copy_from_slice(src);
            }
        }
    }
}

/// 프레임을 몇 개씩 묶어 병렬로 디코딩하고, 합성한 뒤 `finish` 를 (역시 병렬로) 적용해 차례로 돌려준다.
/// 오류가 나면 그 앞 프레임까지 준 뒤 오류를 주고 끝난다.
pub(crate) struct ParallelFrames<'a, T, F> {
    size: (u32, u32),
    has_alpha: bool,
    frames: Vec<Option<Frame<'a>>>,
    canvas: Canvas,
    next: usize,
    batch: usize,
    ready: VecDeque<Result<T>>,
    finish: F,
}

impl<'a, T, F> ParallelFrames<'a, T, F>
where
    T: Send,
    F: Fn(RgbaImage) -> T + Sync,
{
    pub fn new(data: &'a [u8], size: (u32, u32), finish: F) -> Self {
        let mut has_alpha = false;
        let mut frames = Vec::new();
        for (id, body) in riff_chunks(data) {
            match id {
                b"VP8X" => has_alpha = body.first().is_some_and(|f| f & VP8X_ALPHA != 0),
                b"ANMF" if body.len() >= 16 && frames.len() < MAX_FRAMES => {
                    frames.push(Frame::parse(body).filter(|f| f.fits(size)));
                }
                _ => {}
            }
        }
        // 다른 이미지 디코딩과 UI 가 쓸 코어를 남겨 둔다.
        let threads = rayon::current_num_threads().div_ceil(2);
        let frame_bytes = (size.0 as u64 * size.1 as u64 * 4).max(1);
        let batch = threads
            .min(MAX_BATCH)
            .min((BATCH_BYTES / frame_bytes) as usize)
            .max(1);
        Self {
            size,
            has_alpha,
            frames,
            canvas: Canvas {
                image: RgbaImage::new(size.0, size.1),
                clear: None,
            },
            next: 0,
            batch,
            ready: VecDeque::new(),
            finish,
        }
    }

    fn decode_batch(&mut self) {
        // 첫 프레임은 혼자 풀어 가장 빨리 보여 준다.
        let count = if self.next == 0 { 1 } else { self.batch };
        let range = self.next..(self.next + count).min(self.frames.len());
        self.next = range.end;

        let decoded: Vec<Result<RgbaImage>> = self.frames[range.clone()]
            .par_iter()
            .map(|frame| match frame {
                Some(frame) => frame.decode(),
                None => Err(DecodeError::failed(msg_corrupt())),
            })
            .collect();

        let mut composed = Vec::with_capacity(decoded.len());
        let mut error = None;
        for (index, pixels) in range.zip(decoded) {
            match (pixels, &self.frames[index]) {
                (Ok(pixels), Some(frame)) => {
                    let image = if frame.is_independent(self.size) {
                        // 다음 프레임도 전체를 덮으면 캔버스에 남길 필요가 없다.
                        let needed = matches!(self.frames.get(index + 1),
                            Some(Some(next)) if !next.is_independent(self.size));
                        if needed {
                            self.canvas.image.copy_from_slice(&pixels);
                        }
                        pixels
                    } else {
                        self.canvas.draw(frame, &pixels);
                        self.canvas.image.clone()
                    };
                    self.canvas.clear =
                        frame
                            .dispose
                            .then_some((frame.x, frame.y, frame.width, frame.height));
                    composed.push(image);
                }
                (Err(e), _) => {
                    error = Some(e);
                    break;
                }
                (Ok(_), None) => unreachable!("invalid frames are not decoded"),
            }
        }

        let (has_alpha, finish) = (self.has_alpha, &self.finish);
        let finished: Vec<T> = composed
            .into_par_iter()
            .map(|mut image| {
                if !has_alpha {
                    // 알파가 없다고 표시된 파일은 빈 곳도 불투명하게 (검은색) 보인다.
                    image
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .for_each(|p| p[3] = 255);
                }
                finish(image)
            })
            .collect();
        self.ready.extend(finished.into_iter().map(Ok));
        if let Some(e) = error {
            self.ready.push_back(Err(e));
            self.next = self.frames.len();
        }
    }
}

impl<T, F> Iterator for ParallelFrames<'_, T, F>
where
    T: Send,
    F: Fn(RgbaImage) -> T + Sync,
{
    type Item = Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.ready.is_empty() && self.next < self.frames.len() {
            self.decode_batch();
        }
        self.ready.pop_front()
    }
}
