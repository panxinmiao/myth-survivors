//! Original mage behavior, recovered from the installed SHA-pinned PE.
//! Evidence and explicitly bounded adaptations: artifacts/content-restoration/original-mage-logic.json.
use super::*;

impl Simulation {
    pub(super) fn skill_at_bonus(
        &self,
        id: SkillId,
        level: u32,
        damage_bonus: f32,
    ) -> SkillSnapshot {
        let d = id.definition();
        let i = id.index();
        let gear = self.bonuses();
        let talent = self.talents.bonuses();
        let necklace = self.equipment.spell_bonuses(id);
        // Source1458de0a0 folds matching talent and necklace Effect37 passives
        // additively before multiplying the owned spell's upgrade modifiers.
        let passive_damage = 1.0 + talent.damage[i] + necklace.damage;
        let area = (1.0 + self.skill_area_bonus[i])
            * (1.0 + gear.area)
            * (1.0 + talent.area[i] + necklace.area);
        let radius = d.radius * area;
        let range = if d.behavior == SpellBehavior::Cone {
            d.range * area
        } else {
            d.range
        };
        let duration = d.duration
            * 1.4
            * (1.0 + self.skill_duration_bonus[i])
            * (1.0 + necklace.duration + talent.duration[i]);
        let interval = if d.ticks > 0 {
            d.duration / d.ticks as f32
        } else {
            0.0
        };
        let ticks = if interval > 0.0 {
            (duration / interval).round().max(1.0)
        } else {
            0.0
        };
        let global = 1.0 + 0.03 * self.level.saturating_sub(1) as f32 + gear.damage;
        let factor = if matches!(
            d.behavior,
            SpellBehavior::SelfArea | SpellBehavior::GroundArea | SpellBehavior::Cone
        ) {
            0.7
        } else {
            1.4
        };
        // TargetDoT dispatch VA145933436..4d0 rounds the duration's tick
        // count first, then applies haste and rounds again. Its total damage
        // also grows with duration/haste; it is not a refresh-only debuff.
        let periodic_duration = if d.behavior == SpellBehavior::TargetDot {
            ticks * interval
        } else {
            duration
        };
        let ticks = if d.behavior == SpellBehavior::TargetDot {
            (ticks * (1. + gear.dot_haste)).round().max(1.)
        } else {
            ticks
        };
        let mut snapshot = SkillSnapshot {
            reactive: None,
            status_amount: d.status_amount
                * if d.behavior == SpellBehavior::Buff && d.status == 6 {
                    // Original cast145934bc0: healing uses the square root of
                    // upgrade/passive damage, exactly like absorption strength.
                    1.4 * ((1.0 + damage_bonus) * passive_damage).sqrt()
                } else if matches!(d.behavior, SpellBehavior::Buff)
                    || matches!(id, SkillId::DemoralizingShout | SkillId::ShieldSlam)
                {
                    (1. + gear.buff_strength)
                        * (1. + necklace.buff_strength + talent.buff_strength[i])
                } else {
                    1.
                },
            status_duration: d.status_duration * (1. + talent.duration[i]),
            periodic_ticks: ticks as u32,
            dot_stack_cap: self.dot_stack_limit(),
            id,
            level,
            cooldown_remaining: self.cooldowns[i].max(0.0),
            cooldown: (d.cooldown
                * 1.4
                * self.skill_cooldown_mult[i]
                * gear.cooldown_multiplier()
                * (1.0 - talent.cooldown_reduction[i] - necklace.cooldown_reduction).max(0.4)
                / if id == SkillId::Polymorph {
                    1.0 + gear.buff_strength
                } else {
                    1.0
                })
            .max(match id {
                SkillId::SealFate | SkillId::HuntersMark => 2.,
                SkillId::SoulFire => 3.,
                SkillId::Lightwell => 6.,
                SkillId::CallOfFlame => 1.5,
                SkillId::Hellfire => 0.5,
                _ => 0.1,
            }),
            damage: if level == 0 {
                0.0
            } else {
                d.damage
                    / if d.behavior == SpellBehavior::Totem {
                        1.
                    } else if d.behavior == SpellBehavior::TargetDot {
                        ticks.max(1.)
                    } else {
                        d.ticks.max(1) as f32
                    }
                    * factor
                    * (1.0 + damage_bonus)
                    * passive_damage
                    * global
                    * if d.behavior == SpellBehavior::TargetDot {
                        duration / d.duration.max(0.01) * (1. + gear.dot_haste)
                    } else {
                        1.
                    }
                    + self.max_hp() * talent.max_hp_damage[i] * global
            },
            absorb: if matches!(id, SkillId::IceBarrier | SkillId::PowerWordShield) && level > 0 {
                self.max_hp()
                    * d.status_amount
                    * 1.4
                    * ((1.0 + damage_bonus) * passive_damage).sqrt()
                    * (1.0 + gear.buff_strength)
                    * (1.0 + necklace.buff_strength + talent.buff_strength[i])
            } else {
                0.0
            },
            radius,
            duration: periodic_duration,
            range,
            projectile_speed: d.speed,
            tick_interval: if ticks > 0.0 {
                periodic_duration / ticks
            } else {
                0.0
            },
            proc_chance: if id == SkillId::Polymorph {
                // VA1459691c0 compares a literal .12. Necklace Effect13 is a
                // second explosion coefficient, not a trigger probability.
                0.12
            } else {
                0.0
            },
            target_count: self.skill_target_count[i]
                + self.gear.bonuses().bonus_projectiles
                + gear.extra_targets
                + necklace.extra_targets
                + talent.extra_targets[i]
                + if id == SkillId::ArcaneMissiles {
                    talent.extra_arcane_missiles
                } else {
                    0
                },
            rarity: self.skill_rarities[i],
            damage_bonus,
        };
        snapshot.reactive = ReactiveDetailsSnapshot::for_skill(
            id,
            snapshot.cooldown,
            (1. + damage_bonus) * passive_damage,
        );
        snapshot
    }

