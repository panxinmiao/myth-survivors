//! Simulation combat rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn roll_damage(&mut self, damage: f32) -> (f32, bool) {
        let gear = self.bonuses();
        let crit = self.rng.f32() < (0.05 + gear.crit_chance).min(1.0);
        (
            damage * if crit { 2.0 + gear.crit_damage } else { 1.0 },
            crit,
        )
    }

    pub(super) fn tick_areas(&mut self, hits: &mut Vec<Hit>) {
        let mut pulses = Vec::new();
        for area in &mut self.areas {
            // Source ground spells start at +.25s, have an exact pulse count,
            // and expire .30s after the effective duration. Deriving each pulse
            // deadline from its index avoids cumulative interval-rounding drift.
            if area.age_ticks >= area.lifetime_ticks {
                continue;
            }
            let next_pulse =
                seconds_to_ticks(0.25 + area.pulses_fired as f32 * area.pulse_interval_seconds);
            if area.pulses_fired < area.pulse_count && u64::from(area.age_ticks) >= next_pulse {
                pulses.push((area.skill, area.position, area.radius, area.damage));
                area.pulses_fired += 1;
            }
            area.age_ticks += 1;
            area.remaining = (area.duration - area.age_ticks as f32 / 60.0).max(0.0);
        }
        for (skill, position, radius, damage) in pulses {
            let targets: Vec<_> = self
                .enemies
                .iter()
                .filter(|e| e.position.distance(position) <= radius + e.radius)
                .map(|e| e.id)
                .collect();
            for target in targets {
                let (damage, critical) = self.roll_damage(damage);
                hits.push(Hit {
                    attack_id: None,
                    target,
                    skill,
                    damage,
                    critical,
                });
            }
        }
        self.areas.retain(|a| a.age_ticks < a.lifetime_ticks);
    }

    pub(super) fn tick_projectiles(&mut self, hits: &mut Vec<Hit>) {
        for projectile in &mut self.projectiles {
            projectile.remaining -= FIXED_DT;
            if !projectile.released && projectile.remaining <= projectile.total {
                projectile.released = true;
                // A queued missile joins the projectile snapshot when released.
                // It is not a second spell cast: replaying Cast here restarted
                // the character gesture and caster kit four times per volley.
            }
        }
        self.projectiles.retain(|p| {
            if p.remaining <= 0.0 {
                let impact = self
                    .enemies
                    .iter()
                    .find(|e| e.id == p.target)
                    .map_or(p.target_position, |e| e.position);
                if p.skill == SkillId::FireBlast
                    && self.enemies.iter().any(|enemy| enemy.id == p.target)
                {
                    self.events.push(Event::Cast {
                        skill: p.skill,
                        origin: p.origin,
                        target: impact,
                        radius: 0.0,
                        duration: 0.5,
                    });
                }
                for enemy in &self.enemies {
                    if enemy.id == p.target
                        || (p.radius > 0.0
                            && enemy.position.distance(impact) <= p.radius + enemy.radius)
                    {
                        hits.push(Hit {
                            attack_id: None,
                            target: enemy.id,
                            skill: p.skill,
                            damage: p.damage,
                            critical: p.critical,
                        });
                    }
                }
                false
            } else {
                true
            }
        });
    }

    pub(super) fn apply_queued_hits(&mut self, hits: Vec<Hit>) {
        for hit in hits {
            self.apply_hit(hit);
        }
        for (attack_id, (skill, hits)) in std::mem::take(&mut self.melee.attack_outcomes) {
            self.events.push(Event::MeleeAttackResolved {
                attack_id,
                skill,
                hits,
            });
        }
    }

    pub(super) fn apply_hit(&mut self, hit: Hit) {
        self.apply_hit_from(hit, None);
    }

    pub(super) fn apply_hit_from(&mut self, hit: Hit, summon: Option<(EntityId, u32, bool)>) {
        self.apply_hit_resolved(hit, summon, false);
    }

    pub(super) fn apply_periodic_hit(&mut self, hit: Hit) {
        self.apply_hit_resolved(hit, None, true);
    }

    pub(super) fn apply_hit_resolved(
        &mut self,
        hit: Hit,
        summon: Option<(EntityId, u32, bool)>,
        periodic: bool,
    ) {
        let attack = hit.attack_id;
        let pet = summon.is_some_and(|(_, _, pet)| pet);
        let mut hit = if pet {
            self.class_adjust_summon_hit(hit)
        } else {
            self.class_adjust_hit(self.warrior_adjust_hit(self.talent_adjust_hit(hit)))
        };
        hit.damage = self.ward_adjusted_damage(hit.target, hit.damage);
        let Some(i) = self.enemies.iter().position(|e| e.id == hit.target) else {
            return;
        };
        let popped = (self.enemies[i].polymorph_until > self.ticks)
            .then(|| (self.enemies[i].position, self.enemies[i].max_hp));
        self.enemies[i].polymorph_until = 0;
        let enemy = &mut self.enemies[i];
        let talent_position = enemy.position;
        let talent_max_hp = enemy.max_hp;
        let talent_killed = enemy.hp <= hit.damage;
        enemy.hp = (enemy.hp - hit.damage).max(0.0);
        let definition = hit.skill.definition();
        if !pet && definition.status == 1 {
            if enemy.slow <= 0. {
                enemy.control_auras.retain(|a| a.kind != ControlKind::Slow);
            }
            enemy.slow = enemy.slow.max(definition.status_duration);
            enemy.slow_mult = enemy.slow_mult.min(if enemy.boss {
                0.75
            } else {
                1.0 - definition.status_amount
            });
            enemy.note_control(
                self.ticks,
                definition.spell_id,
                ControlKind::Slow,
                definition.status_duration,
            );
        } else if !pet && definition.status == 2 {
            if enemy.root <= 0. {
                enemy.control_auras.retain(|a| a.kind != ControlKind::Root);
            }
            enemy.root = enemy
                .root
                .max(definition.status_amount * if enemy.boss { 0.3 } else { 1.0 });
            enemy.note_control(
                self.ticks,
                definition.spell_id,
                ControlKind::Root,
                definition.status_amount * if enemy.boss { 0.3 } else { 1.0 },
            );
        }
        self.damage_done += f64::from(hit.damage);
        self.events
            .push(if let Some((summon, spell_id, _)) = summon {
                Event::SummonHit {
                    summon,
                    spell_id,
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                }
            } else if periodic {
                Event::PeriodicHit {
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                    skill: hit.skill,
                }
            } else {
                Event::Hit {
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                    skill: hit.skill,
                }
            });
        if let Some((_, outcomes)) = attack.and_then(|id| self.melee.attack_outcomes.get_mut(&id)) {
            outcomes.push(MeleeHitOutcome {
                target: enemy.id,
                position: enemy.position,
                creature_source_id: enemy
                    .boss_id
                    .map_or(enemy.archetype_id, |id| id.original_id()),
                damage: hit.damage,
                critical: hit.critical,
            });
        }
        self.resolve_enemy_death(i);
        if !pet {
            self.talent_on_hit(hit, talent_position, talent_max_hp, talent_killed);
            self.warrior_on_hit(hit, talent_position, talent_max_hp, talent_killed);
            self.class_on_hit(hit, talent_position, talent_max_hp, talent_killed);
        }
        self.amulet_after_hit(hit.target, talent_position, hit.damage, hit.critical);
        if !pet {
            self.spell_amulet_after_hit(hit, talent_position, talent_max_hp, talent_killed);
        }
        let life = self.bonuses().lifesteal;
        self.hp = (self.hp + hit.damage * life).min(self.max_hp());
        if let Some((position, max_hp)) = popped {
            self.pop_polymorph(position, max_hp);
        } else if hit.skill != SkillId::Polymorph {
            self.try_polymorph(hit.target);
        }
    }

    /// Racial abilities keep their original spell identity. They share ordinary
    /// hit settlement without impersonating a learned skill's status or necklace.
    pub(super) fn apply_racial_hit(
        &mut self,
        target: EntityId,
        spell_id: u32,
        damage: f32,
        critical: bool,
    ) {
        let damage = self.ward_adjusted_damage(target, damage);
        let Some(i) = self
            .enemies
            .iter()
            .position(|e| e.id == target && e.hp > 0.0)
        else {
            return;
        };
        let position = self.enemies[i].position;
        let popped =
            (self.enemies[i].polymorph_until > self.ticks).then_some(self.enemies[i].max_hp);
        self.enemies[i].polymorph_until = 0;
        self.enemies[i].hp = (self.enemies[i].hp - damage).max(0.0);
        self.damage_done += f64::from(damage);
        self.events.push(Event::RacialHit {
            spell_id,
            target,
            position,
            damage,
            critical,
        });
        self.resolve_enemy_death(i);
        self.amulet_after_hit(target, position, damage, critical);
        self.hp = (self.hp + damage * self.bonuses().lifesteal).min(self.max_hp());
        if let Some(max_hp) = popped {
            self.pop_polymorph(position, max_hp);
        } else {
            self.try_polymorph(target);
        }
    }

    /// Shared settlement for ordinary spells and non-mage damage such as the
    /// Soulstone pulse. The caller's index is only used before any actor removal.
    pub(super) fn resolve_enemy_death(&mut self, i: usize) {
        if self.enemies.get(i).is_none_or(|enemy| enemy.hp > 0.0) {
            return;
        }
        let dead = self.enemies.remove(i);
        self.kills += 1;
        // Source Game+0x7a0 includes the elite flag on lair guardians;
        // Game+0x7a4 records their additional guardian identity separately.
        if dead.elite {
            self.elite_kills = self.elite_kills.saturating_add(1);
        }
        if let Some(boss) = self
            .bosses
            .iter_mut()
            .find(|boss| boss.entity_id == Some(dead.id))
        {
            boss.defeated = true;
        }
        let xp = if dead.boss {
            dead.xp + 20.0 * self.bosses.iter().filter(|boss| boss.defeated).count() as f32
        } else if dead.elite {
            dead.xp
        } else {
            self.kill_activity += dead.spawn_cost;
            let raw = dead.xp * 1.65 / (self.config.enemy_density / 100.0).max(0.01);
            raw.floor()
                + if self.rng.f32() < raw.fract() {
                    1.0
                } else {
                    0.0
                }
        };
        self.events.push(Event::EnemyDied {
            id: dead.id,
            position: dead.position,
            boss: dead.boss,
            boss_id: dead.boss_id,
            archetype_id: dead.archetype_id,
        });
        if !self.guardian_enemy_died(dead.id, dead.position) {
            self.equipment_enemy_died(dead.position, dead.elite, dead.boss_id);
            self.drop_xp(dead.position, xp);
        }
        self.hp = (self.hp + self.bonuses().heal_on_kill).min(self.max_hp());
        self.amulet_enemy_died(&dead);
    }

    pub(super) fn drop_xp(&mut self, position: Vec2, xp: f32) {
        if xp <= 0.0 {
            return;
        }
        if self.gems.iter().filter(|gem| !gem.pulled).count() >= 45 {
            if let Some(nearest) = self
                .gems
                .iter_mut()
                .filter(|gem| !gem.pulled)
                .min_by(|a, b| {
                    a.position
                        .distance(position)
                        .total_cmp(&b.position.distance(position))
                        .then(a.id.cmp(&b.id))
                })
            {
                nearest.xp += xp;
            }
            return;
        }
        let id = self.serial();
        self.gems.push(Gem {
            id,
            position,
            xp,
            pulled: false,
            spawned_tick: self.ticks,
            arrival_tick: None,
        });
    }

    pub(super) fn collect_gems(&mut self) {
        let magnet = self.magnet();
        let mut collected = Vec::new();
        for gem in &mut self.gems {
            let delta = self.position - gem.position;
            let distance = delta.length();
            let automatic = self.ticks.saturating_sub(gem.spawned_tick) > 360;
            if !gem.pulled && (distance <= magnet || automatic) {
                gem.pulled = true;
                let duration = (distance / if automatic { 32.0 } else { 24.0 }).max(0.12);
                gem.arrival_tick = Some(self.ticks + seconds_to_ticks(duration));
            }
            if !gem.pulled {
                continue;
            }
            let arrival = gem.arrival_tick.unwrap_or(self.ticks);
            if self.ticks >= arrival {
                collected.push((gem.id, gem.xp));
                continue;
            }
            // Rendering follows the current hero toward the authoritative
            // arrival deadline; collection never depends on this interpolation.
            gem.position += delta * (1.0 / (arrival - self.ticks) as f32);
        }
        for (id, raw) in collected {
            let xp = (raw * self.config.xp_rate * (1.0 + self.bonuses().experience))
                .round()
                .max(1.0);
            self.xp += xp;
            self.events.push(Event::GemCollected { id, xp });
            self.gems.retain(|g| g.id != id);
        }
        while self.level < MAX_HERO_LEVEL && self.xp >= xp_to_next(self.level) {
            self.xp -= xp_to_next(self.level);
            self.level += 1;
            self.hp = (self.hp + self.max_hp() * 0.20).min(self.max_hp());
            self.pending_levels += 1;
            self.events.push(Event::LevelUp { level: self.level });
        }
        if self.level == MAX_HERO_LEVEL {
            self.xp = self.xp.min(xp_to_next(self.level));
        }
        if self.pending_levels > 0 {
            self.phase = Phase::LevelUp;
            self.clear_held_movement();
            self.jump_pending = false;
            self.roll_offer();
        }
    }
}
