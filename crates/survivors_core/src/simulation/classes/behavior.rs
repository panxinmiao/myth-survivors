//! One behavior executor for every class. Contracts describe source-observed
//! targeting/event order; class hooks only mutate genuinely specialized state.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CastContract {
    /// Shared source Effect dispatcher and per-target cast events.
    Standard,
    /// A complete ranged volley; repeated targets retain the encounter pool.
    Volley,
    /// Source insertion order, including the original empty-cone rejection.
    InsertionArea,
    /// Lowest entity ID resolves equal-density ground placements.
    DenseGround,
    /// One cast event precedes all contacts; execute adjustment is on impact.
    ContactSequence,
    /// An absorb shield has no independently timed buff record.
    AbsorbOnly,
}
impl CastContract {
    pub(super) fn for_skill(id: SkillId) -> Self {
        match id {
            SkillId::Frostbolt
            | SkillId::Fireball
            | SkillId::FireBlast
            | SkillId::ArcaneMissiles
            | SkillId::Pyroblast => Self::Volley,
            SkillId::FrostNova
            | SkillId::ArcaneExplosion
            | SkillId::BlastWave
            | SkillId::ConeOfCold => Self::InsertionArea,
            SkillId::Blizzard | SkillId::Flamestrike => Self::DenseGround,
            SkillId::IceBarrier => Self::AbsorbOnly,
            SkillId::Cleave
            | SkillId::Whirlwind
            | SkillId::ThunderClap
            | SkillId::MortalStrike
            | SkillId::Execute
            | SkillId::DemoralizingShout
            | SkillId::BattleShout
            | SkillId::Bloodthirst
            | SkillId::Rend
            | SkillId::ShieldSlam
            | SkillId::Bloodrage => Self::ContactSequence,
            _ => Self::Standard,
        }
    }
}

impl Simulation {
    pub(in crate::simulation) fn cast_class_skill(
        &mut self,
        id: SkillId,
        hits: &mut Vec<Hit>,
    ) -> bool {
        let s = self.skill(id);
        let contract = CastContract::for_skill(id);
        // Bloodrage is requested by the rage hook, never the normal cooldown
        // scheduler. Its accepted cast is the same self-area behavior executor.
        let behavior = if id == SkillId::Bloodrage {
            SpellBehavior::SelfArea
        } else {
            id.definition().behavior
        };
        if matches!(behavior, SpellBehavior::Reactive | SpellBehavior::Polymorph) {
            return false;
        }
        let fired = if matches!(behavior, SpellBehavior::Barrier | SpellBehavior::Buff) {
            self.cast_buff_behavior(id, &s, contract, hits)
        } else if behavior == SpellBehavior::GroundArea {
            self.cast_ground_behavior(id, &s, contract)
        } else {
            let targets = self.cast_targets(id, &s, behavior, contract);
            if targets.is_empty() {
                return false;
            }
            if matches!(
                contract,
                CastContract::Standard | CastContract::ContactSequence
            ) {
                self.amulet_first_hit(id, targets[0].0);
            }
            let attack = self.class_melee_start(id);
            if contract == CastContract::ContactSequence {
                self.emit_behavior_cast(
                    id,
                    if behavior == SpellBehavior::SelfArea {
                        self.position
                    } else {
                        targets[0].1
                    },
                    s.radius,
                    if id == SkillId::Rend { s.duration } else { 0.5 },
                );
                self.warrior_cast_started(id, targets[0].0);
            }
            match behavior {
                SpellBehavior::Totem => {
                    self.class_place_totem(id, &s, hits);
                    self.class_cast_visual(id, self.position, &s);
                }
                SpellBehavior::SelfArea | SpellBehavior::Cone => {
                    self.cast_area_behavior(id, &s, behavior, contract, targets, attack, hits);
                }
                SpellBehavior::TargetDot => {
                    self.cast_dot_behavior(id, &s, contract, targets);
                }
                SpellBehavior::Chain => self.cast_chain_behavior(id, &s, targets, hits),
                SpellBehavior::Melee | SpellBehavior::Execute => {
                    for (target, point) in targets {
                        let bonus = if behavior == SpellBehavior::Execute
                            && contract != CastContract::ContactSequence
                        {
                            self.enemies
                                .iter()
                                .find(|e| e.id == target)
                                .map_or(1., |e| if e.hp < e.max_hp * 0.3 { 2. } else { 1. })
                        } else {
                            1.
                        };
                        self.class_hit(id, target, s.damage * bonus, attack, hits);
                        if contract == CastContract::ContactSequence {
                            self.warrior_cast_contact(id, target, &s);
                        } else {
                            self.class_cast_visual(id, point, &s);
                        }
                    }
                }
                _ => self.cast_projectile_behavior(id, &s, contract, targets, attack, hits),
            }
            if contract == CastContract::ContactSequence {
                self.warrior_cast_finished(id);
            }
            true
        };
        if fired && contract == CastContract::Standard {
            self.class_cast_triggers(id, hits);
        }
        fired
    }

