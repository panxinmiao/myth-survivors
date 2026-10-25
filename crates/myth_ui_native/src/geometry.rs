use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self::new(0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0);

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}
impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, scale: f32) -> Self {
        Self::new(self.x * scale, self.y * scale)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    pub const fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn from_min_size(min: Vec2, size: Vec2) -> Self {
        Self::new(min, min + Vec2::new(size.x.max(0.0), size.y.max(0.0)))
    }

    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        Self::from_min_size(center - size * 0.5, size)
    }

    pub fn size(self) -> Vec2 {
        Vec2::new(self.width(), self.height())
    }

    pub fn width(self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn contains(self, position: Vec2) -> bool {
        position.is_finite()
            && self.width() > 0.0
            && self.height() > 0.0
            && position.x >= self.min.x
            && position.y >= self.min.y
            && position.x <= self.max.x
            && position.y <= self.max.y
    }

    pub fn intersect(self, other: Self) -> Self {
        let min = Vec2::new(self.min.x.max(other.min.x), self.min.y.max(other.min.y));
        Self::new(
            min,
            Vec2::new(
                self.max.x.min(other.max.x).max(min.x),
                self.max.y.min(other.max.y).max(min.y),
            ),
        )
    }

    pub fn translated(self, translation: Vec2) -> Self {
        Self::new(self.min + translation, self.max + translation)
    }

    pub fn corners(self) -> [Vec2; 4] {
        [
            self.min,
            Vec2::new(self.max.x, self.min.y),
            self.max,
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

/// A 2D affine transform, represented by two columns and a translation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine2 {
    pub x_axis: Vec2,
    pub y_axis: Vec2,
    pub translation: Vec2,
}

impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2 {
    pub const IDENTITY: Self = Self {
        x_axis: Vec2::new(1.0, 0.0),
        y_axis: Vec2::new(0.0, 1.0),
        translation: Vec2::ZERO,
    };

    pub fn from_scale_rotation_translation(scale: Vec2, rotation: f32, translation: Vec2) -> Self {
        let (sin, cos) = rotation.sin_cos();
        Self {
            x_axis: Vec2::new(cos * scale.x, sin * scale.x),
            y_axis: Vec2::new(-sin * scale.y, cos * scale.y),
            translation,
        }
    }

    pub fn transform_vector(self, value: Vec2) -> Vec2 {
        self.x_axis * value.x + self.y_axis * value.y
    }

    pub fn transform_point(self, value: Vec2) -> Vec2 {
        self.transform_vector(value) + self.translation
    }

    /// `self` is the parent: apply `child` first, then `self`.
    pub fn then_child(self, child: Self) -> Self {
        Self {
            x_axis: self.transform_vector(child.x_axis),
            y_axis: self.transform_vector(child.y_axis),
            translation: self.transform_point(child.translation),
        }
    }

    pub fn inverse(self) -> Option<Self> {
        let determinant = self.x_axis.x * self.y_axis.y - self.x_axis.y * self.y_axis.x;
        if !determinant.is_finite() || determinant.abs() < 1e-8 {
            return None;
        }
        let mut inverse = Self {
            x_axis: Vec2::new(self.y_axis.y, -self.x_axis.y) * (1.0 / determinant),
            y_axis: Vec2::new(-self.y_axis.x, self.x_axis.x) * (1.0 / determinant),
            translation: Vec2::ZERO,
        };
        inverse.translation = inverse.transform_vector(self.translation) * -1.0;
        Some(inverse)
    }

    pub fn transform_rect(self, rect: Rect) -> Rect {
        let corners = rect.corners().map(|point| self.transform_point(point));
        let mut min = corners[0];
        let mut max = corners[0];
        for point in &corners[1..] {
            min.x = min.x.min(point.x);
            min.y = min.y.min(point.y);
            max.x = max.x.max(point.x);
            max.y = max.y.max(point.y);
        }
        Rect::new(min, max)
    }
}
