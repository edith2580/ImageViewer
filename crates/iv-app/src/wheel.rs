//! 마우스 휠 · 트랙패드 연속 스크롤을 이산 단계(이전/다음, 확대/축소)로 바꾼다 (C# `WheelStepFilter`).
//!
//! - 일반 휠(정수 델타)은 지연 없이 즉시 1단계 반응한다.
//! - 부드러운 스크롤(트랙패드, macOS Mos 등)은 제스처 시작에 1단계 반응하고, 감속 꼬리 · 관성 구간의
//!   추가 단계는 억제하며, 재가속하거나 일정 속도로 계속 굴리면 간격을 두고 다음 단계를 실행한다.

use egui::MouseWheelUnit;

#[derive(Clone, Debug)]
pub struct WheelStepFilter {
    start_threshold: f64,
    idle_reset_ms: u64,
    min_reaccel_interval_ms: u64,
    min_sustained_interval_ms: u64,
    sustained_min_accumulated: f64,
    sustained_peak_multiplier: f64,
    sustained_min_speed_ratio: f64,
    is_mac: bool,

    last_event_ms: Option<u64>,
    last_step_ms: Option<u64>,
    direction: i32,
    accumulated: f64,
    peak_delta: f64,
    trough_delta: f64,
    has_decelerated: bool,
    in_smooth_stream: bool,
    gesture_steps: u32,
}

impl WheelStepFilter {
    /// 이미지 이동(이전/다음)용.
    pub fn for_navigation(is_mac: bool) -> Self {
        Self::new(0.05, 220, 80, 140, 1.6, 4.5, 0.65, is_mac)
    }

    /// 확대/축소용.
    pub fn for_zoom(is_mac: bool) -> Self {
        Self::new(0.05, 200, 55, 85, 1.0, 3.5, 0.60, is_mac)
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        start_threshold: f64,
        idle_reset_ms: u64,
        min_reaccel_interval_ms: u64,
        min_sustained_interval_ms: u64,
        sustained_min_accumulated: f64,
        sustained_peak_multiplier: f64,
        sustained_min_speed_ratio: f64,
        is_mac: bool,
    ) -> Self {
        Self {
            start_threshold,
            idle_reset_ms,
            min_reaccel_interval_ms,
            min_sustained_interval_ms,
            sustained_min_accumulated,
            sustained_peak_multiplier,
            sustained_min_speed_ratio,
            is_mac,
            last_event_ms: None,
            last_step_ms: None,
            direction: 0,
            accumulated: 0.0,
            peak_delta: 0.0,
            trough_delta: f64::MAX,
            has_decelerated: false,
            in_smooth_stream: false,
            gesture_steps: 0,
        }
    }

    pub fn reset(&mut self) {
        self.last_event_ms = None;
        self.last_step_ms = None;
        self.direction = 0;
        self.reset_gesture();
    }

    fn reset_gesture(&mut self) {
        self.accumulated = 0.0;
        self.peak_delta = 0.0;
        self.trough_delta = f64::MAX;
        self.has_decelerated = false;
        self.in_smooth_stream = false;
        self.gesture_steps = 0;
    }

    /// 휠 이벤트의 수직 델타(줄 단위, 위로 굴리면 +)를 받아 이번에 실행할 단계(-1, 0, +1)를 돌려준다.
    pub fn process(&mut self, delta_y: f64, now_ms: u64) -> i32 {
        let mag = delta_y.abs();
        if mag < 1e-6 {
            return 0;
        }
        let dir = if delta_y > 0.0 { 1 } else { -1 };
        let dt = self
            .last_event_ms
            .map_or(u64::MAX, |last| now_ms.saturating_sub(last));
        self.last_event_ms = Some(now_ms);

        // 일정 시간 멈췄거나 방향이 바뀌면 새 제스처로 시작한다.
        if dt > self.idle_reset_ms || dir != self.direction {
            self.direction = dir;
            self.reset_gesture();
        }

        let is_integer_step = is_integer_step(mag);
        if !is_integer_step || (self.is_mac && dt < 45) {
            self.in_smooth_stream = true;
        }

        if !self.in_smooth_stream && is_integer_step {
            self.emit_step(now_ms, mag);
            return dir;
        }

        self.accumulated += mag;

        // 새 제스처의 첫 단계(선행 에지)
        if self.gesture_steps == 0 {
            if self.accumulated >= self.start_threshold {
                self.emit_step(now_ms, mag);
                return dir;
            }
            return 0;
        }

        let dt_since_step = self
            .last_step_ms
            .map_or(u64::MAX, |last| now_ms.saturating_sub(last));

        // 상승 구간인지, 정점을 지나 감속(꼬리)에 들어갔는지 추적한다.
        if !self.has_decelerated {
            if mag >= self.peak_delta {
                self.peak_delta = mag;
                self.trough_delta = mag;
            } else if mag < self.peak_delta * 0.80 {
                self.has_decelerated = true;
                self.trough_delta = mag;
            }
        } else if mag < self.trough_delta {
            self.trough_delta = mag;
        }

        // 1) 재가속: 감속 꼬리 도중 새 휠 클릭으로 속도가 뚜렷이 튀어 오름.
        if self.has_decelerated
            && dt_since_step >= self.min_reaccel_interval_ms
            && mag >= 0.12
            && mag > self.trough_delta * 1.40
        {
            self.emit_step(now_ms, mag);
            return dir;
        }

        // 2) 연속 스크롤 유지: 현재 스트림의 최대 속도에 비례한 임계치로 한 단계씩 진행한다.
        let adaptive = self
            .sustained_min_accumulated
            .max(self.peak_delta * self.sustained_peak_multiplier);
        if dt_since_step >= self.min_sustained_interval_ms
            && mag >= 0.15_f64.max(self.peak_delta * self.sustained_min_speed_ratio)
            && self.accumulated >= adaptive
        {
            self.emit_step(now_ms, mag);
            return dir;
        }
        0
    }