    pub(super) fn receive_damage(&mut self, amount: f32, source: EntityId) {
        let cap = if self.talents.warrior_rank(39) > 0 {
            0.7
        } else {
            0.6
        };
        let damage = (amount
            * self.warrior_enemy_multiplier(source)
            * self.class_incoming_multiplier(source)
            * (1.0 - self.bonuses().damage_reduction.min(cap)))
        .max(0.0);
        let absorbed = self.hero_shield.min(damage);
        let shield_before = self.hero_shield;
        self.hero_shield -= absorbed;
        self.amulet_shield_absorbed(shield_before, absorbed);
        self.damage_taken += f64::from((damage - absorbed).min(self.hp));
        self.hp = (self.hp - (damage - absorbed)).max(0.0);
        self.events.push(Event::HeroHurt {
            damage: damage - absorbed,
            hp: self.hp,
        });
        self.class_received_damage(source, absorbed, shield_before);
        if self.hp == 0.0
            && !self.class_prevent_death()
            && !self.warrior_prevent_death()
            && !self.amulet_prevent_death()
            && self.equipment.consume_revival()
        {
            // Original 145909cc3..145909ef9: consume one charge, return at half
            // maximum HP, then spell 15237 deals 200 * global damage in 12 yards.
            // This branch grants no invulnerability window and rolls no critical.
            self.hp = self.max_hp() * 0.5;
            self.revival_pulse();
        }
    }

    fn revival_pulse(&mut self) {
        let position = self.position;
        let radius = 12.0;
        let damage =
            200.0 * (1.0 + 0.03 * self.level.saturating_sub(1) as f32 + self.bonuses().damage);
        self.events.push(Event::RevivalPulse {
            position,
            radius,
            damage,
        });
        let targets: Vec<_> = self
            .enemies
            .iter()
            // Source 1459cf8c0 tests planar distance squared < 144, not actor radius.
            .filter(|e| e.hp > 0.0 && (e.position - position).length_squared() < radius * radius)
            .map(|e| e.id)
            .collect();
        for target in targets {
            let damage = self.ward_adjusted_damage(target, damage);
            let Some(i) = self.enemies.iter().position(|e| e.id == target) else {
                continue;
            };
            let enemy = &mut self.enemies[i];
            enemy.hp = (enemy.hp - damage).max(0.0);
            enemy.polymorph_until = 0;
            self.damage_done += f64::from(damage);
            self.events.push(Event::RevivalHit {
                target,
                position: enemy.position,
                damage,
            });
            self.resolve_enemy_death(i);
        }
    }

