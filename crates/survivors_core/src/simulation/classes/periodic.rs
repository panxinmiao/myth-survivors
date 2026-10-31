//! Simulation periodic rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn class_dot(
        &mut self,
        skill: SkillId,
        target: EntityId,
        damage: f32,
        seconds: f32,
        interval: f32,
        secondary: bool,
    ) {
        let interval = interval.max(FIXED_DT);
        let remaining = (seconds / interval).round().max(1.) as u32;
        // Source enemy.apply_dot VA1458bd260 retains independent layers. At
        // the cap, remove the layer with the fewest ticks left, not every DoT.
        let cap = self.dot_stack_limit() as usize;
        while self
            .classes
            .dots
            .iter()
            .filter(|d| d.target == target && d.skill == skill && d.remaining > 0)
            .count()
            >= cap
        {
            let index = self
                .classes
                .dots
                .iter()
                .enumerate()
                .filter(|(_, d)| d.target == target && d.skill == skill && d.remaining > 0)
                .min_by_key(|(_, d)| d.remaining)
                .unwrap()
                .0;
            self.classes.dots.remove(index);
        }
        self.classes.dots.push(Dot {
            target,
            skill,
            damage,
            next: self.ticks + 1,
            interval: seconds_to_ticks(interval).max(1),
            remaining,
            secondary,
        });
        if skill.definition().behavior == SpellBehavior::TargetDot {
            if let Some(enemy) = self.enemies.iter().find(|e| e.id == target && e.hp > 0.) {
                self.events.push(Event::DotApplied {
                    skill,
                    target,
                    position: enemy.position,
                });
            }
        }
    }

    pub(in crate::simulation) fn dot_effects(&self) -> Vec<DotEffectSnapshot> {
        let mut rows = self.warrior_dot_effects();
        for d in self.classes.dots.iter().filter(|d| d.remaining > 0) {
            let remaining = (d.next + d.interval * u64::from(d.remaining - 1))
                .saturating_sub(self.ticks) as f32
                * FIXED_DT;
            if let Some(row) = rows
                .iter_mut()
                .find(|row| row.skill == d.skill && row.target == d.target)
            {
                row.stacks += 1;
                row.remaining = row.remaining.max(remaining);
            } else {
                rows.push(DotEffectSnapshot {
                    skill: d.skill,
                    target: d.target,
                    remaining,
                    stacks: 1,
                });
            }
        }
        rows.retain(|row| self.enemies.iter().any(|e| e.id == row.target && e.hp > 0.));
        rows.sort_by_key(|row| (row.target, row.skill));
        rows
    }

    pub(super) fn class_dot_targets(
        &self,
        skill: SkillId,
        range: f32,
        count: u32,
    ) -> Vec<(EntityId, Vec2)> {
        let cap = self.dot_stack_limit() as usize;
        let mut targets: Vec<_> = self
            .class_targets(self.position, range, 0)
            .into_iter()
            .filter_map(|(id, point)| {
                let layers = self
                    .classes
                    .dots
                    .iter()
                    .filter(|d| d.target == id && d.skill == skill && d.remaining > 0)
                    .count();
                if layers >= cap {
                    return None;
                }
                let e = self.enemies.iter().find(|e| e.id == id)?;
                let priority =
                    e.boss || e.elite || self.guardian_status(id) == Some(GuardianStatus::Awake);
                Some((id, point, if priority { 0 } else { layers + 1 }))
            })
            .collect();
        targets.sort_by(|a, b| {
            a.2.cmp(&b.2)
                .then(
                    a.1.distance(self.position)
                        .total_cmp(&b.1.distance(self.position)),
                )
                .then(a.0.cmp(&b.0))
        });
        targets.truncate(count.max(1) as usize);
        targets.into_iter().map(|(id, p, _)| (id, p)).collect()
    }

    pub(in crate::simulation) fn tick_classes(&mut self, hits: &mut Vec<Hit>) {
        if !self.uses_source_effects() {
            return;
        }
        let pending = std::mem::take(&mut self.classes.pending_dots);
        for dot in pending {
            if dot.due > self.ticks {
                self.classes.pending_dots.push(dot);
            } else if self.enemies.iter().any(|e| e.id == dot.target && e.hp > 0.) {
                self.class_dot(
                    dot.skill,
                    dot.target,
                    dot.damage,
                    dot.seconds,
                    dot.interval,
                    false,
                );
            }
        }
        let pending = std::mem::take(&mut self.classes.pending_hits);
        for p in pending {
            if p.due > self.ticks {
                self.classes.pending_hits.push(p);
            } else {
                hits.push(p.hit);
            }
        }
        let mut due = Vec::new();
        for d in &mut self.classes.dots {
            if d.remaining > 0 && d.next <= self.ticks {
                due.push((
                    Hit {
                        attack_id: None,
                        target: d.target,
                        skill: d.skill,
                        damage: d.damage,
                        critical: false,
                    },
                    d.secondary,
                ));
                d.remaining -= 1;
                d.next += d.interval;
            }
        }
        for (hit, secondary) in due {
            if secondary {
                let old = self.classes.proc_guard;
                self.classes.proc_guard = true;
                self.apply_periodic_hit(hit);
                self.classes.proc_guard = old;
                // A secondary burn cannot recursively add itself, but its real
                // periodic event still drives e.g. Nightfall and Siphon Life.
                self.class_trigger(4, hit.skill, Some(hit.target), false, false, hits);
                for (_, e, rank) in self.class_effects() {
                    if e.tag == 8
                        && e.words[6] == 4
                        && e.words[2] == 5
                        && e.matches(8, hit.skill)
                        && self.rng.f32() < e.f(1) * rank
                    {
                        self.class_heal(hit.damage * e.f(3), hits);
                    }
                }
            } else {
                self.apply_periodic_hit(hit)
            }
        }
        // Keep the final layer until its hit/death hooks finish: Shadowform,
        // Seed of Corruption and affected-target necklaces inspect that layer.
        self.classes
            .dots
            .retain(|d| d.remaining > 0 && self.enemies.iter().any(|e| e.id == d.target));
        for (key, e, _) in self.class_effects() {
            if e.tag == 26
                && self
                    .classes
                    .ready
                    .get(&key)
                    .is_none_or(|t| *t <= self.ticks)
            {
                let interval = if e.f(1) > 0. {
                    e.f(1)
                } else {
                    e.skill(8)
                        .map_or(FIXED_DT, |skill| self.skill_at_bonus(skill, 1, 0.).cooldown)
                };
                self.classes
                    .ready
                    .insert(key, self.ticks + seconds_to_ticks(interval).max(1));
                if let Some(skill) = e.skill(8) {
                    // Timed auxiliary spells dispatch successful-cast event3
                    // in source14593df66..e050. Unlike triggered free casts,
                    // they are a top-level cast, including summon proc checks.
                    let rank = self.skill_levels[skill.index()];
                    self.skill_levels[skill.index()] = rank.max(1);
                    self.cast_once(skill, hits);
                    self.skill_levels[skill.index()] = rank;
                }
            }
        }
        self.tick_class_reactives(hits);
        self.tick_class_summoning();
        self.tick_class_summons(hits);
    }
}

