//! Simulation encounters rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn spawn_enemies(&mut self) {
        for index in 0..self.bosses.len() {
            if !self.bosses[index].spawned
                && self.ticks >= seconds_to_ticks(self.bosses[index].spawn_seconds)
            {
                let spec = self.config.bosses[index].clone();
                let Some(pos) = self.spawn_position(spec.radius) else {
                    continue;
                };
                let id = self.add_boss(pos, &spec);
                self.bosses[index].spawned = true;
                self.bosses[index].entity_id = Some(id);
                self.events.push(Event::BossSpawned {
                    id,
                    boss_id: spec.id,
                });
            }
        }
        if self.config.max_enemies == 0 || self.config.enemy_density == 0.0 {
            return;
        }
        // Recovered original spawn budget, minimum density and boss suppression.
        // Time continues past the final spawn until its boss is defeated.
        let minute = self.elapsed() / 60.0;
        let density = self.config.enemy_density / 100.0;
        let boss_factor = if self.enemies.iter().any(|enemy| {
            self.config
                .bosses
                .iter()
                .any(|b| b.final_boss && Some(b.id) == enemy.boss_id)
        }) {
            0.30
        } else if self.enemies.iter().any(|enemy| enemy.boss) {
            0.45
        } else {
            1.0
        };
        let budget_rate =
            (0.9 + 0.32 * minute + 0.025 * minute * minute) * 0.6 * density * boss_factor;
        self.kill_activity *= (-FIXED_DT / 12.0).exp();
        let activity_multiplier =
            ((self.kill_activity / 12.0 * 1.25) / budget_rate.max(0.001)).clamp(1.0, 3.0);
        let budget_rate = budget_rate * activity_multiplier;
        self.spawn_budget += f64::from(budget_rate) / 60.0;
        let actor_cap = self.actor_cap();
        let mut alive = self.enemies.len();
        for _ in 0..8 {
            // The original does not draw gameplay RNG until one whole budget
            // point is available. It then rejects an unaffordable chosen cost.
            if self.spawn_budget < 1.0 {
                break;
            }
            let Some(spec) = self.choose_enemy(minute, false) else {
                break;
            };
            if self.spawn_budget < f64::from(spec.spawn_cost) {
                break;
            }
            if alive >= actor_cap {
                // Original failed-spawn handling retains at most this chosen
                // enemy's cost, not a fixed budget or accumulated wave debt.
                self.spawn_budget = self.spawn_budget.min(f64::from(spec.spawn_cost));
                break;
            }
            let Some(pos) = self.spawn_position(spec.radius) else {
                self.spawn_budget = self.spawn_budget.min(f64::from(spec.spawn_cost));
                break;
            };
            self.spawn_budget -= f64::from(spec.spawn_cost);
            self.add_enemy(pos, &spec);
            alive += 1;
        }
        let minimum = ((4.0 + 1.6 * minute).min(36.0) * density * boss_factor) as usize;
        let ordinary_alive = self
            .enemies
            .iter()
            .filter(|enemy| !enemy.boss && !enemy.elite)
            .count();
        for extra in 0..3 * density.ceil() as usize {
            if ordinary_alive + extra >= minimum || alive >= actor_cap {
                break;
            }
            let Some(spec) = self.choose_enemy(minute, false) else {
                break;
            };
            let Some(pos) = self.spawn_position(spec.radius) else {
                break;
            };
            self.add_enemy(pos, &spec);
            alive += 1;
        }
        if self.ticks >= self.next_elite_tick && alive < actor_cap {
            self.next_elite_tick = self.ticks + seconds_to_ticks((55.0 - 2.5 * minute).max(25.0));
            if let Some(spec) = self.choose_enemy(minute, true) {
                if let Some(pos) = self.spawn_position(spec.radius) {
                    self.add_enemy(pos, &spec);
                }
            }
        }
    }

    pub(super) fn actor_cap(&self) -> usize {
        ((50.0 * self.config.enemy_density / 100.0) as usize)
            .clamp(50, 120)
            .min(self.config.max_enemies)
    }

    pub(super) fn choose_enemy(&mut self, minute: f32, elite: bool) -> Option<EnemyArchetype> {
        let eligible: Vec<_> = self
            .config
            .enemy_types
            .iter()
            .filter(|enemy| {
                enemy.elite == elite && self.ticks >= seconds_to_ticks(enemy.first_seconds)
            })
            .map(|enemy| {
                let weight = if elite {
                    1.0
                } else {
                    (1.0 + 0.5 * (minute - enemy.first_seconds / 60.0).max(0.0)).min(4.0)
                        / enemy.spawn_cost.max(0.01)
                };
                (enemy, weight)
            })
            .collect();
        let total: f32 = eligible.iter().map(|(_, weight)| weight).sum();
        if total <= 0.0 {
            return None;
        }
        let mut roll = self.rng.f32() * total;
        for (enemy, weight) in &eligible {
            if roll < *weight {
                return Some((*enemy).clone());
            }
            roll -= *weight;
        }
        eligible.last().map(|(enemy, _)| (*enemy).clone())
    }

    pub(super) fn spawn_position(&mut self, radius: f32) -> Option<Vec2> {
        let mut pos = Vec2::ZERO;
        for _ in 0..16 {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let r = self.rng.range(
                self.config.spawn_radius * 0.85,
                self.config.spawn_radius * 1.1,
            );
            pos = self.position + Vec2::new(a.cos(), a.sin()) * r;
            let limit = self.config.arena_half_size - radius;
            pos.x = pos.x.clamp(-limit, limit);
            pos.z = pos.z.clamp(-limit, limit);
            if self.can_place_actor(pos, radius)
                && pos.distance(self.position) >= self.config.spawn_radius.min(8.0)
            {
                return Some(pos);
            }
        }
        // A deterministic boundary scan prevents a clamped ring from spawning inside a wall.
        let limit = self.config.arena_half_size - radius;
        for i in 0..32 {
            let a = i as f32 * std::f32::consts::TAU / 32.0;
            let candidate = Vec2::new(a.cos(), a.sin()) * limit;
            if self.can_place_actor(candidate, radius) && candidate.distance(self.position) > 4.0 {
                return Some(candidate);
            }
        }
        self.grounded_spawn_near(pos, self.position, radius)
    }

    pub(super) fn can_place_actor(&self, position: Vec2, radius: f32) -> bool {
        let limit = (self.config.arena_half_size - radius).max(0.0);
        position.x.abs() <= limit
            && position.z.abs() <= limit
            && !self.blocked(position, radius)
            && [
                Vec2::ZERO,
                Vec2::new(radius, 0.),
                Vec2::new(-radius, 0.),
                Vec2::new(0., radius),
                Vec2::new(0., -radius),
            ]
            .into_iter()
            .all(|offset| self.floor(position + offset).is_some())
    }

    /// Preserve the requested point when valid; otherwise search toward known
    /// ground. This does not invent floor inside WMO holes or consume RNG.
    pub(super) fn grounded_spawn_near(
        &self,
        desired: Vec2,
        fallback: Vec2,
        radius: f32,
    ) -> Option<Vec2> {
        (0..=64)
            .map(|step| desired + (fallback - desired) * (step as f32 / 64.))
            .find(|&point| self.can_place_actor(point, radius))
    }

    pub(super) fn add_enemy(&mut self, position: Vec2, spec: &EnemyArchetype) -> EntityId {
        let id = self.serial();
        let minute = self.elapsed() / 60.0;
        let zone = self.config.zone_multiplier * self.config.run_multiplier;
        let hp_curve = 1.0
            + 0.10 * minute
            + 0.036 * minute.powi(2)
            + if spec.elite { 0.00594 } else { 0.00704 } * minute.powi(3);
        // SHA0258 14594e308..33a: the harder zones gain this late-run
        // health factor on ordinary/elite spawns, capped at minute twenty.
        let late_health =
            1.0 + self.config.region_id.late_hp_factor() * (minute / 20.0).clamp(0.0, 1.0).powi(2);
        let hp = spec.hp * if spec.elite { 4.8 } else { 4.95 } * hp_curve * zone * late_health;
        let damage_curve = 1.0 + 0.07 * minute + 0.015 * minute.powi(2) + 0.0002 * minute.powi(3);
        let damage = spec.damage * if spec.elite { 1.0 } else { 1.25 } * damage_curve * zone.sqrt();
        self.enemies.push(Enemy {
            summoned_by: None,
            id,
            // Survivors rule: ordinary NPCs keep the player's level at their spawn.
            level: self.level,
            position,
            hp,
            max_hp: hp,
            radius: spec.radius,
            boss: false,
            boss_id: None,
            archetype_id: spec.id,
            elite: spec.elite,
            speed: spec.speed * 1.05,
            damage,
            xp: spec.xp,
            spawn_cost: spec.spawn_cost,
            attack_cd: 0.5 * spec.attack_interval,
            attack_interval: spec.attack_interval,
            attack_range: spec.attack_range,
            ranged: spec.ranged,
            casting_until: None,
            root: 0.0,
            slow: 0.0,
            slow_mult: 1.0,
            control_auras: Vec::new(),
            polymorph_until: 0,
        });
        id
    }

    pub(super) fn add_boss(&mut self, position: Vec2, spec: &BossEncounter) -> EntityId {
        let id = self.serial();
        let zone = self.config.zone_multiplier * self.config.run_multiplier;
        let hp = spec.hp * 5.75 * zone;
        self.enemies.push(Enemy {
            summoned_by: None,
            id,
            level: 0,
            position,
            hp,
            max_hp: hp,
            radius: spec.radius,
            boss: true,
            boss_id: Some(spec.id),
            archetype_id: spec.id.original_id(),
            elite: false,
            speed: spec.speed,
            damage: spec.damage * zone.sqrt(),
            xp: spec.xp,
            spawn_cost: 0.0,
            attack_cd: 1.0,
            attack_interval: spec.attack_interval,
            attack_range: spec.attack_range,
            ranged: None,
            casting_until: None,
            root: 0.0,
            slow: 0.0,
            slow_mult: 1.0,
            control_auras: Vec::new(),
            polymorph_until: 0,
        });
        id
    }

    pub(super) fn move_enemies(&mut self) {
        // Community enemies.rs uses 3-unit spatial cells. BTreeMap and ID order replace
        // randomized HashMap traversal so the core has a stable summation order.
        const CELL: f32 = 3.0;
        let bodies: Vec<(Vec2, f32)> = self
            .enemies
            .iter()
            .map(|e| (e.position, e.radius))
            .collect();
        let key = |p: Vec2| ((p.x / CELL).floor() as i32, (p.z / CELL).floor() as i32);
        let mut grid: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (i, &(p, _)) in bodies.iter().enumerate() {
            grid.entry(key(p)).or_default().push(i);
        }
        // A lethal enemy attack may consume a Soulstone and kill actors in the
        // revival pulse. Keep the original spatial snapshot, but resolve every
        // actor by stable identity after those removals instead of reusing indices.
        let actors: Vec<_> = self.enemies.iter().map(|e| e.id).collect();
        for (body_index, actor) in actors.into_iter().enumerate() {
            let Some(i) = self.enemies.iter().position(|e| e.id == actor) else {
                continue;
            };
            // Returning guardians have one movement owner. Retained combat
            // controls/fear must not hold or redirect the disengaged return.
            if self.move_dormant_guardian(actor) {
                continue;
            }
            if self.talent_stunned(actor) || self.racial_control_remaining(actor) > 0.0 {
                // Stun suspends both movement and attacking; root only stops
                // movement. Other timed controls continue to expire during it.
                let e = &mut self.enemies[i];
                e.root = (e.root - FIXED_DT).max(0.0);
                e.slow = (e.slow - FIXED_DT).max(0.0);
                if e.slow == 0.0 {
                    e.slow_mult = 1.0;
                }
                continue;
            }
            if self.class_move_feared(actor) {
                continue;
            }
            if self.boss_movement_locked(actor) || self.guardian_movement_locked(actor) {
                continue;
            }
            if self.enemies[i].polymorph_until > self.ticks {
                let angle = self.enemies[i].id as f32 * 2.399963 + (self.ticks / 90) as f32 * 1.2;
                let old = self.enemies[i].position;
                self.enemies[i].position = self.collide(
                    old,
                    old + Vec2::new(angle.cos(), angle.sin()) * (1.5 * FIXED_DT),
                    self.enemies[i].radius,
                );
                continue;
            }
            let damage_mult = self.enemy_damage_multiplier(self.enemies[i].id);
            let speed_mult = self.enemy_speed_multiplier(self.enemies[i].id);
            let (position, radius) = bodies[body_index];
            let (cx, cz) = key(position);
            let mut shove = Vec2::ZERO;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cell) = grid.get(&(cx + dx, cz + dz)) {
                        for &j in cell {
                            if body_index == j {
                                continue;
                            }
                            let (other, other_radius) = bodies[j];
                            let delta = position - other;
                            let distance = delta.length();
                            if distance > 1e-4 && distance < radius + other_radius {
                                shove += delta / distance * (radius + other_radius - distance);
                            } else if distance <= 1e-4 {
                                shove +=
                                    Vec2::new((body_index as f32).sin(), (body_index as f32).cos())
                                        * 0.1;
                            }
                        }
                    }
                }
            }
            let e = &mut self.enemies[i];
            e.attack_cd -= FIXED_DT;
            e.root = (e.root - FIXED_DT).max(0.0);
            e.slow = (e.slow - FIXED_DT).max(0.0);
            if e.slow == 0.0 {
                e.slow_mult = 1.0;
            }
            let delta = self.position - e.position;
            let contact = delta.length() <= e.attack_range;
            let in_cast_range = e
                .ranged
                .is_some_and(|ranged| delta.length() <= ranged.range);
            let mut attack = false;
            let mut attack_kind = EnemyAttackKind::Melee;
            if let Some(end) = e.casting_until {
                if self.ticks >= end {
                    e.casting_until = None;
                    attack = in_cast_range;
                    if let Some(ranged) = e.ranged {
                        attack_kind = EnemyAttackKind::Ranged {
                            spell_id: ranged.spell_id,
                        };
                    }
                }
            } else if let Some(ranged) = e.ranged {
                if in_cast_range && e.attack_cd <= 0.0 {
                    e.casting_until = Some(self.ticks + seconds_to_ticks(ranged.cast_time));
                    e.attack_cd = e.attack_interval;
                    self.events.push(Event::EnemyCastStarted {
                        id: e.id,
                        spell_id: ranged.spell_id,
                        position: e.position,
                        target: self.position,
                        cast_time: ranged.cast_time,
                    });
                }
            } else if contact && e.attack_cd <= 0.0 {
                attack = true;
                e.attack_cd = e.attack_interval;
            }
            let movement =
                if !contact && !in_cast_range && e.casting_until.is_none() && e.root == 0.0 {
                    delta.normalized() * (e.speed * speed_mult * e.slow_mult * FIXED_DT)
                } else {
                    Vec2::ZERO
                };
            let desired = e.position + movement + shove * (FIXED_DT * 8.0).min(0.5);
            let old = e.position;
            let damage = e.damage * damage_mult;
            let mut next = self.collide(old, desired, radius);
            // The greybox has solid obstacles; deterministic sidestepping prevents the
            // direct pursuit from remaining pinned to the middle of a rectangular wall.
            if movement.length_squared() > 0.0 && (next - old).length_squared() < 1e-6 {
                let dir = delta.normalized();
                let side = if body_index % 2 == 0 { 1.0 } else { -1.0 };
                next = self.collide(
                    old,
                    old + Vec2::new(-dir.z, dir.x) * (side * self.enemies[i].speed * FIXED_DT),
                    radius,
                );
            }
            self.enemies[i].position = next;
            if attack && damage > 0.0 {
                self.events.push(Event::EnemyAttack {
                    id: self.enemies[i].id,
                    position: self.enemies[i].position,
                    damage,
                });
                let source = self.enemies[i].id;
                let position = self.enemies[i].position;
                // Source reflects raw incoming melee damage before reduction/absorb.
                self.amulet_melee_reflect(source, damage);
                let (outcome, hurt_event) = self.receive_damage_with_receipt(damage, source);
                let hurt_event_back =
                    hurt_event.and_then(|index| u32::try_from(self.events.len() - index).ok());
                self.events.push(Event::EnemyAttackResolved {
                    id: source,
                    position,
                    kind: attack_kind,
                    outcome,
                    hurt_event_back,
                });
                if self.hp == 0.0 {
                    return;
                }
            }
        }
    }
}
