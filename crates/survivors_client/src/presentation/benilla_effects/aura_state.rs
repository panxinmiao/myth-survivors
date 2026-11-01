//! Actual Game occupancy and transforms into the shared source aura-state watch.
use super::*;
use menilla_world::effects::aura_state::{AuraDefinition, AuraEvent, AuraFact, AuraKey};

impl BenillaEffects {
    pub(super) fn visual_spell(&self, id: u32) -> Option<&Spell> {
        self.boss_spells.get(&id).or_else(|| {
            SkillId::RUNTIME
                .iter()
                .find(|skill| skill.definition().spell_id == id)
                .map(|skill| &self.spells[index(*skill)])
        })
    }
    pub(super) fn sync_aura_states(&mut self, snapshot: &Snapshot, ground: &dyn Fn(Vec2) -> f32) {
        let facts = wow_auras::occupied(snapshot)
            .map(|fact| {
                let visual = self.visual_spell(fact.spell_id);
                let definition = visual.and_then(|visual| {
                    visual
                        .definition
                        .as_deref()
                        .and_then(AuraDefinition::from_spell)
                        .or_else(|| {
                            visual
                                .bindings
                                .iter()
                                .any(|b| b.stage == Stage::State)
                                .then_some(AuraDefinition {
                                    effects: true,
                                    ..Default::default()
                                })
                        })
                });
                AuraFact {
                    key: AuraKey {
                        owner: fact.owner,
                        spell_id: fact.spell_id,
                    },
                    definition,
                }
            })
            .collect::<Vec<_>>();
        for event in self.aura_states.sync(facts) {
            match event {
                AuraEvent::Reap(key) => {
                    for instance in &mut self.instances {
                        if instance.aura_state == Some(key)
                            && instance.decay_age.is_none()
                            && !instance.retiring
                        {
                            instance.duration = instance.age;
                            instance.decay_age = Some(0.);
                        }
                    }
                }
                AuraEvent::Begin(key) => {
                    let position = match key.owner {
                        None => Some(snapshot.hero.position),
                        Some(owner) => snapshot
                            .enemies
                            .iter()
                            .find(|e| e.id == owner)
                            .map(|e| e.position),
                    };
                    let Some(position) = position else {
                        continue;
                    };
                    let bindings = self
                        .visual_spell(key.spell_id)
                        .map(|s| s.bindings.clone())
                        .unwrap_or_default();
                    let transform = Mat4::from_translation(at(position, ground));
                    // arm_aura_state_fx emits model Begin directly, not another full
                    // kit play. Sound, body CharProcs and anim pins have their own shared lanes.
                    for binding in bindings.into_iter().filter(|b| b.stage == Stage::State) {
                        let host = menilla_world::effects::host::EffectHost::new(
                            Some(key.owner),
                            binding.effect_id,
                            binding.attachment,
                        );
                        self.replace_slot(host);
                        let attached = (binding.attachment != u16::MAX)
                            .then_some((key.owner, binding.attachment));
                        let start = self.instances.len();
                        self.spawn(
                            binding.model,
                            Stage::State,
                            transform,
                            f32::INFINITY,
                            attached,
                            None,
                            None,
                        );
                        if let Some(instance) = self.instances.get_mut(start) {
                            instance.host = host;
                            instance.aura_state = Some(key);
                        }
                    }
                }
            }
        }
    }
    pub(super) fn impact_state_side_effects(
        &mut self,
        skill: SkillId,
        owner: Option<u64>,
        transform: Mat4,
    ) {
        if let Some(definition) = self.spells[index(skill)].definition.clone() {
            // The unit impact hand-off plays the State kit's non-model legs;
            // its models are owned by the later occupied-slot watch (source play_impact).
            self.kit_side_effects(&definition, Stage::State, transform, Some(owner));
        }
    }
}
