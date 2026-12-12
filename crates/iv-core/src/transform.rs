//! 화면 표시용 회전 · 반전 상태 (C# `ImageTransform`). 원본 파일은 바꾸지 않는다.
//! "시계 방향 `rotation`도 회전 후, 필요하면 좌우 반전" 순서로 정규화해 보관한다.
use crate::{t, tf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImageTransform {
    /// 0 · 90 · 180 · 270.
    pub rotation: i32,
    pub flip_horizontal: bool,
}

impl ImageTransform {
    pub const IDENTITY: Self = Self {
        rotation: 0,
        flip_horizontal: false,
    };

    pub fn is_identity(&self) -> bool {
        self.rotation == 0 && !self.flip_horizontal
    }

    /// 90° / 270° 회전이면 표시 폭과 높이가 바뀐다.
    pub fn swaps_dimensions(&self) -> bool {
        matches!(self.rotation, 90 | 270)
    }

    /// 화면 기준 시계 방향 90° 회전.
    pub fn rotate_clockwise(self) -> Self {
        Self {
            rotation: normalize(self.rotation + if self.flip_horizontal { -90 } else { 90 }),
            ..self
        }
    }

    /// 화면 기준 반시계 방향 90° 회전.
    pub fn rotate_counter_clockwise(self) -> Self {
        Self {
            rotation: normalize(self.rotation + if self.flip_horizontal { 90 } else { -90 }),
            ..self
        }
    }

    /// 화면 기준 좌우 반전.
    pub fn flip_horizontally(self) -> Self {
        Self {
            flip_horizontal: !self.flip_horizontal,
            ..self
        }
    }

    /// 화면 기준 상하 반전 (= 좌우 반전 + 180° 회전).
    pub fn flip_vertically(self) -> Self {
        Self {
            rotation: normalize(self.rotation + 180),
            flip_horizontal: !self.flip_horizontal,
        }
    }

    /// 회전 · 반전을 적용한 뒤의 (폭, 높이).
    pub fn apply_size(&self, width: u32, height: u32) -> (u32, u32) {
        if self.swaps_dimensions() {
            (height, width)
        } else {
            (width, height)
        }
    }

    pub fn describe(&self) -> String {
        if self.is_identity() {
            return t!("transform.none").to_owned();
        }
        let mut parts = Vec::new();
        if self.rotation != 0 {
            parts.push(tf!("transform.rotation", degrees = self.rotation));
        }
        if self.flip_horizontal {
            parts.push(t!("menu.view.flip_horizontal").to_owned());
        }
        parts.join(" · ")
    }
}

fn normalize(degrees: i32) -> i32 {
    degrees.rem_euclid(360)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_compose_and_normalize() {
        let t = ImageTransform::IDENTITY
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise()
            .rotate_clockwise();
        assert!(t.is_identity());
        assert_eq!(
            ImageTransform::IDENTITY.rotate_counter_clockwise().rotation,
            270
        );
        assert!(
            ImageTransform::IDENTITY
                .rotate_clockwise()
                .swaps_dimensions()
        );
        assert_eq!(
            ImageTransform::IDENTITY.rotate_clockwise().apply_size(4, 3),
            (3, 4)
        );
    }

    #[test]
    fn screen_relative_rotation_after_flip() {
        // 좌우 반전한 뒤 화면 기준 시계 방향 회전은 저장값으로는 반시계 방향이다.
        let t = ImageTransform::IDENTITY
            .flip_horizontally()
            .rotate_clockwise();
        assert_eq!(
            t,
            ImageTransform {
                rotation: 270,
                flip_horizontal: true
            }
        );
        // 상하 반전 두 번이면 원래대로
        assert!(
            ImageTransform::IDENTITY
                .flip_vertically()
                .flip_vertically()
                .is_identity()
        );
    }

    #[test]
    fn describes_state() {
        assert_eq!(ImageTransform::IDENTITY.describe(), "회전 · 반전 없음");
        assert_eq!(
            ImageTransform {
                rotation: 90,
                flip_horizontal: true
            }
            .describe(),
            "90° 회전 · 좌우 반전"
        );
    }
}
