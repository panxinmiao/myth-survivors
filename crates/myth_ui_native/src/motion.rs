//! Clock-injected scalar presentation motion. No game or renderer state.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Easing {
    #[default]
    Linear,
    EaseOutCubic,
    EaseInOutSine,
    /// Overshoot is deliberately not clamped away. The caller decides whether
    /// a particular property (for example opacity) must stay within a range.
    EaseOutBack {
        overshoot: f32,
    },
}

impl Easing {
    pub fn sample(self, progress: f32) -> f32 {
        let t = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if t == 0.0 || t == 1.0 {
            return t;
        }
        match self {
            Self::Linear => t,
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOutSine => (1.0 - (t * std::f32::consts::PI).cos()) * 0.5,
            Self::EaseOutBack { overshoot } => {
                let overshoot = if overshoot.is_finite() {
                    overshoot.max(0.0)
                } else {
                    0.0
                };
                1.0 + (overshoot + 1.0) * (t - 1.0).powi(3) + overshoot * (t - 1.0).powi(2)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub started: f64,
    pub duration: f64,
    pub easing: Easing,
}

impl Tween {
    pub fn new(from: f32, to: f32, started: f64, duration: f64, easing: Easing) -> Self {
        Self {
            from,
            to,
            started,
            duration: duration.max(0.0),
            easing,
        }
    }

    pub fn progress(self, now: f64) -> f32 {
        if !now.is_finite() || now < self.started {
            return 0.0;
        }
        if self.duration <= 0.0 {
            return 1.0;
        }
        ((now - self.started) / self.duration).clamp(0.0, 1.0) as f32
    }

    pub fn sample(self, now: f64) -> f32 {
        let progress = self.progress(now);
        // Endpoints are the stored property values, not an algebraically
        // equivalent lerp: cancellation in from + (to - from) can leave a
        // rounding residue after completion or after retargeting an overshoot.
        if progress <= 0.0 {
            self.from
        } else if progress >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * self.easing.sample(progress)
        }
    }

    pub fn finished(self, now: f64) -> bool {
        self.progress(now) == 1.0
    }

    /// Retarget from the currently displayed value, including any overshoot.
    pub fn retarget(&mut self, to: f32, now: f64, duration: f64, easing: Easing) {
        *self = Self::new(self.sample(now), to, now, duration, easing);
    }
}

/// Discrete first-order response for source-compatible hover transitions.
/// Same-time layout passes cannot advance it twice. A backwards or invalid
/// timestamp never rewinds the clock and therefore cannot manufacture a delta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Approach {
    value: f32,
    time: f64,
}

impl Approach {
    pub fn new(value: f32, time: f64) -> Self {
        Self { value, time }
    }

    pub fn value(self) -> f32 {
        self.value
    }

    pub fn step(&mut self, target: f32, rate: f32, now: f64) -> f32 {
        if now.is_finite() && now > self.time && target.is_finite() && rate.is_finite() {
            self.value +=
                (target - self.value) * ((now - self.time) as f32 * rate.max(0.0)).min(1.0);
            self.time = now;
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_back_curve_keeps_overshoot_and_exact_endpoints() {
        let easing = Easing::EaseOutBack { overshoot: 1.4 };
        assert_eq!(easing.sample(0.0), 0.0);
        assert_eq!(easing.sample(1.0), 1.0);
        assert!((easing.sample(0.5) - 1.05).abs() < 1e-6);
        assert!(easing.sample(0.7) > 1.0);
        assert_eq!(easing.sample(-10.0), 0.0);
        assert_eq!(easing.sample(20.0), 1.0);
    }

    #[test]
    fn interrupted_tween_retargets_without_a_visual_jump() {
        let mut tween = Tween::new(0.0, 10.0, 2.0, 1.0, Easing::EaseOutCubic);
        let before = tween.sample(2.4);
        tween.retarget(-2.0, 2.4, 0.3, Easing::EaseInOutSine);
        assert_eq!(before, tween.sample(2.4));
        assert_eq!(tween.sample(2.8), -2.0);
        assert!(tween.finished(2.8));
    }

    #[test]
    fn repeated_or_backwards_layout_clock_does_not_double_hover_response() {
        let mut hover = Approach::new(0.0, 3.0);
        let first = hover.step(1.0, 14.0, 3.02);
        assert!((first - 0.28).abs() < 1e-6);
        assert_eq!(hover.step(1.0, 14.0, 3.02), first);
        assert_eq!(hover.step(1.0, 14.0, 2.9), first);
        assert!((hover.step(1.0, 14.0, 3.04) - 0.4816).abs() < 1e-6);
    }
}