#[cfg(test)]
mod guardian_return_tests {
    use super::*;

    #[test]
    fn retained_dot_cannot_reawaken_a_guardian_outside_its_leash() {
        let mut sim = Simulation::with_config(
            11,
            Config {
                class_id: ClassId::Warlock,
                obstacles: vec![],
                bosses: vec![],
                ..Config::default()
            },
        );
        sim.phase = Phase::Playing;
        sim.waiting_for_movement = false;
        sim.ticks = seconds_to_ticks(20.);
        sim.tick_guardians();
        let lair = sim.guardian_snapshot().lairs[0].clone();
        let id = lair.entity_id.unwrap();
        sim.position = lair.position;
        sim.tick_guardians();
        assert_eq!(sim.guardian_status(id), Some(GuardianStatus::Awake));
        sim.skill_levels[SkillId::Corruption.index()] = 1;
        sim.class_dot(SkillId::Corruption, id, 1., 2., 1., false);
        let index = sim.enemies.iter().position(|enemy| enemy.id == id).unwrap();
        sim.enemies[index].position = lair.position + Vec2::new(10., 0.);
        sim.position = lair.position + Vec2::new(98., 0.);
        sim.tick_guardians();
        assert_eq!(sim.guardian_status(id), Some(GuardianStatus::Dormant));

        // Exercise a real retained periodic hit, not an artificial HP reset.
        sim.ticks += 1;
        sim.tick_classes(&mut vec![]);
        assert!(sim.enemies[index].hp < sim.enemies[index].max_hp);
        sim.tick_guardians();
        assert_eq!(sim.guardian_status(id), Some(GuardianStatus::Dormant));
        let before = sim.enemies[index].position.distance(lair.position);
        sim.move_enemies();
        let travelled = before - sim.enemies[index].position.distance(lair.position);
        assert!((travelled - GUARDIAN_RETURN_SPEED * FIXED_DT).abs() < 1e-5);

        // Damaged-wakes still applies once the hero is back inside the leash.
        sim.position = lair.position + Vec2::new(90., 0.);
        sim.tick_guardians();
        assert_eq!(sim.guardian_status(id), Some(GuardianStatus::Awake));
    }
}
