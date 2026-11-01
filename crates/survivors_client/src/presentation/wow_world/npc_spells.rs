//! Survivors cast/GO/confirmed-hit facts over shared source spell definitions.
//! Holds expire/cancel from core state; an elapsed deadline never emits a GO.
use super::*;
use menilla_assets::spell_visual::{
    AnimationIntent, SpellVisualDefinition, SpellVisualStage as Stage,
};

#[derive(Clone)]
struct Cast {
    root: NodeHandle,
    spell: u32,
    until: f32,
    from_snapshot: bool,
    channel: bool,
}
#[derive(Default)]
pub(super) struct NpcSpells {
    casts: BTreeMap<u64, Cast>,
}
#[derive(Default)]
pub(super) struct Frame {
    pub hold: Option<u16>,
    pub intents: Vec<AnimationIntent>,
    pub melee: bool,
    pub casting: bool,
}
impl NpcSpells {
    pub fn clear(&mut self) {
        self.casts.clear();
    }
    pub fn retain(&mut self, live: &BTreeSet<u64>) {
        self.casts.retain(|id, _| live.contains(id));
    }
    pub fn frame(
        &mut self,
        enemy: &survivors_core::EnemySnapshot,
        root: NodeHandle,
        snapshot: &Snapshot,
        events: &[Event],
        definitions: &BTreeMap<u32, Arc<SpellVisualDefinition>>,
    ) -> Frame {
        let mut frame = Frame::default();
        if enemy.hp <= 0.
            || enemy.polymorph_remaining > 0.
            || snapshot.phase == Phase::Menu
            || snapshot.result.is_some()
            || snapshot.guardians.lairs.iter().any(|lair| {
                lair.entity_id == Some(enemy.id)
                    && lair.status != survivors_core::GuardianStatus::Awake
            })
        {
            self.casts.remove(&enemy.id);
            return frame;
        }
        if self
            .casts
            .get(&enemy.id)
            .is_some_and(|cast| cast.root != root)
        {
            self.casts.remove(&enemy.id);
        }
        let mut released = BTreeSet::new();
        for event in events {
            match *event {
                Event::BossAction {
                    id,
                    kind: survivors_core::BossActionKind::Cast,
                    spell_id,
                    cast_time,
                    ..
                }
                | Event::EnemyCastStarted {
                    id,
                    spell_id,
                    cast_time,
                    ..
                } if id == enemy.id => {
                    if cast_time > 0. {
                        self.casts.insert(
                            id,
                            Cast {
                                root,
                                spell: spell_id,
                                until: snapshot.elapsed + cast_time,
                                from_snapshot: enemy
                                    .casting
                                    .as_ref()
                                    .is_some_and(|cast| cast.spell_id == spell_id),
                                channel: false,
                            },
                        );
                    } else {
                        self.casts.remove(&id);
                        release(&mut frame, &mut released, definitions, spell_id);
                    }
                }
                Event::BossAction {
                    id,
                    kind: survivors_core::BossActionKind::Charge,
                    ..
                } if id == enemy.id => {
                    self.casts.remove(&id);
                }
                Event::EnemyHazardTriggered {
                    owner,
                    spell_id,
                    active_remaining,
                    ..
                } if owner == enemy.id => {
                    self.casts.remove(&owner);
                    release(&mut frame, &mut released, definitions, spell_id);
                    if definitions
                        .get(&spell_id)
                        .is_some_and(|definition| definition.channeled)
                        && active_remaining > 0.
                    {
                        self.casts.insert(
                            owner,
                            Cast {
                                root,
                                spell: spell_id,
                                until: snapshot.elapsed + active_remaining,
                                from_snapshot: false,
                                channel: true,
                            },
                        );
                    }
                }
                Event::EnemyAttack { id, .. } if id == enemy.id => {
                    // The core's ranged completion is an accepted EnemyAttack;
                    // only an actual remembered cast gives it a spell identity.
                    if let Some(cast) = self.casts.get(&id).filter(|cast| !cast.channel).cloned() {
                        self.casts.remove(&id);
                        release(&mut frame, &mut released, definitions, cast.spell);
                    } else {
                        frame.melee = true;
                    }
                }
                _ => {}
            }
            let hit_spell = match *event {
                Event::Hit { target, skill, .. } if target == enemy.id => {
                    Some(skill.definition().spell_id)
                }
                Event::RacialHit {
                    target, spell_id, ..
                }
                | Event::AmuletHit {
                    target, spell_id, ..
                }
                | Event::EnemyHazardHit {
                    target, spell_id, ..
                } if target == enemy.id => Some(spell_id),
                _ => None,
            };
            if let Some(spell) = hit_spell {
                if let Some(definition) = definitions.get(&spell) {
                    // A confirmed contact reaches Impact. State belongs to its
                    // real aura add edge, never to every damage notification.
                    if let Some(intent) = definition
                        .kit(Stage::Impact)
                        .and_then(|kit| kit.animation_intent())
                    {
                        frame.intents.push(intent);
                    }
                }
            }
        }
        if let Some(cast) = &enemy.casting {
            if !released.contains(&cast.spell_id) {
                self.casts.insert(
                    enemy.id,
                    Cast {
                        root,
                        spell: cast.spell_id,
                        until: snapshot.elapsed + cast.remaining,
                        from_snapshot: true,
                        channel: false,
                    },
                );
            }
        }
        if let Some(cast) = self.casts.get(&enemy.id) {
            let active_channel = cast.channel
                && snapshot.enemy_hazards.iter().any(|hazard| {
                    hazard.owner == enemy.id
                        && hazard.spell_id == cast.spell
                        && hazard.active
                        && hazard.active_remaining > 0.
                });
            let cancelled = (cast.from_snapshot && enemy.casting.is_none())
                || (!cast.from_snapshot
                    && !cast.channel
                    && snapshot
                        .boss_combat
                        .iter()
                        .any(|boss| boss.id == enemy.id && boss.casting_remaining <= 0.))
                || (!cast.channel
                    && snapshot.guardians.lairs.iter().any(|lair| {
                        lair.entity_id == Some(enemy.id)
                            && (lair.casting_remaining <= 0.
                                || lair.status != survivors_core::GuardianStatus::Awake)
                    }));
            let active =
                !cancelled && (active_channel || (!cast.channel && snapshot.elapsed < cast.until));
            frame.casting = active;
            if active {
                frame.hold = definitions.get(&cast.spell).and_then(|definition| {
                    if cast.channel {
                        definition.channel_animation()
                    } else {
                        definition.precast_animation()
                    }
                });
            }
            if cancelled
                || (cast.channel && !active_channel)
                || (!cast.channel && snapshot.elapsed >= cast.until)
            {
                self.casts.remove(&enemy.id);
            }
        }
        frame
    }
}
fn release(
    frame: &mut Frame,
    released: &mut BTreeSet<u32>,
    definitions: &BTreeMap<u32, Arc<SpellVisualDefinition>>,
    spell: u32,
) {
    if !released.insert(spell) {
        return;
    }
    if let Some(intent) = definitions
        .get(&spell)
        .and_then(|definition| definition.kit(Stage::Cast))
        .and_then(|kit| kit.animation_intent())
    {
        frame.intents.push(intent);
    }
}

