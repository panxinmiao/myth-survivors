//! Unit movement facts sampled on the simulation clock, independently of render frames.
use survivors_core::Vec2;

pub(super) struct SampledMovement {
    position: Vec2,
    elapsed: f32,
    velocity: Vec2,
}

impl SampledMovement {
    pub(super) fn new(position: Vec2, elapsed: f32) -> Self {
        Self {
            position,
            elapsed,
            velocity: Vec2::ZERO,
        }
    }

    pub(super) fn observe(&mut self, position: Vec2, elapsed: f32) -> Vec2 {
        let dt = elapsed - self.elapsed;
        if dt > 0. {
            self.velocity = (position - self.position) / dt;
            self.position = position;
            self.elapsed = elapsed;
        } else if dt < 0. {
            *self = Self::new(position, elapsed);
        }
        // Repeated render frames of one snapshot retain the same source speed.
        self.velocity
    }

    pub(super) fn speed(&self) -> f32 {
        self.velocity.length()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_step_speed_is_independent_of_render_frame_count() {
        let dt = survivors_core::FIXED_DT;
        // A 12 yd/s mover advances 0.2 yd per simulation step, whether one,
        // two or four render frames consume each completed snapshot.
        for renders in [1, 2, 4] {
            let mut motion = SampledMovement::new(Vec2::ZERO, 0.);
            for step in 1..=6 {
                let elapsed = step as f32 * dt;
                let position = Vec2::new(12. * elapsed, 0.);
                for _ in 0..renders {
                    let velocity = motion.observe(position, elapsed);
                    assert!((velocity.x - 12.).abs() < 0.0001);
                    assert_eq!(velocity.z, 0.);
                }
            }
            // The next stopped simulation sample retires the gait immediately.
            assert_eq!(
                motion.observe(Vec2::new(12. * (6. * dt), 0.), 7. * dt),
                Vec2::ZERO
            );
            assert_eq!(
                motion.observe(Vec2::new(12. * (6. * dt), 0.), 7. * dt),
                Vec2::ZERO
            );
        }
    }
}