    fn emit_behavior_cast(&mut self, id: SkillId, target: Vec2, radius: f32, duration: f32) {
        self.events.push(Event::Cast {
            skill: id,
            origin: self.position,
            target,
            radius,
            duration,
        });
    }

    fn cast_buff_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        contract: CastContract,
        hits: &mut Vec<Hit>,
    ) -> bool {
        if id == SkillId::BattleShout {
            self.warrior_begin_shout(s);
            self.emit_behavior_cast(id, self.position, 0., s.duration);
            return true;
        }
        if matches!(id, SkillId::IceBarrier | SkillId::PowerWordShield) {
            let same_shield_active = if self.config.race_id == RaceId::Dwarf {
                self.classes
                    .buffs
                    .iter()
                    .any(|buff| buff.skill == id && buff.until > self.ticks)
                    || (contract == CastContract::AbsorbOnly && self.racial_class_shield_active())
            } else {
                self.hero_shield > 0.
            };
            if same_shield_active {
                return false;
            }
            if !self.racial_replace_class_shield(s.absorb) {
                self.hero_shield = s.absorb;
            }
            self.classes.absorb_aura = (contract == CastContract::AbsorbOnly).then_some(id);
            self.amulet_shield_created(s.absorb);
            if contract == CastContract::AbsorbOnly {
                self.emit_behavior_cast(id, self.position, 0., s.duration);
                return true;
            }
            self.classes.buffs.retain(|b| b.skill != id);
            self.classes.buffs.push(Buff {
                skill: id,
                until: self.ticks + seconds_to_ticks(s.duration),
                strength: s.absorb,
                next: 0,
                total: s.duration,
            });
        } else if id.definition().status == 6 {
            if self.hp > self.max_hp() * 0.85 {
                return false;
            }
            if s.duration <= 0. {
                self.class_heal(self.max_hp() * s.status_amount, hits);
            } else {
                self.classes.buffs.retain(|b| b.skill != id);
                self.classes.buffs.push(Buff {
                    skill: id,
                    until: self.ticks + seconds_to_ticks(s.duration),
                    strength: self.max_hp() * s.status_amount,
                    next: self.ticks + 1,
                    total: s.duration,
                });
            }
        } else {
            if id.definition().status == 12 && self.hp >= self.max_hp() * 0.35 {
                return false;
            }
            self.classes.buffs.retain(|b| b.skill != id);
            self.classes.buffs.push(Buff {
                skill: id,
                until: self.ticks + seconds_to_ticks(s.duration),
                strength: s.status_amount,
                next: self.ticks + 1,
                total: s.duration,
            });
        }
        self.class_cast_visual(id, self.position, s);
        true
    }

    fn cast_ground_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        contract: CastContract,
    ) -> bool {
        let Some(target) = self.cast_ground_target(id, s, contract) else {
            return false;
        };
        let area_id = self.serial();
        self.areas.push(Area {
            id: area_id,
            skill: id,
            position: target,
            radius: s.radius,
            remaining: s.duration + 0.3,
            duration: s.duration + 0.3,
            age_ticks: 0,
            lifetime_ticks: seconds_to_ticks(s.duration + 0.3).max(1) as u32,
            pulse_interval_seconds: if contract == CastContract::DenseGround {
                s.tick_interval
            } else {
                s.tick_interval.max(FIXED_DT)
            },
            pulse_count: if contract == CastContract::DenseGround {
                (s.duration / s.tick_interval).round().max(1.) as u32
            } else {
                s.periodic_ticks.max(1)
            },
            pulses_fired: 0,
            damage: s.damage,
        });
        if contract == CastContract::DenseGround {
            self.emit_behavior_cast(id, target, s.radius, s.duration);
        } else {
            self.class_cast_visual(id, target, s);
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn cast_area_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        behavior: SpellBehavior,
        contract: CastContract,
        targets: Vec<(EntityId, Vec2)>,
        attack: Option<u64>,
        hits: &mut Vec<Hit>,
    ) {
        let (sin, cos) = self.locomotion.facing.sin_cos();
        let facing = Vec2::new(-sin, -cos);
        for (target, point) in targets {
            if behavior == SpellBehavior::Cone && contract != CastContract::InsertionArea {
                let delta = point - self.position;
                let norm = delta.normalized();
                if !(delta.length() <= s.range
                    && delta.length() > 0.01
                    && norm.x * facing.x + norm.z * facing.z > 0.5)
                {
                    continue;
                }
            }
            self.class_hit(id, target, s.damage, attack, hits);
            if contract == CastContract::ContactSequence {
                self.warrior_cast_contact(id, target, s);
            }
        }
        if contract != CastContract::ContactSequence {
            let target = if behavior == SpellBehavior::Cone {
                self.position + facing * s.range
            } else {
                self.position
            };
            if contract == CastContract::InsertionArea {
                self.emit_behavior_cast(id, target, s.radius, 0.7);
            } else {
                self.class_cast_visual(id, target, s);
            }
        }
    }

    fn cast_dot_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        contract: CastContract,
        targets: Vec<(EntityId, Vec2)>,
    ) {
        for (target, point) in targets {
            if contract == CastContract::ContactSequence {
                self.warrior_apply_rend(id, target, s);
                continue;
            }
            let speed = source_pet_missile_speed(id.definition().spell_id);
            if speed > 0. {
                let duration = point.distance(self.position) / speed;
                let serial = self.serial();
                self.classes.pending_dots.push(PendingDot {
                    id: serial,
                    target,
                    skill: id,
                    damage: s.damage,
                    seconds: s.duration,
                    interval: s.tick_interval,
                    due: self.ticks + seconds_to_ticks(duration).max(1),
                });
                self.events.push(Event::MissileVisual {
                    id: serial,
                    skill: id,
                    origin: self.position,
                    target,
                    target_position: point,
                    duration,
                });
            } else {
                self.class_dot(id, target, s.damage, s.duration, s.tick_interval, false);
            }
            self.class_cast_visual(id, point, s);
        }
    }

    fn cast_projectile_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        contract: CastContract,
        targets: Vec<(EntityId, Vec2)>,
        attack: Option<u64>,
        hits: &mut Vec<Hit>,
    ) {
        for (index, (target, point)) in targets.into_iter().enumerate() {
            let (damage, critical) = self.roll_damage(s.damage);
            if id == SkillId::FireBlast && index > 0 {
                let delay = index as f32 * 0.12 + FIXED_DT;
                let serial = self.serial();
                self.projectiles.push(Projectile {
                    caster: ProjectileCaster::Hero,
                    id: serial,
                    skill: id,
                    radius: 0.,
                    target,
                    origin: self.position,
                    target_position: point,
                    remaining: delay,
                    total: delay,
                    released: true,
                    damage,
                    critical,
                });
                continue;
            }
            if s.projectile_speed > 0. && id != SkillId::FireBlast {
                let delay = (point.distance(self.position) / s.projectile_speed).max(FIXED_DT);
                let serial = self.serial();
                self.projectiles.push(Projectile {
                    caster: ProjectileCaster::Hero,
                    id: serial,
                    skill: id,
                    radius: s.radius,
                    target,
                    origin: self.position,
                    target_position: point,
                    remaining: delay
                        + if id == SkillId::ArcaneMissiles {
                            index as f32 * 0.12
                        } else {
                            0.
                        },
                    total: delay,
                    released: id != SkillId::ArcaneMissiles || index == 0,
                    damage,
                    critical,
                });
                if id == SkillId::ArcaneMissiles {
                    self.events.push(Event::MissileVisual {
                        id: serial,
                        skill: id,
                        origin: self.position,
                        target,
                        target_position: point,
                        duration: delay,
                    });
                }
                if contract == CastContract::Volley {
                    if id != SkillId::ArcaneMissiles || index == 0 {
                        self.emit_behavior_cast(id, point, s.radius, delay);
                    }
                } else {
                    self.class_cast_visual(id, point, s);
                }
            } else {
                hits.push(Hit {
                    attack_id: attack,
                    target,
                    skill: id,
                    damage,
                    critical,
                });
                if contract == CastContract::Volley {
                    self.emit_behavior_cast(id, point, 0., 0.5);
                } else {
                    self.class_cast_visual(id, point, s);
                }
            }
        }
    }

    fn cast_chain_behavior(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        targets: Vec<(EntityId, Vec2)>,
        hits: &mut Vec<Hit>,
    ) {
        let mut origin = self.position;
        let mut target = Some(targets[0]);
        let mut used = Vec::new();
        let falloff = if self.class_effects().iter().any(|(_, e, _)| e.tag == 23) {
            1.0_f32
        } else {
            0.92_f32
        };
        for bounce in 0..s.target_count.max(1) {
            let Some((enemy, point)) = target else { break };
            used.push(enemy);
            let serial = self.serial();
            let delay = bounce as f32 * 0.08;
            self.events.push(Event::MissileVisual {
                id: serial,
                skill: id,
                origin,
                target: enemy,
                target_position: point,
                duration: delay,
            });
            let (damage, critical) = self.roll_damage(s.damage * falloff.powi(bounce as i32));
            let hit = Hit {
                skill: id,
                target: enemy,
                damage,
                critical,
                attack_id: None,
            };
            if bounce == 0 {
                hits.push(hit);
            } else {
                self.classes.pending_hits.push(PendingClassHit {
                    id: serial,
                    due: self.ticks + seconds_to_ticks(delay).max(1),
                    hit,
                });
            }
            origin = point;
            target = self
                .class_targets(point, s.radius, 0)
                .into_iter()
                .filter(|(next, _)| !used.contains(next))
                .min_by(|a, b| a.1.distance(point).total_cmp(&b.1.distance(point)));
        }
        self.class_cast_visual(id, targets[0].1, s);
    }
}
