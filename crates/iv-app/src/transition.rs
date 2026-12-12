//! 슬라이드쇼 전환 효과.
//!
//! 넘어가기 직전에 보이던 이미지(텍스처 · 배치 · 위치)를 잡아 두었다가, 다음 이미지가 화면에 올라오면
//! 정해진 시간 동안 두 이미지를 효과에 맞춰 함께 그린다. 그리는 방법은 [`layers`] 가 정한다:
//! 각 이미지를 어디로 옮기고(offset) · 얼마나 키우고(scale) · 얼마나 비치게(alpha) · 어느 영역만(clip) 그릴지.

use iv_core::t;
use std::time::{Duration, Instant};

use egui::{Pos2, Rect, TextureHandle, Vec2, pos2, vec2};
use iv_core::SlideTransition;
use iv_core::slideshow::SplitMix64;

use crate::texture::TiledTexture;

/// 실제로 그리는 효과 (`SlideTransition::Random` 은 넘길 때마다 이 중 하나를 고른다).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 이전 이미지가 사라지며 다음 이미지가 나타난다.
    Fade,
    /// 다음 이미지가 이전 이미지를 밀어낸다.
    Push,
    /// 경계선이 쓸고 지나가며 다음 이미지가 드러난다.
    Wipe,
    /// 이전 이미지가 커지며 사라지고, 다음 이미지가 살짝 작은 크기에서 제자리로 오며 나타난다.
    ZoomFade,
    /// 이전 이미지가 가운데서 문처럼 갈라져 열린다.
    Split,
    /// 가로 띠 여러 개가 함께 열리며 다음 이미지가 드러난다.
    Blinds,
    /// 바둑판 칸이 번갈아(흰 칸 먼저, 검은 칸 뒤이어) 열린다.
    Checkerboard,
    /// 와이프와 같지만 경계가 흐릿하게 번진다.
    SoftWipe,
    /// 가운데에서 원이 커지며 다음 이미지가 드러난다.
    Iris,
}

impl Effect {
    pub const ALL: [Effect; 9] = [
        Effect::Fade,
        Effect::Push,
        Effect::Wipe,
        Effect::ZoomFade,
        Effect::Split,
        Effect::Blinds,
        Effect::Checkerboard,
        Effect::SoftWipe,
        Effect::Iris,
    ];
}

/// 메뉴 · 설정 창에 쓰는 이름.
pub fn transition_name(t: SlideTransition) -> &'static str {
    match t {
        SlideTransition::None => t!("common.none"),
        SlideTransition::Fade => t!("transition.fade"),
        SlideTransition::Push => t!("transition.push"),
        SlideTransition::Wipe => t!("transition.wipe"),
        SlideTransition::ZoomFade => t!("transition.zoom_fade"),
        SlideTransition::Split => t!("transition.split"),
        SlideTransition::Blinds => t!("transition.blinds"),
        SlideTransition::Checkerboard => t!("transition.checkerboard"),
        SlideTransition::SoftWipe => t!("transition.soft_wipe"),
        SlideTransition::Iris => t!("transition.iris"),
        SlideTransition::Random => t!("transition.random"),
    }
}

/// 설정에 맞는 효과. `없음` 이면 None, `랜덤` 이면 직전 효과와 다른 것을 고른다.
pub fn pick(
    setting: SlideTransition,
    last: Option<Effect>,
    rng: &mut SplitMix64,
) -> Option<Effect> {
    Some(match setting {
        SlideTransition::None => return None,
        SlideTransition::Fade => Effect::Fade,
        SlideTransition::Push => Effect::Push,
        SlideTransition::Wipe => Effect::Wipe,
        SlideTransition::ZoomFade => Effect::ZoomFade,
        SlideTransition::Split => Effect::Split,
        SlideTransition::Blinds => Effect::Blinds,
        SlideTransition::Checkerboard => Effect::Checkerboard,
        SlideTransition::SoftWipe => Effect::SoftWipe,
        SlideTransition::Iris => Effect::Iris,
        SlideTransition::Random => {
            let choices: Vec<Effect> = Effect::ALL
                .into_iter()
                .filter(|e| Some(*e) != last)
                .collect();
            choices[(rng.next_u64() % choices.len() as u64) as usize]
        }
    })
}

