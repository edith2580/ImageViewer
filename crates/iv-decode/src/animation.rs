//! 애니메이션(GIF / WebP) 원본 데이터와 프레임 정보 (C# `AnimationSource`).
//! 프레임은 미리 모두 풀어 두지 않고, 재생하는 쪽이 [`AnimationSource::frames`] 로 차례로 디코딩한다.
//! (큰 애니메이션을 한 번에 풀면 수 GB 의 메모리와 수 초의 대기가 필요하다)
//! 재생할 때는 [`AnimationSource::map_frames`] 로 WebP 프레임을 여러 개씩 병렬로 디코딩한다.

use iv_core::t;
use std::io::Cursor;
use std::sync::Arc;

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, RgbaImage};
use iv_color::OutputColorProfile;

use crate::detect::Kind;
use crate::webp_frames::{ParallelFrames, riff_chunks, u24};
use crate::{DecodeError, MAX_FRAMES, Result, describe_image_error, msg_corrupt};

/// GIF 프레임 지연이 이 값 이하이면 100ms 로 표시한다 (브라우저 동작과 같다).
pub const GIF_MIN_DELAY_MS: u32 = 10;
pub const DEFAULT_DELAY_MS: u32 = 100;

/// 프레임 지연 보정.
/// - GIF: 0 ~ 10ms 는 100ms (지연 0 으로 최대한 빠르게 깜빡이게 만든 GIF 에 대한 브라우저 공통 규칙).
/// - WebP: 동영상을 변환한 파일은 40, 40, 40, 40, 1, 39 처럼 1ms 프레임이 섞여 있다.
///   이를 100ms 로 늘리면 주기적으로 멈칫하므로 그대로 쓴다.
///   모든 프레임이 0 ~ 10ms 인 경우에만(지연 정보가 없는 파일) 100ms 로 표시한다.
pub fn normalize_delays(durations_ms: &[u32], format: &str) -> Vec<u32> {
    if format == "GIF" || durations_ms.iter().all(|&d| d <= GIF_MIN_DELAY_MS) {
        durations_ms
            .iter()
            .map(|&d| {
                if d <= GIF_MIN_DELAY_MS {
                    DEFAULT_DELAY_MS
                } else {
                    d
                }
            })
            .collect()
    } else {
        durations_ms.iter().map(|&d| d.max(1)).collect()
    }
}

/// 애니메이션 원본.
pub struct AnimationSource {
    data: Arc<[u8]>,
    kind: Kind,
    width: u32,
    height: u32,
    delays_ms: Vec<u32>,
    icc: Option<Vec<u8>>,
    output: OutputColorProfile,
    source_color_profile: Option<String>,
}

impl std::fmt::Debug for AnimationSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnimationSource")
            .field("format", &self.format())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frames", &self.delays_ms.len())
            .finish()
    }
}

/// 프레임 정보 (지연 ms, 캔버스 크기, ICC).
struct Probe {
    width: u32,
    height: u32,
    delays: Vec<u32>,
    icc: Option<Vec<u8>>,
}

fn probe_gif(data: &[u8]) -> Option<Probe> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.skip_frame_decoding(true);
    let mut decoder = options.read_info(Cursor::new(data)).ok()?;
    let (width, height) = (decoder.width() as u32, decoder.height() as u32);
    let mut delays = Vec::new();
    while delays.len() < MAX_FRAMES {
        match decoder.read_next_frame() {
            Ok(Some(frame)) => delays.push(frame.delay as u32 * 10),
            Ok(None) => break,
            Err(_) => break, // 손상된 뒤쪽은 버리고 읽은 프레임까지
        }
    }
    Some(Probe {
        width,
        height,
        delays,
        icc: None,
    })
}

/// WebP RIFF 청크에서 캔버스 크기 · 프레임 지연 · ICC 를 읽는다 (프레임은 풀지 않는다).
fn probe_webp(data: &[u8]) -> Option<Probe> {
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    let (mut width, mut height) = (0, 0);
    let mut delays = Vec::new();
    let mut icc = None;
    for (id, body) in riff_chunks(data) {
        match id {
            b"VP8X" if body.len() >= 10 => {
                width = u24(&body[4..7]) + 1;
                height = u24(&body[7..10]) + 1;
            }
            b"ICCP" => icc = Some(body.to_vec()),
            b"ANMF" if body.len() >= 16 && delays.len() < MAX_FRAMES => {
                delays.push(u24(&body[12..15]));
            }
            _ => {}
        }
    }
    Some(Probe {
        width,
        height,
        delays,
        icc,
    })
}

