//! 상단 메뉴 아이콘. C# 판 `Resources/Icons.axaml` 의 경로(24×24 좌표)를 그대로 쓰고,
//! 화면 배율에 맞춰 알파 마스크 텍스처로 직접 래스터화한다 (SVG 의존성 없이).
//! 채우기 규칙은 Avalonia `StreamGeometry` 기본값과 같은 even-odd.

use egui::{Color32, ColorImage, Context, Image, TextureHandle, TextureOptions, Vec2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    FolderOpen,
    View,
    Filter,
    Slideshow,
    Settings,
    /// 메뉴 체크 표시.
    Check,
    /// 메뉴 라디오 표시.
    RadioDot,
}

impl Icon {
    const ALL: [Icon; 7] = [
        Icon::FolderOpen,
        Icon::View,
        Icon::Filter,
        Icon::Slideshow,
        Icon::Settings,
        Icon::Check,
        Icon::RadioDot,
    ];

    fn path(self) -> &'static str {
        match self {
            Icon::FolderOpen => {
                "M10,4 H4 C2.9,4 2,4.9 2,6 V18 C2,19.1 2.9,20 4,20 H20 C21.1,20 22,19.1 22,18 V8 C22,6.9 21.1,6 20,6 H12 L10,4 Z"
            }
            Icon::View => {
                "M12,4.5 C7,4.5 2.73,7.61 1,12 C2.73,16.39 7,19.5 12,19.5 C17,19.5 21.27,16.39 23,12 C21.27,7.61 17,4.5 12,4.5 Z M12,17 C9.24,17 7,14.76 7,12 C7,9.24 9.24,7 12,7 C14.76,7 17,9.24 17,12 C17,14.76 14.76,17 12,17 Z M12,9 C10.34,9 9,10.34 9,12 C9,13.66 10.34,15 12,15 C13.66,15 15,13.66 15,12 C15,10.34 13.66,9 12,9 Z"
            }
            Icon::Filter => {
                "M12,3 C7.03,3 3,6.58 3,11 C3,13.76 4.5,16.2 6.8,17.65 C7.5,18.08 7.8,18.92 7.5,19.68 C7.3,20.21 7.69,20.8 8.26,20.8 C9.43,20.8 10.67,20.38 11.45,19.65 C11.63,19.66 11.81,19.67 12,19.67 C16.97,19.67 21,16.09 21,11.67 C21,6.58 16.97,3 12,3 Z M6.5,12 C5.67,12 5,11.33 5,10.5 C5,9.67 5.67,9 6.5,9 C7.33,9 8,9.67 8,10.5 C8,11.33 7.33,12 6.5,12 Z M9.5,8 C8.67,8 8,7.33 8,6.5 C8,5.67 8.67,5 9.5,5 C10.33,5 11,5.67 11,6.5 C11,7.33 10.33,8 9.5,8 Z M14.5,8 C13.67,8 13,7.33 13,6.5 C13,5.67 13.67,5 14.5,5 C15.33,5 16,5.67 16,6.5 C16,7.33 15.33,8 14.5,8 Z M17.5,12 C16.67,12 16,11.33 16,10.5 C16,9.67 16.67,9 17.5,9 C18.33,9 19,9.67 19,10.5 C19,11.33 18.33,12 17.5,12 Z"
            }
            Icon::Slideshow => {
                "M2,4 H22 V16 H2 Z M4,6 V14 H20 V6 Z M10,7.5 L15.5,10 L10,12.5 Z M7,18 H17 V20 H7 Z"
            }
            Icon::Settings => {
                "M19.14,12.94 C19.18,12.64 19.2,12.33 19.2,12 C19.2,11.67 19.18,11.36 19.13,11.06 L21.16,9.48 C21.34,9.34 21.39,9.07 21.28,8.87 L19.36,5.55 C19.24,5.33 18.99,5.26 18.77,5.33 L16.38,6.29 C15.88,5.91 15.35,5.59 14.76,5.35 L14.4,2.81 C14.36,2.57 14.16,2.4 13.92,2.4 H10.08 C9.84,2.4 9.64,2.57 9.6,2.81 L9.24,5.35 C8.65,5.59 8.12,5.92 7.62,6.29 L5.23,5.33 C5.01,5.25 4.76,5.33 4.64,5.55 L2.72,8.87 C2.6,9.09 2.66,9.34 2.84,9.48 L4.87,11.06 C4.82,11.36 4.8,11.69 4.8,12 C4.8,12.31 4.82,12.64 4.87,12.94 L2.84,14.52 C2.66,14.66 2.61,14.93 2.72,15.13 L4.64,18.45 C4.76,18.67 5.01,18.74 5.23,18.67 L7.62,17.71 C8.12,18.09 8.65,18.41 9.24,18.65 L9.6,21.19 C9.64,21.43 9.84,21.6 10.08,21.6 H13.92 C14.16,21.6 14.36,21.43 14.4,21.19 L14.76,18.65 C15.35,18.41 15.88,18.09 16.38,17.71 L18.77,18.67 C18.99,18.75 19.24,18.67 19.36,18.45 L21.28,15.13 C21.4,14.91 21.34,14.66 21.16,14.52 L19.14,12.94 Z M12,15.6 C10.02,15.6 8.4,13.98 8.4,12 C8.4,10.02 10.02,8.4 12,8.4 C13.98,8.4 15.6,10.02 15.6,12 C15.6,13.98 13.98,15.6 12,15.6 Z"
            }
            Icon::Check => "M9,16.17 L4.83,12 L3.41,13.41 L9,19 L21,7 L19.59,5.59 Z",
            Icon::RadioDot => {
                "M12,7 C14.76,7 17,9.24 17,12 C17,14.76 14.76,17 12,17 C9.24,17 7,14.76 7,12 C7,9.24 9.24,7 12,7 Z"
            }
        }
    }
}

