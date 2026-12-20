//! 슬라이드쇼의 다음 이미지 선택 규칙 (C# `SlideShowService` 의 타이머 밖 부분).
//!
//! - 순차: 마지막 이후 반복이면 처음으로, 아니면 끝.
//! - 랜덤: 섞은 순서(셔플 백)로 재생해 직전 이미지가 연속으로 나오지 않게 한다.
//!   반복이 꺼져 있으면 모든 이미지를 한 번씩 보여 준 뒤 끝낸다.

use std::collections::VecDeque;

use crate::models::SlideShowMode;
use crate::settings::SlideShowSettings;

/// 작은 의사 난수 생성기 (SplitMix64). 셔플에만 쓰므로 암호학적 품질은 필요 없다.
#[derive(Clone, Debug)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// 현재 시각으로 시드를 정한다.
    pub fn from_time() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Self(nanos ^ (std::process::id() as u64).rotate_left(32))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0..bound 의 정수 (bound > 0).
    pub fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}

#[derive(Clone, Debug)]
pub struct SlideShowOrder {
    rng: SplitMix64,
    bag: VecDeque<usize>,
    bag_count: Option<usize>,
    bag_completed_once: bool,
    mode: SlideShowMode,
    interval_seconds: i32,
    pub repeat: bool,
}

impl Default for SlideShowOrder {
    fn default() -> Self {
        Self::with_rng(SplitMix64::from_time())
    }
}

impl SlideShowOrder {
    pub fn with_rng(rng: SplitMix64) -> Self {
        Self {
            rng,
            bag: VecDeque::new(),
            bag_count: None,
            bag_completed_once: false,
            mode: SlideShowMode::Sequential,
            interval_seconds: SlideShowSettings::DEFAULT_INTERVAL_SECONDS,
            repeat: true,
        }
    }

    pub fn mode(&self) -> SlideShowMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: SlideShowMode) {
        if self.mode != mode {
            self.mode = mode;
            self.reset_order();
        }
    }

    pub fn interval_seconds(&self) -> i32 {
        self.interval_seconds
    }

    pub fn set_interval_seconds(&mut self, seconds: i32) {
        self.interval_seconds = SlideShowSettings::clamp_interval(seconds);
    }

    /// 목록이나 재생 방식이 바뀌었을 때 랜덤 순서를 초기화한다.
    pub fn reset_order(&mut self) {
        self.bag.clear();
        self.bag_count = None;
        self.bag_completed_once = false;
    }

    /// 다음에 보여 줄 위치를 꺼낸다 (랜덤 순서에서 소비). 재생을 끝내야 하면 None.
    pub fn next_index(&mut self, current: Option<usize>, count: usize) -> Option<usize> {
        let next = self.peek_next_index(current, count);
        if next.is_some() && self.mode == SlideShowMode::Random && count > 1 {
            self.bag.pop_front();
        }
        next
    }

    /// 다음 타이머에 보여 줄 위치를 소비하지 않고 미리 본다 (미리 읽기용).
    pub fn peek_next_index(&mut self, current: Option<usize>, count: usize) -> Option<usize> {
        if count == 0 {
            return None;
        }
        if count == 1 {
            return self.repeat.then_some(0);
        }

        if self.mode == SlideShowMode::Sequential {
            let next = current.map_or(0, |c| c + 1);
            if next < count {
                return Some(next);
            }
            return self.repeat.then_some(0);
        }

        if self.bag_count != Some(count) {
            self.bag.clear();
            self.bag_count = Some(count);
            self.bag_completed_once = false;
        }

        loop {
            if self.bag.is_empty() {
                if self.bag_completed_once && !self.repeat {
                    return None;
                }
                let first_round = !self.bag_completed_once;
                self.fill_bag(current, count, first_round);
                self.bag_completed_once = true;
            }

            // 현재 이미지(수동으로 이동한 경우 등)이거나 목록 밖이면 건너뛴다.
            let candidate = *self.bag.front().expect("bag is not empty");
            if Some(candidate) != current && candidate < count {
                return Some(candidate);
            }

            self.bag.pop_front();
            if self.bag.is_empty() && !self.repeat {
                return None;
            }
        }
    }

    fn fill_bag(&mut self, current: Option<usize>, count: usize, first_round: bool) {
        let mut order: Vec<usize> = (0..count).filter(|&i| Some(i) != current).collect();
        self.rng.shuffle(&mut order);
        self.bag.extend(order);

        // 반복 재생의 다음 라운드에서는 현재 이미지도 넣되 맨 앞에는 오지 않도록 뒤에 넣는다.
        if let Some(c) = current.filter(|&c| !first_round && c < count) {
            self.bag.push_back(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn order(seed: u64, mode: SlideShowMode, repeat: bool) -> SlideShowOrder {
        let mut s = SlideShowOrder::with_rng(SplitMix64::new(seed));
        s.set_mode(mode);
        s.repeat = repeat;
        s
    }

    #[test]
    fn sequential_repeats_from_start() {
        let mut s = order(1, SlideShowMode::Sequential, true);
        assert_eq!(s.next_index(Some(0), 3), Some(1));
        assert_eq!(s.next_index(Some(2), 3), Some(0));
    }

    #[test]
    fn sequential_ends_without_repeat() {
        assert_eq!(
            order(1, SlideShowMode::Sequential, false).next_index(Some(2), 3),
            None
        );
    }

    #[test]
    fn random_never_repeats_previous_image() {
        let mut s = order(42, SlideShowMode::Random, true);
        let mut current = 0;
        for _ in 0..500 {
            let next = s.next_index(Some(current), 5).unwrap();
            assert_ne!(next, current);
            assert!(next < 5);
            current = next;
        }
    }

    #[test]
    fn random_without_repeat_shows_each_image_once() {
        let mut s = order(7, SlideShowMode::Random, false);
        let mut seen = HashSet::from([3]);
        let mut current = 3;
        while let Some(next) = s.next_index(Some(current), 10) {
            assert!(seen.insert(next), "{next} 중복 재생");
            current = next;
        }
        assert_eq!(seen.len(), 10);
    }

    #[test]
    fn peek_predicts_next_tick_without_consuming() {
        for (mode, repeat) in [
            (SlideShowMode::Random, true),
            (SlideShowMode::Random, false),
            (SlideShowMode::Sequential, true),
        ] {
            let mut s = order(3, mode, repeat);
            let mut current = 4;
            for _ in 0..40 {
                let peeked = s.peek_next_index(Some(current), 8);
                assert_eq!(peeked, s.peek_next_index(Some(current), 8));
                let next = s.next_index(Some(current), 8);
                assert_eq!(peeked, next);
                match next {
                    Some(n) => current = n,
                    None => break,
                }
            }
        }
    }

    #[test]
    fn peek_skips_image_reached_by_manual_navigation() {
        let mut s = order(5, SlideShowMode::Random, true);
        let peeked = s.peek_next_index(Some(0), 6).unwrap();
        let next = s.next_index(Some(peeked), 6).unwrap();
        assert_ne!(peeked, next);
    }

    #[test]
    fn interval_is_clamped_to_1_to_90_seconds() {
        let mut s = SlideShowOrder::default();
        s.set_interval_seconds(0);
        assert_eq!(s.interval_seconds(), 1);
        s.set_interval_seconds(1);
        assert_eq!(s.interval_seconds(), 1);
        s.set_interval_seconds(500);
        assert_eq!(s.interval_seconds(), 90);
        s.set_interval_seconds(30);
        assert_eq!(s.interval_seconds(), 30);
    }
}