    pub(super) fn try_polymorph(&mut self, target: EntityId) {
        let i = SkillId::Polymorph.index();
        if self.skill_levels[i] == 0
            || self.cooldowns[i] > 0.0
            || self
                .enemies
                .iter()
                .filter(|e| e.polymorph_until > self.ticks)
                .count()
                >= 3
        {
            return;
        }
        let Some(enemy) = self.enemies.iter().find(|e| {
            e.id == target
                && e.hp > 0.0
                && !e.boss
                && e.archetype_id != 9600
                && !self.is_guardian(e.id)
                && e.polymorph_until <= self.ticks
        }) else {
            return;
        };
        let position = enemy.position;
        let skill = self.skill(SkillId::Polymorph);
        if self.rng.f32() >= skill.proc_chance {
            return;
        }
        self.cooldowns[i] = skill.cooldown;
        if let Some(e) = self.enemies.iter_mut().find(|e| e.id == target) {
            e.polymorph_until = self.ticks + 600;
            e.casting_until = None;
        }
        self.events.push(Event::Cast {
            skill: SkillId::Polymorph,
            origin: self.position,
            target: position,
            radius: skill.radius,
            duration: 10.0,
        });
    }

    pub(super) fn pop_polymorph(&mut self, position: Vec2, max_hp: f32) {
        let skill = self.skill(SkillId::Polymorph);
        let damage = (max_hp * 0.15).min(skill.damage);
        // Clear every affected sheep first. The original has a recursive proc guard;
        // a pop may hurt another sheep but cannot start an unbounded chain.
        let mut targets = vec![];
        for e in &mut self.enemies {
            if e.position.distance(position) <= skill.radius + e.radius {
                e.polymorph_until = 0;
                targets.push(e.id);
            }
        }
        self.events.push(Event::SpellBurst {
            skill: SkillId::ArcaneExplosion,
            position,
            radius: skill.radius,
        });
        for &target in &targets {
            self.polymorph_explosion_hit(target, damage);
        }
        // VA14596465d..145964911: match Effect13 by spell key, multiply the
        // uncritical explosion damage, then hit surviving original targets in
        // the same call. Both passes roll critical independently per target.
        let echo = self
            .equipment
            .spell_bonuses(SkillId::Polymorph)
            .repeat_explosion_fraction;
        if echo > 0.0
            && targets
                .iter()
                .any(|id| self.enemies.iter().any(|e| e.id == *id))
        {
            self.events.push(Event::SpellBurst {
                skill: SkillId::ArcaneExplosion,
                position,
                radius: skill.radius,
            });
            for target in targets {
                self.polymorph_explosion_hit(target, damage * echo);
            }
        }
    }

    pub(super) fn cast_skills(&mut self, hits: &mut Vec<Hit>) {
        for id in SkillId::ALL {
            let i = id.index();
            if self.skill_levels[i] == 0 {
                continue;
            }
            self.cooldowns[i] -= FIXED_DT;
            if self.cooldowns[i] > 0.0 {
                continue;
            }
            let skill = self.skill(id);
            if matches!(id, SkillId::Polymorph | SkillId::Bloodrage)
                || (id == SkillId::IceBarrier && self.hero_shield > 0.0)
            {
                continue;
            }
            let fired = self.cast_once(id, hits);
            if fired {
                // Immediate independent casts; the talent helper keeps guaranteed
                // repeats separate from the fractional, bounded echo chain.
                let chance = self.bonuses().double_cast.max(0.0);
                let extra = self.talent_echo_count(chance);
                // Source145907128 repeats the cast without dispatching another
                // successful-cast event. Keep the original cast's proc path;
                // only the extra echoes suppress recursive class triggers.
                let class_guard = self.classes.proc_guard;
                self.classes.proc_guard = true;
                for _ in 0..extra {
                    self.cast_once(id, hits);
                }
                self.classes.proc_guard = class_guard;
                self.talent_after_cast(hits);
            }
            self.cooldowns[i] = if fired { skill.cooldown } else { 0.2 };
        }
    }

