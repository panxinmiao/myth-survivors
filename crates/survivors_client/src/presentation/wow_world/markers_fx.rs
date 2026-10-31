//! Original marker masks, projected shapes and Alpha/Add layer submission.
//! See artifacts/decal-restoration for executable addresses and qualifications.
//! The core still owns collision and cast timing.
use super::decal::{arc_segments, ring_hole, Geometry, Plane, Projector};
use super::{CoreVec2, EnemyHazardSnapshot, HazardShape};
use menilla_assets::effects::{FxBatch, FxBlend};
use myth::prelude::Vec3;
use serde_json::{json, Value};
use std::f32::consts::{PI, TAU};

pub(super) fn cast_progress(h: &EnemyHazardSnapshot) -> f32 {
    if h.active || h.cast_time <= 0. {
        1.
    } else {
        (1. - h.remaining / h.cast_time).clamp(0., 1.)
    }
}

// Original 0x140110725..0x140110746. The original uses presentation
// time; Myth deliberately uses the authoritative elapsed time, which freezes
// under menus and cannot make the decal progress ahead of its collision.
fn live_opacity(active: bool, core_elapsed: f32) -> f32 {
    if active {
        0.85 + 0.15 * (core_elapsed * 3.).sin()
    } else {
        1.
    }
}

#[derive(Clone, Debug)]
struct Layer {
    role: u8,
    mask: usize,
    geometry: Geometry,
}