/// 넘어가기 직전에 화면에 보이던 이미지.
pub struct Outgoing {
    /// 페이지마다 (이미지 왼쪽 위 기준 자리, 텍스처). 코믹 뷰어는 두 페이지.
    pub pages: Vec<(Rect, Option<TiledTexture>)>,
    /// 애니메이션이면 마지막으로 보이던 프레임 (코믹 뷰어가 아닐 때만).
    pub anim: Option<TextureHandle>,
    /// 뷰포트 왼쪽 위에서 이미지 왼쪽 위까지 (Viewer::offset).
    pub offset: Vec2,
}

pub struct Transition {
    pub from: Outgoing,
    pub effect: Effect,
    /// 1 = 앞으로(다음 이미지가 오른쪽에서 온다), -1 = 뒤로.
    pub direction: f32,
    pub duration: Duration,
    /// 다음 이미지가 화면에 올라온 시각 (그 전까지는 이전 이미지를 그대로 보여 준다).
    pub started: Option<Instant>,
}

impl Transition {
    /// 0.0 ~ 1.0. 아직 시작하지 않았으면 0.
    pub fn progress(&self, now: Instant) -> f32 {
        let Some(started) = self.started else {
            return 0.0;
        };
        if self.duration.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(started).as_secs_f32() / self.duration.as_secs_f32())
            .clamp(0.0, 1.0)
    }
}

/// 천천히 시작해 천천히 끝나는 곡선 (cubic ease-in-out).
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// 이미지 한 장을 그리는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    /// 원래 자리에서 옮길 거리 (포인트).
    pub shift: Vec2,
    /// 뷰포트 가운데를 기준으로 키울 배율.
    pub scale: f32,
    /// 0.0(안 보임) ~ 1.0.
    pub alpha: f32,
    /// 이 영역 안만 그린다 (뷰포트 좌표).
    pub clip: Rect,
    /// 있으면 이 고리(원) 안쪽만 그린다 (뷰포트 좌표).
    pub ring: Option<Ring>,
}

/// 중심이 같은 두 원 사이의 고리. `inner` 가 0 이면 반지름 `outer` 인 원.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub center: Pos2,
    pub inner: f32,
    pub outer: f32,
}

impl Layer {
    /// 효과 없이 제자리에 그대로.
    pub fn plain(viewport: Rect) -> Self {
        Self {
            shift: Vec2::ZERO,
            scale: 1.0,
            alpha: 1.0,
            clip: viewport,
            ring: None,
        }
    }
}

/// 그릴 순서대로 늘어놓은 층. `from` 은 이전 이미지, `to` 는 다음 이미지를 그린다.
#[derive(Debug, PartialEq)]
pub enum Paint {
    From(Layer),
    To(Layer),
}

