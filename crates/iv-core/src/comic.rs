//! 코믹 뷰어(2페이지 보기)의 펼침 구성 · 수동 빈 페이지 · 이동 · 좌우 배치 (C# `ComicSpreadHelper`).

use std::collections::HashSet;

use crate::models::ComicReadingDirection;

/// 한 화면에 함께 보여 주는 페이지 묶음.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComicSpread {
    pub spread_index: usize,
    pub first: usize,
    pub second: Option<usize>,
    /// 가로 · 정사각형 이미지라 혼자 보여 주는 펼침.
    pub is_wide_single: bool,
    /// 사용자가 뒤에 빈 페이지를 넣어 혼자 보여 주는 펼침.
    pub trailing_blank: bool,
}

impl ComicSpread {
    fn new(
        spread_index: usize,
        first: usize,
        second: Option<usize>,
        is_wide_single: bool,
        trailing_blank: bool,
    ) -> Self {
        Self {
            spread_index,
            first,
            second,
            is_wide_single,
            trailing_blank,
        }
    }

    pub fn contains(&self, index: usize) -> bool {
        self.first == index || self.second == Some(index)
    }
}

/// 1페이지(세로: 높이 > 너비)가 아니라 2페이지 크기(정사각형 · 가로)인지.
/// EXIF 회전(90°/270°)이 있으면 `swapped` 로 너비 · 높이를 바꿔 판별한다.
pub fn is_wide_image(width: u32, height: u32, swapped: bool) -> bool {
    let (w, h) = if swapped {
        (height, width)
    } else {
        (width, height)
    };
    w > 0 && h > 0 && w >= h
}

/// 펼침 목록을 만든다.
/// - 가로 · 정사각형 이미지는 단독 펼침.
/// - `manual_blank_after` 의 위치는 뒤에 빈 페이지를 넣어 단독 펼침으로 하고, 다음 페이지부터 새로 짝을 맞춘다.
pub fn build_spreads(
    count: usize,
    is_wide: Option<&[bool]>,
    manual_blank_after: Option<&HashSet<usize>>,
) -> Vec<ComicSpread> {
    let wide = |i: usize| is_wide.is_some_and(|w| w.get(i).copied().unwrap_or(false));
    let blank = |i: usize| manual_blank_after.is_some_and(|b| b.contains(&i));

    let mut spreads = Vec::with_capacity(count.div_ceil(2));
    let mut i = 0;
    while i < count {
        let n = spreads.len();
        if wide(i) {
            spreads.push(ComicSpread::new(n, i, None, true, false));
            i += 1;
        } else if blank(i) {
            spreads.push(ComicSpread::new(n, i, None, false, true));
            i += 1;
        } else if i + 1 < count && !wide(i + 1) {
            spreads.push(ComicSpread::new(n, i, Some(i + 1), false, false));
            i += 2;
        } else {
            spreads.push(ComicSpread::new(n, i, None, false, false));
            i += 1;
        }
    }
    spreads
}

/// 이미지가 속한 펼침의 번호. 목록 밖이면 마지막 펼침, 빈 목록이면 None.
pub fn find_spread_index(spreads: &[ComicSpread], image_index: usize) -> Option<usize> {
    if spreads.is_empty() {
        return None;
    }
    Some(
        spreads
            .iter()
            .position(|s| s.contains(image_index))
            .unwrap_or(spreads.len() - 1),
    )
}

pub fn find_spread(spreads: &[ComicSpread], image_index: usize) -> Option<&ComicSpread> {
    find_spread_index(spreads, image_index).map(|i| &spreads[i])
}

pub fn spread_start(spreads: &[ComicSpread], image_index: usize) -> Option<usize> {
    find_spread(spreads, image_index).map(|s| s.first)
}

pub fn next_spread_start(
    spreads: &[ComicSpread],
    current: usize,
    wrap_around: bool,
) -> Option<usize> {
    let idx = find_spread_index(spreads, current)?;
    if idx + 1 < spreads.len() {
        return Some(spreads[idx + 1].first);
    }
    (wrap_around && spreads.len() > 1).then(|| spreads[0].first)
}

pub fn previous_spread_start(
    spreads: &[ComicSpread],
    current: usize,
    wrap_around: bool,
) -> Option<usize> {
    let idx = find_spread_index(spreads, current)?;
    if idx > 0 {
        return Some(spreads[idx - 1].first);
    }
    (wrap_around && spreads.len() > 1).then(|| spreads[spreads.len() - 1].first)
}

pub fn last_spread_start(spreads: &[ComicSpread]) -> Option<usize> {
    spreads.last().map(|s| s.first)
}

/// 크기 정보 없이 2장씩 묶었을 때 펼침의 시작 위치 (짝수).
pub fn simple_spread_start(index: usize, count: usize) -> Option<usize> {
    (count > 0).then(|| index.min(count - 1) / 2 * 2)
}

pub fn simple_spread_count(count: usize) -> usize {
    count.div_ceil(2)
}