/// C# 판 메뉴 아이콘 색 (#7DB4FF).
pub const MENU_ICON_COLOR: Color32 = Color32::from_rgb(0x7D, 0xB4, 0xFF);
/// C# 판 메뉴 아이콘 크기 (15×15).
pub const MENU_ICON_SIZE: f32 = 15.0;

/// 화면 배율별로 만든 아이콘 텍스처. 배율이 바뀌면(다른 모니터로 옮기면) 다시 만든다.
#[derive(Default)]
pub struct Icons {
    textures: Vec<TextureHandle>,
    pixels_per_point: f32,
    size: f32,
}

impl Icons {
    /// `size`(포인트) 크기로 칠할 아이콘 이미지. 색은 `tint` 로 준다.
    pub fn image(&mut self, ctx: &Context, icon: Icon, size: f32, tint: Color32) -> Image<'static> {
        let ppp = ctx.pixels_per_point();
        if self.textures.is_empty() || self.pixels_per_point != ppp || self.size != size {
            let px = (size * ppp).round().max(1.0) as usize;
            self.textures = Icon::ALL
                .iter()
                .map(|&i| {
                    let mask = rasterize(i.path(), px);
                    let image = ColorImage::from_rgba_premultiplied(
                        [px, px],
                        &mask.iter().flat_map(|&a| [a, a, a, a]).collect::<Vec<_>>(),
                    );
                    ctx.load_texture(format!("menu-icon-{i:?}"), image, TextureOptions::LINEAR)
                })
                .collect();
            self.pixels_per_point = ppp;
            self.size = size;
        }
        let index = Icon::ALL.iter().position(|&i| i == icon).unwrap_or(0);
        Image::new((self.textures[index].id(), Vec2::splat(size))).tint(tint)
    }
}

/// 24×24 좌표의 경로를 `px`×`px` 알파 마스크로 칠한다 (픽셀당 4×4 표본, even-odd).
fn rasterize(path: &str, px: usize) -> Vec<u8> {
    let scale = px as f32 / 24.0;
    let edges: Vec<(Vec2, Vec2)> = flatten(path)
        .into_iter()
        .flat_map(|poly| {
            let n = poly.len();
            (0..n)
                .map(move |k| (poly[k] * scale, poly[(k + 1) % n] * scale))
                .collect::<Vec<_>>()
        })
        .filter(|(a, b)| a.y != b.y)
        .collect();

    const SS: usize = 4;
    let mut out = vec![0u8; px * px];
    let mut crossings = Vec::new();
    for y in 0..px {
        let mut coverage = vec![0u32; px];
        for sy in 0..SS {
            let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
            crossings.clear();
            for &(a, b) in &edges {
                let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
                if fy >= lo.y && fy < hi.y {
                    crossings.push(lo.x + (fy - lo.y) / (hi.y - lo.y) * (hi.x - lo.x));
                }
            }
            crossings.sort_by(f32::total_cmp);
            for pair in crossings.as_chunks::<2>().0 {
                for sx in 0..px * SS {
                    let fx = (sx as f32 + 0.5) / SS as f32;
                    if fx >= pair[0] && fx < pair[1] {
                        coverage[sx / SS] += 1;
                    }
                }
            }
        }
        for x in 0..px {
            out[y * px + x] = (coverage[x] * 255 / (SS * SS) as u32) as u8;
        }
    }
    out
}