/// 진행도 `t`(0 ~ 1, 곡선 적용 전)에서 두 이미지를 그리는 방법.
pub fn layers(effect: Effect, t: f32, direction: f32, viewport: Rect) -> Vec<Paint> {
    let t = t.clamp(0.0, 1.0);
    let e = ease(t);
    let w = viewport.width();
    let h = viewport.height();
    let (min, max) = (viewport.min, viewport.max);
    let dir = if direction < 0.0 { -1.0 } else { 1.0 };
    let plain = Layer::plain(viewport);
    match effect {
        Effect::Fade => vec![
            // 둘 다 반투명이면 겹친 곳에 배경이 비쳐 어두워지므로, 이전 이미지는 늦게 사라지게 한다.
            Paint::From(Layer {
                alpha: 1.0 - e * e,
                ..plain
            }),
            Paint::To(Layer { alpha: e, ..plain }),
        ],
        Effect::Push => vec![
            Paint::From(Layer {
                shift: vec2(-dir * w * e, 0.0),
                ..plain
            }),
            Paint::To(Layer {
                shift: vec2(dir * w * (1.0 - e), 0.0),
                ..plain
            }),
        ],
        Effect::Wipe => {
            // 앞으로 넘길 때는 오른쪽에서 왼쪽으로 쓸며 다음 이미지가 드러난다.
            // 이전 이미지는 아직 쓸고 지나가지 않은 쪽에만 그린다 (다음 이미지가 더 작아도 드러난 곳에 남지 않게).
            let edge = if dir > 0.0 {
                max.x - w * e
            } else {
                min.x + w * e
            };
            let left = Rect::from_min_max(min, pos2(edge, max.y));
            let right = Rect::from_min_max(pos2(edge, min.y), max);
            let (open, closed) = if dir > 0.0 {
                (right, left)
            } else {
                (left, right)
            };
            vec![
                Paint::From(Layer {
                    clip: closed,
                    ..plain
                }),
                Paint::To(Layer {
                    clip: open,
                    ..plain
                }),
            ]
        }
        Effect::ZoomFade => vec![
            Paint::From(Layer {
                scale: 1.0 + 0.15 * e,
                alpha: 1.0 - e,
                ..plain
            }),
            Paint::To(Layer {
                scale: 0.92 + 0.08 * e,
                alpha: e,
                ..plain
            }),
        ],
        Effect::Split => {
            // 이전 이미지를 왼쪽 · 오른쪽 절반으로 나눠 바깥으로 밀고, 다음 이미지는 그 사이 열린 틈에만 그린다.
            // (다음 이미지가 더 넓거나 높아도 시작부터 이전 이미지 바깥으로 비쳐 보이지 않게.)
            let mid = viewport.center().x;
            let half = w / 2.0 * e;
            let left = Rect::from_min_max(viewport.min, pos2(mid, viewport.max.y));
            let right = Rect::from_min_max(pos2(mid, viewport.min.y), viewport.max);
            let gap = viewport.shrink2(vec2(w / 2.0 - half, 0.0));
            vec![
                Paint::To(Layer { clip: gap, ..plain }),
                Paint::From(Layer {
                    shift: vec2(-half, 0.0),
                    clip: left.translate(vec2(-half, 0.0)),
                    ..plain
                }),
                Paint::From(Layer {
                    shift: vec2(half, 0.0),
                    clip: right.translate(vec2(half, 0.0)),
                    ..plain
                }),
            ]
        }
        Effect::Blinds => {
            // 가로 띠마다 앞으로 넘길 때는 위에서 아래로, 뒤로 넘길 때는 아래에서 위로 열린다.
            // 띠마다 열린 부분에는 다음 이미지를, 나머지에는 이전 이미지를 그린다.
            const SLATS: usize = 10;
            let slat = h / SLATS as f32;
            let mut out = Vec::new();
            for i in 0..SLATS {
                let top = min.y + slat * i as f32;
                let split = if dir > 0.0 {
                    top + slat * e
                } else {
                    top + slat * (1.0 - e)
                };
                let upper = Rect::from_min_max(pos2(min.x, top), pos2(max.x, split));
                let lower = Rect::from_min_max(pos2(min.x, split), pos2(max.x, top + slat));
                let (open, closed) = if dir > 0.0 {
                    (upper, lower)
                } else {
                    (lower, upper)
                };
                push_split(&mut out, plain, open, closed);
            }
            out
        }
        Effect::Checkerboard => {
            // 정사각형 칸으로 나눠, 흰 칸은 앞 절반 동안 · 검은 칸은 뒤 절반 동안 와이프처럼 열린다.
            // 칸마다 열린 부분에는 다음 이미지를, 나머지에는 이전 이미지를 그린다.
            const COLUMNS: usize = 8;
            let cell = w / COLUMNS as f32;
            let rows = (h / cell).ceil().max(1.0) as usize;
            let mut out = Vec::new();
            for row in 0..rows {
                for col in 0..COLUMNS {
                    let p = if (row + col) % 2 == 0 {
                        (e * 2.0).min(1.0)
                    } else {
                        (e * 2.0 - 1.0).max(0.0)
                    };
                    let x = min.x + cell * col as f32;
                    let y = min.y + cell * row as f32;
                    let split = if dir > 0.0 {
                        x + cell * (1.0 - p)
                    } else {
                        x + cell * p
                    };
                    let left = Rect::from_min_max(pos2(x, y), pos2(split, y + cell));
                    let right = Rect::from_min_max(pos2(split, y), pos2(x + cell, y + cell));
                    let (open, closed) = if dir > 0.0 {
                        (right, left)
                    } else {
                        (left, right)
                    };
                    push_split(&mut out, plain, open, closed);
                }
            }
            out
        }
        Effect::SoftWipe => {
            // 화면 너비의 1/5 인 흐릿한 경계가 쓸고 지나간다. 경계는 얇은 띠로 나눠 띠마다 투명도를 조금씩 바꾼다.
            // 이전 이미지는 경계가 닿기 전에는 그대로, 경계 안에서는 서서히 사라지고, 경계 뒤로는 그리지 않는다
            // (다음 이미지가 더 작아도 지나간 자리에 남지 않게).
            const BANDS: usize = 32;
            let soft = w * 0.2;
            let band = soft / BANDS as f32;
            let travel = (w + soft) * e;
            let mut out = Vec::new();
            let (untouched, done) = if dir > 0.0 {
                (
                    Rect::from_min_max(min, pos2(max.x - travel, max.y)),
                    Rect::from_min_max(pos2(max.x - travel + soft, min.y), max),
                )
            } else {
                (
                    Rect::from_min_max(pos2(min.x + travel, min.y), max),
                    Rect::from_min_max(min, pos2(min.x + travel - soft, max.y)),
                )
            };
            if untouched.width() > 0.0 {
                out.push(Paint::From(Layer {
                    clip: untouched,
                    ..plain
                }));
            }
            if done.width() > 0.0 {
                out.push(Paint::To(Layer {
                    clip: done,
                    ..plain
                }));
            }
            for i in 0..BANDS {
                // i = 0 이 경계의 맨 앞(다음 이미지가 가장 투명한 띠).
                let (x0, x1) = if dir > 0.0 {
                    let x0 = max.x - travel + band * i as f32;
                    (x0, x0 + band)
                } else {
                    let x1 = min.x + travel - band * i as f32;
                    (x1 - band, x1)
                };
                if x1 <= min.x || x0 >= max.x {
                    continue;
                }
                let alpha = (i as f32 + 0.5) / BANDS as f32;
                let clip = Rect::from_min_max(pos2(x0, min.y), pos2(x1, max.y));
                // 크로스페이드처럼 이전 이미지를 조금 늦게 사라지게 해 겹친 곳이 어두워지지 않게 한다.
                out.push(Paint::From(Layer {
                    alpha: 1.0 - alpha * alpha,
                    clip,
                    ..plain
                }));
                out.push(Paint::To(Layer {
                    alpha,
                    clip,
                    ..plain
                }));
            }
            out
        }
        Effect::Iris => {
            // 원이 화면 가운데에서 네 귀퉁이까지 커진다. 이전 이미지는 원 바깥(고리)에만 그린다.
            let full = viewport.size().length() / 2.0;
            let radius = full * e;
            let center = viewport.center();
            vec![
                Paint::From(Layer {
                    ring: Some(Ring {
                        center,
                        inner: radius,
                        // 원을 다각형으로 그리므로 귀퉁이가 빠지지 않게 조금 크게.
                        outer: full * 1.02,
                    }),
                    ..plain
                }),
                Paint::To(Layer {
                    ring: (e < 1.0).then_some(Ring {
                        center,
                        inner: 0.0,
                        outer: radius,
                    }),
                    ..plain
                }),
            ]
        }
    }
}

