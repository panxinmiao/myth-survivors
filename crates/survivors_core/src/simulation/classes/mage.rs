//! Mage-specific missile selection and polymorph rules.
use super::*;
impl Simulation {
    pub(in crate::simulation) fn try_polymorph(&mut self, target: EntityId) {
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
    pub(in crate::simulation) fn pop_polymorph(&mut self, position: Vec2, max_hp: f32) {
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
    pub(in crate::simulation) fn cast_mage(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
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
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "mage_tests.rs"]
mod tests;
