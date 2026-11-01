//! Shared skill projection, cast scheduling and confirmed incoming damage.
use super::*;
impl Simulation {
    pub(in crate::simulation) fn cooldown_written(&mut self, id: SkillId) {
        let revision = &mut self.cooldown_revisions[id.index()];
        *revision = revision.wrapping_add(1);
    }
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
            cooldown_remaining: if d.behavior == SpellBehavior::Reactive {
                self.reactive_cooldown_remaining(id)
            } else {
                self.cooldowns[i].max(0.0)
            },
            cooldown_revision: self.cooldown_revisions[i],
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
    pub(super) fn receive_damage(&mut self, amount: f32, source: EntityId) -> DamageTakenOutcome {
        self.receive_damage_with_receipt(amount, source).0
    }
    /// Exact journal position of this call's HeroHurt; no extra rule execution.
    pub(super) fn receive_damage_with_receipt(
        &mut self,
        amount: f32,
        source: EntityId,
    ) -> (DamageTakenOutcome, Option<usize>) {
        // Original status12 filters before shield consumption and hurt procs.
        if self.racial_immune() {
            return (
                DamageTakenOutcome {
                    immune: true,
                    ..Default::default()
                },
                None,
            );
        }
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
        self.racial_absorb(absorbed);
        self.amulet_shield_absorbed(shield_before, absorbed);
        self.damage_taken += f64::from((damage - absorbed).min(self.hp));
        self.hp = (self.hp - (damage - absorbed)).max(0.0);
        let hurt_event = self.events.len();
        self.events.push(Event::HeroHurt {
            damage: damage - absorbed,
            hp: self.hp,
        });
        self.class_received_damage(source, absorbed, shield_before);
        if self.hp == 0.0
            && !self.racial_prevent_death()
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
        (
            DamageTakenOutcome {
                damage: damage - absorbed,
                absorbed,
                immune: false,
            },
            Some(hurt_event),
        )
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
    pub(super) fn cast_skills(&mut self, hits: &mut Vec<Hit>) {
        for id in SkillId::ALL {
            let i = id.index();
            if self.skill_levels[i] == 0 {
                continue;
            }
            // Reactive spells run from their own hit/death/mark queues. Their
            // rejected cast must not fabricate a repeating 0.2 s HUD cooldown.
            if id.definition().behavior == SpellBehavior::Reactive {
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
            self.cooldown_written(id);
        }
    }
    pub(super) fn cast_once(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
        self.cast_class_skill(id, hits)
    }
}

#[cfg(test)]
mod cooldown_write_tests {
    use super::*;
    #[test]
    fn cooldown_write_revisions_track_real_writes_but_not_ticks_or_free_casts() {
        let mut sim = Simulation::new(4);
        sim.begin();
        let id = sim.config.class_id.initial_skill();
        sim.cooldowns[id.index()] = 0.;
        sim.cast_skills(&mut vec![]); // no target: the actual 0.2s retry write
        let revision = sim.skill(id).cooldown_revision;
        assert_eq!(revision, 1);
        let remaining = sim.skill(id).cooldown_remaining;
        sim.cast_skills(&mut vec![]);
        assert!(sim.skill(id).cooldown_remaining < remaining);
        assert_eq!(sim.skill(id).cooldown_revision, revision);
        sim.add_enemy(Vec2::new(0., -2.), &EnemyArchetype::default());
        assert!(sim.cast_once(id, &mut vec![]));
        assert_eq!(sim.skill(id).cooldown_revision, revision);
    }
}