    pub(super) fn cast_once(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
        if id.index() >= 24 {
            return self.cast_class_skill(id, hits);
        }
        let skill = self.skill(id);
        match id {
            SkillId::Frostbolt
            | SkillId::Fireball
            | SkillId::FireBlast
            | SkillId::ArcaneMissiles
            | SkillId::Pyroblast => {
                let range = skill.range;
                let mut candidates: Vec<_> = self
                    .enemies
                    .iter()
                    .filter_map(|e| {
                        let distance = e.position.distance(self.position);
                        let guardian = self.guardian_status(e.id);
                        if e.hp <= 0.0
                            || distance > range
                            || guardian == Some(GuardianStatus::Dormant)
                        {
                            return None;
                        }
                        // Encounter focus is an adapter policy: target active
                        // guardians/bosses before ordinary enemies. Preserve the
                        // source Arcane Missiles elite/boss priority pool as well.
                        let priority = e.boss
                            || guardian == Some(GuardianStatus::Awake)
                            || (id == SkillId::ArcaneMissiles && e.elite);
                        Some((e.id, e.position, distance, priority))
                    })
                    .collect();
                candidates
                    .sort_by(|a, b| b.3.cmp(&a.3).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
                if matches!(id, SkillId::FireBlast | SkillId::ArcaneMissiles)
                    && candidates.iter().any(|candidate| candidate.3)
                {
                    candidates.retain(|candidate| candidate.3);
                }
                let mut targets: Vec<_> = candidates
                    .into_iter()
                    .map(|(id, position, distance, _)| (id, position, distance))
                    .collect();
                if matches!(id, SkillId::FireBlast | SkillId::ArcaneMissiles) && !targets.is_empty()
                {
                    for i in (1..targets.len()).rev() {
                        let pick = (self.rng.next() % (i as u64 + 1)) as usize;
                        targets.swap(i, pick);
                    }
                    targets = targets
                        .iter()
                        .cycle()
                        .take(skill.target_count as usize)
                        .copied()
                        .collect();
                } else {
                    targets.truncate(skill.target_count as usize);
                }
                for (target_index, (target, point, distance)) in targets.iter().enumerate() {
                    let (damage, critical) = self.roll_damage(skill.damage);
                    if id == SkillId::FireBlast {
                        if target_index > 0 {
                            let delay = target_index as f32 * 0.12 + FIXED_DT;
                            let projectile_id = self.serial();
                            self.projectiles.push(Projectile {
                                id: projectile_id,
                                skill: id,
                                radius: 0.0,
                                target: *target,
                                origin: self.position,
                                target_position: *point,
                                remaining: delay,
                                total: delay,
                                released: true,
                                damage,
                                critical,
                            });
                            continue;
                        }
                        hits.push(Hit {
                            attack_id: None,
                            target: *target,
                            skill: id,
                            damage,
                            critical,
                        });
                        self.events.push(Event::Cast {
                            skill: id,
                            origin: self.position,
                            target: *point,
                            radius: 0.0,
                            duration: 0.5,
                        });
                        continue;
                    }
                    // Projectile speed is part of the extracted spell definition,
                    // not a rendering callback or a single shared missile speed.
                    let delay = (*distance / skill.projectile_speed).max(FIXED_DT);
                    let projectile_id = self.serial();
                    self.projectiles.push(Projectile {
                        id: projectile_id,
                        skill: id,
                        radius: skill.radius,
                        target: *target,
                        origin: self.position,
                        target_position: *point,
                        remaining: delay
                            + if id == SkillId::ArcaneMissiles {
                                target_index as f32 * 0.12
                            } else {
                                0.0
                            },
                        total: delay,
                        released: id != SkillId::ArcaneMissiles || target_index == 0,
                        damage,
                        critical,
                    });
                    if id == SkillId::ArcaneMissiles {
                        // Source 14593b0e6 queues GO before 14593b38b adds the index
                        // delay to damage. All chosen targets are visible in one volley.
                        self.events.push(Event::MissileVisual {
                            id: projectile_id,
                            skill: id,
                            origin: self.position,
                            target: *target,
                            target_position: *point,
                            duration: delay,
                        });
                    }
                    if id != SkillId::ArcaneMissiles || target_index == 0 {
                        self.events.push(Event::Cast {
                            skill: id,
                            origin: self.position,
                            target: *point,
                            radius: skill.radius,
                            duration: delay,
                        });
                    }
                }
                !targets.is_empty()
            }
            SkillId::FrostNova
            | SkillId::ArcaneExplosion
            | SkillId::BlastWave
            | SkillId::ConeOfCold => {
                let targets: Vec<_> = self
                    .enemies
                    .iter()
                    .filter(|e| {
                        if id == SkillId::ConeOfCold {
                            let delta = e.position - self.position;
                            let distance = delta.length();
                            let (sin, cos) = self.locomotion.facing.sin_cos();
                            distance > 0.0001
                                && distance <= skill.range
                                && (delta.x * (-sin) + delta.z * (-cos)) / distance > 0.5
                        } else {
                            e.position.distance(self.position) <= skill.radius + e.radius
                        }
                    })
                    .map(|e| e.id)
                    .collect();
                for &target in &targets {
                    let (damage, critical) = self.roll_damage(skill.damage);
                    hits.push(Hit {
                        attack_id: None,
                        target,
                        skill: id,
                        damage,
                        critical,
                    });
                }
                if !targets.is_empty() {
                    self.events.push(Event::Cast {
                        skill: id,
                        origin: self.position,
                        target: if id == SkillId::ConeOfCold {
                            let (sin, cos) = self.locomotion.facing.sin_cos();
                            self.position + Vec2::new(-sin, -cos) * skill.range
                        } else {
                            self.position
                        },
                        radius: skill.radius,
                        duration: 0.7,
                    });
                }
                !targets.is_empty()
            }
            SkillId::Blizzard | SkillId::Flamestrike => {
                let mut best: Option<(usize, EntityId, Vec2)> = None;
                for candidate in &self.enemies {
                    if candidate.position.distance(self.position) > skill.range {
                        continue;
                    }
                    let count = self
                        .enemies
                        .iter()
                        .filter(|e| {
                            e.position.distance(candidate.position) <= skill.radius + e.radius
                        })
                        .count();
                    if best.as_ref().is_none_or(|&(n, entity, _)| {
                        count > n || (count == n && candidate.id < entity)
                    }) {
                        best = Some((count, candidate.id, candidate.position));
                    }
                }
                if let Some((_, _, target)) = best {
                    let area_id = self.serial();
                    self.areas.push(Area {
                        id: area_id,
                        skill: id,
                        position: target,
                        radius: skill.radius,
                        remaining: skill.duration + 0.3,
                        duration: skill.duration + 0.3,
                        age_ticks: 0,
                        // Quantize once to the fixed 60 Hz rules clock.
                        // The tiny tolerance removes f32 representation noise
                        // at exact tick boundaries, not meaningful duration.
                        lifetime_ticks: seconds_to_ticks(skill.duration + 0.3).max(1) as u32,
                        pulse_interval_seconds: skill.tick_interval,
                        pulse_count: (skill.duration / skill.tick_interval).round().max(1.0) as u32,
                        pulses_fired: 0,
                        damage: skill.damage,
                    });
                    self.events.push(Event::Cast {
                        skill: id,
                        origin: self.position,
                        target,
                        radius: skill.radius,
                        duration: skill.duration,
                    });
                    true
                } else {
                    false
                }
            }
            SkillId::IceBarrier => {
                if self.hero_shield > 0.0 {
                    return false;
                }
                self.hero_shield = skill.absorb;
                self.amulet_shield_created(skill.absorb);
                self.events.push(Event::Cast {
                    skill: id,
                    origin: self.position,
                    target: self.position,
                    radius: 0.0,
                    duration: skill.duration,
                });
                true
            }
            SkillId::Polymorph => false,
            _ => self.cast_warrior(id, hits),
        }
    }
}

#[cfg(test)]
#[path = "mage_tests.rs"]
mod tests;
