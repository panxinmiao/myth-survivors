//! Terrain receiver clipping adapted from pinned benilla-world/decal.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//! Marker frame/arc/hole parameters are recovered from the original executable;
//! positions always remain on the original ADT triangle. No floating height grid.
use crate::presentation::wow_effect_pass::FxVertex;
use myth::prelude::Vec3;

#[derive(Clone, Copy, Debug)]
pub(in crate::presentation::wow_world) struct Plane {
    pub n: Vec3,
    pub d: f32,
}
impl Plane {
    pub fn distance(self, p: Vec3) -> f32 {
        self.n.dot(p) + self.d
    }
    pub fn flipped(self) -> Self {
        Self {
            n: -self.n,
            d: -self.d,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::presentation::wow_world) struct Projector {
    pub origin: Vec3,
    pub x: Vec3,
    pub z: Vec3,
    pub bounds: [f32; 4], // local x-min/max, z-min/max
    pub vertical: f32,
    pub clip: Vec<Plane>,
    /// Convex polygon to remove, not a second translucent surface over the hole.
    pub hole: Vec<Plane>,
}

#[derive(Clone, Debug, Default)]
pub(in crate::presentation::wow_world) struct Geometry {
    pub vertices: Vec<FxVertex>,
    pub indices: Vec<u32>,
}

pub(in crate::presentation::wow_world) fn clip(poly: &[Vec3], plane: Plane) -> Vec<Vec3> {
    let mut next = Vec::with_capacity(poly.len() + 1);
    for (a, b) in poly
        .iter()
        .copied()
        .zip(poly.iter().copied().cycle().skip(1))
        .take(poly.len())
    {
        let (da, db) = (plane.distance(a), plane.distance(b));
        if da >= 0. {
            next.push(a);
        }
        if (da >= 0.) != (db >= 0.) {
            next.push(a + (b - a) * (da / (da - db)));
        }
    }
    next
}

impl Projector {
    pub fn project(&self, receivers: &[[[f32; 3]; 3]], out: &mut Geometry) {
        let [xmin, xmax, zmin, zmax] = self.bounds;
        if xmax - xmin < 1e-5 || zmax - zmin < 1e-5 || self.vertical <= 0. {
            return;
        }
        let plane = |n: Vec3, d: f32| Plane {
            n,
            d: d - n.dot(self.origin),
        };
        let planes = [
            plane(self.x, -xmin),
            plane(-self.x, xmax),
            plane(self.z, -zmin),
            plane(-self.z, zmax),
            plane(Vec3::Y, self.vertical),
            plane(-Vec3::Y, self.vertical),
        ];
        for receiver in receivers {
            let mut poly: Vec<_> = receiver.iter().copied().map(Vec3::from).collect();
            for p in planes.iter().chain(&self.clip) {
                poly = clip(&poly, *p);
                if poly.len() < 3 {
                    break;
                }
            }
            if poly.len() < 3 {
                continue;
            }
            if self.hole.is_empty() {
                self.emit(&poly, out);
            } else {
                // Partition the outside of a convex hole into disjoint pieces.
                // Keeping only the remaining inside piece for the next plane
                // prevents overlapping rim/fill and triangles crossing the hole.
                for p in &self.hole {
                    self.emit(&clip(&poly, p.flipped()), out);
                    poly = clip(&poly, *p);
                    if poly.len() < 3 {
                        break;
                    }
                }
            }
        }
    }
    fn emit(&self, poly: &[Vec3], out: &mut Geometry) {
        let [xmin, xmax, zmin, zmax] = self.bounds;
        for i in 1..poly.len().saturating_sub(1) {
            let triangle = [poly[0], poly[i], poly[i + 1]];
            if (triangle[1] - triangle[0])
                .cross(triangle[2] - triangle[0])
                .length_squared()
                < 1e-12
            {
                continue;
            }
            for p in triangle {
                let relative = p - self.origin;
                let height_alpha =
                    ((self.vertical - relative.y.abs()) / (self.vertical * 0.75)).clamp(0., 1.);
                out.indices.push(out.vertices.len() as u32);
                out.vertices.push(FxVertex {
                    position: p.to_array(),
                    uv: [
                        ((relative.dot(self.x) - xmin) / (xmax - xmin)).clamp(0., 1.),
                        ((relative.dot(self.z) - zmin) / (zmax - zmin)).clamp(0., 1.),
                    ],
                    color: [1., 1., 1., height_alpha],
                });
            }
        }
    }
}

/// Source arc tessellation: 2 cm maximum sagitta, pi/8 maximum angular step.
pub(in crate::presentation::wow_world) fn arc_segments(radius: f32, span: f32) -> usize {
    let step = (2. * (1. - 0.02 / radius.max(0.04)).acos()).min(std::f32::consts::FRAC_PI_8);
    (span.abs() / step).ceil().clamp(3., 160.) as usize
}

pub(in crate::presentation::wow_world) fn ring_hole(
    center: Vec3,
    x: Vec3,
    z: Vec3,
    radius: f32,
) -> Vec<Plane> {
    if radius <= 0. {
        return Vec::new();
    }
    let n = arc_segments(radius, std::f32::consts::TAU);
    let step = std::f32::consts::TAU / n as f32;
    let offset = radius * (step * 0.5).cos();
    (0..n)
        .map(|i| {
            let angle = (i as f32 + 0.5) * step;
            let normal = -(x * angle.cos() + z * angle.sin());
            Plane {
                n: normal,
                d: offset - normal.dot(center),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn projector() -> Projector {
        Projector {
            origin: Vec3::ZERO,
            x: Vec3::X,
            z: Vec3::Z,
            bounds: [-2., 2., -2., 2.],
            vertical: 5.,
            clip: Vec::new(),
            hole: Vec::new(),
        }
    }
    fn slope() -> Vec<[[f32; 3]; 3]> {
        vec![
            [[-4., -2., -4.], [4., 2., -4.], [4., 2., 4.]],
            [[-4., -2., -4.], [4., 2., 4.], [-4., -2., 4.]],
        ]
    }
    #[test]
    fn projected_decal_preserves_slope_and_clips_original_triangle_edges() {
        let mut geometry = Geometry::default();
        projector().project(&slope(), &mut geometry);
        assert!(!geometry.vertices.is_empty());
        for v in &geometry.vertices {
            assert!((v.position[1] - v.position[0] * 0.5).abs() < 1e-5);
            assert!(v.position[0].abs() <= 2.00001 && v.position[2].abs() <= 2.00001);
            assert!(v.uv.iter().all(|v| (0. ..=1.).contains(v)));
        }
    }
    #[test]
    fn annular_projection_leaves_the_source_inscribed_hole_open() {
        let mut p = projector();
        p.hole = ring_hole(Vec3::ZERO, Vec3::X, Vec3::Z, 1.);
        let mut geometry = Geometry::default();
        p.project(&slope(), &mut geometry);
        assert!(!geometry.vertices.is_empty());
        for triangle in geometry.vertices.as_chunks::<3>().0 {
            // Every retained triangle lies outside at least one hole half-plane.
            assert!(p.hole.iter().any(|plane| {
                triangle
                    .iter()
                    .all(|v| plane.distance(Vec3::from(v.position)) <= 2e-5)
            }));
        }
    }
    #[test]
    fn receiver_outside_vertical_slab_is_not_projected() {
        let mut geometry = Geometry::default();
        projector().project(
            &[[[-4., 8., -4.], [4., 8., -4.], [0., 8., 4.]]],
            &mut geometry,
        );
        assert!(geometry.vertices.is_empty());
    }
}
