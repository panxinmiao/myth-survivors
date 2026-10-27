//! Warrior fixed-step melee, bleeds, shouts and rage.
//! See `scripts/extract_second_class.py` for the Warrior records.
use super::*;

#[derive(Clone, Debug)]
struct Bleed {
    target: EntityId,
    skill: SkillId,
    damage: f32,
    next: u64,
    interval: u64,
    remaining: u32,
    deep: bool,
}
#[derive(Clone, Debug)]
struct Shout {
    target: EntityId,
    until: u64,
    reduction: f32,
    vulnerability: f32,
}
#[derive(Clone, Debug, Default)]
pub(in crate::simulation) struct WarriorRuntime {
    pub rage: f32,
    tokens: f32,
    last_hit: u64,
    shout_until: u64,
    shout_strength: f32,
    shockwave_target: Option<EntityId>,
    bleeds: Vec<Bleed>,
    shouts: Vec<Shout>,
    proc_guard: bool,
    next_spin: u64,
    rampage_kills: u32,
    mortal_reset: u64,
    last_stand: u64,
}
impl WarriorRuntime {
    pub(in crate::simulation) fn fingerprint(&self, h: &mut Fingerprint) {
        for v in [self.rage, self.tokens, self.shout_strength] {
            h.f32(v);
        }
        for v in [
            self.last_hit,
            self.shout_until,
            self.next_spin,
            self.rampage_kills as u64,
            self.mortal_reset,
            self.last_stand,
            self.proc_guard as u64,
        ] {
            h.u64(v);
        }
        for b in &self.bleeds {
            h.u64(b.target);
            h.u64(b.skill as u64);
            h.f32(b.damage);
            h.u64(b.next);
            h.u64(b.interval);
            h.u64(b.remaining as u64);
            h.u64(b.deep as u64);
        }
        h.u64(self.shockwave_target.unwrap_or(0));
        h.u64(0xf011);
        for s in &self.shouts {
            h.u64(s.target);
            h.u64(s.until);
            h.f32(s.reduction);
            h.f32(s.vulnerability);
        }
    }
}
impl Simulation {
    pub(in crate::simulation) fn warrior_has_rend(&self, id: EntityId) -> bool {
        self.warrior
            .bleeds
            .iter()
            .any(|b| b.target == id && b.skill == SkillId::Rend && !b.deep)
    }
    pub(in crate::simulation) fn warrior_proc_active(&self) -> bool {
        self.warrior.proc_guard
    }
    pub(in crate::simulation) fn warrior_bonuses(
        &self,
        mut base: EquipmentBonuses,
    ) -> EquipmentBonuses {
        if self.config.class_id != ClassId::Warrior {
            return base;
        }
        let rank = |i| f32::from(self.talents.warrior_rank(i));
        if self.ticks < self.warrior.shout_until {
            base.damage += self.warrior.shout_strength;
        }
        if self.hero_shield > 0. && rank(36) > 0. {
            base.damage += 0.2;
        }
        let cap = if rank(39) > 0. { 0.7 } else { 0.6 };
        base.damage += base.damage_reduction.min(cap) * rank(33) * 0.1;
        base.damage += (base.damage_reduction - cap).max(0.) * rank(38);
        // Avoid max_hp()->bonuses recursion; derive the same maximum locally.
        base.regeneration += (self.config.hero_hp
            + 9. * self.level.saturating_sub(1) as f32
            + self.gear.bonuses().flat_health)
            * (1. + base.max_health)
            * rank(29)
            * 0.002;
        base
    }
    pub(in crate::simulation) fn warrior_buff_remaining(&self) -> f32 {
        self.warrior.shout_until.saturating_sub(self.ticks) as f32 * FIXED_DT
    }
    pub(in crate::simulation) fn begin_warrior_talents(&mut self) {
        self.warrior = WarriorRuntime::default();
        self.warrior.next_spin = 180;
        for (node, skill) in [
            (12, SkillId::MortalStrike),
            (25, SkillId::Whirlwind),
            (39, SkillId::ShieldSlam),
        ] {
            if self.talents.warrior_rank(node) > 0 && self.skill_levels[skill.index()] == 0 {
                self.skill_levels[skill.index()] = 1;
                self.skill_order.push(skill);
            }
        }
    }
    pub(in crate::simulation) fn warrior_adjust_hit(&self, mut hit: Hit) -> Hit {
        if self.config.class_id != ClassId::Warrior || self.warrior.proc_guard {
            return hit;
        }
        if self.warrior.bleeds.iter().any(|b| b.target == hit.target) {
            hit.damage *= 1. + 0.03 * f32::from(self.talents.warrior_rank(0));
        }
        if let Some(e) = self.enemies.iter().find(|e| e.id == hit.target) {
            if e.hp < e.max_hp * 0.3 {
                hit.damage *= 1. + 0.1 * f32::from(self.talents.warrior_rank(11));
                if hit.skill == SkillId::Execute {
                    hit.damage *= 2.;
                }
            }
            if hit.skill == SkillId::ShieldSlam && self.talents.warrior_rank(39) > 0 {
                hit.damage += e.max_hp * 0.02;
            }
        }
        if let Some(s) = self
            .warrior
            .shouts
            .iter()
            .find(|s| s.target == hit.target && s.until > self.ticks)
        {
            hit.damage *= 1. + s.vulnerability;
        }
        hit
    }
    pub(in crate::simulation) fn warrior_enemy_multiplier(&self, target: EntityId) -> f32 {
        self.warrior
            .shouts
            .iter()
            .find(|s| s.target == target && s.until > self.ticks)
            .map_or(1., |s| 1. - s.reduction)
    }
    fn warrior_targets(&self, id: SkillId, range: f32, area: bool, count: u32) -> Vec<EntityId> {
        let mut candidates: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                    && e.position.distance(self.position)
                        <= range + if area { e.radius } else { 0. }
                    && (id != SkillId::Rend
                        || self
                            .warrior
                            .bleeds
                            .iter()
                            .filter(|b| b.target == e.id && !b.deep && b.remaining > 0)
                            .count()
                            < self.dot_stack_limit() as usize)
            })
            .collect();
        candidates.sort_by(|a, b| {
            let p = |e: &Enemy| {
                e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake) || e.elite
            };
            p(b).cmp(&p(a))
                .then_with(|| {
                    if id == SkillId::Execute {
                        let below_a = a.hp < a.max_hp * 0.3;
                        let below_b = b.hp < b.max_hp * 0.3;
                        below_b.cmp(&below_a).then_with(|| {
                            if below_a && below_b {
                                (a.hp / a.max_hp).total_cmp(&(b.hp / b.max_hp))
                            } else {
                                a.position
                                    .distance(self.position)
                                    .total_cmp(&b.position.distance(self.position))
                            }
                        })
                    } else if id == SkillId::Rend {
                        let layers = |target| {
                            self.warrior
                                .bleeds
                                .iter()
                                .filter(|dot| {
                                    dot.target == target && !dot.deep && dot.remaining > 0
                                })
                                .count()
                        };
                        layers(a.id).cmp(&layers(b.id)).then_with(|| {
                            a.position
                                .distance(self.position)
                                .total_cmp(&b.position.distance(self.position))
                        })
                    } else {
                        a.position
                            .distance(self.position)
                            .total_cmp(&b.position.distance(self.position))
                    }
                })
                .then(a.id.cmp(&b.id))
        });
        if !area {
            candidates.truncate(count as usize);
        }
        candidates.into_iter().map(|e| e.id).collect()
    }
    pub(in crate::simulation) fn cast_warrior(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
        let s = self.skill(id);
        if id == SkillId::BattleShout {
            self.warrior.shout_until = self.ticks + seconds_to_ticks(s.duration);
            self.warrior.shout_strength = s.status_amount;
            self.events.push(Event::Cast {
                skill: id,
                origin: self.position,
                target: self.position,
                radius: 0.,
                duration: s.duration,
            });
            return true;
        }
        let area = matches!(
            id,
            SkillId::Whirlwind
                | SkillId::ThunderClap
                | SkillId::DemoralizingShout
                | SkillId::Bloodrage
        );
        let targets = self.warrior_targets(
            id,
            if area { s.radius } else { s.range },
            area,
            s.target_count,
        );
        if targets.is_empty() {
            return false;
        }
        self.amulet_first_hit(id, targets[0]);
        let point = self
            .enemies
            .iter()
            .find(|e| e.id == targets[0])
            .unwrap()
            .position;
        let attack_id = matches!(
            id,
            SkillId::Cleave
                | SkillId::Whirlwind
                | SkillId::MortalStrike
                | SkillId::Execute
                | SkillId::Bloodthirst
                | SkillId::ShieldSlam
        )
        .then(|| {
            self.melee.next_attack += 1;
            let attack_id = self.melee.next_attack;
            self.melee
                .attack_outcomes
                .insert(attack_id, (id, Vec::new()));
            self.events.push(Event::MeleeAttackStarted {
                attack_id,
                skill: id,
            });
            attack_id
        });
        self.events.push(Event::Cast {
            skill: id,
            origin: self.position,
            target: if area { self.position } else { point },
            radius: s.radius,
            duration: if id == SkillId::Rend { s.duration } else { 0.5 },
        });
        if id == SkillId::ShieldSlam && self.talents.warrior_rank(31) > 0 {
            self.warrior.shockwave_target = Some(targets[0]);
        }
        for target in targets {
            if id == SkillId::Rend {
                // Original generic TargetDoT preserves independent layers;
                // source stat cap increases at levels 15, 30 and 45.
                self.warrior.bleeds.push(Bleed {
                    target,
                    skill: id,
                    damage: s.damage,
                    next: self.ticks + 1,
                    interval: seconds_to_ticks(s.tick_interval).max(1),
                    remaining: s.periodic_ticks,
                    deep: false,
                });
                if let Some(enemy) = self.enemies.iter().find(|e| e.id == target) {
                    self.events.push(Event::DotApplied {
                        skill: id,
                        target,
                        position: enemy.position,
                    });
                }
            } else {
                let (damage, critical) = self.roll_damage(s.damage);
                hits.push(Hit {
                    attack_id,
                    target,
                    skill: id,
                    damage,
                    critical,
                });
            }
            if id == SkillId::DemoralizingShout {
                self.warrior.shouts.retain(|v| v.target != target);
                self.warrior.shouts.push(Shout {
                    target,
                    until: self.ticks + seconds_to_ticks(s.status_duration),
                    reduction: s.status_amount.min(0.9),
                    vulnerability: 0.05 * f32::from(self.talents.warrior_rank(32)),
                });
            }
        }
        if id == SkillId::ShieldSlam {
            // Two distinct Effect18 grants, in source talent order. A grant
            // below its cap cannot shrink an existing larger shield.
            for (fraction, cap) in [
                (0.04 * f32::from(self.talents.warrior_rank(35)), 0.42),
                (
                    if self.talents.warrior_rank(36) > 0 {
                        0.1
                    } else {
                        0.
                    },
                    0.3,
                ),
            ] {
                let limit = self.max_hp() * cap;
                if self.hero_shield < limit {
                    self.hero_shield = (self.hero_shield + self.max_hp() * fraction).min(limit);
                }
            }
        }
        true
    }
    fn warrior_secondary(&mut self, hits: Vec<Hit>) {
        let old = self.warrior.proc_guard;
        self.warrior.proc_guard = true;
        for h in hits {
            self.apply_hit(h);
        }
        self.warrior.proc_guard = old;
    }
    fn warrior_free_cast(&mut self, id: SkillId) {
        let old = self.skill_levels[id.index()];
        self.skill_levels[id.index()] = old.max(1);
        let mut hits = vec![];
        self.cast_warrior(id, &mut hits);
        self.warrior_secondary(hits);
        self.skill_levels[id.index()] = old;
    }
    pub(in crate::simulation) fn tick_warrior(&mut self, _hits: &mut Vec<Hit>) {
        if self.config.class_id != ClassId::Warrior {
            return;
        }
        self.warrior
            .shouts
            .retain(|s| s.until > self.ticks && self.enemies.iter().any(|e| e.id == s.target));
        let mut due = vec![];
        for b in &mut self.warrior.bleeds {
            if b.remaining > 0 && self.ticks >= b.next {
                due.push(Hit {
                    attack_id: None,
                    target: b.target,
                    skill: b.skill,
                    damage: b.damage,
                    critical: false,
                });
                b.remaining -= 1;
                b.next += b.interval;
            }
        }
        let guard = self.warrior.proc_guard;
        self.warrior.proc_guard = true;
        for hit in due {
            self.apply_periodic_hit(hit);
        }
        self.warrior.proc_guard = guard;
        self.warrior
            .bleeds
            .retain(|b| b.remaining > 0 && self.enemies.iter().any(|e| e.id == b.target));
        if self.skill_levels[SkillId::Bloodrage.index()] > 0 {
            // 145965364..3d2: fill 100/cooldown per second, capacity half a
            // second (minimum2). After3 sec without hit drain15 rage/sec.
            let rate = 100. / self.skill(SkillId::Bloodrage).cooldown;
            self.warrior.tokens = (self.warrior.tokens + rate * FIXED_DT).min((rate * 0.5).max(2.));
            if self.ticks.saturating_sub(self.warrior.last_hit) > 180 {
                self.warrior.rage = (self.warrior.rage - 15. * FIXED_DT).max(0.);
            }
            if self.warrior.rage >= 100. && self.cooldowns[SkillId::Bloodrage.index()] <= 0. {
                let mut hits = vec![];
                if self.cast_warrior(SkillId::Bloodrage, &mut hits) {
                    self.warrior.rage = 0.;
                    self.cooldowns[SkillId::Bloodrage.index()] =
                        self.skill(SkillId::Bloodrage).cooldown;
                    self.warrior_secondary(hits);
                }
            }
        }
        if self.talents.warrior_rank(25) > 0 && self.ticks >= self.warrior.next_spin {
            self.warrior.next_spin = self.ticks + 180;
            self.warrior_free_cast(SkillId::Whirlwind);
        }
    }
    pub(in crate::simulation) fn warrior_dot_effects(&self) -> Vec<DotEffectSnapshot> {
        let mut result: Vec<DotEffectSnapshot> = vec![];
        for b in self
            .warrior
            .bleeds
            .iter()
            .filter(|b| !b.deep && b.remaining > 0)
        {
            let remaining = (b.next + b.interval * u64::from(b.remaining - 1))
                .saturating_sub(self.ticks) as f32
                * FIXED_DT;
            if let Some(row) = result
                .iter_mut()
                .find(|r| r.target == b.target && r.skill == b.skill)
            {
                row.stacks += 1;
                row.remaining = row.remaining.max(remaining);
            } else {
                result.push(DotEffectSnapshot {
                    skill: b.skill,
                    target: b.target,
                    remaining,
                    stacks: 1,
                });
            }
        }
        result
    }
    pub(in crate::simulation) fn warrior_on_hit(
        &mut self,
        hit: Hit,
        position: Vec2,
        _max_hp: f32,
        killed: bool,
    ) {
        if self.config.class_id != ClassId::Warrior || self.warrior.proc_guard {
            return;
        }
        if self.skill_levels[SkillId::Bloodrage.index()] > 0 {
            let gain = self.warrior.tokens.clamp(0., 2.);
            self.warrior.tokens -= gain;
            self.warrior.rage = (self.warrior.rage + gain).min(100.);
            self.warrior.last_hit = self.ticks;
        }
        if hit.skill == SkillId::Bloodthirst {
            self.hp =
                (self.hp + hit.damage * hit.skill.definition().status_amount).min(self.max_hp());
        }
        if !killed && hit.skill == SkillId::ShieldSlam {
            self.talent_stun(hit.target, self.skill(SkillId::ShieldSlam).status_amount);
        }
        if !killed && hit.critical && self.talents.warrior_rank(4) > 0 {
            let carry: f32 = self
                .warrior
                .bleeds
                .iter()
                .filter(|b| b.deep && b.target == hit.target)
                .map(|b| b.damage * b.remaining as f32)
                .sum();
            self.warrior
                .bleeds
                .retain(|b| !b.deep || b.target != hit.target);
            self.warrior.bleeds.push(Bleed {
                target: hit.target,
                skill: hit.skill,
                damage: (hit.damage * 0.8 + carry) / 6.,
                next: self.ticks + 1,
                interval: 60,
                remaining: 6,
                deep: true,
            });
        }
        let mut extra = vec![];
        if self.warrior.shockwave_target == Some(hit.target) && hit.skill == SkillId::ShieldSlam {
            self.warrior.shockwave_target = None;
            let near: Vec<_> = self
                .enemies
                .iter()
                .filter(|e| {
                    e.id != hit.target
                        && e.position.distance(position) <= 8.
                        && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                })
                .map(|e| e.id)
                .collect();
            for target in near {
                self.talent_stun(target, 1.5);
                extra.push(Hit {
                    attack_id: None,
                    target,
                    damage: hit.damage * 0.4,
                    critical: false,
                    ..hit
                });
            }
            self.events.push(Event::SpellBurst {
                skill: SkillId::ThunderClap,
                position,
                radius: 8.,
            });
        }
        if self.talents.warrior_rank(8) > 0
            && matches!(
                hit.skill,
                SkillId::Cleave | SkillId::MortalStrike | SkillId::Execute
            )
        {
            let mut near: Vec<_> = self
                .enemies
                .iter()
                .filter(|e| {
                    e.id != hit.target
                        && e.position.distance(position) < 10.
                        && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                })
                .collect();
            near.sort_by(|a, b| {
                a.position
                    .distance(position)
                    .total_cmp(&b.position.distance(position))
                    .then(a.id.cmp(&b.id))
            });
            for e in near.into_iter().take(2) {
                extra.push(Hit {
                    attack_id: None,
                    target: e.id,
                    damage: hit.damage * 0.7,
                    critical: false,
                    ..hit
                });
            }
        }
        if !killed
            && self.talents.warrior_rank(21) > 0
            && matches!(hit.skill, SkillId::Whirlwind | SkillId::Bloodthirst)
        {
            extra.push(Hit {
                attack_id: None,
                damage: hit.damage * 0.4,
                critical: false,
                ..hit
            });
        }
        self.warrior_secondary(extra);
        if killed {
            if self.talents.warrior_rank(12) > 0
                && matches!(hit.skill, SkillId::MortalStrike | SkillId::Execute)
                && self.ticks >= self.warrior.mortal_reset
            {
                self.cooldowns[hit.skill.index()] = 0.;
                self.warrior.mortal_reset = self.ticks + 60;
            }
            if self.talents.warrior_rank(17) > 0 {
                self.warrior.rampage_kills += 1;
                if self.warrior.rampage_kills >= 7 {
                    self.warrior.rampage_kills = 0;
                    self.warrior_free_cast(SkillId::Whirlwind);
                }
            }
        }
    }
    pub(in crate::simulation) fn warrior_prevent_death(&mut self) -> bool {
        if self.talents.warrior_rank(37) == 0 || self.ticks < self.warrior.last_stand {
            return false;
        }
        self.warrior.last_stand = self.ticks + 5400;
        self.hp = self.max_hp() * 0.4;
        self.hero_shield += self.max_hp() * 0.1;
        self.warrior_free_cast(SkillId::ShieldSlam);
        true
    }
}

#[cfg(test)]
#[path = "warrior_tests.rs"]
mod tests;
