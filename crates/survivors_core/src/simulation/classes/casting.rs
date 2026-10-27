//! Simulation casting rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn class_targets(
        &self,
        origin: Vec2,
        range: f32,
        count: u32,
    ) -> Vec<(EntityId, Vec2)> {
        let mut targets: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                    && e.position.distance(origin) <= range + e.radius
            })
            .map(|e| {
                (
                    e.id,
                    e.position,
                    e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake),
                    e.elite,
                    e.position.distance(origin),
                )
            })
            .collect();
        targets.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.3.cmp(&a.3))
                .then(a.4.total_cmp(&b.4))
                .then(a.0.cmp(&b.0))
        });
        if count > 0 {
            targets.truncate(count as usize)
        }
        targets.into_iter().map(|(id, p, ..)| (id, p)).collect()
    }

    pub(super) fn class_cast_visual(&mut self, id: SkillId, target: Vec2, s: &SkillSnapshot) {
        self.events.push(Event::Cast {
            skill: id,
            origin: self.position,
            target,
            radius: s.radius,
            duration: if s.duration > 0. { s.duration } else { 0.5 },
        });
    }

    pub(super) fn class_hit(
        &mut self,
        id: SkillId,
        target: EntityId,
        damage: f32,
        attack: Option<u64>,
        hits: &mut Vec<Hit>,
    ) {
        let (damage, critical) = self.roll_damage(damage);
        hits.push(Hit {
            attack_id: attack,
            target,
            skill: id,
            damage,
            critical,
        });
    }

    pub(super) fn class_melee_start(&mut self, id: SkillId) -> Option<u64> {
        if !matches!(
            id.definition().behavior,
            SpellBehavior::Melee | SpellBehavior::Execute
        ) && !matches!(id, SkillId::BladeFlurry | SkillId::Swipe)
        {
            return None;
        }
        self.melee.next_attack += 1;
        let attack = self.melee.next_attack;
        self.melee.attack_outcomes.insert(attack, (id, Vec::new()));
        self.events.push(Event::MeleeAttackStarted {
            attack_id: attack,
            skill: id,
        });
        Some(attack)
    }

    pub(in crate::simulation) fn cast_class_skill(
        &mut self,
        id: SkillId,
        hits: &mut Vec<Hit>,
    ) -> bool {
        match id.class_id() {
            ClassId::Mage => self.cast_mage(id, hits),
            ClassId::Warrior => self.cast_warrior(id, hits),
            ClassId::Paladin
            | ClassId::Hunter
            | ClassId::Rogue
            | ClassId::Priest
            | ClassId::Shaman
            | ClassId::Warlock
            | ClassId::Druid => self.cast_source_skill(id, hits),
        }
    }

    pub(super) fn cast_source_skill(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
        let s = self.skill(id);
        let def = id.definition();
        if def.behavior == SpellBehavior::Reactive {
            return false;
        }
        if def.behavior == SpellBehavior::Buff {
            if id == SkillId::PowerWordShield {
                if self.hero_shield > 0. {
                    return false;
                }
                self.hero_shield = s.absorb;
                self.amulet_shield_created(self.hero_shield);
                self.classes.buffs.retain(|b| b.skill != id);
                self.classes.buffs.push(Buff {
                    skill: id,
                    until: self.ticks + seconds_to_ticks(s.duration),
                    strength: s.absorb,
                    next: 0,
                    total: s.duration,
                });
            } else if def.status == 6 {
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
                if def.status == 12 && self.hp >= self.max_hp() * 0.35 {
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
            self.class_cast_visual(id, self.position, &s);
            self.class_cast_triggers(id, hits);
            return true;
        }
        let area = matches!(
            def.behavior,
            SpellBehavior::SelfArea | SpellBehavior::GroundArea | SpellBehavior::Totem
        );
        let range = if def.behavior == SpellBehavior::Totem {
            25.
        } else if area && s.range <= 0. {
            s.radius
        } else {
            s.range
        };
        let targets = if def.behavior == SpellBehavior::TargetDot {
            self.class_dot_targets(id, range, s.target_count)
        } else {
            self.class_targets(
                self.position,
                range,
                if area || def.behavior == SpellBehavior::Cone {
                    0
                } else {
                    s.target_count.max(1)
                },
            )
        };
        if targets.is_empty() {
            return false;
        }
        self.amulet_first_hit(id, targets[0].0);
        let attack = self.class_melee_start(id);
        match def.behavior {
            SpellBehavior::GroundArea => {
                let target = if s.range <= 0. {
                    self.position
                } else {
                    targets
                        .iter()
                        .max_by_key(|(_, p)| {
                            self.enemies
                                .iter()
                                .filter(|e| e.position.distance(*p) <= s.radius + e.radius)
                                .count()
                        })
                        .unwrap()
                        .1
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
                    pulse_interval_seconds: s.tick_interval.max(FIXED_DT),
                    pulse_count: s.periodic_ticks.max(1),
                    pulses_fired: 0,
                    damage: s.damage,
                });
                self.class_cast_visual(id, target, &s);
            }
            SpellBehavior::Totem => {
                self.class_place_totem(id, &s, hits);
                self.class_cast_visual(id, self.position, &s);
            }
            SpellBehavior::SelfArea => {
                for (target, _) in targets {
                    self.class_hit(id, target, s.damage, attack, hits);
                }
                self.class_cast_visual(id, self.position, &s);
            }
            SpellBehavior::TargetDot => {
                for (target, point) in targets {
                    // Original common application helper VA14593ae90 queues
                    // the DoT payload until missile arrival (1978 = 40 yd/s).
                    let speed = source_pet_missile_speed(def.spell_id);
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
                    self.class_cast_visual(id, point, &s);
                }
            }
            SpellBehavior::Cone => {
                let (sin, cos) = self.locomotion.facing.sin_cos();
                let facing = Vec2::new(-sin, -cos);
                for (target, point) in targets {
                    let delta = point - self.position;
                    let norm = delta.normalized();
                    // Source behavior 8 (including Mind Flay) is an immediate
                    // cone, not WoW's channel. VA1459cf0e0 tests centers within
                    // range and a strict 60-degree half-angle; no body padding.
                    if delta.length() <= s.range
                        && delta.length() > 0.01
                        && norm.x * facing.x + norm.z * facing.z > 0.5
                    {
                        self.class_hit(id, target, s.damage, None, hits);
                    }
                }
                self.class_cast_visual(id, self.position + facing * s.range, &s);
            }
            SpellBehavior::Chain => {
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
                    // Source queues each chain contact at now + index * .08
                    // (VA1459339e6..9f0). The GO chain visual is submitted once
                    // with every link; damage does not all land on frame zero.
                    let delay = bounce as f32 * 0.08;
                    self.events.push(Event::MissileVisual {
                        id: serial,
                        skill: id,
                        origin,
                        target: enemy,
                        target_position: point,
                        duration: delay,
                    });
                    let (damage, critical) =
                        self.roll_damage(s.damage * falloff.powi(bounce as i32));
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
                self.class_cast_visual(id, targets[0].1, &s);
            }
            SpellBehavior::Melee | SpellBehavior::Execute => {
                for (target, point) in targets {
                    let bonus = if def.behavior == SpellBehavior::Execute {
                        self.enemies
                            .iter()
                            .find(|e| e.id == target)
                            .map_or(1., |e| if e.hp < e.max_hp * 0.3 { 2. } else { 1. })
                    } else {
                        1.
                    };
                    self.class_hit(id, target, s.damage * bonus, attack, hits);
                    self.class_cast_visual(id, point, &s);
                }
            }
            _ => {
                for (target, point) in targets {
                    let (damage, critical) = self.roll_damage(s.damage);
                    if s.projectile_speed > 0. {
                        let delay =
                            (point.distance(self.position) / s.projectile_speed).max(FIXED_DT);
                        let serial = self.serial();
                        self.projectiles.push(Projectile {
                            id: serial,
                            skill: id,
                            radius: s.radius,
                            target,
                            origin: self.position,
                            target_position: point,
                            remaining: delay,
                            total: delay,
                            released: true,
                            damage,
                            critical,
                        });
                    } else {
                        hits.push(Hit {
                            attack_id: attack,
                            target,
                            skill: id,
                            damage,
                            critical,
                        });
                    }
                    self.class_cast_visual(id, point, &s);
                }
            }
        }
        self.class_cast_triggers(id, hits);
        true
    }
}