/// 절대 좌표 명령(M · L · H · V · C · Z)만 쓰는 경로를 닫힌 다각형들로 펼친다.
fn flatten(path: &str) -> Vec<Vec<Vec2>> {
    let tokens: Vec<&str> = path
        .split([' ', ','])
        .filter(|t| !t.is_empty())
        .flat_map(|t| {
            // "M10" 처럼 명령과 숫자가 붙어 있으면 나눈다.
            let (head, rest) = t.split_at(t.chars().next().map_or(0, |c| c.len_utf8()));
            if head.chars().all(|c| c.is_ascii_alphabetic()) && !rest.is_empty() {
                vec![head, rest]
            } else {
                vec![t]
            }
        })
        .collect();

    let mut polys = Vec::new();
    let mut current: Vec<Vec2> = Vec::new();
    let mut pos = Vec2::ZERO;
    let mut i = 0;
    let num = |i: &mut usize| -> f32 {
        let v = tokens.get(*i).and_then(|t| t.parse().ok()).unwrap_or(0.0);
        *i += 1;
        v
    };
    let mut cmd = 'M';
    while i < tokens.len() {
        if let Some(c) = tokens[i].chars().next().filter(|c| c.is_ascii_alphabetic()) {
            cmd = c;
            i += 1;
            if cmd == 'Z' {
                if current.len() > 2 {
                    polys.push(std::mem::take(&mut current));
                }
                current.clear();
                continue;
            }
        }
        match cmd {
            'M' => {
                if current.len() > 2 {
                    polys.push(std::mem::take(&mut current));
                }
                current.clear();
                pos = vec2(num(&mut i), num(&mut i));
                current.push(pos);
                cmd = 'L';
            }
            'L' => {
                pos = vec2(num(&mut i), num(&mut i));
                current.push(pos);
            }
            'H' => {
                pos.x = num(&mut i);
                current.push(pos);
            }
            'V' => {
                pos.y = num(&mut i);
                current.push(pos);
            }
            'C' => {
                let (c1, c2, end) = (
                    vec2(num(&mut i), num(&mut i)),
                    vec2(num(&mut i), num(&mut i)),
                    vec2(num(&mut i), num(&mut i)),
                );
                const STEPS: usize = 12;
                for s in 1..=STEPS {
                    let t = s as f32 / STEPS as f32;
                    let u = 1.0 - t;
                    current.push(
                        pos * (u * u * u)
                            + c1 * (3.0 * u * u * t)
                            + c2 * (3.0 * u * t * t)
                            + end * (t * t * t),
                    );
                }
                pos = end;
            }
            _ => i += 1,
        }
    }
    if current.len() > 2 {
        polys.push(current);
    }
    polys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_path_parses_into_closed_shapes() {
        let expected = [
            (Icon::FolderOpen, 1),
            (Icon::View, 3),
            (Icon::Filter, 5),
            (Icon::Slideshow, 4),
            (Icon::Settings, 2),
            (Icon::Check, 1),
            (Icon::RadioDot, 1),
        ];
        for (icon, shapes) in expected {
            assert_eq!(flatten(icon.path()).len(), shapes, "{icon:?}");
        }
    }

    #[test]
    fn holes_are_left_empty() {
        // 눈 모양: 바깥 · 홍채 링 · 동공. 중심(동공)은 칠하고, 링 안쪽(반지름 2.5 근처)은 비운다.
        let px = 24;
        let mask = rasterize(Icon::View.path(), px);
        assert!(mask[12 * px + 12] > 200, "pupil");
        assert!(mask[12 * px + 8] < 50, "ring gap");
        assert!(mask[12 * px + 3] > 200, "outer");
        assert_eq!(mask[0], 0, "corner");
        // 설정(톱니): 가운데 구멍.
        let mask = rasterize(Icon::Settings.path(), px);
        assert!(mask[12 * px + 12] < 50, "gear hole");
        assert!(mask[12 * px + 6] > 200, "gear body");
    }
}
