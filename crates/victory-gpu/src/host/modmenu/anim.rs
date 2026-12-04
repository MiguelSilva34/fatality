//! The menu's motion: tweens timed by the clock, not by frames (the game runs anywhere from 16
//! to 60 frames a second), so a 150 ms slide takes 150 ms and always ends exactly where it
//! should.

use std::time::{Duration, Instant};

/// Fast start, gentle stop (cubic).
pub(crate) fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Gentle start, fast stop (cubic).
pub(crate) fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Gentle at both ends (cubic).
pub(crate) fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ease {
    Out,
    In,
    InOut,
}

impl Ease {
    fn at(self, t: f32) -> f32 {
        match self {
            Ease::Out => ease_out(t),
            Ease::In => ease_in(t),
            Ease::InOut => ease_in_out(t),
        }
    }
}

/// A value going from `from` to `to` over `dur` from `start`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    dur: Duration,
    ease: Ease,
}

impl Tween {
    /// At `v`, still.
    pub(crate) fn still(v: f32, now: Instant) -> Tween {
        Tween { from: v, to: v, start: now, dur: Duration::ZERO, ease: Ease::Out }
    }
    /// The value at `now`.
    pub(crate) fn at(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        if t >= 1.0 { self.to } else { lerp(self.from, self.to, self.ease.at(t)) }
    }
    /// How far along (0..=1).
    pub(crate) fn progress(&self, now: Instant) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32()).clamp(0.0, 1.0)
    }
    pub(crate) fn target(&self) -> f32 {
        self.to
    }
    pub(crate) fn moving(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
    /// Heads for `to` from where it is now; nothing changes if it already heads there.
    pub(crate) fn go(&mut self, to: f32, dur: Duration, ease: Ease, now: Instant) {
        if self.to == to {
            return;
        }
        *self = Tween { from: self.at(now), to, start: now, dur, ease };
    }
    /// Jumps to `v`.
    pub(crate) fn set(&mut self, v: f32, now: Instant) {
        *self = Tween::still(v, now);
    }
}

/// The first row shown so `at` stays visible with a margin, for `rows` rows and `shown` places.
pub(crate) fn first_shown(at: usize, rows: usize, shown: usize, first: usize) -> usize {
    if rows <= shown {
        return 0;
    }
    let margin = 2.min(shown / 2);
    let mut f = first.min(rows - shown);
    if at < f + margin {
        f = at.saturating_sub(margin);
    } else if at + margin >= f + shown {
        f = (at + margin + 1).saturating_sub(shown);
    }
    f.min(rows - shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_start_and_end_exactly() {
        for f in [ease_out, ease_in, ease_in_out] {
            assert_eq!(f(0.0), 0.0);
            assert_eq!(f(1.0), 1.0);
            assert_eq!(f(-3.0), 0.0);
            assert_eq!(f(7.0), 1.0);
            let mut last = 0.0;
            for i in 1..=100 {
                let v = f(i as f32 / 100.0);
                assert!(v >= last, "monotonic");
                last = v;
            }
        }
        assert!(ease_out(0.25) > 0.25 && ease_in(0.25) < 0.25);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn tweens_follow_the_clock_not_frames() {
        let t0 = Instant::now();
        let mut tw = Tween::still(0.0, t0);
        tw.go(10.0, Duration::from_millis(150), Ease::Out, t0);
        assert_eq!(tw.at(t0), 0.0);
        let mid = tw.at(t0 + Duration::from_millis(75));
        assert!(mid > 5.0 && mid < 10.0, "{mid}");
        assert_eq!(tw.at(t0 + Duration::from_millis(150)), 10.0);
        assert_eq!(tw.at(t0 + Duration::from_secs(5)), 10.0);
        assert!(tw.moving(t0 + Duration::from_millis(149)));
        assert!(!tw.moving(t0 + Duration::from_millis(151)));
        // Turning round half way starts from where it is.
        let half = t0 + Duration::from_millis(75);
        tw.go(0.0, Duration::from_millis(100), Ease::In, half);
        assert_eq!(tw.at(half), mid);
        assert_eq!(tw.at(half + Duration::from_millis(100)), 0.0);
        // The same target again changes nothing.
        let before = tw;
        tw.go(0.0, Duration::from_millis(500), Ease::Out, half + Duration::from_millis(10));
        assert_eq!(tw.at(half + Duration::from_millis(100)), before.at(half + Duration::from_millis(100)));
        tw.set(3.0, half);
        assert_eq!(tw.at(half), 3.0);
        assert_eq!(tw.target(), 3.0);
    }

    #[test]
    fn the_list_scrolls_only_when_needed() {
        // Fewer rows than places: never scrolled.
        assert_eq!(first_shown(5, 8, 11, 3), 0);
        // Moving down inside the window keeps it.
        assert_eq!(first_shown(4, 40, 11, 0), 0);
        // Near the bottom edge: scrolled to keep two rows of margin.
        assert_eq!(first_shown(9, 40, 11, 0), 1);
        assert_eq!(first_shown(39, 40, 11, 0), 29);
        // Near the top edge.
        assert_eq!(first_shown(10, 40, 11, 12), 8);
        assert_eq!(first_shown(0, 40, 11, 12), 0);
        for at in 0..40 {
            let f = first_shown(at, 40, 11, 0);
            assert!(f <= at && at < f + 11 && f + 11 <= 40);
        }
    }
}