fn add_layer(
    layers: &mut Vec<Layer>,
    role: u8,
    mask: usize,
    projector: Projector,
    receivers: &[[[f32; 3]; 3]],
) {
    if let Some(layer) = layers.iter_mut().find(|l| l.role == role && l.mask == mask) {
        projector.project(receivers, &mut layer.geometry);
    } else {
        let mut geometry = Geometry::default();
        projector.project(receivers, &mut geometry);
        if !geometry.vertices.is_empty() {
            layers.push(Layer {
                role,
                mask,
                geometry,
            });
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    center: Vec3,
    x: Vec3,
    z: Vec3,
    vertical: f32,
}
impl Frame {
    fn new(h: &EnemyHazardSnapshot, height: f32) -> Self {
        let x = Vec3::new(h.direction.x, 0., h.direction.z)
            .try_normalize()
            .unwrap_or(Vec3::X);
        Self {
            center: Vec3::new(h.position.x, height, h.position.z),
            x,
            z: Vec3::new(-x.z, 0., x.x),
            vertical: extent(h.shape) * 0.25 + 4.,
        }
    }
    fn at(self, x: f32, z: f32) -> Vec3 {
        self.center + self.x * x + self.z * z
    }
    fn rectangle(self, bounds: [f32; 4]) -> Projector {
        Projector {
            origin: self.center,
            x: self.x,
            z: self.z,
            bounds,
            vertical: self.vertical,
            clip: Vec::new(),
            hole: Vec::new(),
        }
    }
    fn wedge(self, start: f32, end: f32) -> Vec<Plane> {
        let a = self.x * start.cos() + self.z * start.sin();
        let b = self.x * end.cos() + self.z * end.sin();
        let na = Vec3::new(-a.z, 0., a.x);
        let nb = Vec3::new(b.z, 0., -b.x);
        vec![
            Plane {
                n: na,
                d: -na.dot(self.center),
            },
            Plane {
                n: nb,
                d: -nb.dot(self.center),
            },
        ]
    }
}
fn extent(shape: HazardShape) -> f32 {
    match shape {
        HazardShape::Circle { radius } | HazardShape::Cone { radius, .. } => radius,
        HazardShape::Ring { outer, .. } => outer,
        HazardShape::Line { length, width } => length.max(width),
    }
}

#[allow(clippy::too_many_arguments)]
fn radial(
    layers: &mut Vec<Layer>,
    frame: Frame,
    receivers: &[[[f32; 3]; 3]],
    radius: f32,
    inner: f32,
    angle: f32,
    role: u8,
    mask: usize,
) {
    if radius <= 0.0001 {
        return;
    }
    let mut projector = frame.rectangle([-radius, radius, -radius, radius]);
    projector.hole = ring_hole(frame.center, frame.x, frame.z, inner);
    if angle >= TAU - 0.01 {
        add_layer(layers, role, mask, projector, receivers);
    } else {
        // Wide cones are a disjoint union of convex sectors, never their inverse.
        let count = (angle / PI).ceil().max(1.) as usize;
        for i in 0..count {
            let a = -angle * 0.5 + angle * i as f32 / count as f32;
            let b = -angle * 0.5 + angle * (i + 1) as f32 / count as f32;
            let mut part = projector.clone();
            part.clip = frame.wedge(a, b);
            add_layer(layers, role, mask, part, receivers);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn arc(
    layers: &mut Vec<Layer>,
    frame: Frame,
    receivers: &[[[f32; 3]; 3]],
    radius: f32,
    start: f32,
    end: f32,
    half_width: f32,
    role: u8,
    mask: usize,
) {
    if radius <= 0.0001 || half_width <= 0.0001 {
        return;
    }
    let n = arc_segments(radius, end - start);
    for i in 0..n {
        let a = start + (end - start) * i as f32 / n as f32;
        let b = start + (end - start) * (i + 1) as f32 / n as f32;
        let from = frame.at(radius * a.cos(), radius * a.sin());
        let to = frame.at(radius * b.cos(), radius * b.sin());
        let delta = to - from;
        let length = delta.length();
        let x = delta / length;
        // Signed UV points outward on a CCW arc; reversing the ring arc puts
        // the long mask-5 tail towards the newly filled outside annulus.
        let z = Vec3::new(x.z, 0., -x.x);
        let projector = Projector {
            origin: from,
            x,
            z,
            bounds: [-half_width, length + half_width, -half_width, half_width],
            vertical: frame.vertical,
            clip: frame.wedge(a.min(b), a.max(b)),
            hole: Vec::new(),
        };
        add_layer(layers, role, mask, projector, receivers);
    }
}

fn edge(
    layers: &mut Vec<Layer>,
    frame: Frame,
    receivers: &[[[f32; 3]; 3]],
    a: (f32, f32),
    b: (f32, f32),
    half_width: f32,
    miter: bool,
) {
    let from = frame.at(a.0, a.1);
    let to = frame.at(b.0, b.1);
    let delta = to - from;
    let length = delta.length();
    if length <= 0.0001 {
        return;
    }
    let x = delta / length;
    let z = Vec3::new(x.z, 0., -x.x);
    let start = x + if miter { z } else { Vec3::ZERO };
    let end = -x + if miter { z } else { Vec3::ZERO };
    let projector = Projector {
        origin: from,
        x,
        z,
        bounds: [-half_width, length + half_width, -half_width, half_width],
        vertical: frame.vertical,
        clip: vec![
            Plane {
                n: start,
                d: -start.dot(from),
            },
            Plane {
                n: end,
                d: -end.dot(to),
            },
        ],
        hole: Vec::new(),
    };
    add_layer(layers, 1, 4, projector, receivers);
}

fn static_layers(h: &EnemyHazardSnapshot, frame: Frame, receivers: &[[[f32; 3]; 3]]) -> Vec<Layer> {
    let mut layers = Vec::new();
    match h.shape {
        HazardShape::Circle { radius } => {
            radial(&mut layers, frame, receivers, radius, 0., TAU, 0, 0);
            arc(
                &mut layers,
                frame,
                receivers,
                radius,
                0.,
                TAU,
                (radius * 0.3).min(0.9),
                1,
                4,
            );
        }
        HazardShape::Ring { inner, outer } => {
            radial(&mut layers, frame, receivers, outer, inner, TAU, 0, 0);
            let width = ((outer - inner) * 0.3).min(0.9);
            arc(&mut layers, frame, receivers, outer, 0., TAU, width, 1, 4);
            arc(&mut layers, frame, receivers, inner, 0., TAU, width, 1, 4);
        }
        HazardShape::Cone { radius, angle } => {
            radial(&mut layers, frame, receivers, radius, 0., angle, 0, 0);
            let width = (radius * 0.3).min(0.9);
            arc(
                &mut layers,
                frame,
                receivers,
                radius,
                -angle * 0.5,
                angle * 0.5,
                width,
                1,
                4,
            );
            if angle < TAU - 0.01 {
                let a = (radius * (angle * 0.5).cos(), radius * (angle * 0.5).sin());
                edge(
                    &mut layers,
                    frame,
                    receivers,
                    (0., 0.),
                    (a.0, -a.1),
                    width,
                    false,
                );
                edge(&mut layers, frame, receivers, a, (0., 0.), width, false);
            }
        }
        HazardShape::Line { length, width } => {
            add_layer(
                &mut layers,
                0,
                2,
                frame.rectangle([0., length, -width * 0.5, width * 0.5]),
                receivers,
            );
            let w = width * 0.5;
            let feather = (width * 0.3).min(0.9);
            for (a, b) in [
                ((0., -w), (length, -w)),
                ((length, -w), (length, w)),
                ((length, w), (0., w)),
                ((0., w), (0., -w)),
            ] {
                edge(&mut layers, frame, receivers, a, b, feather, true);
            }
        }
    }
    layers
}
fn moving_layers(h: &EnemyHazardSnapshot, frame: Frame, receivers: &[[[f32; 3]; 3]]) -> Vec<Layer> {
    let mut layers = Vec::new();
    let p = cast_progress(h);
    if p < 0.01 {
        return layers;
    }
    let growing = !h.active && p < 0.995;
    match h.shape {
        HazardShape::Circle { radius } => {
            radial(&mut layers, frame, receivers, radius * p, 0., TAU, 2, 1);
            if growing {
                arc(
                    &mut layers,
                    frame,
                    receivers,
                    radius * p,
                    0.,
                    TAU,
                    (radius * 0.3).min(1.2),
                    3,
                    5,
                );
            }
        }
        HazardShape::Cone { radius, angle } => {
            radial(&mut layers, frame, receivers, radius * p, 0., angle, 2, 1);
            if growing {
                arc(
                    &mut layers,
                    frame,
                    receivers,
                    radius * p,
                    -angle * 0.5,
                    angle * 0.5,
                    (radius * 0.3).min(1.2),
                    3,
                    5,
                );
            }
        }
        HazardShape::Ring { inner, outer } => {
            let shrinking_hole = outer - (outer - inner) * p;
            radial(
                &mut layers,
                frame,
                receivers,
                outer,
                shrinking_hole,
                TAU,
                2,
                1,
            );
            if growing {
                arc(
                    &mut layers,
                    frame,
                    receivers,
                    shrinking_hole,
                    TAU,
                    0.,
                    ((outer - inner) * 0.3).min(1.2),
                    3,
                    5,
                );
            }
        }
        HazardShape::Line { length, width } => {
            let end = length * p;
            add_layer(
                &mut layers,
                2,
                3,
                frame.rectangle([0., end, -width * 0.5, width * 0.5]),
                receivers,
            );
            if growing {
                add_layer(
                    &mut layers,
                    3,
                    6,
                    frame.rectangle([(end - 1.8).max(0.), end, -width * 0.5, width * 0.5]),
                    receivers,
                );
            }
        }
    }
    layers
}
fn same_footprint(a: &EnemyHazardSnapshot, b: &EnemyHazardSnapshot) -> bool {
    a.position == b.position && a.direction == b.direction && a.shape == b.shape
}

pub(super) struct HazardDecal {
    pub sample: EnemyHazardSnapshot,
    frame: Frame,
    receivers: Vec<[[f32; 3]; 3]>,
    fixed: Vec<Layer>,
    moving: Vec<Layer>,
    pub receiver_queries: u64,
    pub static_rebuilds: u64,
    pub dynamic_rebuilds: u64,
}
impl HazardDecal {
    pub fn new(
        h: &EnemyHazardSnapshot,
        ground: &impl Fn(CoreVec2) -> f32,
        receivers: &impl Fn(CoreVec2, CoreVec2) -> Vec<[[f32; 3]; 3]>,
    ) -> Self {
        let frame = Frame::new(h, ground(h.position));
        // A rotated line's far corner is farther than either side length.
        // Include the source feather band in the cached receiver query too.
        let r = match h.shape {
            HazardShape::Line { length, width } => length.hypot(width * 0.5),
            _ => extent(h.shape),
        } + 1.8;
        let triangles = receivers(
            CoreVec2::new(h.position.x - r, h.position.z - r),
            CoreVec2::new(h.position.x + r, h.position.z + r),
        );
        Self {
            sample: h.clone(),
            frame,
            fixed: static_layers(h, frame, &triangles),
            moving: moving_layers(h, frame, &triangles),
            receivers: triangles,
            receiver_queries: 1,
            static_rebuilds: 1,
            dynamic_rebuilds: 1,
        }
    }
    pub fn sync(
        &mut self,
        h: &EnemyHazardSnapshot,
        ground: &impl Fn(CoreVec2) -> f32,
        receivers: &impl Fn(CoreVec2, CoreVec2) -> Vec<[[f32; 3]; 3]>,
    ) {
        if !same_footprint(&self.sample, h) {
            let counts = (
                self.receiver_queries,
                self.static_rebuilds,
                self.dynamic_rebuilds,
            );
            *self = Self::new(h, ground, receivers);
            self.receiver_queries += counts.0;
            self.static_rebuilds += counts.1;
            self.dynamic_rebuilds += counts.2;
        } else if cast_progress(&self.sample) != cast_progress(h) || self.sample.active != h.active
        {
            self.moving = moving_layers(h, self.frame, &self.receivers);
            self.dynamic_rebuilds += 1;
        }
        self.sample = h.clone();
    }
    pub fn batches(&self, texture_base: usize, core_elapsed: f32) -> Vec<FxBatch> {
        let h = &self.sample;
        let mut result = Vec::new();
        let color = if h.safe {
            [0.15, 0.8, 1.0]
        } else if h.active {
            [1., 0.28, 0.08]
        } else {
            [1., 0.5, 0.12]
        };
        let t = ((cast_progress(h) - 0.7) / 0.3).clamp(0., 1.);
        let urgency = if h.active { 0. } else { t * t * (3. - 2. * t) };
        // Original order: footprint, dynamic layers, fixed outlines. Each
        // outline submits Alpha followed by Add. No substitute HDR bloom.
        for layer in self
            .fixed
            .iter()
            .filter(|l| l.role == 0)
            .chain(&self.moving)
            .chain(self.fixed.iter().filter(|l| l.role != 0))
        {
            let (white, alpha, add) = match layer.role {
                0 => (0., 1., 0.),
                1 => (0.2, 1., 0.3 + 0.5 * urgency),
                2 => (0.25, 0.24, 0.),
                3 => (0.4, 0.9, 0.35),
                _ => unreachable!(),
            };
            for (blend, weight) in [(FxBlend::Alpha, alpha), (FxBlend::Add, add)] {
                if weight <= 0. {
                    continue;
                }
                let mut vertices = layer.geometry.vertices.clone();
                for vertex in &mut vertices {
                    for (component, source) in vertex.color[..3].iter_mut().zip(color) {
                        *component = source + (1. - source) * white;
                    }
                    vertex.color[3] *= weight * live_opacity(h.active, core_elapsed);
                }
                result.push(FxBatch {
                    texture: texture_base + layer.mask,
                    blend,
                    vertices,
                    indices: layer.geometry.indices.clone(),
                    depth_write: false,
                    depth_test: true,
                    two_sided: true,
                    wrap_u: false,
                    wrap_v: false,
                    depth_bias: 32768,
                    lighting: None,
                    owner_sort_key: None,
                });
            }
        }
        result
    }
    pub fn stats(&self) -> Value {
        let mut height = [f32::INFINITY, f32::NEG_INFINITY];
        let mut triangles = 0;
        for layer in self.fixed.iter().chain(&self.moving) {
            triangles += layer.geometry.indices.len() / 3;
            for v in &layer.geometry.vertices {
                height[0] = height[0].min(v.position[1]);
                height[1] = height[1].max(v.position[1]);
            }
        }
        json!({"id":self.sample.id,"progress":cast_progress(&self.sample),"remaining":self.sample.remaining,"active":self.sample.active,"receiver_triangles":self.receivers.len(),"triangles":triangles,"height_min_max":height.iter().all(|v|v.is_finite()).then_some(height),"receiver_queries":self.receiver_queries,"static_rebuilds":self.static_rebuilds,"dynamic_rebuilds":self.dynamic_rebuilds,"layers":self.fixed.iter().chain(&self.moving).map(|l|json!({"role":l.role,"mask":l.mask,"triangles":l.geometry.indices.len()/3})).collect::<Vec<_>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn hazard(shape: HazardShape) -> EnemyHazardSnapshot {
        EnemyHazardSnapshot {
            id: 1,
            owner: 0,
            boss_id: None,
            spell_id: 0,
            position: CoreVec2::new(0., 0.),
            direction: CoreVec2::new(1., 0.),
            shape,
            remaining: 1.,
            active_remaining: 0.,
            cast_time: 2.,
            active: false,
            damage: 0.,
            safe: false,
        }
    }
    fn terrain(_: CoreVec2, _: CoreVec2) -> Vec<[[f32; 3]; 3]> {
        vec![
            [[-30., -3., -30.], [30., 3., -30.], [30., 3., 30.]],
            [[-30., -3., -30.], [30., 3., 30.], [-30., -3., 30.]],
        ]
    }
    #[test]
    fn rotated_wide_line_queries_terrain_under_the_outer_feather_corner() {
        let mut h = hazard(HazardShape::Line {
            length: 7.,
            width: 7.,
        });
        let angle = -29_f32.to_radians();
        h.direction = CoreVec2::new(angle.cos(), angle.sin());
        let frame = Frame::new(&h, 0.);
        let corner = frame.at(7.76, 4.26);
        // All three receiver vertices are beyond the former max(L,W)+1.8
        // query, yet inside the source's 0.9-unit feather at this corner.
        let triangle = [
            (corner + Vec3::new(-0.01, 0., -0.01)).to_array(),
            (corner + Vec3::new(0.01, 0., -0.01)).to_array(),
            (corner + Vec3::new(0., 0., 0.01)).to_array(),
        ];
        assert!(triangle.iter().all(|p| p[0] > 8.8));
        let receivers = |min: CoreVec2, max: CoreVec2| {
            if triangle
                .iter()
                .all(|p| p[0] < min.x || p[0] > max.x || p[2] < min.z || p[2] > max.z)
            {
                Vec::new()
            } else {
                vec![triangle]
            }
        };
        let decal = HazardDecal::new(&h, &|_| 0., &receivers);
        assert_eq!(decal.receivers.len(), 1);
        assert!(decal
            .fixed
            .iter()
            .any(|l| l.role == 1 && !l.geometry.vertices.is_empty()));
        assert_eq!(decal.receiver_queries, 1);
    }
    #[test]
    fn live_alpha_uses_recovered_pulse_and_freezes_at_identical_core_time() {
        assert_eq!(live_opacity(false, 123.), 1.);
        assert!((live_opacity(true, 0.) - 0.85).abs() < 1e-6);
        assert!((live_opacity(true, std::f32::consts::FRAC_PI_2 / 3.) - 1.).abs() < 1e-6);
        let h = hazard(HazardShape::Circle { radius: 4. });
        let mut active = h.clone();
        active.active = true;
        let decal = HazardDecal::new(&active, &|_| 0., &terrain);
        let alpha = |time| {
            decal
                .batches(0, time)
                .iter()
                .flat_map(|b| b.vertices.iter().map(|v| v.color[3]))
                .collect::<Vec<_>>()
        };
        assert_eq!(alpha(12.), alpha(12.));
        assert_ne!(alpha(12.), alpha(12.5));
        assert_eq!(decal.dynamic_rebuilds, 1);
    }
    #[test]
    fn cast_rebuilds_progress_without_requerying_static_terrain_and_pause_reuses_it() {
        let calls = Cell::new(0);
        let query = |a, b| {
            calls.set(calls.get() + 1);
            terrain(a, b)
        };
        let mut h = hazard(HazardShape::Circle { radius: 5. });
        let mut decal = HazardDecal::new(&h, &|_| 0., &query);
        decal.sync(&h, &|_| 0., &query);
        assert_eq!(decal.dynamic_rebuilds, 1);
        h.remaining = 0.5;
        decal.sync(&h, &|_| 0., &query);
        assert_eq!(calls.get(), 1);
        assert_eq!(decal.static_rebuilds, 1);
        assert_eq!(decal.dynamic_rebuilds, 2);
        h.position.x = 2.;
        decal.sync(&h, &|_| 0., &query);
        assert_eq!(calls.get(), 2);
    }
    #[test]
    fn source_ring_progress_moves_from_outer_edge_towards_inner_hole() {
        let h = hazard(HazardShape::Ring {
            inner: 2.,
            outer: 6.,
        });
        let decal = HazardDecal::new(&h, &|_| 0., &terrain);
        let fill = decal.moving.iter().find(|l| l.role == 2).unwrap();
        for v in &fill.geometry.vertices {
            let r = v.position[0].hypot(v.position[2]);
            assert!(r >= 3.979, "ring progress crossed shrinking hole: {r}");
        }
        assert!(decal.moving.iter().any(|l| l.mask == 5));
    }
    #[test]
    fn four_shapes_submit_source_masks_alpha_add_and_coplanar_vertices() {
        for shape in [
            HazardShape::Circle { radius: 4. },
            HazardShape::Ring {
                inner: 2.,
                outer: 5.,
            },
            HazardShape::Cone {
                radius: 5.,
                angle: PI * 1.5,
            },
            HazardShape::Line {
                length: 7.,
                width: 2.,
            },
        ] {
            let decal = HazardDecal::new(&hazard(shape), &|_| 0., &terrain);
            let batches = decal.batches(10, 12.);
            assert!(batches.iter().any(|b| b.blend == FxBlend::Add));
            assert!(batches.iter().any(|b| b.blend == FxBlend::Alpha));
            for b in batches {
                assert!((10..18).contains(&b.texture));
                assert_eq!(b.depth_bias, 32768);
                for v in b.vertices {
                    assert!((v.position[1] - v.position[0] * 0.1).abs() < 1e-5);
                }
            }
        }
    }
}