/// 열린 부분(`open`)에는 다음 이미지를, 닫힌 부분(`closed`)에는 이전 이미지를 그리게 한다.
fn push_split(out: &mut Vec<Paint>, plain: Layer, open: Rect, closed: Rect) {
    if closed.width() > 0.0 && closed.height() > 0.0 {
        out.push(Paint::From(Layer {
            clip: closed,
            ..plain
        }));
    }
    if open.width() > 0.0 && open.height() > 0.0 {
        out.push(Paint::To(Layer {
            clip: open,
            ..plain
        }));
    }
}

/// 뷰포트 가운데 `center` 를 기준으로 `rect` 를 `scale` 배 키우고 `shift` 만큼 옮긴다.
pub fn place(rect: Rect, layer: &Layer, center: egui::Pos2) -> Rect {
    let min = center + (rect.min - center) * layer.scale + layer.shift;
    let max = center + (rect.max - center) * layer.scale + layer.shift;
    Rect::from_min_max(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))
    }

    fn from_layers(p: &[Paint]) -> Vec<Layer> {
        p.iter()
            .filter_map(|p| match p {
                Paint::From(l) => Some(*l),
                Paint::To(_) => None,
            })
            .collect()
    }

    fn to_layer(p: &[Paint]) -> Layer {
        p.iter()
            .find_map(|p| match p {
                Paint::To(l) => Some(*l),
                Paint::From(_) => None,
            })
            .unwrap()
    }

    #[test]
    fn ease_starts_and_ends_in_place() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.5) - 0.5).abs() < 1e-6);
        assert!(ease(0.25) < 0.25 && ease(0.75) > 0.75);
    }

    /// 두 영역이 실제로 겹치는 넓이 (변만 맞닿으면 0).
    fn overlap(a: Rect, b: Rect) -> f32 {
        let r = a.intersect(b);
        r.width().max(0.0) * r.height().max(0.0)
    }

    /// 그 층이 뷰포트에 실제로 그리는 넓이 (투명하면 0). 원은 화면을 다 덮을 때만 넓이를 센다.
    fn visible(layer: &Layer, vp: Rect) -> f32 {
        if layer.alpha <= 0.0 {
            return 0.0;
        }
        let area = overlap(place(vp, layer, vp.center()).intersect(layer.clip), vp);
        let Some(ring) = layer.ring else {
            return area;
        };
        let corners = [
            vp.left_top(),
            vp.right_top(),
            vp.left_bottom(),
            vp.right_bottom(),
        ];
        let within = |r: f32| corners.iter().all(|p| p.distance(ring.center) <= r);
        if ring.outer <= ring.inner || ring.outer <= 0.0 || within(ring.inner) {
            0.0
        } else if ring.inner <= 0.0 && within(ring.outer) {
            area
        } else {
            // 일부만 덮는다: 정확한 넓이 대신 0 과 전체 사이의 값.
            let ring_area = std::f32::consts::PI * (ring.outer.powi(2) - ring.inner.powi(2));
            area.min(ring_area).min(area - 1.0)
        }
    }

    fn to_layers(p: &[Paint]) -> Vec<Layer> {
        p.iter()
            .filter_map(|p| match p {
                Paint::To(l) => Some(*l),
                Paint::From(_) => None,
            })
            .collect()
    }

    /// 시작할 때는 이전 이미지만, 끝날 때는 다음 이미지만 제자리에 온전히 보인다.
    #[test]
    fn every_effect_starts_on_the_old_image_and_ends_on_the_new_one() {
        let vp = viewport();
        let full = vp.width() * vp.height();
        let close = |a: f32, b: f32| (a - b).abs() < 1.0;
        for effect in Effect::ALL {
            for dir in [1.0, -1.0] {
                let start = layers(effect, 0.0, dir, vp);
                let from = from_layers(&start);
                let from_area: f32 = from.iter().map(|f| visible(f, vp)).sum();
                assert!(
                    close(from_area, full),
                    "{effect:?} 시작에 이전 이미지가 다 보이지 않음"
                );
                for f in &from {
                    assert_eq!(
                        (f.alpha, f.shift, f.scale),
                        (1.0, Vec2::ZERO, 1.0),
                        "{effect:?}"
                    );
                }
                // 다음 이미지는 전혀 보이지 않는다 (이전 이미지에 가려지는 것만으로는 안 된다:
                // 두 이미지의 비율이 다르면 이전 이미지 바깥으로 비쳐 보인다).
                for to in to_layers(&start) {
                    assert_eq!(
                        visible(&to, vp),
                        0.0,
                        "{effect:?} 시작에 다음 이미지가 보임"
                    );
                }

                // 끝에는 다음 이미지가 제자리에 불투명하게 화면 전체를 덮는다.
                let end = layers(effect, 1.0, dir, vp);
                let mut to_area = 0.0;
                for to in to_layers(&end) {
                    let area = visible(&to, vp);
                    if area > 0.0 {
                        assert_eq!(
                            (to.alpha, to.shift, to.scale),
                            (1.0, Vec2::ZERO, 1.0),
                            "{effect:?}"
                        );
                    }
                    to_area += area;
                }
                assert!(
                    close(to_area, full),
                    "{effect:?} 끝에 다음 이미지가 다 덮지 않음: {to_area}"
                );
                // 이전 이미지는 사라지거나, 위에 온전히 그려지는 다음 이미지에 완전히 가려진다.
                let to_last = matches!(end.last(), Some(Paint::To(_)));
                for f in from_layers(&end) {
                    assert!(
                        visible(&f, vp) == 0.0 || to_last,
                        "{effect:?} 끝에 이전 이미지가 남음"
                    );
                }
            }
        }
    }

    /// 중간에는 다음 이미지의 일부만 드러나 있다.
    #[test]
    fn every_effect_is_partly_revealed_halfway() {
        let vp = viewport();
        let full = vp.width() * vp.height();
        for effect in [
            Effect::Wipe,
            Effect::Split,
            Effect::Blinds,
            Effect::Checkerboard,
            Effect::SoftWipe,
            Effect::Iris,
        ] {
            let mid = layers(effect, 0.5, 1.0, vp);
            let area: f32 = to_layers(&mid).iter().map(|l| visible(l, vp)).sum();
            assert!(area > 0.0 && area < full, "{effect:?}: {area}");
        }
    }

    /// 경계가 분명한 효과는 진행 중에도 화면을 이전 이미지 쪽과 다음 이미지 쪽으로 겹치지 않게 나눈다.
    /// (한쪽 이미지가 더 작아도 다른 이미지가 그 바깥에 남아 보이지 않게.)
    #[test]
    fn reveal_effects_split_the_screen_between_the_two_images() {
        let vp = viewport();
        let full = vp.width() * vp.height();
        let area = |rs: &[Rect]| rs.iter().map(|r| overlap(*r, vp)).sum::<f32>();
        for effect in [
            Effect::Wipe,
            Effect::Split,
            Effect::Blinds,
            Effect::Checkerboard,
        ] {
            for dir in [1.0, -1.0] {
                for t in [0.2, 0.5, 0.8] {
                    let p = layers(effect, t, dir, vp);
                    let from: Vec<Rect> = from_layers(&p)
                        .iter()
                        .map(|l| place(vp, l, vp.center()).intersect(l.clip))
                        .collect();
                    let to: Vec<Rect> = to_layers(&p).iter().map(|l| l.clip).collect();
                    assert!(
                        (area(&from) + area(&to) - full).abs() < 1.0,
                        "{effect:?} {dir} {t}: {} + {}",
                        area(&from),
                        area(&to)
                    );
                    for f in &from {
                        for o in &to {
                            assert!(overlap(*f, *o) < 0.01, "{effect:?} {dir} {t}: 겹침");
                        }
                    }
                }
            }
        }
    }

    /// 원형 아이리스: 이전 이미지는 원 바깥, 다음 이미지는 원 안쪽만.
    #[test]
    fn iris_draws_the_old_image_only_outside_the_circle() {
        let vp = viewport();
        let p = layers(Effect::Iris, 0.5, 1.0, vp);
        let from = from_layers(&p)[0].ring.unwrap();
        let to = to_layers(&p)[0].ring.unwrap();
        assert_eq!(to.inner, 0.0);
        assert_eq!(from.inner, to.outer);
        assert!(from.outer > vp.size().length() / 2.0);
    }

    #[test]
    fn soft_wipe_edge_gets_more_opaque_behind_the_front() {
        let vp = viewport();
        let mid = to_layers(&layers(Effect::SoftWipe, 0.5, 1.0, vp));
        let bands: Vec<&Layer> = mid.iter().filter(|l| l.alpha < 1.0).collect();
        assert!(bands.len() > 1);
        // 앞으로 넘기면 경계는 오른쪽에서 왼쪽으로 가므로, 왼쪽(맨 앞) 띠가 가장 투명하다.
        for pair in bands.windows(2) {
            assert!(pair[0].clip.min.x < pair[1].clip.min.x);
            assert!(pair[0].alpha < pair[1].alpha);
        }
    }

    #[test]
    fn push_follows_the_direction() {
        let vp = viewport();
        let forward = layers(Effect::Push, 0.5, 1.0, vp);
        assert!(from_layers(&forward)[0].shift.x < 0.0);
        assert!(to_layer(&forward).shift.x > 0.0);
        let back = layers(Effect::Push, 0.5, -1.0, vp);
        assert!(from_layers(&back)[0].shift.x > 0.0);
        assert!(to_layer(&back).shift.x < 0.0);
    }

    #[test]
    fn random_never_repeats_the_last_effect() {
        let mut rng = SplitMix64::new(7);
        let mut last = None;
        for _ in 0..200 {
            let e = pick(SlideTransition::Random, last, &mut rng).unwrap();
            assert_ne!(Some(e), last);
            last = Some(e);
        }
        assert_eq!(pick(SlideTransition::None, None, &mut rng), None);
        assert_eq!(
            pick(SlideTransition::Wipe, Some(Effect::Wipe), &mut rng),
            Some(Effect::Wipe)
        );
    }

    #[test]
    fn progress_waits_for_the_new_image() {
        let mut t = Transition {
            from: Outgoing {
                pages: Vec::new(),
                anim: None,
                offset: Vec2::ZERO,
            },
            effect: Effect::Fade,
            direction: 1.0,
            duration: Duration::from_millis(500),
            started: None,
        };
        let now = Instant::now();
        assert_eq!(t.progress(now), 0.0);
        t.started = Some(now);
        assert_eq!(t.progress(now + Duration::from_millis(250)), 0.5);
        assert_eq!(t.progress(now + Duration::from_secs(5)), 1.0);
    }
}
