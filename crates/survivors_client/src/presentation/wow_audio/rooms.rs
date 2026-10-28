//! Exact physical WMO floor claims and original per-room audio overrides.
//! Audio field precedence follows pinned benilla sound/interior.rs + sound/zone.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
use anyhow::{ensure, Context, Result};
use benilla_formats::{AreaSoundCatalog, WmoArea, WmoAreaCatalog};
use serde_json::{json, Value};

// benilla world/wmo_portal/interior.rs: listener at the character, not camera.
const AUDIO_PROBE_HEIGHT: f32 = 1.7;
const MAX_DEPTH: f32 = 1000.;
const EXTERIOR: u32 = 0x8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct InteriorAudio {
    pub row_id: u32,
    pub sound_provider: [u32; 2],
    pub ambience: u32,
    pub zone_music: u32,
    pub intro_sound: u32,
}
impl From<&WmoArea> for InteriorAudio {
    fn from(row: &WmoArea) -> Self {
        Self {
            row_id: row.id,
            sound_provider: row.sound_provider,
            ambience: row.ambience,
            zone_music: row.zone_music,
            intro_sound: row.intro_sound,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct AudioLocation {
    pub area: Option<u32>,
    pub interior: Option<InteriorAudio>,
}

pub(super) struct ResolvedAudio {
    pub music: u32,
    pub intro: Option<(u32, u32, u32)>,
    pub ambience: u32,
}

/// Nonzero WMO keys override the AreaTable parent walk independently. Zero
/// falls through, matching the pinned adapter (not a claim about untraced client code).
pub(super) fn resolve(
    catalog: &AreaSoundCatalog,
    location: AudioLocation,
    phase: usize,
) -> ResolvedAudio {
    let base = location.area.and_then(|id| catalog.resolve(id));
    let interior = location.interior.unwrap_or_default();
    let music = if interior.zone_music != 0 {
        interior.zone_music
    } else {
        base.as_ref().and_then(|r| r.music).map_or(0, |r| r.id)
    };
    let intro = if interior.intro_sound != 0 {
        catalog.intro(interior.intro_sound)
    } else {
        base.as_ref().and_then(|r| r.intro)
    }
    .map(|r| (r.id, r.sound_id, r.min_delay_minutes));
    let ambience = (interior.ambience != 0)
        .then(|| catalog.ambience_row(interior.ambience))
        .flatten()
        .map(|r| r.kits[phase])
        .filter(|id| *id != 0)
        .or_else(|| {
            base.as_ref()
                .and_then(|r| r.ambience)
                .map(|r| r.kits[phase])
        })
        .unwrap_or(0);
    ResolvedAudio {
        music,
        intro,
        ambience,
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Room {
    wmo_id: u32,
    name_set: u32,
    group_id: u32,
    flags: u32,
    bounds: Bounds,
    floor_triangles: Vec<[[f32; 3]; 3]>,
    coordinate_space: String,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Rooms {
    rooms: Vec<Room>,
    catalog: WmoAreaCatalog,
}
impl Rooms {
    pub(super) fn new(manifest: &Value, catalog: WmoAreaCatalog) -> Result<Self> {
        let rooms: Vec<Room> = if manifest["region"]["loaded"].as_bool() == Some(false) {
            Vec::new()
        } else {
            let values = manifest["region"]
                .get("wmo_rooms")
                .cloned()
                .unwrap_or(json!([]));
            values
                .as_array()
                .context("region WMO rooms must be an array")?
                .iter()
                .map(|room| {
                    let integer = |key: &str| -> Result<u32> {
                        u32::try_from(
                            room[key]
                                .as_u64()
                                .with_context(|| format!("WMO room {key} missing"))?,
                        )
                        .with_context(|| format!("WMO room {key} overflow"))
                    };
                    Ok(Room {
                        wmo_id: integer("wmo_id")?,
                        name_set: integer("name_set")?,
                        group_id: integer("group_id")?,
                        flags: integer("flags")?,
                        bounds: Bounds {
                            min: serde_json::from_value(room["bounds"]["min"].clone())?,
                            max: serde_json::from_value(room["bounds"]["max"].clone())?,
                        },
                        floor_triangles: serde_json::from_value(room["floor_triangles"].clone())?,
                        coordinate_space: room["coordinate_space"]
                            .as_str()
                            .context("WMO room coordinate_space missing")?
                            .into(),
                    })
                })
                .collect::<Result<Vec<_>>>()?
        };
        for room in &rooms {
            ensure!(
                room.coordinate_space == "region_local",
                "WMO audio floor must be region_local"
            );
            ensure!(
                room.bounds
                    .min
                    .iter()
                    .chain(&room.bounds.max)
                    .all(|v| v.is_finite())
                    && room
                        .floor_triangles
                        .iter()
                        .flatten()
                        .flatten()
                        .all(|v| v.is_finite()),
                "WMO audio room has non-finite geometry"
            );
        }
        Ok(Self { rooms, catalog })
    }

    /// The nearest source face wins across all placements. A nearer exterior
    /// WMO face or ADT terrain clears a lower indoor claim instead of letting a
    /// tunnel beneath grass or another storey claim the listener.
    pub(super) fn at(&self, feet: [f32; 3], terrain_height: Option<f32>) -> Option<WmoArea> {
        if feet.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let eye = feet[1] + AUDIO_PROBE_HEIGHT;
        let mut nearest: Option<(f32, &Room)> = None;
        for room in &self.rooms {
            if feet[0] < room.bounds.min[0]
                || feet[0] > room.bounds.max[0]
                || feet[2] < room.bounds.min[2]
                || feet[2] > room.bounds.max[2]
            {
                continue;
            }
            for triangle in &room.floor_triangles {
                let Some(height) = floor_height(*triangle, feet) else {
                    continue;
                };
                if height > eye || eye - height > MAX_DEPTH {
                    continue;
                }
                if nearest.is_none_or(|(best, _)| height > best + 1e-5) {
                    nearest = Some((height, room));
                }
            }
        }
        let (height, room) = nearest?;
        if room.flags & EXTERIOR != 0
            || terrain_height.is_some_and(|ground| ground <= eye && ground > height + 0.001)
        {
            return None;
        }
        self.catalog
            .resolve(room.wmo_id, room.name_set, room.group_id)
    }

    pub(super) fn evidence(&self) -> Value {
        json!({"rooms":self.rooms.len(),"floor_triangles":self.rooms.iter().map(|r|r.floor_triangles.len()).sum::<usize>(),
            "claim":"nearest exact physical WMO floor vs ADT; exterior nearest clears interior",
            "probe_height":AUDIO_PROBE_HEIGHT,"source":"WMOAreaTable exact group / whole WMO / name set 0; nonzero audio fields override AreaTable"})
    }
}

fn floor_height([a, b, c]: [[f32; 3]; 3], p: [f32; 3]) -> Option<f32> {
    let determinant = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
    if determinant.abs() < 1e-7 {
        return None;
    }
    let u = ((b[2] - c[2]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[2] - c[2])) / determinant;
    let v = ((c[2] - a[2]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[2] - c[2])) / determinant;
    let w = 1. - u - v;
    (u >= -1e-5 && v >= -1e-5 && w >= -1e-5).then_some(u * a[1] + v * b[1] + w * c[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: u32, music: u32) -> WmoArea {
        WmoArea {
            id,
            sound_provider: [0; 2],
            ambience: 0,
            zone_music: music,
            intro_sound: 0,
            area_table_id: id,
            name: String::new(),
        }
    }
    fn room(group: u32, y: f32, flags: u32) -> Value {
        json!({"wmo_id":4489,"name_set":1,"group_id":group,"flags":flags,"coordinate_space":"region_local",
        "bounds":{"min":[0.,y,0.],"max":[10.,y+5.,10.]},"floor_triangles":[[[0.,y,0.],[10.,y,0.],[0.,y,10.]]]})
    }
    #[test]
    fn exact_floor_holes_storeys_and_exterior_terrain_race() {
        let catalog = WmoAreaCatalog::from_rows([
            (4489, 1, 1, row(1, 301)),
            (4489, 1, 2, row(2, 302)),
            (4489, 1, 3, row(3, 303)),
        ]);
        let rooms = Rooms::new(
            &json!({"region":{"wmo_rooms":[room(1,0.,0),room(2,4.,0),room(3,8.,EXTERIOR)]}}),
            catalog,
        )
        .unwrap();
        assert_eq!(rooms.at([2., 0., 2.], None).unwrap().id, 1);
        assert_eq!(rooms.at([2., 4., 2.], None).unwrap().id, 2);
        assert!(
            rooms.at([9., 0., 9.], None).is_none(),
            "group AABB is not a floor"
        );
        assert!(
            rooms.at([2., 8., 2.], None).is_none(),
            "exterior floor wins over lower rooms"
        );
        assert!(
            rooms.at([2., 5., 2.], Some(5.)).is_none(),
            "grass above tunnel wins"
        );
        assert_eq!(
            rooms.at([2., 4., 2.], Some(30.)).unwrap().id,
            2,
            "terrain above listener must not steal interior"
        );
        assert_eq!(rooms.at([2., 0., 2.], Some(-4.)).unwrap().id, 1);
    }
    #[test]
    fn original_group_default_and_nameset_fallback_override_music_without_area_table_music() {
        let mut group = row(4, 0);
        group.ambience = 9;
        let catalog =
            WmoAreaCatalog::from_rows([(4489, 0, u32::MAX, row(3456, 301)), (4489, 0, 2, group)]);
        let rooms = Rooms::new(&json!({"region":{"wmo_rooms":[room(2,0.,0)]}}), catalog).unwrap();
        let claimed = rooms.at([2., 0., 2.], None).unwrap();
        assert_eq!(
            (claimed.id, claimed.zone_music, claimed.ambience),
            (4, 301, 9)
        );
        let areas = AreaSoundCatalog::zone_music_for_tests(301, [1; 2], [2; 2]);
        let resolved = resolve(
            &areas,
            AudioLocation {
                area: Some(3456),
                interior: Some((&claimed).into()),
            },
            0,
        );
        assert_eq!(
            resolved.music, 301,
            "Naxx AreaTable has no music; WMO must supply it"
        );
        assert_eq!(resolve(&areas, AudioLocation::default(), 0).music, 0);
    }
}