impl WowWorld {
    pub(crate) fn drain_npc_combat_events(
        &mut self,
        engine: &Engine,
    ) -> Vec<menilla_world::sound::combat::CombatAnimationEvent> {
        let scene = engine.scene_manager.active_scene();
        let mut out = Vec::new();
        // These content actors use their own spell/result audio bindings, not
        // EnemyAttack identities. Still retire their unbound combat markers.
        for actor in self.summons.values().chain(self.talent_pet.iter()) {
            if let Some((pose, _)) = &actor.source_animation {
                let _ = pose.drain_cast_events();
            }
        }
        // Drain hidden and detached bodies too, so stale markers cannot replay.
        for (&attacker, actor) in self
            .enemies
            .iter()
            .chain(self.corpses.iter().map(|(id, corpse)| (id, &corpse.actor)))
        {
            let Some((pose, _)) = &actor.source_animation else {
                continue;
            };
            for event in pose.drain_cast_events() {
                if !matches!(
                    &event.ident,
                    b"$CSS" | b"$AH0" | b"$AH1" | b"$AH2" | b"$AH3" | b"$CAH"
                ) {
                    continue;
                }
                let Some(scene) =
                    scene.filter(|scene| source_sounds::owner_visible(scene, actor.root))
                else {
                    continue;
                };
                let Some(position) = menilla_assets::source_attachments::event_point(
                    scene,
                    actor.root,
                    event.bone,
                    event.offset,
                    event.source_point,
                ) else {
                    continue;
                };
                out.push(menilla_world::sound::combat::CombatAnimationEvent {
                    attacker,
                    instance: event.instance,
                    ident: event.ident,
                    position: position.to_array(),
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menilla_assets::spell_visual::KitDefinition;
    #[test]
    fn deadline_only_cancels_hold_and_actual_go_keeps_stand_without_a_melee_substitute() {
        let mut snapshot = survivors_core::Simulation::new(17).snapshot();
        snapshot.phase = Phase::Playing;
        let mut enemy = survivors_core::EnemySnapshot {
            id: 71,
            level: 1,
            position: CoreVec2::ZERO,
            hp: 20.,
            max_hp: 20.,
            radius: 1.,
            boss: false,
            boss_id: None,
            archetype_id: 601,
            elite: false,
            casting: Some(survivors_core::EnemyCastSnapshot {
                spell_id: 133,
                remaining: 2.,
                total: 2.,
            }),
            attack_range: 1.,
            attack_cooldown_remaining: 0.,
            speed: 1.,
            root_remaining: 0.,
            slow_remaining: 0.,
            polymorph_remaining: 0.,
        };
        let kit = |stage, animation_id| KitDefinition {
            stage,
            id: 1,
            animation_id: Some(animation_id),
            sound: None,
            shake: None,
            effects: vec![],
            char_proc_slots: [None; 4],
        };
        let definitions = BTreeMap::from([(
            133,
            Arc::new(SpellVisualDefinition {
                spell_id: 133,
                kits: vec![
                    kit(Stage::Precast, 52),
                    kit(Stage::Cast, 0),
                    kit(Stage::Impact, 8),
                    kit(Stage::State, 0),
                ],
                ..Default::default()
            }),
        )]);
        let start = Event::EnemyCastStarted {
            id: 71,
            spell_id: 133,
            position: CoreVec2::ZERO,
            target: CoreVec2::ZERO,
            cast_time: 2.,
        };
        let root = NodeHandle::default();
        let mut state = NpcSpells::default();
        let frame = state.frame(&enemy, root, &snapshot, &[start.clone()], &definitions);
        assert_eq!(frame.hold, Some(52));
        assert!(frame.intents.is_empty());
        snapshot.elapsed = 3.;
        enemy.casting = None;
        let frame = state.frame(&enemy, root, &snapshot, &[], &definitions);
        assert_eq!(frame.hold, None);
        assert!(
            frame.intents.is_empty(),
            "timeout cannot invent a SpellGo/release"
        );
        snapshot.elapsed = 0.;
        enemy.casting = Some(survivors_core::EnemyCastSnapshot {
            spell_id: 133,
            remaining: 2.,
            total: 2.,
        });
        state.frame(&enemy, root, &snapshot, &[start.clone()], &definitions);
        enemy.casting = None;
        let go = Event::EnemyHazardTriggered {
            id: 8,
            owner: 71,
            spell_id: 133,
            position: CoreVec2::ZERO,
            direction: CoreVec2::ZERO,
            shape: survivors_core::HazardShape::Circle { radius: 2. },
            active_remaining: 0.,
        };
        let frame = state.frame(&enemy, root, &snapshot, &[go], &definitions);
        assert_eq!(
            frame.intents,
            vec![AnimationIntent::Play(0)],
            "Stand is authored, not absent"
        );
        assert!(!frame.melee, "a spell GO is never a guessed Attack/Swing");
        // Guardians publish EnemyCastStarted too, but the active core timer is
        // in their lair/hazard lane, not EnemySnapshot::casting.
        snapshot.guardians.lairs = vec![survivors_core::GuardianLairSnapshot {
            index: 0,
            archetype_id: enemy.archetype_id,
            position: CoreVec2::ZERO,
            entity_id: Some(enemy.id),
            status: survivors_core::GuardianStatus::Awake,
            respawn_seconds: 0.,
            casting_remaining: 2.,
        }];
        let frame = state.frame(&enemy, root, &snapshot, &[start], &definitions);
        assert_eq!(
            frame.hold,
            Some(52),
            "real Guardian start holds despite enemy.casting=None"
        );
        assert!(frame.intents.is_empty());
        snapshot.guardians.lairs[0].casting_remaining = 0.;
        let frame = state.frame(&enemy, root, &snapshot, &[], &definitions);
        assert_eq!(
            frame.hold, None,
            "Guardian's actual lair cancellation clears hold"
        );
        assert!(
            frame.intents.is_empty(),
            "cancellation cannot synthesize release"
        );
        let hit = Event::EnemyHazardHit {
            owner: 72,
            target: enemy.id,
            spell_id: 133,
            position: CoreVec2::ZERO,
            damage: 1.,
        };
        let frame = state.frame(&enemy, root, &snapshot, &[hit], &definitions);
        assert_eq!(
            frame.intents,
            vec![AnimationIntent::Wound],
            "contact plays Impact only; no invented State aura add edge"
        );
    }
}
