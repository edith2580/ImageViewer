//! 이미지 목록 안에서 이전 · 다음 위치 계산 (C# `ImageNavigationService`).

#[derive(Clone, Debug)]
pub struct Navigation {
    count: usize,
    current: Option<usize>,
    pub wrap_around: bool,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            count: 0,
            current: None,
            wrap_around: true,
        }
    }
}

impl Navigation {
    pub fn new(wrap_around: bool) -> Self {
        Self {
            wrap_around,
            ..Self::default()
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn reset(&mut self, count: usize, initial: usize) {
        self.count = count;
        self.current = (count > 0).then(|| initial.min(count - 1));
    }

    pub fn move_to(&mut self, index: usize) -> bool {
        if index >= self.count {
            return false;
        }
        self.current = Some(index);
        true
    }

    pub fn next(&self) -> Option<usize> {
        self.offset(1)
    }

    pub fn previous(&self) -> Option<usize> {
        self.offset(-1)
    }

    pub fn first(&self) -> Option<usize> {
        (self.count > 0).then_some(0)
    }

    pub fn last(&self) -> Option<usize> {
        self.count.checked_sub(1)
    }

    fn offset(&self, offset: isize) -> Option<usize> {
        let current = self.current? as isize;
        let count = self.count as isize;
        let target = current + offset;
        if (0..count).contains(&target) {
            return Some(target as usize);
        }
        if !self.wrap_around || count == 1 {
            return None;
        }
        Some(target.rem_euclid(count) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_around_when_enabled() {
        let mut nav = Navigation::new(true);
        nav.reset(3, 2);
        assert_eq!(nav.next(), Some(0));
        nav.move_to(0);
        assert_eq!(nav.previous(), Some(2));
    }

    #[test]
    fn stops_at_edges_when_wrap_disabled() {
        let mut nav = Navigation::new(false);
        nav.reset(3, 2);
        assert_eq!(nav.next(), None);
        nav.move_to(0);
        assert_eq!(nav.previous(), None);
        assert_eq!(nav.next(), Some(1));
    }

    #[test]
    fn empty_list_has_no_targets() {
        let mut nav = Navigation::default();
        nav.reset(0, 0);
        assert_eq!(nav.current(), None);
        assert_eq!(
            (nav.next(), nav.previous(), nav.first(), nav.last()),
            (None, None, None, None)
        );
        assert!(!nav.move_to(0));
    }

    #[test]
    fn single_image_does_not_wrap_to_itself() {
        let mut nav = Navigation::new(true);
        nav.reset(1, 5);
        assert_eq!(nav.current(), Some(0));
        assert_eq!(nav.next(), None);
    }
}
