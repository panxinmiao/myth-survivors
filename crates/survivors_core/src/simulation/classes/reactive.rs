//! Reactive spells use their source queues, not the ordinary automatic cast loop.
//! Pinned dispatch: 145965190, 145969400, 145969cf0, 14596b170, 14596b970.
use super::*;
impl Simulation {
    pub(in crate::simulation) fn class_marks(&self) -> Vec<ClassMarkSnapshot> {
        self.classes
            .marks
            .iter()
            .filter(|(skill, target, _)| {
                self.class_owns(*skill) && self.enemies.iter().any(|e| e.id == *target && e.hp > 0.)
            })
            .map(|&(skill, target, _)| ClassMarkSnapshot { skill, target })
            .collect()
    }
    pub(in crate::simulation) fn reactive_cooldown_remaining(&self, id: SkillId) -> f32 {
        self.classes.reactive_ready.get(&id).map_or(0., |until| {
            until.saturating_sub(self.ticks) as f32 * FIXED_DT
        })
    }
    pub(in crate::simulation) fn class_buffs(&self) -> Vec<ClassBuffSnapshot> {
        self.classes
            .buffs
            .iter()
            .filter(|b| b.until > self.ticks)
            .map(|b| ClassBuffSnapshot {
                skill: b.skill,
                remaining: b.until.saturating_sub(self.ticks) as f32 * FIXED_DT,
                total: b.total,
                strength: b.strength,
            })
            .collect()
    }
    fn class_owns(&self, id: SkillId) -> bool {
        self.skill_levels[id.index()] > 0
    }
    fn reactive_ready(&self, id: SkillId) -> bool {
        self.classes
            .reactive_ready
            .get(&id)
            .is_none_or(|t| *t <= self.ticks)
    }
    fn reactive_delay(&mut self, id: SkillId, seconds: f32) {
        self.classes
            .reactive_ready
            .insert(id, self.ticks + seconds_to_ticks(seconds));
        self.cooldown_written(id);
    }
    pub(super) fn reactive_damage_multiplier(&self, id: SkillId) -> f32 {
        let b = self.talents.bonuses();
        let n = self.equipment.spell_bonuses(id);
        (1. + self.skill_damage_bonus[id.index()]) * (1. + b.damage[id.index()] + n.damage)
    }
    pub(super) fn class_reactive_hit(
        &mut self,
        hit: Hit,
        position: Vec2,
        killed: bool,
        hits: &mut Vec<Hit>,
    ) {
        if killed
            && self.class_owns(SkillId::Redemption)
            && self.classes.redemption_depth < 2
            && self.classes.redemption.len() < 4
        {
            let s = self.skill(SkillId::Redemption);
            let Some(ReactiveDetailsSnapshot::Redemption { chance, .. }) = s.reactive else {
                unreachable!()
            };
            if self.rng.f32() < chance {
                self.classes
                    .redemption
                    .push((position, self.classes.redemption_depth + 1));
            }
        }
        if self.classes.proc_guard {
            return;
        }
        if self.class_owns(SkillId::SealFate)
            && self.classes.combo_tokens >= 1.
            && hit.skill != SkillId::SealFate
        {
            let gain =
                if hit.critical { 2.0_f32 } else { 1.0_f32 }.min(self.classes.combo_tokens.floor());
            self.classes.combo = (self.classes.combo + gain as u32).min(5);
            self.classes.combo_tokens -= gain;
        }
        if killed && self.class_owns(SkillId::SoulFire) && self.classes.shard_next <= self.ticks {
            self.classes.shards = (self.classes.shards + 1).min(5);
            self.classes.shard_next =
                self.ticks + seconds_to_ticks(self.skill(SkillId::SoulFire).cooldown / 5.);
        }
        if self.class_owns(SkillId::HuntersMark)
            && killed
            && self
                .classes
                .marks
                .iter()
                .any(|(s, id, _)| *s == SkillId::HuntersMark && *id == hit.target)
        {
            self.classes
                .marks
                .retain(|(s, id, _)| *s != SkillId::HuntersMark || *id != hit.target);
            if self.reactive_ready(SkillId::HuntersMark) {
                let s = self.skill(SkillId::HuntersMark);
                self.reactive_delay(SkillId::HuntersMark, s.cooldown);
                self.reactive_burst(SkillId::HuntersMark, position, s.damage, s.radius, hits);
            }
            self.classes
                .ready
                .insert(90001, self.ticks + seconds_to_ticks(1.));
        }
        if let Some(mark) =
            self.classes.marks.iter_mut().find(|(s, id, tokens)| {
                *s == SkillId::FaerieFire && *id == hit.target && *tokens >= 1.
            })
        {
            mark.2 -= 1.;
            let s = self.skill(SkillId::FaerieFire);
            let Some(ReactiveDetailsSnapshot::FaerieFire {
                hit_fraction: ratio,
                ..
            }) = s.reactive
            else {
                unreachable!()
            };
            let mut targets = self.class_targets(position, s.radius, 0);
            targets.retain(|(id, _)| *id != hit.target);
            targets.sort_by(|a, b| a.1.distance(position).total_cmp(&b.1.distance(position)));
            for (target, point) in targets.into_iter().take(2) {
                let damage = (hit.damage * ratio).min(s.damage);
                hits.push(Hit {
                    target,
                    skill: SkillId::FaerieFire,
                    damage,
                    critical: false,
                    attack_id: None,
                });
                let echo = self
                    .equipment
                    .spell_bonuses(SkillId::FaerieFire)
                    .repeat_explosion_fraction;
                if echo > 0. {
                    hits.push(Hit {
                        target,
                        skill: SkillId::FaerieFire,
                        damage: damage * echo,
                        critical: false,
                        attack_id: None,
                    });
                }
                self.events.push(Event::SourceSpellVisual {
                    // Source1459514bf sends 8921 for the neighbouring hit;
                    // 770 belongs only to the persistent marked enemy.
                    spell_id: 8921,
                    origin: position,
                    target: point,
                    duration: 0.3,
                });
            }
        }
    }
    fn reactive_burst(
        &mut self,
        id: SkillId,
        position: Vec2,
        damage: f32,
        radius: f32,
        hits: &mut Vec<Hit>,
    ) {
        let spell_id = match id {
            SkillId::Redemption => 15237,
            SkillId::CallOfFlame => 8349,
            _ => id.definition().spell_id,
        };
        self.events.push(Event::SourceSpellVisual {
            spell_id,
            origin: position,
            target: position,
            duration: 0.7,
        });
        self.events.push(Event::Cast {
            skill: id,
            origin: position,
            target: position,
            radius,
            duration: 0.7,
        });
        let targets = self.class_targets(position, radius, 0);
        for &(target, _) in &targets {
            self.class_hit(id, target, damage, None, hits);
        }
        // Shared source explosion helper1459644e0 applies Effect13 as another
        // independently critical pass, without recursively echoing that pass.
        let echo = self.equipment.spell_bonuses(id).repeat_explosion_fraction;
        if echo > 0. {
            for (target, _) in targets {
                self.class_hit(id, target, damage * echo, None, hits);
            }
        }
    }
    pub(super) fn class_totem_expired(&mut self, position: Vec2, hits: &mut Vec<Hit>) {
        if !self.class_owns(SkillId::CallOfFlame) || !self.reactive_ready(SkillId::CallOfFlame) {
            return;
        }
        let s = self.skill(SkillId::CallOfFlame);
        if self.class_targets(position, s.radius, 1).is_empty() {
            return;
        }
        self.reactive_delay(SkillId::CallOfFlame, s.cooldown);
        self.reactive_burst(SkillId::CallOfFlame, position, s.damage, s.radius, hits);
    }
    pub(super) fn tick_class_reactives(&mut self, hits: &mut Vec<Hit>) {
        if self.class_owns(SkillId::SealFate) {
            let s = self.skill(SkillId::SealFate);
            let Some(ReactiveDetailsSnapshot::SealFate {
                points_per_second: rate,
                ..
            }) = s.reactive
            else {
                unreachable!()
            };
            self.classes.combo_tokens =
                (self.classes.combo_tokens + FIXED_DT * rate).min((rate * 0.5).max(2.));
            if self.classes.combo >= 5 && self.reactive_ready(SkillId::SealFate) {
                let mut targets = self.class_targets(self.position, s.range, 0);
                targets.sort_by(|a, b| {
                    let ea = self.enemies.iter().find(|e| e.id == a.0).unwrap();
                    let eb = self.enemies.iter().find(|e| e.id == b.0).unwrap();
                    let special = |e: &Enemy| {
                        e.boss
                            || e.elite
                            || self.guardian_status(e.id) == Some(GuardianStatus::Awake)
                    };
                    special(eb)
                        .cmp(&special(ea))
                        .then((eb.hp < eb.max_hp * 0.3).cmp(&(ea.hp < ea.max_hp * 0.3)))
                        .then(ea.hp.total_cmp(&eb.hp))
                        .then(a.0.cmp(&b.0))
                });
                if !targets.is_empty() {
                    self.classes.combo = 0;
                    self.reactive_delay(SkillId::SealFate, s.cooldown);
                    for (target, p) in targets
                        .into_iter()
                        .take(s.target_count.clamp(1, 3) as usize)
                    {
                        let low = self
                            .enemies
                            .iter()
                            .find(|e| e.id == target)
                            .is_some_and(|e| e.hp < e.max_hp * 0.3);
                        self.class_hit(
                            SkillId::SealFate,
                            target,
                            s.damage * if low { 2. } else { 1. },
                            None,
                            hits,
                        );
                        self.events.push(Event::SourceSpellVisual {
                            spell_id: 2098,
                            origin: self.position,
                            target: p,
                            duration: 0.4,
                        });
                    }
                }
            }
        }
        if self.class_owns(SkillId::SoulFire)
            && self.classes.shards >= 5
            && self.reactive_ready(SkillId::SoulFire)
        {
            let s = self.skill(SkillId::SoulFire);
            let targets = self.class_targets(self.position, s.range, s.target_count.clamp(1, 3));
            if !targets.is_empty() {
                self.classes.shards = 0;
                self.reactive_delay(SkillId::SoulFire, s.cooldown);
                for (target, point) in targets {
                    let serial = self.serial();
                    let delay = (point.distance(self.position) / 24.).max(FIXED_DT);
                    let (damage, critical) = self.roll_damage(s.damage);
                    self.projectiles.push(Projectile {
                        caster: ProjectileCaster::Hero,
                        id: serial,
                        skill: SkillId::SoulFire,
                        radius: 0.,
                        target,
                        origin: self.position,
                        target_position: point,
                        remaining: delay,
                        total: delay,
                        released: true,
                        damage,
                        critical,
                    });
                    self.class_cast_visual(SkillId::SoulFire, point, &s);
                }
            }
        }
        if self.class_owns(SkillId::Redemption)
            && self.reactive_ready(SkillId::Redemption)
            && !self.classes.redemption.is_empty()
        {
            let (position, depth) = self.classes.redemption.remove(0);
            let s = self.skill(SkillId::Redemption);
            self.reactive_delay(SkillId::Redemption, 0.5);
            self.classes.redemption_depth = depth;
            let mut burst = Vec::new();
            self.reactive_burst(
                SkillId::Redemption,
                position,
                s.damage,
                s.radius,
                &mut burst,
            );
            self.class_secondary(burst);
            self.classes.redemption_depth = 0;
        }
        self.classes
            .marks
            .retain(|(_, id, _)| self.enemies.iter().any(|e| e.id == *id && e.hp > 0.));
        for (_, _, tokens) in &mut self.classes.marks {
            *tokens = (*tokens + FIXED_DT * 4.).min(4.);
        }
        for id in [SkillId::HuntersMark, SkillId::FaerieFire] {
            if !self.class_owns(id) {
                continue;
            }
            let s = self.skill(id);
            if id == SkillId::FaerieFire {
                // Source145964400 retains marks up to 1.5 * acquisition range,
                // preventing boundary jitter without leaving remote marks stuck.
                let invalid: Vec<_> = self
                    .classes
                    .marks
                    .iter()
                    .filter_map(|&(skill, target, _)| {
                        (skill == id
                            && self
                                .enemies
                                .iter()
                                .find(|e| e.id == target)
                                .is_none_or(|e| {
                                    e.position.distance(self.position) > s.range * 1.5
                                        || self.guardian_status(target)
                                            == Some(GuardianStatus::Dormant)
                                }))
                        .then_some(target)
                    })
                    .collect();
                self.classes
                    .marks
                    .retain(|(skill, target, _)| *skill != id || !invalid.contains(target));
            }
            let desired = if id == SkillId::HuntersMark {
                1
            } else {
                s.target_count.clamp(1, 3) as usize
            };
            if id == SkillId::HuntersMark
                && self
                    .classes
                    .ready
                    .get(&90001)
                    .is_some_and(|t| *t > self.ticks)
            {
                continue;
            }
            let count = self
                .classes
                .marks
                .iter()
                .filter(|(spell, _, _)| *spell == id)
                .count();
            if count >= desired && id == SkillId::HuntersMark {
                continue;
            }
            let mut candidates = self.class_targets(self.position, s.range, 0);
            candidates.retain(|(target, _)| {
                !self
                    .classes
                    .marks
                    .iter()
                    .any(|(spell, t, _)| *spell == id && t == target)
            });
            if id == SkillId::FaerieFire {
                candidates.retain(|(_, point)| point.distance(self.position) <= s.range);
            }
            if id == SkillId::HuntersMark {
                candidates.sort_by(|a, b| {
                    let hp = |id| self.enemies.iter().find(|e| e.id == id).unwrap().max_hp;
                    hp(b.0).total_cmp(&hp(a.0)).then(a.0.cmp(&b.0))
                });
            }
            for (target, p) in candidates {
                let count = self
                    .classes
                    .marks
                    .iter()
                    .filter(|(spell, _, _)| *spell == id)
                    .count();
                if count >= desired {
                    if id != SkillId::FaerieFire {
                        break;
                    }
                    // Source145966533 replaces only a strictly weaker rank;
                    // moving nearer does not continually reapply equal marks.
                    let priority = |target| {
                        self.enemies.iter().find(|e| e.id == target).map_or(0, |e| {
                            2 * u8::from(
                                e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake),
                            ) + u8::from(e.elite)
                        })
                    };
                    let weakest = self
                        .classes
                        .marks
                        .iter()
                        .enumerate()
                        .filter(|(_, (spell, _, _))| *spell == id)
                        .min_by_key(|(_, (_, target, _))| priority(*target))
                        .map(|(index, (_, target, _))| (index, priority(*target)));
                    let Some((index, rank)) = weakest else { break };
                    if priority(target) <= rank {
                        break;
                    }
                    self.classes.marks.remove(index);
                }
                self.classes.marks.push((id, target, 4.));
                self.events.push(Event::SourceSpellVisual {
                    spell_id: id.definition().spell_id,
                    origin: self.position,
                    target: p,
                    duration: 1.,
                });
            }
        }
        if self.class_owns(SkillId::Lightwell)
            && self.reactive_ready(SkillId::Lightwell)
            && !self.class_targets(self.position, 25., 1).is_empty()
        {
            let Some(position) = self.class_summon_spawn_position(self.position, 1.) else {
                return;
            };
            let s = self.skill(SkillId::Lightwell);
            self.reactive_delay(SkillId::Lightwell, s.cooldown);
            if self
                .classes
                .summons
                .iter()
                .filter(|p| p.snapshot.skill == SkillId::Lightwell)
                .count()
                >= 3
            {
                if let Some(i) = self
                    .classes
                    .summons
                    .iter()
                    .position(|p| p.snapshot.skill == SkillId::Lightwell)
                {
                    self.classes.summons.remove(i);
                }
            }
            let serial = self.serial();
            self.classes.summons.push(Summon {
                initial_effect_key: None,
                snapshot: SummonSnapshot {
                    id: serial,
                    skill: SkillId::Lightwell,
                    display_id: 6671,
                    position,
                    facing: 0.,
                    scale: 1.,
                    remaining: Some(s.duration),
                    kind: SummonKind::GameObject,
                },
                until: self.ticks + seconds_to_ticks(s.duration),
                next: self.ticks + 60,
                damage: s.damage,
                damage_scale: 1.,
                interval: 1.,
                range: s.range,
                targets: s.target_count.clamp(1, 3),
                // Original145966c72 pulse visual, distinct from summon724.
                spell_id: 25912,
            });
            self.class_cast_visual(SkillId::Lightwell, position, &s);
        }
    }
}

#[cfg(test)]
mod cooldown_write_tests {
    use super::*;
    #[test]
    fn cooldown_write_revisions_keep_reactive_natural_expiry_quiet() {
        let mut sim = Simulation::new(4);
        let id = SkillId::HuntersMark;
        sim.reactive_delay(id, 1.);
        assert_eq!(sim.skill(id).cooldown_revision, 1);
        sim.ticks += 120;
        assert_eq!(sim.skill(id).cooldown_remaining, 0.);
        assert_eq!(sim.skill(id).cooldown_revision, 1);
        sim.reactive_delay(id, 0.);
        assert_eq!(sim.skill(id).cooldown_revision, 2);
    }
}
