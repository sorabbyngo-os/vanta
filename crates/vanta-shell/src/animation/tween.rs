use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    EaseOutCubic,
    EaseInOutCubic,
}

#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
    easing: Easing,
}

impl Tween {
    pub fn new(from: f32, to: f32, started: Instant, duration: Duration, easing: Easing) -> Self {
        Self {
            from,
            to,
            started,
            duration,
            easing,
        }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn value(&self, now: Instant) -> f32 {
        let progress = if self.duration.is_zero() {
            1.0
        } else {
            (now.saturating_duration_since(self.started).as_secs_f32()
                / self.duration.as_secs_f32())
            .clamp(0.0, 1.0)
        };

        let eased = match self.easing {
            Easing::Linear => progress,
            Easing::EaseOutCubic => 1.0 - (1.0 - progress).powi(3),
            Easing::EaseInOutCubic => {
                if progress < 0.5 {
                    4.0 * progress.powi(3)
                } else {
                    1.0 - (-2.0 * progress + 2.0).powi(3) / 2.0
                }
            }
        };

        self.from + (self.to - self.from) * eased
    }

    pub fn is_finished(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tween_starts_at_initial_value() {
        let start = Instant::now();
        let tween = Tween::new(
            0.0,
            1.0,
            start,
            Duration::from_millis(180),
            Easing::EaseOutCubic,
        );

        assert_eq!(tween.value(start), 0.0);
    }

    #[test]
    fn tween_reaches_target_at_completion() {
        let start = Instant::now();
        let duration = Duration::from_millis(180);
        let tween = Tween::new(0.0, 1.0, start, duration, Easing::EaseOutCubic);

        assert_eq!(tween.value(start + duration), 1.0);
        assert!(tween.is_finished(start + duration));
    }

    #[test]
    fn ease_out_cubic_advances_quickly_at_first() {
        let start = Instant::now();
        let duration = Duration::from_millis(180);
        let tween = Tween::new(0.0, 1.0, start, duration, Easing::EaseOutCubic);

        let midpoint = tween.value(start + duration / 2);
        assert!(midpoint > 0.8);
        assert!(midpoint < 1.0);
    }

    #[test]
    fn zero_duration_tween_finishes_immediately() {
        let start = Instant::now();
        let tween = Tween::new(0.0, 1.0, start, Duration::ZERO, Easing::Linear);

        assert_eq!(tween.value(start), 1.0);
        assert!(tween.is_finished(start));
    }
}
