//! Simulation summons rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn class_begin_pets(&mut self) {
        let supremacy = self.talents.bonuses().source_stats[32] > 0.;
        for (key, e, rank) in self.class_effects() {
            let address = if e.tag == 29 {
                u64::from(e.words[2]) | (u64::from(e.words[3]) << 32)
            } else if supremacy && e.tag == 33 {
                u64::from(e.words[4]) | (u64::from(e.words[5]) << 32)
            } else {
                continue;
            };
            let Some(pet) = SOURCE_PETS.iter().find(|p| p.source_va == address).copied() else {
                continue;
            };
            // Source1459c5ab0 excludes only lesser demons with Supremacy.
            if supremacy && (1..=4).contains(&pet.kind) {
                continue;
            }
            // Tag29 is one constructor call per source effect record. Two
            // records may intentionally use the same template (trees/wolves).
            // Keep the distinct Tag33/Supremacy uniqueness rule unchanged.
            let already_present = if e.tag == 29 {
                self.classes
                    .summons
                    .iter()
                    .any(|p| p.initial_effect_key == Some(key))
            } else {
                self.classes
                    .summons
                    .iter()
                    .any(|p| p.snapshot.display_id == pet.display_id)
            };
            if already_present {
                continue;
            }
            if self.class_spawn_pet(pet, u64::MAX) {
                let summon = self.classes.summons.last_mut().unwrap();
                if e.tag == 29 {
                    summon.initial_effect_key = Some(key);
                } else if pet.kind != 7 {
                    summon.damage_scale = 1. + (rank - 1.).max(0.) * 0.2;
                }
            }
        }
    }

    pub(super) fn class_summon_radius(scale: f32) -> f32 {
        0.35 * scale.abs().max(0.25)
    }

    pub(super) fn class_summon_spawn_position(&self, desired: Vec2, scale: f32) -> Option<Vec2> {
        self.grounded_spawn_near(desired, self.position, Self::class_summon_radius(scale))
    }

    pub(super) fn class_summon_move(&self, old: Vec2, desired: Vec2, scale: f32) -> Vec2 {
        let radius = Self::class_summon_radius(scale);
        // Small sweep steps prevent a valid destination beyond a narrow wall or
        // an indoor hole from permitting a teleport through the missing floor.
        let delta = desired - old;
        let steps = (delta.length() / 0.15).ceil().max(1.) as usize;
        let mut point = old;
        for _ in 0..steps.min(2048) {
            let requested = point + delta / steps as f32;
            let next = self.collide(point, requested, radius);
            if self.can_place_actor(next, radius) {
                point = next;
            } else {
                // Slide on the safe axis if possible, never invent a floor.
                let x = Vec2::new(next.x, point.z);
                let z = Vec2::new(point.x, next.z);
                if self.can_place_actor(x, radius) {
                    point = x;
                } else if self.can_place_actor(z, radius) {
                    point = z;
                } else {
                    break;
                }
            }
        }
        point
    }

    pub(super) fn class_spawn_pet(&mut self, pet: SourcePetDefinition, until: u64) -> bool {
        let skill = match pet.kind {
            7 => SkillId::ShadowBolt,
            8 => SkillId::SearingPain,
            _ => self.config.class_id.initial_skill(),
        };
        let n = self.classes.summons.len() as f32;
        let desired = self.position + Vec2::new(2.4 + n * 0.7, 1.2);
        let Some(position) = self.class_summon_spawn_position(desired, pet.scale) else {
            return false;
        };
        let serial = self.serial();
        // Keep the existing deterministic formation slot in the Myth adapter.
        // The source constructor samples a random angle; floor safety and
        // movement must not silently advance the combat random stream.
        let offset = desired - self.position;
        self.classes.pet_motion.insert(
            serial,
            PetMotion {
                goal: position,
                speed: 0.,
                decision: self.ticks,
                target: None,
                formation_angle: (-offset.z).atan2(offset.x) - self.locomotion.facing,
                empowered: false,
            },
        );
        self.classes.summons.push(Summon {
            initial_effect_key: None,
            snapshot: SummonSnapshot {
                id: serial,
                skill,
                display_id: pet.display_id,
                position,
                facing: self.locomotion.facing,
                scale: pet.scale,
                remaining: None,
                kind: SummonKind::Pet,
            },
            until,
            next: self.ticks + seconds_to_ticks(pet.period),
            damage: pet.damage,
            damage_scale: 1.,
            interval: pet.period,
            range: if pet.spell_id > 0 {
                28.
            } else if pet.kind == 5 {
                15.
            } else {
                7.
            },
            targets: if matches!(pet.kind, 2 | 3 | 7) {
                2
            } else if pet.kind == 5 {
                10
            } else if pet.kind == 8 {
                6
            } else {
                1
            },
            spell_id: pet.spell_id,
        });
        true
    }

    pub(super) fn class_pet_target(
        &self,
        summon: &Summon,
        current: Option<EntityId>,
    ) -> Option<EntityId> {
        let eligible = |e: &&Enemy| {
            e.hp > 0.
                && e.polymorph_until <= self.ticks
                && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
        };
        let old = self
            .enemies
            .iter()
            .filter(eligible)
            .find(|e| Some(e.id) == current && e.position.distance(self.position) <= 32.);
        let priority = |e: &Enemy| {
            (
                e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake),
                e.elite,
            )
        };
        let best = self
            .enemies
            .iter()
            .filter(eligible)
            .filter(|e| {
                e.position.distance(self.position) <= 28.
                    && e.position.distance(summon.snapshot.position) <= 26.
            })
            .min_by(|a, b| {
                priority(b)
                    .cmp(&priority(a))
                    .then_with(|| {
                        a.position
                            .distance(summon.snapshot.position)
                            .total_cmp(&b.position.distance(summon.snapshot.position))
                    })
                    .then(a.id.cmp(&b.id))
            });
        // Source retains its current target inside the larger 32-yard leash,
        // unless a higher encounter priority is available. The original
        // helper's overkill/other-pet reservation score remains a separate
        // adapter difference, not a reason to retarget on every render frame.
        match (old, best) {
            (Some(a), Some(b)) if priority(b) > priority(a) => Some(b.id),
            (Some(a), _) => Some(a.id),
            (_, Some(b)) => Some(b.id),
            _ => None,
        }
    }

    pub(super) fn class_move_pet(&mut self, index: usize) {
        let summon = self.classes.summons[index].clone();
        let Some(pet) = SOURCE_PETS
            .iter()
            .find(|p| p.display_id == summon.snapshot.display_id)
        else {
            return;
        };
        let Some(mut motion) = self.classes.pet_motion.get(&summon.snapshot.id).cloned() else {
            return;
        };
        if motion.decision <= self.ticks {
            // Original 14593ee8b..ee9b: make a new decision every 0.25 sec;
            // 1459486f0 then interpolates the resulting move at constant speed.
            motion.decision = self.ticks + seconds_to_ticks(0.25);
            let angle = motion.formation_angle + self.locomotion.facing;
            let formation = self.position
                + Vec2::new(angle.cos(), -angle.sin()) * if pet.kind < 5 { 2.8 } else { 4.5 };
            let origin = summon.snapshot.position;
            let base_speed = self.hero_speed();
            let mut requested = None;
            if origin.distance(self.position) > 40. {
                requested = Some((formation, base_speed * 3.));
            } else if summon.spell_id != 0 {
                if origin.distance(formation) > 3.5 {
                    requested = Some((formation, base_speed.max(7.) * 1.15));
                }
            } else {
                motion.target = self.class_pet_target(&summon, motion.target);
                if let Some(target) = motion
                    .target
                    .and_then(|id| self.enemies.iter().find(|e| e.id == id))
                {
                    let mut goal = target.position;
                    if pet.kind != 0 {
                        let angle =
                            (summon.snapshot.id as u16) as f32 * 2.4 + motion.formation_angle;
                        goal += Vec2::new(angle.cos(), -angle.sin()) * 1.3;
                    }
                    let delta = goal - origin;
                    if delta.length() > 2.6 {
                        requested =
                            Some((goal - delta.normalized() * 1.6, (base_speed * 2.2).max(16.)));
                    }
                } else if origin.distance(formation) > 4. {
                    requested = Some((formation, base_speed.max(7.) * 1.2));
                }
            }
            if let Some((goal, speed)) = requested {
                if goal.distance(origin) >= 0.3 {
                    motion.goal = goal;
                    motion.speed = speed;
                }
            }
        }
        let delta = motion.goal - summon.snapshot.position;
        let desired = summon.snapshot.position
            + delta.normalized() * delta.length().min(motion.speed * FIXED_DT);
        let point =
            self.class_summon_move(summon.snapshot.position, desired, summon.snapshot.scale);
        let movement = point - summon.snapshot.position;
        let p = &mut self.classes.summons[index];
        p.snapshot.position = point;
        if movement.length() > 0.0001 {
            p.snapshot.facing = (-movement.x).atan2(-movement.z);
        }
        self.classes.pet_motion.insert(summon.snapshot.id, motion);
    }

    pub(super) fn tick_infernal_pulses(&mut self) {
        let infernal = SOURCE_PETS.iter().find(|p| p.kind == 6).unwrap().display_id;
        let summons: Vec<_> = self
            .classes
            .summons
            .iter()
            .filter(|s| s.snapshot.display_id == infernal)
            .cloned()
            .collect();
        for pet in summons {
            let key = 200000 + pet.snapshot.id as usize;
            if self
                .classes
                .ready
                .get(&key)
                .is_some_and(|t| *t > self.ticks)
            {
                continue;
            }
            let skill = SkillId::Hellfire;
            let damage_bonus = if self.skill_levels[skill.index()] > 0 {
                self.skill_damage_bonus[skill.index()]
            } else {
                let owned: Vec<_> = self
                    .skill_order
                    .iter()
                    .filter(|id| self.skill_levels[id.index()] > 0)
                    .collect();
                owned
                    .iter()
                    .map(|id| self.skill_damage_bonus[id.index()])
                    .sum::<f32>()
                    / owned.len().max(1) as f32
            };
            let s =
                self.skill_at_bonus(skill, self.skill_levels[skill.index()].max(1), damage_bonus);
            self.classes
                .ready
                .insert(key, self.ticks + seconds_to_ticks(s.cooldown.max(0.5)));
            let targets = self.class_targets(pet.snapshot.position, s.radius, 0);
            if let Some((target, _)) = targets.first() {
                self.events.push(Event::SummonAttack {
                    summon: pet.snapshot.id,
                    target: *target,
                    spell_id: skill.definition().spell_id,
                });
            }
            self.events.push(Event::SourceSpellVisual {
                spell_id: skill.definition().spell_id,
                origin: pet.snapshot.position,
                target: pet.snapshot.position,
                duration: 0.8,
            });
            let empowered = self
                .classes
                .pet_motion
                .get_mut(&pet.snapshot.id)
                .is_some_and(|motion| std::mem::take(&mut motion.empowered));
            let damage = s.damage * pet.damage_scale * if empowered { 1.5 } else { 1. };
            let mut hits = Vec::new();
            for (target, _) in targets {
                self.class_hit(skill, target, damage, None, &mut hits);
            }
            if self.rng.f32() < self.talents.bonuses().source_stats[31] {
                hits.extend(hits.clone());
            }
            for hit in hits {
                self.apply_hit_from(
                    hit,
                    Some((pet.snapshot.id, skill.definition().spell_id, true)),
                );
            }
        }
    }

    pub(super) fn class_place_totem(
        &mut self,
        skill: SkillId,
        s: &SkillSnapshot,
        hits: &mut Vec<Hit>,
    ) {
        let desired = self.position
            + if self.classes.proc_guard {
                Vec2::new(2., 0.)
            } else {
                Vec2::ZERO
            };
        let Some(position) = self.class_summon_spawn_position(desired, 1.) else {
            return;
        };
        // Original145933b08 permits overlapping instances (cap40 per skill),
        // expiring the oldest through the same Call of Flame rule path.
        if self
            .classes
            .summons
            .iter()
            .filter(|p| p.snapshot.skill == skill && p.snapshot.kind == SummonKind::Totem)
            .count()
            >= 40
        {
            if let Some(index) = self
                .classes
                .summons
                .iter()
                .position(|p| p.snapshot.skill == skill && p.snapshot.kind == SummonKind::Totem)
            {
                let old = self.classes.summons.remove(index);
                self.class_totem_expired(old.snapshot.position, hits);
            }
        }
        let serial = self.serial();
        self.classes.summons.push(Summon {
            initial_effect_key: None,
            snapshot: SummonSnapshot {
                id: serial,
                skill,
                display_id: if skill == SkillId::MagmaTotem {
                    4589
                } else {
                    4587
                },
                position,
                facing: self.locomotion.facing,
                scale: 1.,
                remaining: Some(s.duration),
                kind: SummonKind::Totem,
            },
            until: self.ticks + seconds_to_ticks(s.duration),
            next: self.ticks + 1,
            damage: s.damage,
            damage_scale: 1.,
            interval: s.tick_interval.max(1.),
            range: if s.range > 0. { s.range } else { s.radius },
            targets: if skill == SkillId::MagmaTotem {
                0
            } else {
                s.target_count.max(1)
            },
            // Source SkillDefinition+0x64, consumed by periodic updater.
            spell_id: if skill == SkillId::MagmaTotem {
                8187
            } else {
                3606
            },
        });
    }

    pub(super) fn tick_class_summons(&mut self, hits: &mut Vec<Hit>) {
        let mut arrived = Vec::new();
        self.classes.missiles.retain(|missile| {
            if missile.due <= self.ticks {
                arrived.push(missile.clone());
                false
            } else {
                true
            }
        });
        for missile in arrived {
            self.apply_hit_from(
                missile.hit,
                Some((missile.summon, missile.spell_id, missile.pet)),
            );
        }
        let expired: Vec<_> = self
            .classes
            .summons
            .iter()
            .filter(|p| {
                p.until <= self.ticks
                    && p.snapshot.kind == SummonKind::Totem
                    && p.snapshot.skill != SkillId::Lightwell
            })
            .map(|p| p.snapshot.position)
            .collect();
        for position in expired {
            self.class_totem_expired(position, hits);
        }
        self.classes.summons.retain(|p| p.until > self.ticks);
        self.classes
            .pet_focus
            .retain(|id, _| self.classes.summons.iter().any(|s| s.snapshot.id == *id));
        self.classes
            .pet_motion
            .retain(|id, _| self.classes.summons.iter().any(|s| s.snapshot.id == *id));
        self.tick_infernal_pulses();
        let mut due = Vec::new();
        for i in 0..self.classes.summons.len() {
            if self.classes.summons[i].snapshot.kind == SummonKind::Pet {
                self.class_move_pet(i);
                let p = &self.classes.summons[i];
                if p.spell_id == 0
                    && self
                        .classes
                        .pet_motion
                        .get(&p.snapshot.id)
                        .and_then(|m| m.target)
                        .and_then(|id| self.enemies.iter().find(|e| e.id == id && e.hp > 0.))
                        .is_none_or(|e| e.position.distance(p.snapshot.position) > 3.5)
                {
                    continue;
                }
            }
            let p = &mut self.classes.summons[i];
            if p.next <= self.ticks {
                due.push(p.clone());
                let interval = seconds_to_ticks(p.interval).max(1);
                p.next = if p.snapshot.kind == SummonKind::Pet {
                    self.ticks + interval
                } else {
                    p.next + interval
                };
            }
        }
        for summon in due {
            let pet = SOURCE_PETS
                .iter()
                .find(|p| p.display_id == summon.snapshot.display_id)
                .copied();
            let mut targets =
                self.class_targets(summon.snapshot.position, summon.range, summon.targets);
            if summon.snapshot.kind == SummonKind::Pet && summon.spell_id == 0 {
                if let Some(target) = self
                    .classes
                    .pet_motion
                    .get(&summon.snapshot.id)
                    .and_then(|m| m.target)
                {
                    if let Some(e) = self.enemies.iter().find(|e| e.id == target && e.hp > 0.) {
                        targets.retain(|(id, _)| *id != target);
                        targets.insert(0, (e.id, e.position));
                        if summon.targets > 0 {
                            targets.truncate(summon.targets as usize);
                        }
                    }
                }
            }
            // Original Pit Lord Searing Pain dispatch1459739c5..145973a06
            // queues target i with an additional i * 0.12 seconds. This is a
            // rule timer even though spell5676 itself has no missile flight.
            let stagger_targets: Vec<_> = targets.iter().map(|(id, _)| *id).collect();
            let bonuses = self.talents.bonuses();
            let stats = self.bonuses();
            if pet.is_some_and(|p| p.kind == 1) && bonuses.source_stats[30] > 0. {
                for dot in &self.classes.dots {
                    if dot.skill == SkillId::Immolate
                        && !targets.iter().any(|(id, _)| *id == dot.target)
                    {
                        if let Some(e) = self.enemies.iter().find(|e| e.id == dot.target) {
                            targets.push((e.id, e.position));
                        }
                    }
                }
            }
            let count = self
                .classes
                .counters
                .entry(100000 + summon.snapshot.id as usize)
                .or_default();
            *count += 1;
            let attack_count = *count;
            let pet_buff: f32 = self
                .classes
                .buffs
                .iter()
                .filter(|b| b.until > self.ticks && b.skill.definition().status == 10)
                .map(|b| b.strength)
                .sum();
            let empowered = pet.is_some_and(|p| p.kind == 7)
                && !targets.is_empty()
                && self
                    .classes
                    .pet_motion
                    .get_mut(&summon.snapshot.id)
                    .is_some_and(|motion| std::mem::take(&mut motion.empowered));
            let mut pet_hits = Vec::new();
            if let Some((target, _)) = targets.first() {
                self.events.push(Event::SummonAttack {
                    summon: summon.snapshot.id,
                    target: *target,
                    spell_id: summon.spell_id,
                });
            }
            if summon.snapshot.kind == SummonKind::Totem {
                let healing: f32 = self
                    .class_effects()
                    .iter()
                    .filter(|(_, e, _)| e.tag == 22)
                    .map(|(_, e, rank)| e.f(1) * rank)
                    .sum();
                if healing > 0. {
                    self.class_heal(self.max_hp() * healing, hits);
                }
                if summon.snapshot.skill == SkillId::MagmaTotem {
                    self.events.push(Event::SourceSpellVisual {
                        spell_id: summon.spell_id,
                        origin: summon.snapshot.position,
                        target: summon.snapshot.position,
                        duration: 0.5,
                    });
                }
            }
            for (index, (target, point)) in targets.into_iter().enumerate() {
                let mut damage = summon.damage;
                if let Some(pet) = pet {
                    damage = if matches!(pet.kind, 7 | 8) {
                        self.skill_at_bonus(
                            summon.snapshot.skill,
                            self.skill_levels[summon.snapshot.skill.index()].max(1),
                            self.skill_damage_bonus[summon.snapshot.skill.index()],
                        )
                        .damage
                            * summon.damage
                    } else {
                        damage
                            * (1. + 0.12 * self.level.saturating_sub(1) as f32)
                            * (1. + stats.damage)
                    };
                    damage *= summon.damage_scale
                        * (1. + bonuses.source_stats[17] + pet_buff)
                        * if empowered { 1.5 } else { 1. };
                    if pet.kind == 1 {
                        damage *= 1.05 * (1. + bonuses.source_stats[30]);
                    }
                    if pet.kind == 3 && self.class_effects().iter().any(|(_, e, _)| e.tag == 31) {
                        damage *= 1.1 * (1. + stats.damage_reduction * 3. + stats.max_health * 2.);
                    }
                    if pet.kind == 2 {
                        let rank = self
                            .class_effects()
                            .iter()
                            .filter(|(_, e, _)| e.tag == 30)
                            .map(|(_, _, rank)| *rank as usize)
                            .max()
                            .unwrap_or(0);
                        if rank > 0 {
                            if let Some(e) = self.enemies.iter().find(|e| e.id == target) {
                                // VA145974319..37b, source table147332208.
                                damage *= 1.
                                    + (1. - e.hp / e.max_hp.max(1.)).clamp(0., 1.)
                                        * [0.5, 1., 2.][rank.min(3) - 1];
                            }
                        }
                    }
                    if pet.kind == 7 && index == 0 {
                        let special = self
                            .enemies
                            .iter()
                            .any(|e| e.id == target && (e.boss || e.elite));
                        let rank = self
                            .class_effects()
                            .iter()
                            .filter(|(_, e, _)| {
                                e.tag == 33
                                    && (u64::from(e.words[4]) | u64::from(e.words[5]) << 32)
                                        == pet.source_va
                            })
                            .map(|(_, _, r)| *r as u32)
                            .max()
                            .unwrap_or(1);
                        let focus = self
                            .classes
                            .pet_focus
                            .entry(summon.snapshot.id)
                            .or_insert((target, 0));
                        if focus.0 != target || !special {
                            *focus = (target, 0);
                        }
                        if special {
                            damage *= 1. + 0.2 * focus.1.min(rank.min(3) + 2) as f32;
                            focus.1 += 1;
                        }
                    }
                    if pet.kind == 5 {
                        if attack_count.is_multiple_of(3) {
                            damage *= 2.;
                        }
                        if self
                            .enemies
                            .iter()
                            .any(|e| e.id == target && e.hp < e.max_hp * 0.3)
                        {
                            damage *= 1.5;
                        }
                    }
                    if pet.kind == 8 && index == 0 {
                        damage *= 1.25;
                    }
                    if pet.kind == 4
                        && self
                            .classes
                            .dots
                            .iter()
                            .any(|d| d.target == target && d.skill == SkillId::Corruption)
                    {
                        damage *= 1.2;
                        self.talent_stun(target, 2.);
                    }
                    // Pet Echo and critical chance are distinct source stats; a pet
                    // hit must never feed the hero's cast/shot/critical proc chain.
                    let critical = self.rng.f32()
                        < (0.05 + stats.crit_chance + bonuses.source_stats[29]).min(1.);
                    damage *= if critical { 2. + stats.crit_damage } else { 1. };
                    let hit = Hit {
                        target,
                        skill: summon.snapshot.skill,
                        damage,
                        critical,
                        attack_id: None,
                    };
                    pet_hits.push((hit, false));
                    if self.rng.f32() < bonuses.source_stats[31] {
                        pet_hits.push((hit, true));
                    }
                    if pet.kind == 2 && self.class_effects().iter().any(|(_, e, _)| e.tag == 30) {
                        if let Some(dot) = self
                            .classes
                            .dots
                            .iter_mut()
                            .filter(|d| d.target == target && !d.secondary)
                            .max_by_key(|d| self.skill_levels[d.skill.index()])
                        {
                            let consumed = ((dot.remaining as f32) * 0.1).ceil() as u32;
                            let amount = dot.damage * consumed as f32 * 1.5;
                            dot.remaining = dot.remaining.saturating_sub(consumed);
                            pet_hits.push((
                                Hit {
                                    damage: amount,
                                    critical: false,
                                    ..hit
                                },
                                true,
                            ));
                        }
                    }
                    for (key, e, rank) in self.class_effects() {
                        if e.tag == 0
                            && e.words[10] & 255 == 6
                            && self
                                .classes
                                .ready
                                .get(&key)
                                .is_none_or(|t| *t <= self.ticks)
                            && self.rng.f32() < e.f(1) * rank
                        {
                            self.classes
                                .ready
                                .insert(key, self.ticks + seconds_to_ticks(e.f(2)));
                            if let Some(skill) = e.skill(16) {
                                self.class_free_cast(skill, hits);
                            }
                        }
                        if e.tag == 6 && e.words[6] & 255 == 6 {
                            for (other, _) in self.class_targets(point, 10., e.words[1] + 1) {
                                if other != target {
                                    pet_hits.push((
                                        Hit {
                                            target: other,
                                            damage: damage * e.f(2) * rank,
                                            ..hit
                                        },
                                        true,
                                    ));
                                }
                            }
                        }
                        if e.tag == 7 && e.words[6] & 255 == 6 && self.rng.f32() < e.f(1) * rank {
                            for _ in 0..e.words[2] {
                                pet_hits.push((
                                    Hit {
                                        damage: damage * e.f(3),
                                        ..hit
                                    },
                                    true,
                                ));
                            }
                        }
                        if e.tag == 31 && pet.kind == 3 {
                            self.hero_shield = (self.hero_shield + damage * e.f(1) * rank)
                                .min(self.max_hp() * 0.25);
                        }
                    }
                } else {
                    let (damage, critical) = self.roll_damage(damage);
                    pet_hits.push((
                        Hit {
                            target,
                            skill: summon.snapshot.skill,
                            damage,
                            critical,
                            attack_id: None,
                        },
                        true,
                    ));
                }
                if pet.is_none() && summon.snapshot.kind != SummonKind::Totem && summon.spell_id > 0
                {
                    self.events.push(Event::SourceSpellVisual {
                        spell_id: summon.spell_id,
                        origin: summon.snapshot.position,
                        target: point,
                        duration: 0.5,
                    });
                }
            }
            for (hit, extra) in pet_hits {
                if pet.is_some() || summon.snapshot.skill == SkillId::SearingTotem {
                    let delay = if pet.is_some_and(|p| p.kind == 8) {
                        stagger_targets
                            .iter()
                            .position(|id| *id == hit.target)
                            .unwrap_or(0) as f32
                            * 0.12
                    } else {
                        0.
                    };
                    self.class_pet_contact(&summon, hit, delay, extra);
                } else {
                    self.apply_hit_from(hit, Some((summon.snapshot.id, summon.spell_id, false)));
                }
            }
        }
    }

    pub(super) fn class_succubus_kill(&mut self, summon: &Summon) {
        if !SOURCE_PETS
            .iter()
            .any(|pet| pet.kind == 4 && pet.display_id == summon.snapshot.display_id)
        {
            return;
        }
        let skill = SkillId::DeathCoil;
        let coil = self.skill_at_bonus(
            skill,
            self.skill_levels[skill.index()].max(1),
            self.skill_damage_bonus[skill.index()],
        );
        // Source14596eed9..ef39: a uniform live target in the HERO's range,
        // after actual damage/death settlement. The launch origin stays the pet.
        let candidates: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && e.position.distance(self.position) <= coil.range
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
            })
            .map(|e| e.id)
            .collect();
        if candidates.is_empty() {
            return;
        }
        let target = candidates[(self.rng.next() % candidates.len() as u64) as usize];
        let (damage, critical) = self.roll_damage(coil.damage);
        self.class_pet_contact(
            summon,
            Hit {
                target,
                skill,
                damage: damage * 0.5,
                critical,
                attack_id: None,
            },
            0.,
            true,
        );
    }

    pub(super) fn class_pet_contact(&mut self, summon: &Summon, hit: Hit, delay: f32, extra: bool) {
        let Some(target_position) = self
            .enemies
            .iter()
            .find(|e| e.id == hit.target)
            .map(|e| e.position)
        else {
            return;
        };
        let spell_id = if hit.skill == summon.snapshot.skill {
            summon.spell_id
        } else {
            hit.skill.definition().spell_id
        };
        let speed = source_pet_missile_speed(spell_id);
        if speed > 0. {
            let duration = target_position.distance(summon.snapshot.position) / speed + delay;
            let id = self.serial();
            self.classes.missiles.push(PetMissile {
                id,
                summon: summon.snapshot.id,
                spell_id,
                due: self.ticks + seconds_to_ticks(duration).max(1),
                hit,
                pet: summon.snapshot.kind == SummonKind::Pet,
            });
            self.events.push(Event::SummonMissile {
                id,
                summon: summon.snapshot.id,
                spell_id,
                origin: summon.snapshot.position,
                target: hit.target,
                target_position,
                duration,
            });
        } else {
            if spell_id > 0 {
                self.events.push(Event::SourceSpellVisual {
                    spell_id,
                    origin: summon.snapshot.position,
                    target: target_position,
                    duration: 0.5,
                });
            }
            if delay > 0. {
                let id = self.serial();
                self.classes.missiles.push(PetMissile {
                    id,
                    summon: summon.snapshot.id,
                    spell_id,
                    due: self.ticks + seconds_to_ticks(delay).max(1),
                    hit,
                    pet: summon.snapshot.kind == SummonKind::Pet,
                });
            } else {
                self.apply_hit_from(
                    hit,
                    Some((
                        summon.snapshot.id,
                        spell_id,
                        summon.snapshot.kind == SummonKind::Pet,
                    )),
                );
                if !extra
                    && spell_id == 0
                    && !self.enemies.iter().any(|e| e.id == hit.target && e.hp > 0.)
                {
                    self.class_succubus_kill(summon);
                }
            }
        }
    }

    pub(super) fn class_cast_summoning(&mut self, id: SkillId) {
        // Source Effect33 (145943d62) accepts successful-cast event3 only.
        // Free casts and echo are guarded; periodic/ordinary hits never roll.
        // Demonic Tyranny and an existing matching pet skip BEFORE the RNG.
        if id.definition().damage <= 0.
            || id.definition().behavior == SpellBehavior::Reactive
            || self.talents.bonuses().source_stats[32] > 0.
        {
            return;
        }
        for (_, e, rank) in self.class_effects() {
            if e.tag != 33 {
                continue;
            }
            let va = u64::from(e.words[4]) | (u64::from(e.words[5]) << 32);
            let Some(pet) = SOURCE_PETS.iter().find(|p| p.source_va == va).copied() else {
                continue;
            };
            if self
                .classes
                .summons
                .iter()
                .any(|p| p.snapshot.display_id == pet.display_id)
            {
                continue;
            }
            if self.rng.f32() >= e.f(1) {
                continue;
            }
            let until = self.ticks + seconds_to_ticks(e.f(2));
            if !self.class_spawn_pet(pet, until) {
                continue;
            }
            if pet.kind != 7 {
                // VA145946ef6: original pet+0x70 stores 100/120/140%.
                self.classes.summons.last_mut().unwrap().damage_scale =
                    1. + (rank - 1.).max(0.) * 0.2;
            }
            if pet.kind == 6 {
                for (target, _) in self.class_targets(self.position, 8., 0) {
                    self.talent_stun(target, 2.);
                }
            }
        }
    }

    pub(super) fn tick_class_summoning(&mut self) {
        for (key, e, _) in self.class_effects() {
            if !matches!(e.tag, 32 | 34)
                || self
                    .classes
                    .ready
                    .get(&key)
                    .is_some_and(|t| *t > self.ticks)
            {
                continue;
            }
            if e.tag == 32 {
                if self.talents.bonuses().source_stats[32] > 0. {
                    self.classes
                        .ready
                        .insert(key, self.ticks + seconds_to_ticks(12.));
                    for summon in &self.classes.summons {
                        if SOURCE_PETS.iter().any(|p| {
                            matches!(p.kind, 6 | 7) && p.display_id == summon.snapshot.display_id
                        }) {
                            if let Some(motion) =
                                self.classes.pet_motion.get_mut(&summon.snapshot.id)
                            {
                                motion.empowered = true;
                            }
                        }
                    }
                    continue;
                }
                self.classes
                    .ready
                    .insert(key, self.ticks + seconds_to_ticks(e.f(1)));
                for _ in 0..e.words[2] {
                    if self
                        .classes
                        .summons
                        .iter()
                        .filter(|s| s.until != u64::MAX)
                        .count()
                        >= 12
                    {
                        break;
                    }
                    let kinds = [1, 2, 3, 4];
                    let kind = kinds[(self.rng.next() % 4) as usize];
                    if let Some(pet) = SOURCE_PETS.iter().find(|p| p.kind == kind).copied() {
                        let duration = e.f(4) + (e.f(3) - e.f(4)) * self.rng.f32();
                        self.class_spawn_pet(pet, self.ticks + seconds_to_ticks(duration));
                    }
                }
            } else {
                let va = u64::from(e.words[4]) | (u64::from(e.words[5]) << 32);
                let period = (e.f(2) * self.bonuses().cooldown_multiplier()).max(e.f(3));
                self.classes
                    .ready
                    .insert(key, self.ticks + seconds_to_ticks(period));
                if let Some(pet) = SOURCE_PETS.iter().find(|p| p.source_va == va).copied() {
                    if self
                        .classes
                        .summons
                        .iter()
                        .filter(|p| p.snapshot.display_id == pet.display_id)
                        .count()
                        < 2
                    {
                        self.class_spawn_pet(pet, self.ticks + seconds_to_ticks(e.f(1)));
                    }
                }
            }
        }
    }
}
