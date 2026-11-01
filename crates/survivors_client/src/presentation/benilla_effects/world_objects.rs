//! Original battlefield GameObjectDisplayInfo models through the common M2 pass.
//! Ready/Closed animation lookup follows pinned benilla's GO remap (0x5f3972),
//! separate from a spell effect's Birth/Hold/Decay lifecycle.
use super::*;
use survivors_core::RuneKind;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Boundary(u64),
    Rune(u64),
    Summon(u64),
    Scene(u64),
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Clock {
    pub slot: Option<usize>,
    pub frozen: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ObjectModel {
    model: usize,
    clock: Clock,
    sound_slots: [u32; 10],
}

pub(super) struct SoundSource {
    pub owner: String,
    pub slots: [u32; 10],
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct WorldObjects {
    models: BTreeMap<u32, ObjectModel>,
    #[serde(with = "super::worker::json")]
    source: Vec<Value>,
    doodads: Vec<(usize, Mat4, Clock, [f32; 4], bool, Option<String>)>,
}

impl WorldObjects {
    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn validate_indices(&self, model_count: usize) -> Result<()> {
        anyhow::ensure!(
            self.models
                .values()
                .all(|object| object.model < model_count)
                && self.doodads.iter().all(|(model, ..)| *model < model_count),
            "Worker world-object model index invalid"
        );
        Ok(())
    }
    pub fn report(&self, instances: &[Instance]) -> Value {
        json!({"source":self.source,
            "active_boundary":instances.iter().filter(|i|matches!(i.world_object,Some(Key::Boundary(_)))).count(),
            "active_runes":instances.iter().filter(|i|matches!(i.world_object,Some(Key::Rune(_)))).count(),
            "authority":"core rune pickups and source boundary positions; no presentation pickups or RNG"})
    }
}

impl BenillaEffects {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn bind_surface_ground(
        &mut self,
        data: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) {
        self.surface_ground = data;
    }
    pub fn load_region_doodads(
        &mut self,
        source: &crate::assets::content::WowSource,
        manifest: &Value,
        surface_ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) -> Result<()> {
        self.world_objects.doodads.clear();
        self.surface_ground = surface_ground;
        if let Some(rows) = manifest["region"]["effect_doodads"].as_array() {
            source.with_chain(|chain| {
                for row in rows {
                    let path = row["source"]
                        .as_str()
                        .context("scene effect source missing")?;
                    let model = self.load_model(chain, path)?;
                    let position: [f32; 3] = serde_json::from_value(row["position"].clone())?;
                    let rotation: [f32; 4] = serde_json::from_value(row["rotation"].clone())?;
                    let scale = row["scale"]
                        .as_f64()
                        .context("scene effect scale missing")?
                        as f32;
                    let color: [u8; 4] = serde_json::from_value(row["source_color_rgba"].clone())?;
                    anyhow::ensure!(
                        position.iter().chain(&rotation).all(|n| n.is_finite())
                            && scale.is_finite()
                            && scale > 0.,
                        "invalid scene effect transform"
                    );
                    let clock = Clock {
                        slot: self.models[model].clip(0).map(|clip| clip.seq_index),
                        frozen: false,
                    };
                    let transform = Mat4::from_scale_rotation_translation(
                        Vec3::splat(scale),
                        Quat::from_array(rotation),
                        Vec3::from_array(position),
                    );
                    self.world_objects.doodads.push((
                        model,
                        transform,
                        clock,
                        color.map(|n| f32::from(n) / 255.),
                        row["effect_only"].as_bool().unwrap_or(false),
                        row["source_placement_key"].as_str().map(str::to_owned),
                    ));
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) fn load_world_objects(&mut self, chain: &mut Chain) -> Result<()> {
        let catalog = bf::load_gameobject_catalog(chain)?;
        let sounds = bf::load_gameobject_sounds(chain)?;
        for display in [
            crate::presentation::battlefield_boundary::DISPLAY_ID,
            5931,
            5995,
            5991,
            6671,
        ] {
            let path = catalog
                .model_path(display)
                .with_context(|| format!("missing battlefield GO display {display}"))?;
            let model = self.load_model(chain, path)?;
            let raw = chain
                .read_file(&bf::m2_file_name(path).context("world object model path is not M2")?)?;
            let m2 = benilla_m2::parse_m2(&mut std::io::Cursor::new(&raw))?;
            let source = m2.model();
            let menilla_assets::source_gameobject::RestingAnimation {
                requested,
                resolved,
                slot,
                frozen,
            } = menilla_assets::source_gameobject::resolve_rest(
                source,
                menilla_assets::source_gameobject::READY,
            )
            .context("GameObject READY rest animation missing")?;
            let sound_slots = sounds.slots(display).copied().unwrap_or([0; 10]);
            self.world_objects.source.push(json!({"display":display,"path":path,
                "ready_animation":requested,"resolved_animation":resolved,"slot":slot,"frozen":frozen,
                "sound_slots":sound_slots,
                "meshes":self.models[model].meshes.len(),"emitters":self.models[model].emitters.len(),"ribbons":self.models[model].ribbons.len(),"scale":1.0}));
            self.world_objects.models.insert(
                display,
                ObjectModel {
                    model,
                    clock: Clock { slot, frozen },
                    sound_slots,
                },
            );
        }
        Ok(())
    }

    pub(super) fn sync_world_objects(&mut self, snapshot: &Snapshot, ground: &dyn Fn(Vec2) -> f32) {
        let mut desired = BTreeMap::new();
        if snapshot.phase != Phase::Menu {
            for (index, _) in self.world_objects.doodads.iter().enumerate() {
                desired.insert(Key::Scene(index as u64), (0, Vec2::ZERO));
            }
            for (index, point) in
                crate::presentation::battlefield_boundary::positions(&snapshot.arena)
                    .into_iter()
                    .enumerate()
            {
                desired.insert(
                    Key::Boundary(index as u64),
                    (crate::presentation::battlefield_boundary::DISPLAY_ID, point),
                );
            }
            for rune in &snapshot.runes.pickups {
                desired.insert(
                    Key::Rune(rune.id),
                    (rune.kind.definition().display_id, rune.position),
                );
            }
            for summon in snapshot
                .summons
                .iter()
                .filter(|summon| summon.kind == survivors_core::SummonKind::GameObject)
            {
                desired.insert(Key::Summon(summon.id), (summon.display_id, summon.position));
            }
        }
        // A despawn removes the owned object and its particles together. No
        // lingering fake pickup, decay mesh, or re-award is created by rendering.
        self.instances.retain(|instance| {
            instance
                .world_object
                .is_none_or(|key| desired.contains_key(&key))
        });
        for (key, (display, point)) in desired {
            if self
                .instances
                .iter()
                .any(|instance| instance.world_object == Some(key))
            {
                continue;
            }
            let (model, transform, clock, tint, draw_geometry, source_placement_key) =
                if let Key::Scene(index) = key {
                    self.world_objects.doodads[index as usize].clone()
                } else {
                    let Some(source) = self.world_objects.models.get(&display) else {
                        continue;
                    };
                    (
                        source.model,
                        Mat4::from_translation(at(point, ground)),
                        source.clock,
                        [1.; 4],
                        true,
                        None,
                    )
                };
            let start = self.instances.len();
            let sound_slots = self
                .world_objects
                .models
                .get(&display)
                .map(|source| source.sound_slots)
                .filter(|slots| slots.iter().any(|&kit| kit != 0));
            self.spawn(model, Stage::State, transform, f32::MAX, None, None, None);
            if self.instances.len() > start {
                let instance = self.instances.last_mut().unwrap();
                instance.world_object = Some(key);
                instance.object_clock = Some(clock);
                instance.object_sound = sound_slots.map(|slots| SoundSource {
                    owner: format!("effect-go:{}:{}", self.run_id, self.spawned_instances),
                    slots,
                });
                // GO geometry is its own object, not spell ground-quad projection.
                instance.ground_anchor = false;
                instance.tint = tint;
                instance.draw_geometry = draw_geometry;
                instance.source_placement_key = source_placement_key;
            }
        }
    }

    pub(crate) fn take_gameobject_sounds(
        &mut self,
    ) -> (Vec<menilla_world::sound::SourceSoundEvent>, Vec<String>) {
        let live = self
            .instances
            .iter()
            .filter_map(|instance| {
                instance
                    .object_sound
                    .as_ref()
                    .map(|source| source.owner.clone())
            })
            .collect();
        (std::mem::take(&mut self.gameobject_sounds), live)
    }

    pub(super) fn rune_collected(
        &mut self,
        kind: RuneKind,
        position: Vec2,
        snapshot: &Snapshot,
        ground: &dyn Fn(Vec2) -> f32,
    ) {
        let def = kind.definition();
        let frame = Mat4::from_translation(at(position, ground));
        self.boss_stage(def.spell_id, Stage::Cast, frame, 0., Some(None));
        self.boss_stage(def.spell_id, Stage::Impact, frame, 0., Some(None));
        // Refreshing a timed rune replaces the old aura instead of drawing two.
        self.instances
            .retain(|instance| instance.rune_aura != Some(kind));
        if let Some(buff) = snapshot.runes.buffs.iter().find(|buff| buff.kind == kind) {
            let start = self.instances.len();
            self.boss_stage(
                def.spell_id,
                Stage::State,
                frame,
                buff.remaining,
                Some(None),
            );
            for instance in &mut self.instances[start..] {
                instance.rune_aura = Some(kind);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads installed original GameObjectDisplayInfo and M2/BLP assets"]
    fn original_world_objects_load_animate_and_despawn() {
        let data = Path::new("Data");
        let mut effects = BenillaEffects::load(data).unwrap();
        let mut state = survivors_core::Simulation::new(11).snapshot();
        state.phase = Phase::Playing;
        state.runes.pickups = RuneKind::ALL
            .into_iter()
            .enumerate()
            .map(|(index, kind)| survivors_core::RunePickupSnapshot {
                id: 800 + index as u64,
                kind,
                position: Vec2::new(index as f32 * 3., 0.),
            })
            .collect();
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None, None);
        assert_eq!(
            effects
                .instances
                .iter()
                .filter(|i| matches!(i.world_object, Some(Key::Rune(_))))
                .count(),
            3
        );
        let spawned = effects.spawned_instances;
        effects.sync(&state, &[], 0.1, &|_| 0., &|_, _| None, None);
        assert_eq!(
            effects.spawned_instances, spawned,
            "persistent GO instances do not re-spawn each frame"
        );
        let frame = effects.frame(Vec3::new(0., 8., 15.), Vec3::ZERO, &|_, _| Vec::new());
        assert!(frame.batches.iter().any(|batch| !batch.indices.is_empty()));
        let ages: Vec<_> = effects.instances.iter().map(|i| i.age).collect();
        state.phase = Phase::Paused;
        effects.sync(&state, &[], 0.1, &|_| 0., &|_, _| None, None);
        assert_eq!(
            effects.instances.iter().map(|i| i.age).collect::<Vec<_>>(),
            ages
        );
        state.runes.pickups.clear();
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None, None);
        assert!(
            !effects
                .instances
                .iter()
                .any(|i| matches!(i.world_object, Some(Key::Rune(_))))
        );
        state.phase = Phase::Menu;
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None, None);
        assert!(!effects.instances.iter().any(|i| i.world_object.is_some()));
        println!(
            "world_objects={}",
            effects.world_objects.report(&effects.instances)
        );
    }
}
