//! Only the Game's actual aura identities/lifetimes are projected here.
//! Source slot order, pins, body nodes and animation requests live in Menilla.
use menilla_assets::{
    source_auras::StateKit,
    spell_visual::{SpellVisualDefinition, SpellVisualStage},
};
use std::{collections::BTreeMap, sync::Arc};
use survivors_core::{Event, Phase, SkillId, Snapshot};

#[derive(Default)]
pub(super) struct BodyAuras {
    run: Option<u64>,
    ice_barrier: bool,
}
impl BodyAuras {
    pub fn slots(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        definitions: &BTreeMap<u32, Arc<SpellVisualDefinition>>,
    ) -> BodySlots {
        if self.run != Some(snapshot.run_id) {
            self.run = Some(snapshot.run_id);
            self.ice_barrier = false;
        }
        if snapshot.hero.shield <= 0. || snapshot.hero.hp <= 0. || snapshot.phase == Phase::Menu {
            self.ice_barrier = false;
        } else if events.iter().any(|e| {
            matches!(
                e,
                Event::Cast {
                    skill: SkillId::IceBarrier,
                    ..
                }
            )
        }) {
            self.ice_barrier = true;
        }
        BodySlots::from_snapshot(snapshot, definitions, self.ice_barrier)
    }
}

#[derive(Default)]
pub(super) struct BodySlots(BTreeMap<Option<u64>, Vec<(u32, StateKit)>>);
impl BodySlots {
    fn from_snapshot(
        snapshot: &Snapshot,
        definitions: &BTreeMap<u32, Arc<SpellVisualDefinition>>,
        ice_barrier: bool,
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
        // Stable host collections are occupied slots, not a sort by spell id or
        // a reconstructed aura timer. Menilla reaps before adding new slots.
        for mark in &snapshot.class_marks {
            if snapshot
                .enemies
                .iter()
                .any(|e| e.id == mark.target && e.hp > 0.)
            {
                add(Some(mark.target), mark.skill.definition().spell_id);
            }
        }
        for dot in &snapshot.dot_effects {
            if dot.remaining > 0.
                && snapshot
                    .enemies
                    .iter()
                    .any(|e| e.id == dot.target && e.hp > 0.)
            {
                add(Some(dot.target), dot.skill.definition().spell_id);
            }
        }
        for aura in &snapshot.enemy_auras {
            if aura.remaining > 0.
                && snapshot
                    .enemies
                    .iter()
                    .any(|e| e.id == aura.owner && e.hp > 0.)
            {
                add(Some(aura.owner), aura.spell_id);
            }
        }
        if snapshot.hero.hp > 0. {
            for buff in &snapshot.class_buffs {
                if buff.remaining > 0. {
                    add(None, buff.skill.definition().spell_id);
                }
            }
            if ice_barrier {
                add(None, SkillId::IceBarrier.definition().spell_id);
            }
            if let Some(spell) = snapshot.hero.form_spell_id {
                add(None, spell);
            }
        }
        for enemy in &snapshot.enemies {
            if enemy.hp > 0. && enemy.polymorph_remaining > 0. {
                add(Some(enemy.id), SkillId::Polymorph.definition().spell_id);
            }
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
    fn shield_amount_alone_does_not_invent_an_ice_barrier_aura() {
        let mut snapshot = survivors_core::Simulation::new(17).snapshot();
        snapshot.phase = Phase::Playing;
        snapshot.hero.shield = 20.;
        let spell = SkillId::IceBarrier.definition().spell_id;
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
        let mut state = BodyAuras::default();
        assert!(state
            .slots(&snapshot, &[], &definitions)
            .get(None)
            .is_empty());
        let cast = Event::Cast {
            skill: SkillId::IceBarrier,
            origin: survivors_core::Vec2::ZERO,
            target: survivors_core::Vec2::ZERO,
            radius: 0.,
            duration: 0.,
        };
        assert_eq!(
            state.slots(&snapshot, &[cast], &definitions).get(None)[0].0,
            spell
        );
        assert_eq!(
            state.slots(&snapshot, &[], &definitions).get(None)[0].0,
            spell
        );
        snapshot.hero.shield = 0.;
        assert!(state
            .slots(&snapshot, &[], &definitions)
            .get(None)
            .is_empty());
        snapshot.hero.shield = 20.;
        assert!(state
            .slots(&snapshot, &[], &definitions)
            .get(None)
            .is_empty());
    }
}
