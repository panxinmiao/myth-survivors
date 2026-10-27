//! Original WMO minimap containment, portal window and per-group tile grid.
//! Adapted from benilla 7a403d05 minimap/interior.rs and minimap_grid.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
use anyhow::{ensure, Context, Result};
use myth::prelude::{Quat, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeSet;

struct Portal {
    group: usize,
    vertices: Vec<[f32; 3]>,
}
struct Room {
    source: String,
    instance: u32,
    index: usize,
    flags: u32,
    position: Vec3,
    rotation: Quat,
    min: [f32; 3],
    max: [f32; 3],
    floors: Vec<[[f32; 3]; 3]>,
    portals: Vec<Portal>,
}
impl Room {
    fn local(&self, p: [f32; 3]) -> Vec3 {
        self.position + self.rotation * Vec3::new(-p[1], p[2], -p[0])
    }
    fn model(&self, p: Vec3) -> [f32; 3] {
        let p = self.rotation.inverse() * (p - self.position);
        [-p.z, -p.x, p.y]
    }
    fn same_instance(&self, other: &Self) -> bool {
        self.instance == other.instance && self.source == other.source
    }
}
#[derive(Default)]
pub(in crate::presentation::wow_ui) struct Interior {
    origin: [f32; 3],
    rooms: Vec<Room>,
    seed: Option<usize>,
    window: Option<Window>,
}
struct Window {
    seed: usize,
    radius: f32,
    min: [f32; 3],
    max: [f32; 3],
    groups: Vec<usize>,
}
pub(in crate::presentation::wow_ui) struct Tile {
    pub key: String,
    pub corners: [[f32; 2]; 4],
}
pub(in crate::presentation::wow_ui) fn group_axis_grid(extent: f32) -> (u32, f32) {
    let pixels = ((extent / 0.5).max(1.).ceil() as u32)
        .next_power_of_two()
        .clamp(32, 256);
    ((extent / 128.).ceil().max(1.) as u32, pixels as f32 * 0.5)
}
fn stem(path: &str) -> Option<String> {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    Some(
        path.strip_prefix("world\\")?
            .strip_suffix(".wmo")?
            .to_owned(),
    )
}
fn window(p: [f32; 3], radius: f32) -> ([f32; 3], [f32; 3]) {
    let reciprocal = 1. / f64::from(radius);
    let snap = |value: f32, reciprocal: f64| {
        ((f64::from((f64::from(value) * reciprocal) as f32) - 0.5).round_ties_even()
            * f64::from(radius)) as f32
    };
    let (x, y) = (
        snap(p[0], f64::from(reciprocal as f32)),
        snap(p[1], reciprocal),
    );
    ([x, y, p[2] - radius * 0.5], [x + radius, y + radius, p[2]])
}
impl Interior {
    pub(in crate::presentation::wow_ui) fn inside(&self) -> bool {
        self.seed.is_some()
    }
    pub(in crate::presentation::wow_ui) fn parse(region: &Value) -> Result<Self> {
        let origin = serde_json::from_value(region["center_wow"].clone())?;
        let mut rooms = Vec::new();
        if region["loaded"].as_bool() != Some(false) {
            for room in region["wmo_rooms"].as_array().into_iter().flatten() {
                ensure!(
                    room["coordinate_space"] == "region_local",
                    "minimap WMO coordinate space"
                );
                let source = room["source"]
                    .as_str()
                    .context("minimap WMO source missing")?
                    .to_owned();
                ensure!(
                    stem(&source).is_some(),
                    "minimap WMO path has no source stem"
                );
                let position: [f32; 3] = serde_json::from_value(room["position"].clone())?;
                let rotation: [f32; 4] = serde_json::from_value(room["rotation"].clone())?;
                let min: [f32; 3] = serde_json::from_value(room["model_bounds"]["min"].clone())?;
                let max: [f32; 3] = serde_json::from_value(room["model_bounds"]["max"].clone())?;
                ensure!(
                    min.iter()
                        .chain(&max)
                        .chain(&position)
                        .chain(&rotation)
                        .all(|x| x.is_finite()),
                    "non-finite minimap WMO transform"
                );
                let integer = |key: &str| {
                    room[key]
                        .as_u64()
                        .with_context(|| format!("minimap WMO {key} missing"))
                };
                let mut portals = Vec::new();
                for portal in room["portal_connections"]
                    .as_array()
                    .context("minimap WMO portals missing")?
                {
                    portals.push(Portal {
                        group: portal["group"]
                            .as_u64()
                            .context("minimap portal group missing")?
                            as usize,
                        vertices: serde_json::from_value(portal["vertices"].clone())?,
                    });
                }
                rooms.push(Room {
                    source,
                    instance: integer("unique_id")? as u32,
                    index: integer("group_index")? as usize,
                    flags: integer("flags")? as u32,
                    position: Vec3::from_array(position),
                    rotation: Quat::from_array(rotation),
                    min,
                    max,
                    floors: serde_json::from_value(room["floor_triangles"].clone())?,
                    portals,
                });
            }
        }
        Ok(Self {
            origin,
            rooms,
            seed: None,
            window: None,
        })
    }
    /// Exact floor race, not an AABB or a region-name heuristic. The currently
    /// accepted ground height prevents grass above a buried room claiming it.
    pub(in crate::presentation::wow_ui) fn update(&mut self, feet: Vec3, ground: f32) -> bool {
        let eye = feet.y + 1.7;
        self.seed = self
            .rooms
            .iter()
            .enumerate()
            .filter_map(|(index, room)| {
                let height = room
                    .floors
                    .iter()
                    .filter_map(|triangle| floor(*triangle, feet))
                    .filter(|z| *z <= eye && *z >= eye - 1000.)
                    .max_by(f32::total_cmp)?;
                Some((index, height))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .and_then(|(index, height)| {
                (self.rooms[index].flags & 8 == 0 && ground <= height + 0.001).then_some(index)
            });
        if self.seed.is_none() {
            self.window = None;
        }
        self.seed.is_some()
    }
    pub(in crate::presentation::wow_ui) fn evidence(&self) -> Value {
        json!({"room_count":self.rooms.len(),"inside":self.seed.is_some(),"seed":self.seed.map(|i|
            json!({"wmo":self.rooms[i].source,"instance":self.rooms[i].instance,"group":self.rooms[i].index})),
            "drawable_groups":self.window.as_ref().map(|w|w.groups.iter().map(|i|self.rooms[*i].index).collect::<Vec<_>>()),
            "claim":"nearest actual physical floor + exterior/accepted ground race"})
    }
    pub(in crate::presentation::wow_ui) fn tiles(&mut self, feet: Vec3, radius: f32) -> Vec<Tile> {
        let Some(seed) = self.seed else {
            return Vec::new();
        };
        let p = [
            self.origin[0] - feet.z,
            self.origin[1] - feet.x,
            self.origin[2] + feet.y,
        ];
        let holds = self.window.as_ref().is_some_and(|w| {
            w.seed == seed
                && w.radius == radius
                && p[0] > w.min[0]
                && p[0] < w.max[0]
                && p[1] > w.min[1]
                && p[1] < w.max[1]
        });
        if !holds {
            let (min, max) = window(p, radius);
            let mut low = [f32::INFINITY; 3];
            let mut high = [f32::NEG_INFINITY; 3];
            for x in [min[0] - radius, max[0] + radius] {
                for y in [min[1] - radius, max[1] + radius] {
                    for z in [min[2] - radius, max[2] + radius] {
                        let model = self.rooms[seed].model(Vec3::new(
                            self.origin[1] - y,
                            z - self.origin[2],
                            self.origin[0] - x,
                        ));
                        for axis in 0..3 {
                            low[axis] = low[axis].min(model[axis]);
                            high[axis] = high[axis].max(model[axis]);
                        }
                    }
                }
            }
            high[2] = self.rooms[seed].max[2];
            let groups = self.flood(seed, low, high);
            self.window = Some(Window {
                seed,
                radius,
                min,
                max,
                groups,
            });
        }
        let mut order = self.window.as_ref().unwrap().groups.clone();
        let player_z = self.rooms[seed].model(feet)[2];
        let key = |i: usize| {
            if i == seed {
                f32::MAX
            } else {
                (self.rooms[i].min[2] + self.rooms[i].max[2]) * 0.5 - player_z
            }
        };
        order.sort_by(|a, b| key(*a).total_cmp(&key(*b)));
        let mut tiles = Vec::new();
        let pixel_scale = 128. / (1.5 * radius);
        for index in order {
            let room = &self.rooms[index];
            let (nx, sx) = group_axis_grid(room.max[0] - room.min[0]);
            let (ny, sy) = group_axis_grid(room.max[1] - room.min[1]);
            let stem = stem(&room.source).unwrap();
            let stretch = |span: f32| span / (span - 0.5);
            for x in 0..nx {
                for y in 0..ny {
                    let x0 = room.min[0] + x as f32 * sx - if x == 0 { 1. } else { 0. };
                    let x1 = room.min[0] + (x + 1) as f32 * sx + if x + 1 == nx { 1. } else { 0. };
                    let y0 = room.min[1] + y as f32 * sy - if y == 0 { 1. } else { 0. };
                    let y1 = room.min[1] + (y + 1) as f32 * sy + if y + 1 == ny { 1. } else { 0. };
                    let center = [
                        (x0 + x1) * 0.5,
                        (y0 + y1) * 0.5,
                        (room.min[2] + room.max[2]) * 0.5,
                    ];
                    let half_x = (x1 - x0) * 0.5 * stretch(sx);
                    let half_y = (y1 - y0) * 0.5 * stretch(sy);
                    // The source quad's U axis is model +X; V runs along -Y.
                    let corners = [
                        [-half_x, half_y],
                        [half_x, half_y],
                        [half_x, -half_y],
                        [-half_x, -half_y],
                    ]
                    .map(|d| {
                        let p = room.local([center[0] + d[0], center[1] + d[1], center[2]]);
                        [
                            128. + (p.x - feet.x) * pixel_scale,
                            128. + (p.z - feet.z) * pixel_scale,
                        ]
                    });
                    if corners.iter().all(|p| p[0] < 0.)
                        || corners.iter().all(|p| p[0] > 256.)
                        || corners.iter().all(|p| p[1] < 0.)
                        || corners.iter().all(|p| p[1] > 256.)
                    {
                        continue;
                    }
                    tiles.push(Tile {
                        key: format!("{stem}_{:03}_{x:02}_{y:02}.blp", room.index),
                        corners,
                    });
                }
            }
        }
        tiles
    }
    fn flood(&self, seed: usize, lo: [f32; 3], hi: [f32; 3]) -> Vec<usize> {
        let mut visited = BTreeSet::new();
        let mut stack = vec![seed];
        let mut draw = Vec::new();
        while let Some(index) = stack.pop() {
            if !visited.insert(index) {
                continue;
            }
            let room = &self.rooms[index];
            if room.flags & 8 != 0
                || room.min[0] > hi[0]
                || room.max[0] < lo[0]
                || room.min[1] > hi[1]
                || room.max[1] < lo[1]
            {
                continue;
            }
            if room.flags & 0x88 == 0 {
                draw.push(index);
            }
            for portal in &room.portals {
                let mut outside = 0xffu8;
                for p in &portal.vertices {
                    let mut code = 0;
                    for axis in 0..3 {
                        if p[axis] < lo[axis] {
                            code |= 1 << (axis * 2);
                        }
                        if p[axis] > hi[axis] {
                            code |= 1 << (axis * 2 + 1);
                        }
                    }
                    outside &= code;
                }
                if outside != 0 {
                    continue;
                }
                if let Some(next) = self
                    .rooms
                    .iter()
                    .position(|other| room.same_instance(other) && other.index == portal.group)
                {
                    stack.push(next);
                }
            }
        }
        draw
    }
}
fn floor([a, b, c]: [[f32; 3]; 3], p: Vec3) -> Option<f32> {
    let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
    if det.abs() < 1e-7 {
        return None;
    }
    let u = ((b[2] - c[2]) * (p.x - c[0]) + (c[0] - b[0]) * (p.z - c[2])) / det;
    let v = ((c[2] - a[2]) * (p.x - c[0]) + (a[0] - c[0]) * (p.z - c[2])) / det;
    let w = 1. - u - v;
    (u >= -1e-5 && v >= -1e-5 && w >= -1e-5).then_some(u * a[1] + v * b[1] + w * c[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn room(index: u32, z: f32, flags: u32) -> Value {
        json!({"source":"World/WMO/Test/Stacked.wmo","unique_id":7,"group_index":index,"flags":flags,
            "coordinate_space":"region_local","position":[0.,0.,0.],"rotation":[0.,0.,0.,1.],
            "model_bounds":{"min":[-10.,-10.,z],"max":[10.,10.,z+5.]},
            "floor_triangles":[[[-8.,z,-8.],[8.,z,-8.],[8.,z,8.]],[[-8.,z,-8.],[8.,z,8.],[-8.,z,8.]]],
            "portal_connections":[]})
    }
    fn region(rooms: Vec<Value>) -> Interior {
        Interior::parse(&json!({"center_wow":[0.,0.,0.],"wmo_rooms":rooms})).unwrap()
    }
    #[test]
    fn exact_floor_race_rejects_box_holes_grass_and_exterior_roofs() {
        let mut map = region(vec![room(0, 0., 0), room(1, 20., 0)]);
        assert!(map.update(Vec3::new(2., 0., 2.), 0.));
        assert_eq!(map.seed, Some(0));
        assert!(map.update(Vec3::new(2., 20., 2.), 20.));
        assert_eq!(map.seed, Some(1));
        assert!(
            !map.update(Vec3::new(9., 0., 9.), 0.),
            "group box alone must not fill a physical hole"
        );
        assert!(
            !map.update(Vec3::new(2., 3., 2.), 3.),
            "outdoor ground above a buried group wins"
        );
        let mut roof = region(vec![room(0, 0., 0), room(2, 20., 8)]);
        assert!(!roof.update(Vec3::new(2., 20., 2.), 20.));
    }
    #[test]
    fn portal_ceiling_gates_storeys_and_current_group_draws_last() {
        let mut lower = room(0, 0., 0);
        let mut upper = room(1, 20., 0);
        let portal =
            json!({"group":1,"vertices":[[-2.,0.,12.],[2.,0.,12.],[2.,0.,15.],[-2.,0.,15.]]});
        lower["portal_connections"] = json!([portal.clone()]);
        let mut reverse = portal;
        reverse["group"] = json!(0);
        upper["portal_connections"] = json!([reverse]);
        let mut map = region(vec![lower, upper]);
        let position = Vec3::new(-2., 0., -2.);
        assert!(map.update(position, 0.));
        let lower = map.tiles(position, 60.);
        assert!(!lower.is_empty());
        assert!(
            lower.iter().all(|t| t.key.contains("_000_")),
            "portal above seed ceiling must not reveal upstairs"
        );
        let upstairs = Vec3::new(-2., 20., -2.);
        assert!(map.update(upstairs, 20.));
        let upper = map.tiles(upstairs, 60.);
        assert!(upper.last().unwrap().key.contains("_001_"));
        let stored_z = map.window.as_ref().unwrap().min[2];
        let climbing = Vec3::new(-2., 23., -2.);
        assert!(map.update(climbing, 20.));
        map.tiles(climbing, 60.);
        assert_eq!(
            map.window.as_ref().unwrap().min[2],
            stored_z,
            "source holds Z until the group/cell/zoom changes"
        );
        map.tiles(climbing, 40.);
        assert_ne!(map.window.as_ref().unwrap().min[2], stored_z);
    }
    #[test]
    fn original_grid_stem_and_placement_are_not_adt_or_unrotated_coordinates() {
        assert_eq!(group_axis_grid(20.6), (1, 32.));
        assert_eq!(group_axis_grid(201.), (2, 128.));
        assert_eq!(
            stem("World/WMO/KhazModan/Test.wmo").as_deref(),
            Some("wmo\\khazmodan\\test")
        );
        let mut a = region(vec![room(0, 0., 0)]);
        assert!(a.update(Vec3::ZERO, 0.));
        let tiles = a.tiles(Vec3::ZERO, 60.);
        let first = &tiles[0];
        assert!(first.key.ends_with("stacked_000_00_00.blp"));
        assert!(
            first.corners[0][1] > first.corners[1][1],
            "source U runs north along model +X"
        );
        assert!(
            first.corners[0][0] < first.corners[3][0],
            "source V runs east along model -Y"
        );
    }
}