pub fn simple_last_spread_start(count: usize) -> Option<usize> {
    (count > 0).then(|| (count - 1) / 2 * 2)
}

pub fn simple_next_spread_start(current: usize, count: usize, wrap_around: bool) -> Option<usize> {
    next_spread_start(&build_spreads(count, None, None), current, wrap_around)
}

pub fn simple_previous_spread_start(
    current: usize,
    count: usize,
    wrap_around: bool,
) -> Option<usize> {
    previous_spread_start(&build_spreads(count, None, None), current, wrap_around)
}

/// 읽기 방향에 따라 화면 (왼쪽, 오른쪽)에 둘 항목.
pub fn order_pair<T>(
    first: Option<T>,
    second: Option<T>,
    direction: ComicReadingDirection,
) -> (Option<T>, Option<T>) {
    match direction {
        ComicReadingDirection::RightToLeft => (second, first),
        ComicReadingDirection::LeftToRight => (first, second),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ComicReadingDirection::*;

    fn s(i: usize, first: usize, second: Option<usize>, wide: bool, blank: bool) -> ComicSpread {
        ComicSpread::new(i, first, second, wide, blank)
    }

    #[test]
    fn spread_navigation_moves_by_two_pages_and_wraps() {
        assert_eq!(simple_spread_count(5), 3);
        assert_eq!(simple_spread_start(1, 5), Some(0));
        assert_eq!(simple_spread_start(3, 5), Some(2));
        assert_eq!(simple_last_spread_start(5), Some(4));

        assert_eq!(simple_next_spread_start(0, 5, true), Some(2));
        assert_eq!(simple_next_spread_start(2, 5, true), Some(4));
        assert_eq!(simple_next_spread_start(4, 5, true), Some(0));
        assert_eq!(simple_next_spread_start(4, 5, false), None);

        assert_eq!(simple_previous_spread_start(0, 5, true), Some(4));
        assert_eq!(simple_previous_spread_start(0, 5, false), None);
        assert_eq!(simple_previous_spread_start(4, 5, true), Some(2));
    }

    #[test]
    fn spread_ordering_supports_both_directions() {
        assert_eq!(
            order_pair(Some(0), Some(1), LeftToRight),
            (Some(0), Some(1))
        );
        assert_eq!(
            order_pair(Some(0), Some(1), RightToLeft),
            (Some(1), Some(0))
        );
        assert_eq!(order_pair(Some(4), None, LeftToRight), (Some(4), None));
        assert_eq!(order_pair(Some(4), None, RightToLeft), (None, Some(4)));
    }

    #[test]
    fn wide_and_square_images_are_shown_as_single_spread() {
        assert!(!is_wide_image(800, 1200, false));
        assert!(is_wide_image(1000, 1000, false));
        assert!(is_wide_image(1600, 1200, false));
        assert!(!is_wide_image(1600, 1200, true));
        assert!(is_wide_image(800, 1200, true));

        let wide = [true, false, false, false, true, false, false];
        let spreads = build_spreads(7, Some(&wide), None);
        assert_eq!(
            spreads,
            [
                s(0, 0, None, true, false),
                s(1, 1, Some(2), false, false),
                s(2, 3, None, false, false),
                s(3, 4, None, true, false),
                s(4, 5, Some(6), false, false)
            ]
        );

        assert_eq!(next_spread_start(&spreads, 0, false), Some(1));
        assert_eq!(next_spread_start(&spreads, 1, false), Some(3));
        assert_eq!(next_spread_start(&spreads, 3, false), Some(4));
        assert_eq!(next_spread_start(&spreads, 4, false), Some(5));
        assert_eq!(next_spread_start(&spreads, 5, true), Some(0));
        assert_eq!(previous_spread_start(&spreads, 4, false), Some(3));
    }

    #[test]
    fn manual_blank_page_splits_pair_and_shifts_following_spreads() {
        let base = build_spreads(6, None, None);
        assert_eq!(
            base,
            [
                s(0, 0, Some(1), false, false),
                s(1, 2, Some(3), false, false),
                s(2, 4, Some(5), false, false)
            ]
        );

        let mut blanks = HashSet::from([0]);
        assert_eq!(
            build_spreads(6, None, Some(&blanks)),
            [
                s(0, 0, None, false, true),
                s(1, 1, Some(2), false, false),
                s(2, 3, Some(4), false, false),
                s(3, 5, None, false, false)
            ]
        );

        blanks.insert(3);
        assert_eq!(
            build_spreads(6, None, Some(&blanks)),
            [
                s(0, 0, None, false, true),
                s(1, 1, Some(2), false, false),
                s(2, 3, None, false, true),
                s(3, 4, Some(5), false, false)
            ]
        );

        blanks.clear();
        assert_eq!(build_spreads(6, None, Some(&blanks)), base);
    }

    #[test]
    fn out_of_range_index_maps_to_last_spread() {
        let spreads = build_spreads(3, None, None);
        assert_eq!(find_spread_index(&spreads, 99), Some(1));
        assert_eq!(find_spread_index(&[], 0), None);
    }
}
