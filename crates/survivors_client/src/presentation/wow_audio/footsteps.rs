//! Authored M2 `$FSD` events -> ADT ground effect -> FootstepTerrainLookup.
//! Adapted from pinned benilla creature_anim/events.rs and sound/footsteps.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! WMO physical floor claims also supply the region's room audio identity.
//! WMO footstep surface materials and swimming are not yet mapped: uncertain
//! floors/wet cells stay silent rather than playing the buried outdoor grass.
use crate::presentation::wow_actor_pose::{
    PreparedFootstepClip as Clip, PreparedFootstepKey as Key, PreparedFootsteps,
};
use anyhow::{Context, Result};
use benilla_formats::{self as bf, Chain, ChunkMesh, FootstepCatalog};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
struct Cursor {
    last: Option<(u64, String, f32, bool)>,
}
impl Cursor {
    // Source arming/head/wrap rules. Read an already advanced animation clock;
    // do not invent a walking cadence or advance a second animation clock.
    fn interval(&mut self, run: u64, clip: &str, time: f32) -> Option<f32> {
        let previous = self
            .last
            .take()
            .filter(|(r, c, _, _)| *r == run && c == clip);
        self.last = Some((run, clip.to_owned(), time, previous.is_none()));
        previous.map(|(_, _, seek, armed)| if armed && seek <= 0.25 { -1. } else { seek })
    }
}
fn crossed(time: f32, previous: f32, current: f32, duration: f32) -> bool {
    current != previous
        && if current >= previous {
            time > previous && time <= current
        } else {
            (time > previous && time <= duration) || (time >= 0. && time <= current)
        }
}

pub(super) struct StepCue {
    pub kit: u32,
    pub position: [f32; 3],
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Footsteps {
    clips: BTreeMap<String, Clip>,
    other_actors: BTreeMap<u32, (BTreeMap<String, Clip>, u32)>,
    active_display: u32,
    chunks: Vec<ChunkMesh>,
    rooms: super::rooms::Rooms,
    catalog: FootstepCatalog,
    class: u32,
    center: [f32; 3],
    #[serde(skip)]
    cursor: Cursor,
    emitted: u64,
    unknown_surface: u64,
    missing_tiles: Vec<String>,
    body_source: String,
}
impl Footsteps {
    /// Prepared by the appearance worker. A wardrobe update during a Druid
    /// form changes the stored humanoid bank, not the active animal cadence.
    pub(super) fn install_body(&mut self, body: &PreparedFootsteps) {
        self.body_source = body.source_m2.clone();
        if self.active_display == 0 {
            self.clips = body.clips.clone();
            self.class = body.class;
            self.reset_cursor();
        } else {
            self.other_actors
                .insert(0, (body.clips.clone(), body.class));
        }
    }
    pub(super) fn reset_cursor(&mut self) {
        self.cursor = Cursor::default();
    }

    pub(super) fn new(data: &Path, manifest: &Value) -> Result<Self> {
        let mut chain = Chain::open(data)?;
        let model = &manifest["models"]["mage"];
        let (clips, class) = actor_steps(&mut chain, model)?;
        let mut other_actors = BTreeMap::new();
        for display in [2281u32, 892] {
            if let Some(model) = manifest["models"].get(format!("display_{display}")) {
                other_actors.insert(display, actor_steps(&mut chain, model)?);
            }
        }
        let catalog = bf::load_footstep_catalog(&mut chain)?;
        let rooms = super::rooms::Rooms::new(manifest, bf::load_wmo_area_catalog(&mut chain)?)?;
        let center = serde_json::from_value(manifest["region"]["center_wow"].clone())?;
        let mut chunks = Vec::new();
        let mut missing_tiles = Vec::new();
        // Menu metadata retains the source ADT list for provenance, but the
        // map has not been requested yet. The loading worker prepares these
        // queries later; legacy validation manifests without `loaded` still
        // describe a full region and retain their existing behavior.
        if manifest["region"]["loaded"].as_bool() != Some(false) {
            for path in manifest["region"]["adts"]
                .as_array()
                .context("region ADTs missing")?
            {
                let path = path.as_str().context("ADT path missing")?;
                match chain.read(path).and_then(|b| bf::adt_to_tile_mesh(&b)) {
                    Ok(tile) => {
                        for mut chunk in tile.chunks {
                            // Keep only query data, not another set of render textures/meshes.
                            chunk.normals.clear();
                            chunk.uvs.clear();
                            chunk.indices.clear();
                            chunk.alpha_map = None;
                            chunk.shadow = None;
                            chunk.base_texture = None;
                            chunk.layer_textures.clear();
                            chunks.push(chunk);
                        }
                    }
                    Err(e) => missing_tiles.push(format!("{path}: {e:#}")),
                }
            }
        }
        Ok(Self {
            clips,
            other_actors,
            active_display: 0,
            chunks,
            rooms,
            catalog,
            class,
            center,
            cursor: Cursor::default(),
            emitted: 0,
            unknown_surface: 0,
            missing_tiles,
            body_source: model["source_m2"].as_str().unwrap_or_default().into(),
        })
    }