impl AnimationSource {
    /// 프레임이 2개 이상인 애니메이션이면 정보를 만든다. 애니메이션이 아니거나 읽을 수 없으면 None.
    pub fn try_create(
        data: Arc<[u8]>,
        kind: Kind,
        output: OutputColorProfile,
    ) -> Option<AnimationSource> {
        let probe = match kind {
            Kind::Gif => probe_gif(&data)?,
            Kind::WebP => probe_webp(&data)?,
            _ => return None,
        };
        if probe.delays.len() < 2 || probe.width == 0 || probe.height == 0 {
            return None;
        }
        let source_color_profile = probe.icc.as_deref().map(|icc| {
            iv_color::icc_description(icc)
                .unwrap_or_else(|| t!("color.embedded_icc_profile").to_owned())
        });
        let delays_ms = normalize_delays(&probe.delays, kind.name());
        Some(AnimationSource {
            data,
            kind,
            width: probe.width,
            height: probe.height,
            delays_ms,
            icc: probe.icc,
            output,
            source_color_profile,
        })
    }

    pub fn format(&self) -> &'static str {
        self.kind.name()
    }

    /// 캔버스(전체 화면) 크기.
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn frame_count(&self) -> usize {
        self.delays_ms.len()
    }

    /// 각 프레임의 표시 시간(ms). [`normalize_delays`] 로 보정한 값.
    pub fn delays_ms(&self) -> &[u32] {
        &self.delays_ms
    }

    /// 파일에 색 프로필이 있으면 그 설명, 없으면 None (sRGB 로 간주).
    pub fn source_color_profile(&self) -> Option<&str> {
        self.source_color_profile.as_deref()
    }

    /// 프레임을 변환할 화면 색 공간.
    pub fn output(&self) -> &OutputColorProfile {
        &self.output
    }

    /// 원본 데이터 크기 (메모리 사용량 추정용).
    pub fn data_len(&self) -> usize {
        self.data.len()
    }

    /// 프레임을 차례로 디코딩한다 (캔버스 크기로 합성된 RGBA, 출력 색 공간으로 변환).
    pub fn frames(&self) -> Result<Box<dyn Iterator<Item = Result<RgbaImage>> + '_>> {
        let cursor = Cursor::new(self.data.clone());
        let frames: image::Frames<'_> = match self.kind {
            Kind::Gif => GifDecoder::new(cursor)
                .map_err(|e| describe_image_error(&e))?
                .into_frames(),
            Kind::WebP => WebPDecoder::new(cursor)
                .map_err(|e| describe_image_error(&e))?
                .into_frames(),
            _ => return Err(DecodeError::failed(msg_corrupt())),
        };
        let icc = self.icc.clone();
        let output = self.output.clone();
        let (width, height) = (self.width, self.height);
        Ok(Box::new(frames.take(MAX_FRAMES).map(move |frame| {
            let frame = frame.map_err(|e| describe_image_error(&e))?;
            let mut buffer = frame.into_buffer();
            if buffer.width() != width || buffer.height() != height {
                // 디코더가 다른 캔버스 크기를 쓰면 맞춘다 (손상된 헤더)
                let mut canvas = RgbaImage::new(width, height);
                image::imageops::overlay(&mut canvas, &buffer, 0, 0);
                buffer = canvas;
            }
            iv_color::convert_rgba8(&mut buffer, icc.as_deref(), &output);
            Ok(buffer)
        })))
    }

    /// 프레임을 차례로 디코딩해 `finish` 를 적용한 결과를 돌려준다. 프레임 내용은 [`Self::frames`] 와 같다.
    /// WebP 는 몇 프레임씩 미리 병렬로 디코딩하고 `finish` 도 작업 스레드에서 부른다.
    /// GIF 는 앞에서부터만 풀 수 있어 하나씩 처리한다.
    pub fn map_frames<'a, T: Send + 'a>(
        &'a self,
        finish: impl Fn(RgbaImage) -> T + Sync + 'a,
    ) -> Result<Box<dyn Iterator<Item = Result<T>> + 'a>> {
        if self.kind != Kind::WebP {
            return Ok(Box::new(
                self.frames()?.map(move |frame| frame.map(&finish)),
            ));
        }
        Ok(Box::new(ParallelFrames::new(
            &self.data,
            (self.width, self.height),
            move |mut image: RgbaImage| {
                iv_color::convert_rgba8(&mut image, self.icc.as_deref(), &self.output);
                finish(image)
            },
        )))
    }

    /// 첫 프레임을 정지 이미지로 디코딩한다 (재생을 끈 경우 · 썸네일 · 필터 적용용).
    pub fn decode_first_frame(&self) -> Result<RgbaImage> {
        self.frames()?
            .next()
            .unwrap_or_else(|| Err(DecodeError::failed(t!("error.animation_first_frame"))))
    }
}
