//! Game's explicit unit/GO/channel bindings to the shared source chain runtime.
use anyhow::Result;
use menilla_assets::{
    effects::FxFrame,
    source_attachments::Endpoint,
    spell_visual::{SourceSpellCatalog, SpellVisualDefinition, SpellVisualStage},
};
use menilla_world::effects::chain::{ChainBinding, ChainPlay, ChainRuntime};
use myth::prelude::{Mat4, Vec3};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};
use survivors_core::{Event, Phase, SkillId, Snapshot, SpellBehavior, Vec2};

const MAX_CHAINS: usize = 128;
type Unit = Option<u64>;
type Key = (u32, Unit);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Binding {
    spell_id: u32,
    visual_id: u32,
    stage: SpellVisualStage,
    kit_id: u32,
    source: ChainBinding,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ChainBeams {
    bindings: Vec<Binding>,
    channeled_spells: BTreeSet<u32>,
    #[serde(skip)]
    runtime: ChainRuntime<Unit>,
    #[serde(skip)]
    run_id: Option<u64>,
    #[serde(skip)]
    groups: BTreeMap<Key, VecDeque<Vec<Unit>>>,
    #[serde(skip)]
    targets: BTreeMap<Key, Vec<Unit>>,
    #[serde(skip)]
    current: BTreeMap<Key, Vec<Unit>>,
    #[serde(skip)]
    channels: BTreeMap<Key, Vec<Unit>>,
    #[serde(skip)]
    serial: u32,
    #[serde(skip)]
    unresolved_plays: u64,
}

impl ChainBeams {
    /// Only cold source definitions cross the existing loading Worker.
    pub(super) fn load(
        catalog: &SourceSpellCatalog,
        definitions: impl IntoIterator<Item = Arc<SpellVisualDefinition>>,
        load_texture: &mut dyn FnMut(&str) -> Result<usize>,
    ) -> Result<Self> {
        let mut out = Self::default();
        for definition in definitions {
            if definition.channeled {
                out.channeled_spells.insert(definition.spell_id);
            }
            for stage in [
                SpellVisualStage::Precast,
                SpellVisualStage::Cast,
                SpellVisualStage::Impact,
                SpellVisualStage::State,
                SpellVisualStage::Channel,
            ] {
                let Some(kit) = definition.kit(stage) else {
                    continue;
                };
                for proc in kit.char_procs().filter_map(|proc| proc.as_chain()) {
                    let Some(effect) = catalog.visuals().chain_effect(proc.effect_id) else {
                        continue;
                    };
                    if effect.texture.is_empty() {
                        continue;
                    }
                    let texture = load_texture(&effect.texture)?;
                    out.bindings.push(Binding {
                        spell_id: definition.spell_id,
                        visual_id: definition.visual_id,
                        stage,
                        kit_id: kit.id,
                        source: ChainBinding {
                            effect: effect.clone(),
                            proc,
                            texture,
                            dest_tag: definition.missile_attach,
                        },
                    });
                }
            }
        }
        Ok(out)
    }

    pub(super) fn supports(&self, skill: SkillId) -> bool {
        skill.definition().behavior == SpellBehavior::Chain
            && self.bindings.iter().any(|binding| {
                binding.spell_id == skill.definition().spell_id
                    && binding.stage == SpellVisualStage::Cast
            })
    }
    pub(super) fn clear_run(&mut self) {
        self.runtime.clear();
        self.groups.clear();
        self.targets.clear();
        self.current.clear();
        self.channels.clear();
        self.run_id = None;
        self.serial = 0;
        self.unresolved_plays = 0;
    }
    pub(super) fn source(&self) -> Value {
        json!({"runtime":"menilla-world::effects::chain::ChainRuntime",
            "active_chains":self.runtime.len(),"unresolved_target_plays":self.unresolved_plays,
            "bindings":self.bindings.iter().map(|binding| json!({
                "spell_id":binding.spell_id,"visual_id":binding.visual_id,"kit_id":binding.kit_id,
                "stage":format!("{:?}",binding.stage),"effect_id":binding.source.proc.effect_id,
                "persistent":binding.source.proc.flag,"texture":binding.source.effect.texture
            })).collect::<Vec<_>>()})
    }

    /// Prepare authority facts before ordered play_kit calls. No rendering state
    /// or chain is created here, and delayed damage never supplies bolt timing.
    pub(super) fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        _ground: &dyn Fn(Vec2) -> f32,
        _attachments: &dyn Fn(Unit, Endpoint) -> Option<Mat4>,
    ) {
        if self.run_id != Some(snapshot.run_id) {
            self.clear_run();
            self.run_id = Some(snapshot.run_id);
        }
        self.groups.clear();
        self.targets.clear();
        self.channels.clear();
        self.current.clear();
        if snapshot.phase == Phase::Menu || snapshot.hero.hp <= 0. {
            self.runtime.clear();
            return;
        }
        self.runtime.advance(if snapshot.phase == Phase::Playing {
            dt
        } else {
            0.
        });
        // These channeled Game spells are authoritative target DoTs. Their
        // actual rows, rather than a visual timeout, own the Hold teardown.
        for dot in &snapshot.dot_effects {
            let spell_id = dot.skill.definition().spell_id;
            if dot.remaining > 0. && self.channeled_spells.contains(&spell_id) {
                self.channels
                    .entry((spell_id, None))
                    .or_default()
                    .push(Some(dot.target));
            }
        }
        self.runtime.retain_channels(|caster, spell, target| {
            self.channels
                .get(&(spell, caster))
                .is_some_and(|targets| targets.contains(&target))
        });

        let mut casts = BTreeMap::<Key, usize>::new();
        let mut missiles = BTreeMap::<Key, Vec<Unit>>::new();
        for event in events {
            match event {
                Event::Cast { skill, .. } => {
                    *casts
                        .entry((skill.definition().spell_id, None))
                        .or_default() += 1;
                }
                Event::MissileVisual {
                    skill,
                    target,
                    duration,
                    ..
                } => {
                    let key = (skill.definition().spell_id, None);
                    if skill.definition().behavior == SpellBehavior::Chain {
                        let groups = self.groups.entry(key).or_default();
                        if *duration <= 0. || groups.is_empty() {
                            groups.push_back(Vec::new());
                        }
                        groups.back_mut().unwrap().push(Some(*target));
                    } else {
                        missiles.entry(key).or_default().push(Some(*target));
                    }
                }
                Event::DotApplied { skill, target, .. } => {
                    self.groups
                        .entry((skill.definition().spell_id, None))
                        .or_default()
                        .push_back(vec![Some(*target)]);
                }
                Event::Hit { skill, target, .. } => {
                    self.targets
                        .entry((skill.definition().spell_id, None))
                        .or_default()
                        .push(Some(*target));
                }
                Event::TalentPetCast {
                    skill, target_id, ..
                } => {
                    let caster = super::super::wow_actor_pose::caster_owner(
                        survivors_core::ProjectileCaster::TalentPet,
                    );
                    let key = (skill.definition().spell_id, caster);
                    self.groups
                        .entry(key)
                        .or_default()
                        .push_back(vec![Some(*target_id)]);
                    self.targets.entry(key).or_default().push(Some(*target_id));
                }
                Event::SummonMissile {
                    summon,
                    spell_id,
                    target,
                    ..
                } => {
                    self.groups
                        .entry((*spell_id, Some(*summon)))
                        .or_default()
                        .push_back(vec![Some(*target)]);
                }
                Event::SummonHit {
                    summon,
                    spell_id,
                    target,
                    ..
                } => {
                    self.targets
                        .entry((*spell_id, Some(*summon)))
                        .or_default()
                        .push(Some(*target));
                }
                Event::EnemyHazardHit {
                    owner,
                    spell_id,
                    target,
                    ..
                } => {
                    self.targets
                        .entry((*spell_id, Some(*owner)))
                        .or_default()
                        .push(Some(*target));
                }
                Event::RacialHit {
                    spell_id, target, ..
                }
                | Event::AmuletHit {
                    spell_id, target, ..
                } => {
                    self.targets
                        .entry((*spell_id, None))
                        .or_default()
                        .push(Some(*target));
                }
                _ => {}
            }
        }
        for (key, targets) in missiles {
            let count = casts.get(&key).copied().unwrap_or(0);
            if count == 1 {
                self.groups.entry(key).or_default().push_back(targets);
            } else if count == targets.len() {
                self.groups
                    .entry(key)
                    .or_default()
                    .extend(targets.into_iter().map(|target| vec![target]));
            }
        }
        // Multiple casts without GO target identities cannot safely partition
        // their later contacts. Leave that target fact unavailable, never infer
        // a cast's unit from its target coordinates or nearest enemy.
        self.targets
            .retain(|key, _| casts.get(key).is_none_or(|count| *count <= 1));
        for targets in self.targets.values_mut() {
            let mut seen = BTreeSet::new();
            targets.retain(|target| seen.insert(*target));
        }
    }

    pub(super) fn play_kit(
        &mut self,
        spell_id: u32,
        stage: SpellVisualStage,
        owner: Unit,
        kit_id: u32,
    ) {
        let key = (spell_id, owner);
        let targets = if stage == SpellVisualStage::Cast {
            self.groups
                .get_mut(&key)
                .and_then(VecDeque::pop_front)
                .or_else(|| self.targets.remove(&key))
                .or_else(|| self.channels.get(&key).cloned())
        } else if stage == SpellVisualStage::Precast {
            self.groups.get(&key).and_then(VecDeque::front).cloned()
        } else {
            self.current
                .get(&key)
                .cloned()
                .or_else(|| self.channels.get(&key).cloned())
        };
        let Some(targets) = targets.filter(|targets| !targets.is_empty()) else {
            if self
                .bindings
                .iter()
                .any(|b| b.spell_id == spell_id && b.stage == stage && b.kit_id == kit_id)
            {
                self.unresolved_plays += 1;
            }
            return;
        };
        self.current.insert(key, targets.clone());
        for binding in self
            .bindings
            .iter()
            .filter(|b| b.spell_id == spell_id && b.stage == stage && b.kit_id == kit_id)
        {
            let mut play_targets = targets.clone();
            if binding.source.proc.flag {
                let Some(active) = self.channels.get(&key) else {
                    continue;
                };
                play_targets.retain(|target| active.contains(target));
            }
            if self.runtime.len() == MAX_CHAINS {
                self.runtime.drop_oldest();
            }
            self.serial = self.serial.wrapping_add(1);
            self.runtime.play(ChainPlay {
                spell_id,
                caster: owner,
                targets: play_targets,
                binding: binding.source.clone(),
                seed: 0x9E37_79B9 ^ spell_id.wrapping_mul(2654435761) ^ self.serial,
            });
        }
    }
    pub(super) fn sample_endpoints(
        &mut self,
        attachments: &dyn Fn(Unit, Endpoint) -> Option<Mat4>,
    ) {
        self.runtime.sample_endpoints(&|owner, endpoint| {
            attachments(owner, endpoint).map(|m| m.w_axis.truncate())
        });
    }
    pub(super) fn frame(&mut self, eye: Vec3, target: Vec3) -> FxFrame {
        self.runtime.frame(eye, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use benilla_formats::{ChainEffect, ChainProc};
    use survivors_core::{DotEffectSnapshot, Simulation};

    #[test]
    fn a_non_lightning_kit_uses_confirmed_dot_unit_and_ends_with_that_authority_row() {
        let spell_id = SkillId::DrainLife.definition().spell_id;
        let mut chain = ChainBeams::default();
        chain.channeled_spells.insert(spell_id);
        chain.bindings.push(Binding {
            spell_id,
            visual_id: 1,
            stage: SpellVisualStage::Cast,
            kit_id: 7,
            source: ChainBinding {
                effect: ChainEffect {
                    avg_seg_len: 2.,
                    half_width: 0.5,
                    noise_scale: 0.04,
                    scroll_period_s: -0.5,
                    bolt_life_ms: 1,
                    bolt_stagger_ms: 300,
                    texture: "fixture.blp".into(),
                },
                proc: ChainProc {
                    effect_id: 1,
                    beams: 1,
                    flag: true,
                    ty: 12,
                },
                texture: 0,
                dest_tag: Some(34),
            },
        });
        let mut snapshot = Simulation::new(1).snapshot();
        snapshot.phase = Phase::Playing;
        snapshot.dot_effects.push(DotEffectSnapshot {
            skill: SkillId::DrainLife,
            target: 7,
            remaining: 3.,
            stacks: 1,
        });
        let events = [Event::DotApplied {
            skill: SkillId::DrainLife,
            target: 7,
            position: Vec2::ZERO,
        }];
        let endpoints = |owner, _| {
            Some(Mat4::from_translation(if owner == Some(7) {
                Vec3::new(10., 2., 0.)
            } else {
                Vec3::Y
            }))
        };
        chain.sync(&snapshot, &events, 0., &|_| 0., &endpoints);
        chain.play_kit(spell_id, SpellVisualStage::Cast, None, 7);
        chain.sample_endpoints(&endpoints);
        assert_eq!(chain.runtime.len(), 1);
        assert!(!chain.frame(Vec3::Z * 10., Vec3::ZERO).batches.is_empty());
        chain.sync(&snapshot, &[], 0.1, &|_| 0., &endpoints);
        assert_eq!(
            chain.runtime.len(),
            1,
            "the 1ms art lifetime cannot expire a persistent proc"
        );
        snapshot.dot_effects.clear();
        chain.sync(&snapshot, &[], 0., &|_| 0., &endpoints);
        assert!(
            chain.runtime.is_empty(),
            "teardown follows actual dot removal, while the unit still resolves"
        );
    }
}
