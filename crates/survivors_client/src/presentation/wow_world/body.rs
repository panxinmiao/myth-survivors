//! Only the Game's actual aura identities/lifetimes are projected here.
//! Source slot order, pins, body nodes and animation requests live in Menilla.
use super::WowWorld;
use menilla_assets::{
    source_auras::StateKit,
    spell_visual::{SpellVisualDefinition, SpellVisualStage},
};
use myth::prelude::{Scene, Vec3};
use std::{collections::BTreeMap, sync::Arc};
use survivors_core::{Phase, Snapshot};

impl WowWorld {
    /// The active displayed body supplies source bounds and its actual root
    /// transform. Missing source bodies leave the pure query's minimum reach.
    pub(crate) fn hero_room_reach(&self, engine: &myth::prelude::Engine) -> Option<f32> {
        let actor = self.hero_form.as_ref().or(self.hero.as_ref())?;
        self.source_renderer
            .body_room_reach(engine.scene_manager.active_scene()?, actor.root)
    }

    pub(super) fn sync_source_conform(&mut self, scene: &mut Scene, dt: f32) {
        let mut errors = Vec::new();
        let source = &self.source_scene;
        let mut apply =
            |root: myth::prelude::NodeHandle,
             body: &mut menilla_world::runtime::source_body_state::SourceBodyState,
             pose: Option<&menilla_world::runtime::actor_pose::ActorPoseHandle>| {
                if !body.needs_conform() {
                    return;
                }
                let Some(pose) = pose else { return };
                let Some(world) =
                    menilla_world::runtime::source_visibility::live_world(scene, root)
                else {
                    return;
                };
                let feet = Vec3::from(world.translation);
                let normal = source
                    .cast_ground_hit(feet + Vec3::Y * 2., 6.)
                    .map(|hit| hit.normal);
                // These host actor drivers are not parked by a separate LOD owner.
                match body.conform(scene, root, normal, dt, false) {
                    Ok(carrier) => pose.set_conform_carrier(carrier),
                    Err(error) => errors.push(format!("source conform: {error:#}")),
                }
            };
        if let Some(hero) = &mut self.hero {
            apply(hero.root, &mut hero.body, self.hero_pose.as_ref());
        }
        for actor in self
            .enemies
            .values_mut()
            .chain(self.summons.values_mut())
            .chain(self.talent_pet.iter_mut())
            .chain(self.hero_form.iter_mut())
            .chain(self.corpses.values_mut().map(|corpse| &mut corpse.actor))
        {
            apply(
                actor.root,
                &mut actor.body,
                actor.source_animation.as_ref().map(|(pose, _)| pose),
            );
        }
        if let Some(error) = errors.into_iter().next() {
            self.load_error = Some(error);
        }
    }
}

#[derive(Default)]
pub(super) struct BodySlots(BTreeMap<Option<u64>, Vec<(u32, StateKit)>>);
impl BodySlots {
    pub(super) fn from_snapshot(
        snapshot: &Snapshot,
        definitions: &BTreeMap<u32, Arc<SpellVisualDefinition>>,
    ) -> Self {
        let mut slots = Self::default();
        if snapshot.phase == Phase::Menu {
            return slots;
        }
        let mut add = |owner: Option<u64>, spell: u32| {
            if let Some(kit) = definitions
                .get(&spell)
                .and_then(|definition| definition.kit(SpellVisualStage::State))
            {
                slots
                    .0
                    .entry(owner)
                    .or_default()
                    .push((spell, StateKit::from_definition(kit)));
            }
        };
        // The common Game fact adapter preserves occupied-slot order; Menilla
        // reaps removed slots before it applies StateKit nodes to new slots.
        for aura in crate::presentation::wow_auras::occupied(snapshot) {
            add(aura.owner, aura.spell_id);
        }
        slots
    }
    pub fn get(&self, owner: Option<u64>) -> &[(u32, StateKit)] {
        self.0.get(&owner).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menilla_assets::spell_visual::KitDefinition;
    #[test]
    fn source_body_reads_core_absorb_identity_instead_of_replaying_casts() {
        let mut snapshot = survivors_core::Simulation::new(17).snapshot();
        snapshot.phase = Phase::Playing;
        snapshot.hero.shield = 20.;
        let spell = survivors_core::SkillId::IceBarrier.definition().spell_id;
        let definitions = BTreeMap::from([(
            spell,
            Arc::new(SpellVisualDefinition {
                spell_id: spell,
                kits: vec![KitDefinition {
                    stage: SpellVisualStage::State,
                    id: 1,
                    animation_id: Some(0),
                    sound: None,
                    shake: None,
                    effects: vec![],
                    char_proc_slots: [None; 4],
                }],
                ..Default::default()
            }),
        )]);
        assert!(BodySlots::from_snapshot(&snapshot, &definitions)
            .get(None)
            .is_empty());
        snapshot.hero.absorb_aura_spell_id = Some(spell);
        assert_eq!(
            BodySlots::from_snapshot(&snapshot, &definitions).get(None)[0].0,
            spell
        );
        // An unrelated pool can remain after the named class shield is removed.
        snapshot.hero.absorb_aura_spell_id = None;
        assert!(BodySlots::from_snapshot(&snapshot, &definitions)
            .get(None)
            .is_empty());
    }
}
