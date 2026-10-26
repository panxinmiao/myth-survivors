//! Original battlefield GameObjectDisplayInfo models through the common M2 pass.
//! Ready/Closed animation lookup follows pinned benilla's GO remap (0x5f3972),
//! separate from a spell effect's Birth/Hold/Decay lifecycle.
use super::*;
use survivors_core::RuneKind;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Boundary(u64),
    Rune(u64),
}

#[derive(Clone, Copy)]
pub(super) struct Clock {
    pub slot: Option<usize>,
    pub frozen: bool,
}

struct ObjectModel {
    model: usize,
    clock: Clock,
}

#[derive(Default)]
pub(super) struct WorldObjects {
    models: BTreeMap<u32, ObjectModel>,
    source: Vec<Value>,
}

impl WorldObjects {
    pub fn report(&self, instances: &[Instance]) -> Value {
        json!({"source":self.source,
            "active_boundary":instances.iter().filter(|i|matches!(i.world_object,Some(Key::Boundary(_)))).count(),
            "active_runes":instances.iter().filter(|i|matches!(i.world_object,Some(Key::Rune(_)))).count(),
            "authority":"core rune pickups and source boundary positions; no presentation pickups or RNG"})
    }
}

impl BenillaEffects {
    pub(super) fn load_world_objects(&mut self, chain: &mut Chain) -> Result<()> {
        let catalog = bf::load_gameobject_catalog(chain)?;
        for display in [crate::battlefield_boundary::DISPLAY_ID, 5931, 5995, 5991] {
            let path = catalog
                .model_path(display)
                .with_context(|| format!("missing battlefield GO display {display}"))?;
            let model = self.load_model(chain, path)?;
            let raw = chain.read_file(&normalize_model(path))?;
            let m2 = benilla_m2::parse_m2(&mut std::io::Cursor::new(&raw))?;
            let source = m2.model();
            // READY settled -> Closed (147). Its missing-animation arms match
            // benilla scan/sequence.rs go_remap/go_resolve_slot exactly.
            let (requested, frozen) = if source.owns_animation(147) || source.owns_animation(146) {
                (147, false)
            } else if source.owns_animation(148) {
                (148, true)
            } else {
                (0, false)
            };
            let resolved = source
                .playable_animation_lookup
                .get(requested as usize)
                .map_or(requested, |p| p.resolved_id);
            let slot = source
                .animation_lookup
                .get(resolved as usize)
                .copied()
                .filter(|&s| s != u16::MAX)
                .map(usize::from);
            self.world_objects.source.push(json!({"display":display,"path":path,
                "ready_animation":requested,"resolved_animation":resolved,"slot":slot,"frozen":frozen,
                "meshes":self.models[model].meshes.len(),"emitters":self.models[model].emitters.len(),"ribbons":self.models[model].ribbons.len(),"scale":1.0}));
            self.world_objects.models.insert(
                display,
                ObjectModel {
                    model,
                    clock: Clock { slot, frozen },
                },
            );
        }
        Ok(())
    }

    pub(super) fn sync_world_objects(&mut self, snapshot: &Snapshot, ground: &dyn Fn(Vec2) -> f32) {
        let mut desired = BTreeMap::new();
        if snapshot.phase != Phase::Menu {
            for (index, point) in crate::battlefield_boundary::positions(&snapshot.arena)
                .into_iter()
                .enumerate()
            {
                desired.insert(
                    Key::Boundary(index as u64),
                    (crate::battlefield_boundary::DISPLAY_ID, point),
                );
            }
            for rune in &snapshot.runes.pickups {
                desired.insert(
                    Key::Rune(rune.id),
                    (rune.kind.definition().display_id, rune.position),
                );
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
            let Some(source) = self.world_objects.models.get(&display) else {
                continue;
            };
            let (model, clock) = (source.model, source.clock);
            let start = self.instances.len();
            self.spawn(
                model,
                Stage::State,
                Mat4::from_translation(at(point, ground)),
                f32::MAX,
                None,
                None,
                None,
            );
            if self.instances.len() > start {
                let instance = self.instances.last_mut().unwrap();
                instance.world_object = Some(key);
                instance.object_clock = Some(clock);
                // GO geometry is its own object, not spell ground-quad projection.
                instance.ground_anchor = false;
            }
        }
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
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None);
        assert_eq!(
            effects
                .instances
                .iter()
                .filter(|i| matches!(i.world_object, Some(Key::Rune(_))))
                .count(),
            3
        );
        let spawned = effects.spawned_instances;
        effects.sync(&state, &[], 0.1, &|_| 0., &|_, _| None);
        assert_eq!(
            effects.spawned_instances, spawned,
            "persistent GO instances do not re-spawn each frame"
        );
        let frame = effects.frame(Vec3::new(0., 8., 15.), Vec3::ZERO, &|_, _| Vec::new());
        assert!(frame.batches.iter().any(|batch| !batch.indices.is_empty()));
        let ages: Vec<_> = effects.instances.iter().map(|i| i.age).collect();
        state.phase = Phase::Paused;
        effects.sync(&state, &[], 0.1, &|_| 0., &|_, _| None);
        assert_eq!(
            effects.instances.iter().map(|i| i.age).collect::<Vec<_>>(),
            ages
        );
        state.runes.pickups.clear();
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None);
        assert!(!effects
            .instances
            .iter()
            .any(|i| matches!(i.world_object, Some(Key::Rune(_)))));
        state.phase = Phase::Menu;
        effects.sync(&state, &[], 0., &|_| 0., &|_, _| None);
        assert!(!effects.instances.iter().any(|i| i.world_object.is_some()));
        println!(
            "world_objects={}",
            effects.world_objects.report(&effects.instances)
        );
    }
}
