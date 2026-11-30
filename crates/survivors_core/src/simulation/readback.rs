//! Simulation readback rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    fn applied_debuffs(&self) -> Vec<ClassDebuffSnapshot> {
        let mut rows = self.warrior_debuffs();
        for enemy in self.enemies.iter().filter(|e| e.hp > 0.) {
            for aura in &enemy.control_auras {
                let active = match aura.kind {
                    ControlKind::Slow => enemy.slow,
                    ControlKind::Root => enemy.root,
                };
                let remaining =
                    (aura.until.saturating_sub(self.ticks) as f32 * FIXED_DT).min(active);
                if remaining > 0. {
                    rows.push(ClassDebuffSnapshot {
                        spell_id: aura.spell_id,
                        target: enemy.id,
                        remaining,
                    });
                }
            }
        }
        rows.extend(self.racial_debuffs());
        rows
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            summons: self.class_summons(),
            class_buffs: self.class_buffs(),
            class_marks: self.class_marks(),
            class_debuffs: self.applied_debuffs(),
            dot_effects: self.dot_effects(),
            class_id: self.config.class_id,
            race_id: self.config.race_id,
            region_id: self.config.region_id,
            phase: self.phase,
            hero: HeroSnapshot {
                power_type: self.class_power_type(),
                form_spell_id: self.classes.form,
                power: if self.config.class_id == ClassId::Warrior {
                    self.warrior.rage
                } else {
                    100.
                },
                max_power: 100.,
                battle_shout_remaining: self.warrior_buff_remaining(),
                position: self.position,
                ground_y: self.ground_y,
                jump: self.jump,
                locomotion: self.locomotion,
                swim: SwimSnapshot {
                    swimming: self.mover.swimming,
                    pitch_keys: self.swim_state.pitch_keys,
                    pitch: self.swim_state.pitch,
                    stroke_speed: self.swim_state.stroke_speed,
                    liquid_surface: self.swim_state.liquid_surface,
                },
                hp: self.hp,
                max_hp: self.max_hp(),
                shield: self.hero_shield,
                absorb_aura_spell_id: self
                    .classes
                    .absorb_aura
                    .filter(|_| self.hero_shield > 0.)
                    .map(|skill| skill.definition().spell_id),
                speed: self.hero_speed(),
                level: self.level,
                xp: self.xp,
                xp_to_next: xp_to_next(self.level),
            },
            skills: self.skill_order.iter().map(|&id| self.skill(id)).collect(),
            waiting_for_movement: self.waiting_for_movement,
            enemies: self
                .enemies
                .iter()
                .map(|e| EnemySnapshot {
                    id: e.id,
                    level: e.level,
                    position: e.position,
                    hp: e.hp,
                    max_hp: e.max_hp,
                    radius: e.radius,
                    boss: e.boss,
                    boss_id: e.boss_id,
                    archetype_id: e.archetype_id,
                    elite: e.elite,
                    attack_range: e.attack_range,
                    attack_cooldown_remaining: e.attack_cd.max(0.0),
                    speed: e.speed,
                    casting: self.encounter_cast_snapshot(e.id).or_else(|| {
                        e.casting_until.and_then(|end| {
                            e.ranged.map(|ranged| EnemyCastSnapshot {
                                spell_id: ranged.spell_id,
                                remaining: end.saturating_sub(self.ticks) as f32 / 60.0,
                                total: ranged.cast_time,
                            })
                        })
                    }),
                    root_remaining: e.root.max(self.racial_control_remaining(e.id)),
                    slow_remaining: e.slow,
                    polymorph_remaining: e.polymorph_until.saturating_sub(self.ticks) as f32 / 60.0,
                })
                .collect(),
            gems: self
                .gems
                .iter()
                .map(|g| GemSnapshot {
                    id: g.id,
                    position: g.position,
                    xp: g.xp,
                    pulled: g.pulled,
                })
                .collect(),
            projectiles: self
                .projectiles
                .iter()
                // Queued instant Fire Blast releases have no travelling missile.
                .filter(|p| p.skill != SkillId::FireBlast && p.released)
                .map(|p| {
                    let target = self
                        .enemies
                        .iter()
                        .find(|e| e.id == p.target)
                        .map_or(p.target_position, |e| e.position);
                    let t = (1.0 - p.remaining / p.total.max(FIXED_DT)).clamp(0.0, 1.0);
                    ProjectileSnapshot {
                        id: p.id,
                        caster: p.caster,
                        skill: p.skill,
                        target: p.target,
                        origin: p.origin,
                        total: p.total,
                        position: p.origin + (target - p.origin) * t,
                        target_position: target,
                        remaining: p.remaining.max(0.0),
                    }
                })
                .collect(),
            areas: self
                .areas
                .iter()
                .map(|a| AreaSnapshot {
                    id: a.id,
                    skill: a.skill,
                    position: a.position,
                    radius: a.radius,
                    remaining: a.remaining.max(0.0),
                    duration: a.duration,
                })
                .collect(),
            offer: self.offer.clone(),
            rerolls_remaining: self.rerolls_remaining,
            reroll_cost: self.reroll_cost(),
            skip_gold: self
                .config
                .skip_unlocked
                .then(|| skip_base_gold(self.loot.cache_cost)),
            arena: Arena {
                half_size: self.config.arena_half_size,
                battlefield_radius: self.config.battlefield_radius,
                obstacles: self.config.obstacles.clone(),
            },
            elapsed: self.elapsed(),
            victory_seconds: self.config.victory_seconds,
            kills: self.kills,
            damage_done: self.damage_done,
            boss_spawned: self.boss_spawned(),
            boss_defeated: self.boss_defeated(),
            bosses: self.bosses.clone(),
            enemy_hazards: self.enemy_hazard_snapshots(),
            boss_combat: self.boss_combat_snapshots(),
            enemy_auras: self.enemy_aura_snapshots(),
            horde: self.horde_snapshot(),
            guardians: self.guardian_snapshot(),
            equipment: self.equipment.snapshot(),
            gear: self.gear.snapshot(),
            talents: self.talent_snapshot(),
            racial: self.racial_snapshot(),
            runes: self.rune_snapshot(),
            endless: self.endless,
            loot: self.loot.snapshot(),
            seed: self.seed,
            run_id: self.run_id,
            result: self.result.clone(),
        }
    }

    /// Rules fingerprint. It excludes the presentation event queue: draining visual events
    /// cannot change deterministic replay. Includes RNG, pending work and current offers.
    pub fn state_hash(&self) -> u64 {
        self.state_hash_fields(true)
    }

    /// The pre-movement cast oracle never advances physics. Keep its existing
    /// cast/RNG/queue golden while refusing to hide any active source-mover state.
    #[cfg(test)]
    pub(in crate::simulation) fn cast_contract_hash(&self) -> u64 {
        assert_eq!(self.mover_ticks, 0);
        assert_eq!(self.mover, menilla_movement::mover::MoverState::default());
        assert_eq!(
            self.config.body_geometry.as_ref(),
            &menilla_movement::BodyGeometry::flat_floor(136.)
        );
        self.state_hash_fields(false)
    }

    fn state_hash_fields(&self, include_source_mover: bool) -> u64 {
        let mut h = Fingerprint(0xcbf2_9ce4_8422_2325);
        h.u64(self.config.class_id.raw() as u64);
        h.u64(self.config.region_id.raw() as u64);
        self.warrior.fingerprint(&mut h);
        for value in [
            self.config.arena_half_size,
            self.config.victory_seconds,
            self.config.enemy_density,
            self.config.spawn_radius,
            self.config.hero_hp,
            self.config.hero_speed,
            self.config.xp_rate,
            self.config.zone_multiplier,
            self.config.run_multiplier,
        ] {
            h.f32(value);
        }
        for boss in &self.config.bosses {
            h.u64(boss.id as u64);
            for value in [
                boss.spawn_seconds,
                boss.hp,
                boss.damage,
                boss.speed,
                boss.radius,
                boss.attack_interval,
                boss.attack_range,
                boss.xp,
            ] {
                h.f32(value);
            }
            h.u64(boss.final_boss as u64);
        }
        h.u64(0xff10);
        for enemy in &self.config.enemy_types {
            h.u64(enemy.id as u64);
            for value in [
                enemy.hp,
                enemy.damage,
                enemy.attack_interval,
                enemy.attack_range,
                enemy.speed,
                enemy.radius,
                enemy.xp,
                enemy.spawn_cost,
                enemy.first_seconds,
            ] {
                h.f32(value);
            }
            h.u64(enemy.elite as u64);

            if let Some(ranged) = enemy.ranged {
                h.u64(ranged.spell_id as u64);
                h.f32(ranged.range);
                h.f32(ranged.cast_time);
            } else {
                h.u64(0);
            }
        }
        h.u64(0xff11);
        h.u64(self.config.max_enemies as u64);
        h.f32(self.config.battlefield_radius.unwrap_or(0.0));
        h.u64(self.ground.fingerprint);
        if include_source_mover {
            h.u64(self.body_world.fingerprint());
        }
        h.vec(self.config.start_position);
        for obstacle in &self.config.obstacles {
            h.vec(obstacle.center);
            h.vec(obstacle.half_size);
        }
        h.u64(0xff00);
        h.u64(self.seed);
        h.u64(self.run_id);
        h.u64(self.rng.0);
        h.u64(self.phase as u64);
        h.u64(self.ticks);
        h.u64(self.accumulator.to_bits());
        h.u64(self.next_id);
        h.u64(self.offer_revision);
        h.u64(u64::from(self.rerolls_remaining));
        h.u64(self.pending_levels as u64);
        h.vec(self.movement);
        h.u64(self.locomotion.active as u64);
        h.f32(self.locomotion.facing);
        h.f32(self.locomotion.forward);
        h.f32(self.locomotion.strafe);
        h.f32(self.locomotion.turn);
        h.u64(self.locomotion.walking as u64);
        h.u64(self.locomotion.turning as u64);
        h.vec(self.locomotion.velocity);
        h.f32(self.locomotion.speed);
        h.vec(self.position);
        h.f32(self.ground_y);
        h.f32(self.feet_y);
        h.f32(self.jump.height);
        h.f32(self.jump.vertical_speed);
        h.vec(self.jump.horizontal_velocity);
        h.u64(self.jump.airborne as u64);
        h.f32(self.jump.elapsed);
        h.f32(self.jump.launch_y);
        h.f32(self.jump.launch_speed);
        h.u64(self.jump.falling_far as u64);
        h.u64(self.jump.sequence);
        h.u64(self.jump_pending as u64);
        h.u64(self.air_direction_set as u64);
        if include_source_mover {
            h.u64(self.mover_ticks);
            for value in [
                self.mover.vel_y,
                self.mover.horiz_vel.x,
                self.mover.horiz_vel.y,
                self.mover.horiz_vel.z,
                self.mover.mover_pitch,
                self.mover.launch_vz,
                self.mover.jump_zspeed,
                self.mover.fall_start_y,
            ] {
                h.f32(value);
            }
            h.u64(self.mover.airborne_since.is_some() as u64);
            if let Some(time) = self.mover.airborne_since {
                h.f32(time);
            }
            for flag in [
                self.mover.modes.rooted,
                self.mover.modes.water_walking,
                self.mover.modes.feather_fall,
                self.mover.modes.hover,
                self.mover.swimming,
                self.mover.settling,
                self.mover.airborne_prev,
                self.mover.steep_support,
                self.mover.wedged,
                self.mover.arc_dirs_set,
                self.mover.knock_arc,
                self.mover.fall_far,
            ] {
                h.u64(flag as u64);
            }
            h.u64(u64::from(self.mover.wedge_still));
            h.u64(self.mover.rest.is_some() as u64);
            if let Some(rest) = self.mover.rest {
                let (position, ground) = rest.position_and_ground();
                for value in position.to_array() {
                    h.f32(value);
                }
                h.u64(ground.is_some() as u64);
                if let Some(ground) = ground {
                    h.u64(ground);
                }
            }
        }
        h.f32(self.hp);
        h.f32(self.hero_shield);
        h.u64(self.level as u64);
        h.f32(self.xp);
        for level in self.skill_levels {
            h.u64(level as u64);
        }
        for cd in self.cooldowns {
            h.f32(cd);
        }
        h.u64(self.waiting_for_movement as u64);
        for skill in &self.skill_order {
            h.u64(skill.index() as u64);
        }
        h.u64(0xff04);
        for rarity in self.skill_rarities {
            h.u64(rarity as u64);
        }
        for bonus in self.skill_damage_bonus {
            h.f32(bonus);
        }
        for count in self.skill_damage_traits {
            h.u64(u64::from(count));
        }
        for count in self.skill_target_count {
            h.u64(u64::from(count));
        }
        for mult in self.skill_cooldown_mult {
            h.f32(mult);
        }
        for bonus in self.skill_area_bonus {
            h.f32(bonus);
        }
        for bonus in self.skill_duration_bonus {
            h.f32(bonus);
        }
        h.u64(self.kills as u64);
        h.u64(self.damage_done.to_bits());
        h.u64(self.damage_taken.to_bits());
        h.u64(u64::from(self.elite_kills));
        h.u64(self.endless as u64);
        self.hash_talents(&mut h);
        self.classes.fingerprint(&mut h);
        self.hash_racial(&mut h);
        self.hash_runes(&mut h);
        for boss in &self.bosses {
            h.u64(boss.id as u64);
            h.u64(boss.spawned as u64);
            h.u64(boss.defeated as u64);
            h.u64(boss.entity_id.unwrap_or(0));
            h.u64(boss.final_boss as u64);
        }
        h.u64(self.spawn_budget.to_bits());
        h.u64(self.next_elite_tick);
        h.f32(self.kill_activity);
        for enemy in &self.enemies {
            h.u64(enemy.id);
            h.vec(enemy.position);
            for v in [
                enemy.hp,
                enemy.max_hp,
                enemy.radius,
                enemy.speed,
                enemy.damage,
                enemy.xp,
                enemy.spawn_cost,
                enemy.attack_cd,
                enemy.attack_interval,
                enemy.attack_range,
                enemy.root,
                enemy.slow,
                enemy.slow_mult,
            ] {
                h.f32(v);
            }
            h.u64(enemy.boss as u64);
            h.u64(enemy.boss_id.map_or(0, |id| u64::from(id.original_id())));
            h.u64(enemy.archetype_id as u64);
            h.u64(enemy.summoned_by.unwrap_or(0));
            h.u64(enemy.elite as u64);
            h.u64(enemy.polymorph_until);
            h.u64(enemy.casting_until.unwrap_or(0));
            if let Some(ranged) = enemy.ranged {
                h.u64(u64::from(ranged.spell_id));
                h.f32(ranged.range);
                h.f32(ranged.cast_time);
            }
        }
        h.u64(0xff01);
        for gem in &self.gems {
            h.u64(gem.id);
            h.vec(gem.position);
            h.f32(gem.xp);
            h.u64(gem.pulled as u64);
            h.u64(gem.spawned_tick);
            h.u64(gem.arrival_tick.unwrap_or(u64::MAX));
        }
        h.u64(0xff02);
        for p in &self.projectiles {
            h.u64(p.id);
            h.u64(p.skill.index() as u64);
            h.f32(p.radius);
            h.u64(p.target);
            h.vec(p.origin);
            h.vec(p.target_position);
            for v in [p.remaining, p.total, p.damage] {
                h.f32(v);
            }
            h.u64(p.critical as u64);
            h.u64(p.released as u64);
        }
        h.u64(0xff03);
        for a in &self.areas {
            h.u64(a.id);
            h.u64(a.skill.index() as u64);
            h.vec(a.position);
            h.u64(u64::from(a.age_ticks));
            h.u64(u64::from(a.lifetime_ticks));
            h.f32(a.pulse_interval_seconds);
            h.u64(u64::from(a.pulse_count));
            h.u64(u64::from(a.pulses_fired));
            for v in [a.radius, a.remaining, a.duration, a.damage] {
                h.f32(v);
            }
        }
        if let Some(offer) = &self.offer {
            h.u64(offer.revision);
            for choice in &offer.choices {
                h.u64(kind_code(choice.kind));
                h.u64(choice.rarity as u64);
                h.f32(choice.damage_bonus);
                for effect in &choice.trait_effects {
                    h.u64(effect.kind as u64);
                    h.f32(effect.bonus);
                }
            }
        }
        h.u64(self.gear.fingerprint());
        h.u64(self.equipment.fingerprint());
        h.u64(self.loot.fingerprint());
        h.u64(self.amulet_runtime.fingerprint());
        h.u64(self.config.skip_unlocked as u64);
        self.hash_boss_hordes(&mut h);
        self.hash_guardians(&mut h);
        h.0
    }
}
