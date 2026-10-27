//! Renderer-free public domain contract.

pub const FIXED_DT: f32 = 1.0 / 60.0;
/// No gameplay rank cap; this is only the representation's overflow boundary.
pub const MAX_SKILL_LEVEL: u32 = u32::MAX;
pub const MAX_HERO_LEVEL: u32 = 99;
pub const MAX_SPELL_SLOTS: usize = 6;
/// Pinned benilla 7a403d05 player/state.rs, in yards and seconds.
pub const JUMP_SPEED: f32 = 7.955_547;
pub const GRAVITY: f32 = 19.291_105;
pub const TERMINAL_FALL_SPEED: f32 = 60.148_003;
pub const RUN_BACK_RATIO: f32 = 4.5 / 7.0;
pub const WALK_RATIO: f32 = 2.5 / 7.0;
pub const TURN_RATE: f32 = std::f32::consts::PI;
pub const TURN_RATE_MOVING: f32 = 0.75;
pub const REROLLS_PER_RUN: u8 = 3;
pub const FALL_FAR_DROP: f32 = 0.111_11;
pub const FALL_FAR_TIME: f32 = 0.5;
pub const STEP_SLOPE_RATIO: f32 = 1.849_399;
pub const STEP_SNAP_SLACK: f32 = 0.027_777_8;
pub type EntityId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub z: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, z: 0.0 };
    pub const fn new(x: f32, z: f32) -> Self {
        Self { x, z }
    }
    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.z * self.z
    }
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-6 && len.is_finite() {
            self / len
        } else {
            Self::ZERO
        }
    }
    pub(crate) fn finite(self) -> bool {
        self.x.is_finite() && self.z.is_finite()
    }
}
impl std::ops::Add for Vec2 {
    type Output = Self;
    fn add(self, r: Self) -> Self {
        Self::new(self.x + r.x, self.z + r.z)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Self;
    fn sub(self, r: Self) -> Self {
        Self::new(self.x - r.x, self.z - r.z)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, r: f32) -> Self {
        Self::new(self.x * r, self.z * r)
    }
}
impl std::ops::Div<f32> for Vec2 {
    type Output = Self;
    fn div(self, r: f32) -> Self {
        Self::new(self.x / r, self.z / r)
    }
}
impl std::ops::AddAssign for Vec2 {
    fn add_assign(&mut self, r: Self) {
        *self = *self + r;
    }
}

/// Original `wenilla-rogue` XP helper: n = current hero level - 1.
pub fn xp_to_next(level: u32) -> f32 {
    let n = level.clamp(1, MAX_HERO_LEVEL) as f32 - 1.0;
    (5.0 + 4.0 * n + 0.35 * n * n).round()
}