    fn emit_step(&mut self, now_ms: u64, mag: f64) {
        self.last_step_ms = Some(now_ms);
        self.accumulated = 0.0;
        self.peak_delta = mag;
        self.trough_delta = mag;
        self.has_decelerated = false;
        self.gesture_steps += 1;
    }
}

fn is_integer_step(mag: f64) -> bool {
    mag >= 0.99 && (mag - mag.round()).abs() < 0.01
}

/// 한 줄(휠 한 칸)에 해당하는 포인트 수. 트랙패드의 픽셀 델타를 줄 단위로 바꿀 때 쓴다.
const POINTS_PER_LINE: f32 = 50.0;

/// egui 휠 델타를 줄 단위(휠 한 칸 = 1)로 바꾼다.
pub fn to_lines(unit: MouseWheelUnit, delta: f32) -> f64 {
    match unit {
        MouseWheelUnit::Line => delta as f64,
        MouseWheelUnit::Point => (delta / POINTS_PER_LINE) as f64,
        MouseWheelUnit::Page => (delta * 3.0) as f64,
    }
}

/// 연속 이동(Shift+휠, 썸네일 줄 스크롤) 델타를 포인트로 바꾸고, macOS 부드러운 스크롤의 과민함을 줄인다.
pub fn continuous_points(unit: MouseWheelUnit, delta: f32, is_mac: bool) -> f32 {
    let points = match unit {
        MouseWheelUnit::Line => delta * 60.0,
        MouseWheelUnit::Point => delta,
        MouseWheelUnit::Page => delta * 400.0,
    };
    if is_mac { points * 0.45 } else { points }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_wheel_steps_immediately() {
        let mut f = WheelStepFilter::for_navigation(false);
        assert_eq!(f.process(1.0, 1000), 1);
        assert_eq!(f.process(1.0, 1010), 1);
        assert_eq!(f.process(-1.0, 1020), -1);
    }

    #[test]
    fn smooth_stream_steps_once_then_suppresses_tail() {
        let mut f = WheelStepFilter::for_navigation(false);
        // 램프업 → 감속 꼬리
        let deltas = [0.3, 0.6, 0.9, 0.7, 0.5, 0.35, 0.25, 0.15, 0.1, 0.05];
        let mut steps = 0;
        for (i, d) in deltas.iter().enumerate() {
            steps += f.process(*d, 1000 + i as u64 * 16).abs();
        }
        assert_eq!(steps, 1);
    }

    #[test]
    fn idle_gap_starts_new_gesture() {
        let mut f = WheelStepFilter::for_zoom(false);
        assert_eq!(f.process(0.3, 1000), 1);
        assert_eq!(f.process(0.3, 1016), 0);
        assert_eq!(f.process(0.3, 1500), 1);
    }

    #[test]
    fn reacceleration_emits_next_step() {
        let mut f = WheelStepFilter::for_navigation(false);
        assert_eq!(f.process(0.8, 1000), 1);
        assert_eq!(f.process(0.5, 1016), 0); // 감속
        assert_eq!(f.process(0.3, 1032), 0);
        assert_eq!(f.process(0.9, 1100), 1); // 재가속
    }

    #[test]
    fn units() {
        assert_eq!(to_lines(MouseWheelUnit::Line, 1.0), 1.0);
        assert!((to_lines(MouseWheelUnit::Point, 25.0) - 0.5).abs() < 1e-9);
        assert_eq!(continuous_points(MouseWheelUnit::Line, 1.0, false), 60.0);
    }
}