    pub(super) fn set_form(&mut self, display: Option<u32>) -> bool {
        let display = display.unwrap_or(0);
        if display == self.active_display {
            return true;
        }
        let Some((clips, class)) = self.other_actors.remove(&display) else {
            return false;
        };
        let old = (
            std::mem::replace(&mut self.clips, clips),
            std::mem::replace(&mut self.class, class),
        );
        self.other_actors.insert(self.active_display, old);
        self.active_display = display;
        self.reset_cursor();
        true
    }

    fn wow(&self, position: [f32; 3]) -> [f32; 3] {
        [
            self.center[0] - position[2],
            self.center[1] - position[0],
            self.center[2] + position[1],
        ]
    }

    #[cfg(test)]
    pub(super) fn zone_area(&self, position: [f32; 3]) -> Option<u32> {
        self.audio_location(position).area
    }

    pub(super) fn audio_location(&self, position: [f32; 3]) -> super::rooms::AudioLocation {
        let wow = self.wow(position);
        let area = bf::area_id_at(&self.chunks, wow);
        let terrain = self
            .chunks
            .iter()
            .filter_map(|chunk| chunk.height_at(wow))
            .map(|height| height - self.center[2])
            .filter(|height| *height <= position[1] + 1.7)
            .max_by(f32::total_cmp);
        let room = self.rooms.at(position, terrain);
        super::rooms::AudioLocation {
            area: room
                .as_ref()
                .map(|r| r.area_table_id)
                .filter(|id| *id != 0)
                .or(area),
            interior: room.as_ref().map(Into::into),
        }
    }

    fn surface_kit(&self, position: [f32; 3]) -> Option<u32> {
        let wow = self.wow(position);
        let chunk = self.chunks.iter().find(|c| c.area_at(wow).is_some())?;
        // No hole or upper WMO/doodad floor fallback to outdoor grass. The
        // tolerance accounts for our imported triangle collision quantization.
        if (chunk.height_at(wow)? - wow[2]).abs() > 0.7 || wet_at(chunk, wow) {
            return None;
        }
        self.catalog
            .resolve(self.class, chunk.ground_effect_at(wow))
            .map(|(dry, _)| dry)
            .filter(|id| *id != 0)
    }

