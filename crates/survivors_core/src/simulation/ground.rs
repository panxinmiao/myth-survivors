//! Exact, asset-free floor queries over immutable level triangles.
use std::collections::BTreeMap;

use crate::Vec2;

const CELL: f32 = 4.0;

pub(crate) struct GroundSurface {
    bins: BTreeMap<(i32, i32), Vec<usize>>,
    pub(crate) fingerprint: u64,
}

impl GroundSurface {
    pub(crate) fn new(triangles: &[[[f32; 3]; 3]], half_size: f32) -> Self {
        let mut result = Self {
            bins: BTreeMap::new(),
            fingerprint: 0xcbf2_9ce4_8422_2325,
        };
        for (index, triangle) in triangles.iter().enumerate() {
            for value in triangle.iter().flatten() {
                for byte in value.to_bits().to_le_bytes() {
                    result.fingerprint ^= u64::from(byte);
                    result.fingerprint = result.fingerprint.wrapping_mul(0x100_0000_01b3);
                }
            }
            let min_x = triangle.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let max_x = triangle
                .iter()
                .map(|p| p[0])
                .fold(f32::NEG_INFINITY, f32::max);
            let min_z = triangle.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
            let max_z = triangle
                .iter()
                .map(|p| p[2])
                .fold(f32::NEG_INFINITY, f32::max);
            if min_x > half_size || max_x < -half_size || min_z > half_size || max_z < -half_size {
                continue;
            }
            for z in bin(min_z.max(-half_size))..=bin(max_z.min(half_size)) {
                for x in bin(min_x.max(-half_size))..=bin(max_x.min(half_size)) {
                    result.bins.entry((x, z)).or_default().push(index);
                }
            }
        }
        result
    }

    /// Highest support below a feet-space ceiling, independent of triangle
    /// insertion order when a platform overlaps the lower terrain.
    pub(crate) fn sample_below(
        &self,
        triangles: &[[[f32; 3]; 3]],
        p: Vec2,
        ceiling: f32,
    ) -> Option<f32> {
        if triangles.is_empty() {
            return (ceiling >= 0.0).then_some(0.0);
        }
        self.bins
            .get(&(bin(p.x), bin(p.z)))?
            .iter()
            .filter_map(|&index| triangle_height(&triangles[index], p))
            .filter(|&y| y <= ceiling)
            .max_by(f32::total_cmp)
    }
}

fn triangle_height(t: &[[f32; 3]; 3], p: Vec2) -> Option<f32> {
    let d = denominator(t);
    let a = ((t[1][2] - t[2][2]) * (p.x - t[2][0]) + (t[2][0] - t[1][0]) * (p.z - t[2][2])) / d;
    let b = ((t[2][2] - t[0][2]) * (p.x - t[2][0]) + (t[0][0] - t[2][0]) * (p.z - t[2][2])) / d;
    let c = 1.0 - a - b;
    (a >= -1e-5 && b >= -1e-5 && c >= -1e-5).then_some(a * t[0][1] + b * t[1][1] + c * t[2][1])
}

pub(crate) fn valid(t: &[[f32; 3]; 3]) -> bool {
    t.iter()
        .flatten()
        .all(|v| v.is_finite() && v.abs() <= 10_000.0)
        && denominator(t).abs() > 1e-9
}

fn denominator(p: &[[f32; 3]; 3]) -> f32 {
    (p[1][2] - p[2][2]) * (p[0][0] - p[2][0]) + (p[2][0] - p[1][0]) * (p[0][2] - p[2][2])
}
fn bin(v: f32) -> i32 {
    (v / CELL).floor() as i32
}