    pub(super) fn kit_ids(&self) -> Vec<u32> {
        let mut ids: Vec<_> = self
            .chunks
            .iter()
            .flat_map(|c| &c.layer_effect_ids)
            .flat_map(|effect| {
                std::iter::once(self.class)
                    .chain(self.other_actors.values().map(|(_, class)| *class))
                    .filter_map(move |class| self.catalog.resolve(class, Some(*effect)))
            })
            .map(|(dry, _)| dry)
            .filter(|id| *id != 0)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn sample(
        &mut self,
        run: u64,
        clip: &str,
        time: f32,
        playing: bool,
        grounded: bool,
        position: [f32; 3],
        mut point: impl FnMut(u16, [f32; 3]) -> Option<[f32; 3]>,
    ) -> Vec<StepCue> {
        let previous = self.cursor.interval(run, clip, time);
        if !playing || !grounded || !time.is_finite() {
            return Vec::new();
        }
        let Some((previous, animation)) = previous.zip(self.clips.get(clip)) else {
            return Vec::new();
        };
        let keys: Vec<_> = animation
            .keys
            .iter()
            .filter(|key| crossed(key.time, previous, time, animation.duration))
            .cloned()
            .collect();
        if keys.is_empty() {
            return Vec::new();
        }
        let Some(kit) = self.surface_kit(position) else {
            self.unknown_surface += keys.len() as u64;
            return Vec::new();
        };
        self.emitted += keys.len() as u64;
        keys.into_iter()
            .map(|key| StepCue {
                kit,
                position: point(key.bone, key.offset).unwrap_or(position),
            })
            .collect()
    }

    pub(super) fn evidence(&self) -> Value {
        json!({"source":"M2 $FSD / GroundEffectTexture / TerrainType / FootstepTerrainLookup",
            "clock":"post-animation Myth base action", "footstep_class":self.class,"active_form_display":self.active_display,"body_source":self.body_source,
            "chunks":self.chunks.len(), "preloaded_kits":self.kit_ids(),
            "clips":self.clips.iter().map(|(name,c)| (name, json!({"duration":c.duration,
                "keys":c.keys.iter().map(|k|k.time).collect::<Vec<_>>()}))).collect::<BTreeMap<_,_>>(),
            "emitted":self.emitted,"unknown_surface":self.unknown_surface,
            "missing_tiles":self.missing_tiles,
            "wmo_rooms":self.rooms.evidence(),
            "limitations":["footstep material lookup supports dry ADT surfaces; WMO room audio is separate",
                "wet cells silent until swimming/wading is represented", "player only; cloth foley silent"]})
    }
}

fn actor_steps(chain: &mut Chain, model: &Value) -> Result<(BTreeMap<String, Clip>, u32)> {
    let source = model["source_m2"]
        .as_str()
        .context("mage source M2 missing")?;
    let bytes = chain.read(source)?;
    let all = bf::parse_m2_animations(&bytes);
    let skeleton = bf::parse_m2_skeleton(&bytes)?;
    let mut clips = BTreeMap::new();
    for entry in model["validation"]["animations"]
        .as_array()
        .context("mage animation metadata missing")?
    {
        let name = entry["name"].as_str().context("clip name missing")?;
        let sequence = entry["sequence_index"]
            .as_u64()
            .context("sequence missing")?;
        let animation = all
            .iter()
            .find(|a| a.seq_index == sequence as usize)
            .context("authored animation missing")?;
        let keys = animation
            .events
            .iter()
            .filter(|e| e.ident == *b"$FSD")
            .filter_map(|e| {
                let pivot = skeleton.bones.get(e.bone as usize)?.pivot;
                let [x, y, z] = std::array::from_fn(|i| e.position[i] - pivot[i]);
                Some(Key {
                    time: e.time,
                    bone: e.bone,
                    offset: [-y, z, -x],
                })
            })
            .collect();
        clips.insert(
            name.to_owned(),
            Clip {
                duration: animation.duration,
                keys,
            },
        );
    }
    let voices = bf::load_creature_voice_catalog(chain)?;
    let class = model["display_id"]
        .as_u64()
        .and_then(|d| voices.for_display(d as u32))
        .map_or(0, |v| v.footstep_class);
    Ok((clips, class))
}

fn wet_at(chunk: &ChunkMesh, wow: [f32; 3]) -> bool {
    chunk.liquids.iter().any(|liquid| {
        let [cols, rows] = liquid.grid;
        if cols < 2 || rows < 2 || liquid.positions.len() != (cols * rows) as usize {
            return false;
        }
        let nw = liquid.positions[0];
        let se = liquid.positions[(cols * rows - 1) as usize];
        let row = (nw[0] - wow[0]) / (nw[0] - se[0]) * (rows - 1) as f32;
        let col = (nw[1] - wow[1]) / (nw[1] - se[1]) * (cols - 1) as f32;
        if !(0. ..(rows - 1) as f32).contains(&row) || !(0. ..(cols - 1) as f32).contains(&col) {
            return false;
        }
        liquid
            .wet
            .get(row as usize * (cols - 1) as usize + col as usize)
            .copied()
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn body_swap_updates_source_events_without_overwriting_active_form_or_cursor() {
        let mut steps: Footsteps = serde_json::from_value(json!({
            "clips":{},"other_actors":{},"active_display":0,"chunks":[],
            "rooms":{"rooms":[],"catalog":{"groups":{},"defaults":{}}},
            "catalog":{"effect_terrain":{},"terrain_sound":{},"terrain_flags":{},"lookup":{}},
            "class":0,"center":[0.,0.,0.],"emitted":0,"unknown_surface":0,"missing_tiles":[],"body_source":"old"
        })).unwrap();
        let body = |name: &str, class: u32, bone: u16, time: f32| PreparedFootsteps {
            source_m2: name.into(),
            class,
            clips: BTreeMap::from([(
                "run".into(),
                Clip {
                    duration: 1.,
                    keys: vec![Key {
                        time,
                        bone,
                        offset: [1., 2., 3.],
                    }],
                },
            )]),
        };
        let first = body("small-body", 7, 11, 0.2);
        steps.install_body(&first);
        steps.cursor.interval(1, "run", 0.1);
        steps
            .other_actors
            .insert(2281, (body("cat", 3, 4, 0.4).clips, 3));
        assert!(steps.set_form(Some(2281)));
        steps.cursor.interval(1, "run", 0.6);
        let current = steps.cursor.last.clone();
        let second = body("large-body", 8, 52, 0.7);
        steps.install_body(&second);
        assert_eq!(steps.class, 3);
        assert_eq!(steps.clips["run"].keys[0].bone, 4);
        assert_eq!(steps.cursor.last, current);
        assert!(steps.set_form(None));
        assert_eq!(steps.class, 8);
        assert_eq!(steps.clips["run"].keys[0].bone, 52);
        assert_eq!(steps.clips["run"].keys[0].time, 0.7);
        assert_eq!(steps.body_source, "large-body");
        assert!(steps.cursor.last.is_none());
        steps.cursor.interval(1, "run", 0.8);
        steps.install_body(&first);
        assert_eq!(steps.clips["run"].keys[0].bone, 11);
        assert!(steps.cursor.last.is_none());
    }

    #[test]
    fn source_arm_head_wrap_and_no_duplicate() {
        let mut c = Cursor::default();
        assert_eq!(c.interval(1, "run", 0.), None);
        let p = c.interval(1, "run", 0.1).unwrap();
        assert!(crossed(0., p, 0.1, 1.));
        assert_eq!(c.interval(1, "run", 0.1), Some(0.1));
        assert!(!crossed(0.1, 0.1, 0.1, 1.));
        assert!(crossed(0.9, 0.8, 0.1, 1.));
        assert!(crossed(0., 0.8, 0.1, 1.));
        assert!(!crossed(0.5, 0.8, 0.1, 1.));
        assert_eq!(c.interval(1, "walk", 0.7), None);
        assert_eq!(c.interval(1, "walk", 0.8), Some(0.7));
        assert_eq!(c.interval(2, "walk", 0.), None);
    }

    #[test]
    #[ignore = "requires original MPQs; decodes SM/Naxx and verifies actual room music PCM"]
    fn installed_wmo_rooms_resolve_and_stream_from_actual_spawn_floor() {
        use crate::assets::content::native_region::{decode_region_for, RegionIdentity};
        use myth_audio::{AudioConfig, AudioEngine};
        use std::time::{Duration, Instant};
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let data = Path::new(&data);
        let source = crate::assets::content::WowSource::open(data).unwrap();
        let mage = source.actor("mage").unwrap();
        let mut reports = Vec::new();
        for region in [RegionIdentity::ScarletMonastery, RegionIdentity::Naxxramas] {
            let mut chain = Chain::open(data).unwrap();
            let decoded = decode_region_for(&mut chain, region, 512.).unwrap();
            let manifest = json!({"models":{"mage":mage.metadata},"region":decoded.metadata});
            let steps = Footsteps::new(data, &manifest).unwrap();
            let start: [f32; 2] =
                serde_json::from_value(manifest["region"]["start_local"].clone()).unwrap();
            let y =
                manifest["region"]["spawn_ground_wow_z"].as_f64().unwrap() as f32 - steps.center[2];
            let position = [start[0], y, start[1]];
            let location = steps.audio_location(position);
            assert!(
                location.interior.is_some(),
                "{} spawn floor did not claim a real WMO room: {position:?} {location:?}",
                region.key()
            );
            let areas = bf::load_area_sound_catalog(&mut chain).unwrap();
            let resolved = super::super::rooms::resolve(&areas, location, 0);
            assert_ne!(
                resolved.music,
                0,
                "{} original room music missing",
                region.key()
            );
            let mut music = super::super::music::MusicController::new(data).unwrap();
            let mut engine = AudioEngine::silent(AudioConfig {
                master_volume: 1.,
                ..Default::default()
            });
            let deadline = Instant::now() + Duration::from_secs(12);
            while music.evidence()["zone_path"]
                .as_str()
                .unwrap_or("")
                .is_empty()
                && Instant::now() < deadline
            {
                music.update(
                    &mut engine,
                    1,
                    location.area,
                    location.interior,
                    720,
                    true,
                    0.01,
                );
                engine.render_offline_frames(256).unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(
                !music.evidence()["zone_path"]
                    .as_str()
                    .unwrap_or("")
                    .is_empty(),
                "{} {}",
                region.key(),
                music.evidence()
            );
            let mut peak = 0f32;
            for _ in 0..375 {
                for frame in engine.render_offline_frames(256).unwrap() {
                    for sample in frame {
                        peak = peak.max(sample.abs());
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(
                peak > 0.0001,
                "{} original room music opened without PCM",
                region.key()
            );
            assert_eq!(engine.stats().stream_decode_errors, 0);
            // Changing only the room, within the same AreaTable, must re-evaluate
            // the override. Leaving the world also discards the old room claim.
            music.update(&mut engine, 1, location.area, None, 720, true, 0.01);
            assert!(music.evidence()["wmo_audio_row"].is_null());
            music.update(
                &mut engine,
                1,
                location.area,
                location.interior,
                720,
                true,
                0.01,
            );
            assert_eq!(music.evidence()["zone_music_row"], resolved.music);
            music.update(&mut engine, 1, None, None, 720, false, 0.01);
            assert!(music.evidence()["wmo_audio_row"].is_null());
            reports.push(json!({"region":region.key(),"spawn_local":position,"area":location.area,
                "wmo_audio_row":location.interior.unwrap().row_id,"music_row":resolved.music,
                "ambience_kit":resolved.ambience,"music_pcm_peak":peak,"room_query":steps.rooms.evidence(),
                "qualification":"actual native MPQ geometry + room tables + silent mixer PCM; no device or human listening claim"}));
            engine.stop_all();
            engine.render_offline_frames(4800).unwrap();
        }
        let out = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/all-content/wmo-audio-spawn.json");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::fs::write(out, serde_json::to_vec_pretty(&reports).unwrap()).unwrap();
    }

    #[test]
    #[ignore = "requires installed original MPQs; set MYTH_WOW_DATA"]
    fn real_animation_keys_resolve_original_terrain_kits() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let source = crate::assets::content::WowSource::open(Path::new(&data)).unwrap();
        let mage = source.actor("mage").unwrap();
        let manifest = serde_json::json!({
            "models":{"mage":mage.metadata},
            "region":crate::assets::content::native_region::region_source_metadata(512.).unwrap(),
        });
        let mut steps = Footsteps::new(Path::new(&data), &manifest).unwrap();
        assert_eq!(steps.class, 7);
        assert!(steps.missing_tiles.is_empty(), "{}", steps.evidence());
        assert!(!steps.kit_ids().is_empty());
        let (clip_name, duration, keys) = steps
            .clips
            .iter()
            .find(|(name, c)| name.as_str() == "run" && !c.keys.is_empty())
            .map(|(n, c)| (n.clone(), c.duration, c.keys.len()))
            .expect("authored run footfalls");
        let chunk = steps
            .chunks
            .iter()
            .find(|c| {
                c.layer_effect_ids
                    .iter()
                    .any(|e| steps.catalog.resolve(steps.class, Some(*e)).is_some())
            })
            .unwrap();
        let nw = chunk.positions[0];
        let wow = [
            nw[0] - 1.,
            nw[1] - 1.,
            chunk.height_at([nw[0] - 1., nw[1] - 1., 0.]).unwrap(),
        ];
        let pos = [
            steps.center[1] - wow[1],
            wow[2] - steps.center[2],
            steps.center[0] - wow[0],
        ];
        assert!(steps.zone_area(pos).is_some());
        assert!(steps
            .sample(1, &clip_name, 0., true, true, pos, |_, _| None)
            .is_empty());
        let cues = steps.sample(1, &clip_name, duration, true, true, pos, |_, _| {
            Some([1., 2., 3.])
        });
        assert_eq!(cues.len(), keys, "{}", steps.evidence());
        assert!(cues
            .iter()
            .all(|s| s.kit != 0 && s.position == [1., 2., 3.]));
        assert!(steps
            .sample(1, &clip_name, duration, true, true, pos, |_, _| None)
            .is_empty());
        assert!(steps
            .sample(1, &clip_name, 0.1, true, false, pos, |_, _| None)
            .is_empty());
        assert!(steps
            .sample(1, &clip_name, 0.2, false, true, pos, |_, _| None)
            .is_empty());
        println!("{}", steps.evidence());
    }
}
