//! Fixed-step adapters for the additional source classes. All damage, timers,
//! targets, summons and talent triggers remain under Simulation authority.
use super::*;
mod reactive;
use crate::class_effects::{active_effects, SourceEffect};
#[derive(Clone, Debug)]
struct Dot {
    target: EntityId,
    skill: SkillId,
    damage: f32,
    next: u64,
    interval: u64,
    remaining: u32,
    secondary: bool,
}
#[derive(Clone, Debug)]
struct PendingDot {
    id: EntityId,
    target: EntityId,
    skill: SkillId,
    damage: f32,
    seconds: f32,
    interval: f32,
    due: u64,
}
#[derive(Clone, Debug)]
struct PendingClassHit {
    id: EntityId,
    due: u64,
    hit: Hit,
}
#[derive(Clone, Debug)]
struct Buff {
    skill: SkillId,
    until: u64,
    strength: f32,
    next: u64,
    total: f32,
}
#[derive(Clone, Debug)]
struct Summon {
    snapshot: SummonSnapshot,
    /// Tag29 occurrence identity (talent index * 16 + effect offset), not skin.
    initial_effect_key: Option<usize>,
    until: u64,
    next: u64,
    damage: f32,
    damage_scale: f32,
    interval: f32,
    range: f32,
    targets: u32,
    spell_id: u32,
}
#[derive(Clone, Debug)]
struct PetMissile {
    id: u64,
    summon: EntityId,
    spell_id: u32,
    due: u64,
    hit: Hit,
    pet: bool,
}
#[derive(Clone, Debug)]
struct PetMotion {
    goal: Vec2,
    speed: f32,
    decision: u64,
    target: Option<EntityId>,
    formation_angle: f32,
    empowered: bool,
}
#[derive(Clone, Debug, Default)]
pub(super) struct ClassRuntime {
    pub(super) form: Option<u32>,
    pub(super) proc_guard: bool,
    dots: Vec<Dot>,
    pending_dots: Vec<PendingDot>,
    pending_hits: Vec<PendingClassHit>,
    buffs: Vec<Buff>,
    summons: Vec<Summon>,
    missiles: Vec<PetMissile>,
    ready: BTreeMap<usize, u64>,
    counters: BTreeMap<usize, u32>,
    proc_windows: BTreeMap<usize, Vec<u64>>,
    statuses: BTreeMap<EntityId, (u64, f32, f32)>,
    fears: BTreeMap<EntityId, u64>,
    pet_focus: BTreeMap<EntityId, (EntityId, u32)>,
    pet_motion: BTreeMap<EntityId, PetMotion>,
    stat_buffs: BTreeMap<usize, (usize, u64, f32)>,
    last_heal: f32,
    shield_absorbed: f32,
    shield_peak: f32,
    immune_until: u64,
    combo: u32,
    combo_tokens: f32,
    shards: u32,
    shard_next: u64,
    marks: Vec<(SkillId, EntityId, f32)>,
    reactive_ready: BTreeMap<SkillId, u64>,
    redemption: Vec<(Vec2, u8)>,
    redemption_depth: u8,
}
impl ClassRuntime {
    pub(super) fn fingerprint(&self, h: &mut Fingerprint) {
        for (&id, &until) in &self.fears {
            h.u64(id);
            h.u64(until);
        }
        for (&pet, &(target, count)) in &self.pet_focus {
            h.u64(pet);
            h.u64(target);
            h.u64(count as u64);
        }
        for (&pet, motion) in &self.pet_motion {
            h.u64(pet);
            h.f32(motion.goal.x);
            h.f32(motion.goal.z);
            h.f32(motion.speed);
            h.u64(motion.decision);
            h.u64(motion.target.unwrap_or(0));
            h.f32(motion.formation_angle);
            h.u64(motion.empowered as u64);
        }
        h.u64(self.combo as u64);
        h.f32(self.combo_tokens);
        h.u64(self.shards as u64);
        h.u64(self.shard_next);
        h.f32(self.shield_absorbed);
        h.f32(self.shield_peak);
        h.u64(self.immune_until);
        h.f32(self.last_heal);
        for missile in &self.missiles {
            h.u64(missile.id);
            h.u64(missile.summon);
            h.u64(missile.spell_id as u64);
            h.u64(missile.due);
            h.u64(missile.hit.target);
            h.u64(missile.hit.skill.index() as u64);
            h.f32(missile.hit.damage);
            h.u64(missile.hit.critical as u64);
            h.u64(missile.pet as u64);
        }
        for (&key, &(stat, end, value)) in &self.stat_buffs {
            h.u64(key as u64);
            h.u64(stat as u64);
            h.u64(end);
            h.f32(value);
        }
        for (skill, id, tokens) in &self.marks {
            h.u64(skill.index() as u64);
            h.u64(*id);
            h.f32(*tokens);
        }
        for (skill, ready) in &self.reactive_ready {
            h.u64(skill.index() as u64);
            h.u64(*ready);
        }
        for (p, depth) in &self.redemption {
            h.f32(p.x);
            h.f32(p.z);
            h.u64(*depth as u64);
        }
        h.u64(self.redemption_depth as u64);
        h.u64(self.form.unwrap_or(0) as u64);
        h.u64(self.proc_guard as u64);
        for d in &self.dots {
            h.u64(d.target);
            h.u64(d.skill.index() as u64);
            h.f32(d.damage);
            h.u64(d.next);
            h.u64(d.interval);
            h.u64(d.remaining as u64);
            h.u64(d.secondary as u64);
        }
        for d in &self.pending_dots {
            h.u64(d.id);
            h.u64(d.target);
            h.u64(d.skill.index() as u64);
            h.f32(d.damage);
            h.f32(d.seconds);
            h.f32(d.interval);
            h.u64(d.due);
        }
        for p in &self.pending_hits {
            h.u64(p.id);
            h.u64(p.due);
            h.u64(p.hit.skill.index() as u64);
            h.u64(p.hit.target);
            h.f32(p.hit.damage);
            h.u64(p.hit.critical as u64);
        }
        for b in &self.buffs {
            h.u64(b.skill.index() as u64);
            h.u64(b.until);
            h.f32(b.strength);
            h.u64(b.next);
            h.f32(b.total);
        }
        for s in &self.summons {
            h.u64(s.snapshot.id);
            h.u64(s.snapshot.display_id as u64);
            h.u64(s.initial_effect_key.map_or(0, |key| key as u64 + 1));
            h.f32(s.snapshot.position.x);
            h.f32(s.snapshot.position.z);
            h.u64(s.until);
            h.u64(s.next);
            h.f32(s.damage);
            h.f32(s.damage_scale);
            h.f32(s.interval);
            h.f32(s.range);
            h.u64(s.targets as u64);
            h.u64(s.spell_id as u64);
            h.u64(s.snapshot.skill.index() as u64);
            h.u64(s.snapshot.kind as u64);
            h.f32(s.snapshot.facing);
            h.f32(s.snapshot.scale);
        }
        for (&k, &v) in &self.ready {
            h.u64(k as u64);
            h.u64(v);
        }
        for (&k, &v) in &self.counters {
            h.u64(k as u64);
            h.u64(v as u64);
        }
        for (&key, times) in &self.proc_windows {
            h.u64(key as u64);
            for &time in times {
                h.u64(time);
            }
        }
        for (&id, &(end, weak, vuln)) in &self.statuses {
            h.u64(id);
            h.u64(end);
            h.f32(weak);
            h.f32(vuln);
        }
    }
}
impl Simulation {
    pub(super) fn class_move_feared(&mut self, id: EntityId) -> bool {
        if self
            .classes
            .fears
            .get(&id)
            .is_none_or(|until| *until <= self.ticks)
        {
            return false;
        }
        let Some(enemy) = self.enemies.iter().find(|e| e.id == id) else {
            return false;
        };
        if enemy.boss || self.guardian_status(id) == Some(GuardianStatus::Awake) {
            return false;
        }
        let position = enemy.position;
        let radius = enemy.radius;
        let speed = enemy.speed;
        let away = (position - self.position).normalized();
        let next = self.collide(position, position + away * (speed * FIXED_DT), radius);
        if let Some(enemy) = self.enemies.iter_mut().find(|e| e.id == id) {
            enemy.position = next;
        }
        true
    }
    fn extra_class(&self) -> bool {
        !matches!(self.config.class_id, ClassId::Mage | ClassId::Warrior)
    }
    pub(super) fn class_power_type(&self) -> u8 {
        match self.classes.form {
            Some(9634) => 1,
            Some(768) => 3,
            _ => self.config.class_id.power_type(),
        }
    }
    pub(super) fn class_summons(&self) -> Vec<SummonSnapshot> {
        self.classes
            .summons
            .iter()
            .map(|s| {
                let mut p = s.snapshot.clone();
                p.remaining = (s.until != u64::MAX)
                    .then(|| s.until.saturating_sub(self.ticks) as f32 * FIXED_DT);
                p
            })
            .collect()
    }
    fn class_effects(&self) -> Vec<(usize, SourceEffect, f32)> {
        let mut out = active_effects(&self.talents);
        if let Some(item) = self.equipment.amulet() {
            if let Some(def) = item.id.spell_amulet() {
                let scale = amulet_rank_scale(item.id, item.rank);
                out.extend(
                    source_spell_amulet_effects(def.skill)
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, e)| e.tag != 37)
                        .map(|(i, e)| (10000 + i, e, scale)),
                );
            }
        }
        out
    }
    pub(super) fn begin_class_talents(&mut self) {
        self.classes = ClassRuntime::default();
        for (key, e, _) in self.class_effects() {
            match e.tag {
                25 => self.classes.form = Some(e.words[1]),
                27 | 28 => {
                    if let Some(skill) = e.skill(8) {
                        if e.tag == 28 {
                            let initial = self.config.class_id.initial_skill();
                            self.skill_levels[initial.index()] = 0;
                            self.skill_order.retain(|id| *id != initial);
                        }
                        self.skill_levels[skill.index()] = 1;
                        if !self.skill_order.contains(&skill) {
                            self.skill_order.push(skill);
                        }
                    }
                }
                26 => {
                    let interval = if e.f(1) > 0. {
                        e.f(1)
                    } else {
                        e.skill(8)
                            .map_or(FIXED_DT, |skill| self.skill_at_bonus(skill, 1, 0.).cooldown)
                    };
                    self.classes
                        .ready
                        .insert(key, seconds_to_ticks(interval).max(1));
                }
                _ => {}
            }
        }
        self.class_begin_pets();
    }
    pub(super) fn class_runtime_bonuses(&self, mut base: EquipmentBonuses) -> EquipmentBonuses {
        if !self.extra_class() {
            return base;
        }
        let pass = self.talents.bonuses();
        if self.hero_shield > 0. {
            base.damage += pass.source_stats[28];
        }
        base.regeneration += (self.config.hero_hp
            + 9. * self.level.saturating_sub(1) as f32
            + self.gear.bonuses().flat_health)
            * (1. + base.max_health)
            * pass.source_stats[24];
        for &(stat, end, value) in self.classes.stat_buffs.values() {
            if end > self.ticks {
                crate::class_effects::add_stat(&mut base, stat, value);
            }
        }
        for buff in &self.classes.buffs {
            if buff.until <= self.ticks {
                continue;
            }
            match buff.skill.definition().status {
                7 if buff.skill != SkillId::PowerWordShield => {
                    base.damage_reduction += buff.strength
                }
                8 => base.damage += buff.strength,
                9 => base.cooldown_haste += buff.strength,
                _ => {}
            }
        }
        base
    }
    fn class_targets(&self, origin: Vec2, range: f32, count: u32) -> Vec<(EntityId, Vec2)> {
        let mut targets: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                    && e.position.distance(origin) <= range + e.radius
            })
            .map(|e| {
                (
                    e.id,
                    e.position,
                    e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake),
                    e.elite,
                    e.position.distance(origin),
                )
            })
            .collect();
        targets.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.3.cmp(&a.3))
                .then(a.4.total_cmp(&b.4))
                .then(a.0.cmp(&b.0))
        });
        if count > 0 {
            targets.truncate(count as usize)
        }
        targets.into_iter().map(|(id, p, ..)| (id, p)).collect()
    }
    fn class_cast_visual(&mut self, id: SkillId, target: Vec2, s: &SkillSnapshot) {
        self.events.push(Event::Cast {
            skill: id,
            origin: self.position,
            target,
            radius: s.radius,
            duration: if s.duration > 0. { s.duration } else { 0.5 },
        });
    }
    fn class_dot(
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
    /// Original global DoT layer cap: one, then one additional layer at levels
    /// 15, 30 and 45. Source stat fold VA14590d389..428 / apply VA1459396f0.
    pub fn dot_stack_limit(&self) -> u32 {
        1 + (self.level / 15).min(3)
    }
    pub(super) fn dot_effects(&self) -> Vec<DotEffectSnapshot> {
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
    fn class_dot_targets(&self, skill: SkillId, range: f32, count: u32) -> Vec<(EntityId, Vec2)> {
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
    fn class_hit(
        &mut self,
        id: SkillId,
        target: EntityId,
        damage: f32,
        attack: Option<u64>,
        hits: &mut Vec<Hit>,
    ) {
        let (damage, critical) = self.roll_damage(damage);
        hits.push(Hit {
            attack_id: attack,
            target,
            skill: id,
            damage,
            critical,
        });
    }
    fn class_melee_start(&mut self, id: SkillId) -> Option<u64> {
        if !matches!(
            id.definition().behavior,
            SpellBehavior::Melee | SpellBehavior::Execute
        ) && !matches!(id, SkillId::BladeFlurry | SkillId::Swipe)
        {
            return None;
        }
        self.warrior.next_attack += 1;
        let attack = self.warrior.next_attack;
        self.warrior
            .attack_outcomes
            .insert(attack, (id, Vec::new()));
        self.events.push(Event::MeleeAttackStarted {
            attack_id: attack,
            skill: id,
        });
        Some(attack)
    }
    pub(super) fn cast_class_skill(&mut self, id: SkillId, hits: &mut Vec<Hit>) -> bool {
        let s = self.skill(id);
        let def = id.definition();
        if def.behavior == SpellBehavior::Reactive {
            return false;
        }
        if def.behavior == SpellBehavior::Buff {
            if id == SkillId::PowerWordShield {
                if self.hero_shield > 0. {
                    return false;
                }
                self.hero_shield = s.absorb;
                self.amulet_shield_created(self.hero_shield);
                self.classes.buffs.retain(|b| b.skill != id);
                self.classes.buffs.push(Buff {
                    skill: id,
                    until: self.ticks + seconds_to_ticks(s.duration),
                    strength: s.absorb,
                    next: 0,
                    total: s.duration,
                });
            } else if def.status == 6 {
                if self.hp > self.max_hp() * 0.85 {
                    return false;
                }
                if s.duration <= 0. {
                    self.class_heal(self.max_hp() * s.status_amount, hits);
                } else {
                    self.classes.buffs.retain(|b| b.skill != id);
                    self.classes.buffs.push(Buff {
                        skill: id,
                        until: self.ticks + seconds_to_ticks(s.duration),
                        strength: self.max_hp() * s.status_amount,
                        next: self.ticks + 1,
                        total: s.duration,
                    });
                }
            } else {
                if def.status == 12 && self.hp >= self.max_hp() * 0.35 {
                    return false;
                }
                self.classes.buffs.retain(|b| b.skill != id);
                self.classes.buffs.push(Buff {
                    skill: id,
                    until: self.ticks + seconds_to_ticks(s.duration),
                    strength: s.status_amount,
                    next: self.ticks + 1,
                    total: s.duration,
                });
            }
            self.class_cast_visual(id, self.position, &s);
            self.class_cast_triggers(id, hits);
            return true;
        }
        let area = matches!(
            def.behavior,
            SpellBehavior::SelfArea | SpellBehavior::GroundArea | SpellBehavior::Totem
        );
        let range = if def.behavior == SpellBehavior::Totem {
            25.
        } else if area && s.range <= 0. {
            s.radius
        } else {
            s.range
        };
        let targets = if def.behavior == SpellBehavior::TargetDot {
            self.class_dot_targets(id, range, s.target_count)
        } else {
            self.class_targets(
                self.position,
                range,
                if area || def.behavior == SpellBehavior::Cone {
                    0
                } else {
                    s.target_count.max(1)
                },
            )
        };
        if targets.is_empty() {
            return false;
        }
        self.amulet_first_hit(id, targets[0].0);
        let attack = self.class_melee_start(id);
        match def.behavior {
            SpellBehavior::GroundArea => {
                let target = if s.range <= 0. {
                    self.position
                } else {
                    targets
                        .iter()
                        .max_by_key(|(_, p)| {
                            self.enemies
                                .iter()
                                .filter(|e| e.position.distance(*p) <= s.radius + e.radius)
                                .count()
                        })
                        .unwrap()
                        .1
                };
                let area_id = self.serial();
                self.areas.push(Area {
                    id: area_id,
                    skill: id,
                    position: target,
                    radius: s.radius,
                    remaining: s.duration + 0.3,
                    duration: s.duration + 0.3,
                    age_ticks: 0,
                    lifetime_ticks: seconds_to_ticks(s.duration + 0.3).max(1) as u32,
                    pulse_interval_seconds: s.tick_interval.max(FIXED_DT),
                    pulse_count: s.periodic_ticks.max(1),
                    pulses_fired: 0,
                    damage: s.damage,
                });
                self.class_cast_visual(id, target, &s);
            }
            SpellBehavior::Totem => {
                self.class_place_totem(id, &s, hits);
                self.class_cast_visual(id, self.position, &s);
            }
            SpellBehavior::SelfArea => {
                for (target, _) in targets {
                    self.class_hit(id, target, s.damage, attack, hits);
                }
                self.class_cast_visual(id, self.position, &s);
            }
            SpellBehavior::TargetDot => {
                for (target, point) in targets {
                    // Original common application helper VA14593ae90 queues
                    // the DoT payload until missile arrival (1978 = 40 yd/s).
                    let speed = source_pet_missile_speed(def.spell_id);
                    if speed > 0. {
                        let duration = point.distance(self.position) / speed;
                        let serial = self.serial();
                        self.classes.pending_dots.push(PendingDot {
                            id: serial,
                            target,
                            skill: id,
                            damage: s.damage,
                            seconds: s.duration,
                            interval: s.tick_interval,
                            due: self.ticks + seconds_to_ticks(duration).max(1),
                        });
                        self.events.push(Event::MissileVisual {
                            id: serial,
                            skill: id,
                            origin: self.position,
                            target,
                            target_position: point,
                            duration,
                        });
                    } else {
                        self.class_dot(id, target, s.damage, s.duration, s.tick_interval, false);
                    }
                    self.class_cast_visual(id, point, &s);
                }
            }
            SpellBehavior::Cone => {
                let (sin, cos) = self.locomotion.facing.sin_cos();
                let facing = Vec2::new(-sin, -cos);
                for (target, point) in targets {
                    let delta = point - self.position;
                    let norm = delta.normalized();
                    // Source behavior 8 (including Mind Flay) is an immediate
                    // cone, not WoW's channel. VA1459cf0e0 tests centers within
                    // range and a strict 60-degree half-angle; no body padding.
                    if delta.length() <= s.range
                        && delta.length() > 0.01
                        && norm.x * facing.x + norm.z * facing.z > 0.5
                    {
                        self.class_hit(id, target, s.damage, None, hits);
                    }
                }
                self.class_cast_visual(id, self.position + facing * s.range, &s);
            }
            SpellBehavior::Chain => {
                let mut origin = self.position;
                let mut target = Some(targets[0]);
                let mut used = Vec::new();
                let falloff = if self.class_effects().iter().any(|(_, e, _)| e.tag == 23) {
                    1.0_f32
                } else {
                    0.92_f32
                };
                for bounce in 0..s.target_count.max(1) {
                    let Some((enemy, point)) = target else { break };
                    used.push(enemy);
                    let serial = self.serial();
                    // Source queues each chain contact at now + index * .08
                    // (VA1459339e6..9f0). The GO chain visual is submitted once
                    // with every link; damage does not all land on frame zero.
                    let delay = bounce as f32 * 0.08;
                    self.events.push(Event::MissileVisual {
                        id: serial,
                        skill: id,
                        origin,
                        target: enemy,
                        target_position: point,
                        duration: delay,
                    });
                    let (damage, critical) =
                        self.roll_damage(s.damage * falloff.powi(bounce as i32));
                    let hit = Hit {
                        skill: id,
                        target: enemy,
                        damage,
                        critical,
                        attack_id: None,
                    };
                    if bounce == 0 {
                        hits.push(hit);
                    } else {
                        self.classes.pending_hits.push(PendingClassHit {
                            id: serial,
                            due: self.ticks + seconds_to_ticks(delay).max(1),
                            hit,
                        });
                    }
                    origin = point;
                    target = self
                        .class_targets(point, s.radius, 0)
                        .into_iter()
                        .filter(|(next, _)| !used.contains(next))
                        .min_by(|a, b| a.1.distance(point).total_cmp(&b.1.distance(point)));
                }
                self.class_cast_visual(id, targets[0].1, &s);
            }
            SpellBehavior::Melee | SpellBehavior::Execute => {
                for (target, point) in targets {
                    let bonus = if def.behavior == SpellBehavior::Execute {
                        self.enemies
                            .iter()
                            .find(|e| e.id == target)
                            .map_or(1., |e| if e.hp < e.max_hp * 0.3 { 2. } else { 1. })
                    } else {
                        1.
                    };
                    self.class_hit(id, target, s.damage * bonus, attack, hits);
                    self.class_cast_visual(id, point, &s);
                }
            }
            _ => {
                for (target, point) in targets {
                    let (damage, critical) = self.roll_damage(s.damage);
                    if s.projectile_speed > 0. {
                        let delay =
                            (point.distance(self.position) / s.projectile_speed).max(FIXED_DT);
                        let serial = self.serial();
                        self.projectiles.push(Projectile {
                            id: serial,
                            skill: id,
                            radius: s.radius,
                            target,
                            origin: self.position,
                            target_position: point,
                            remaining: delay,
                            total: delay,
                            released: true,
                            damage,
                            critical,
                        });
                    } else {
                        hits.push(Hit {
                            attack_id: attack,
                            target,
                            skill: id,
                            damage,
                            critical,
                        });
                    }
                    self.class_cast_visual(id, point, &s);
                }
            }
        }
        self.class_cast_triggers(id, hits);
        true
    }
    fn class_heal(&mut self, amount: f32, hits: &mut Vec<Hit>) {
        let excess = (self.hp + amount - self.max_hp()).max(0.);
        self.hp = (self.hp + amount).min(self.max_hp());
        self.classes.last_heal = amount;
        if !self.classes.proc_guard {
            for (_, e, rank) in self.class_effects() {
                match e.tag {
                    20 => {
                        self.hero_shield =
                            (self.hero_shield + excess).min(self.max_hp() * e.f(1) * rank);
                    }
                    21 => {
                        for (target, _) in self.class_targets(self.position, e.f(2), 0) {
                            self.class_hit(
                                self.config.class_id.initial_skill(),
                                target,
                                amount * e.f(1) * rank,
                                None,
                                hits,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    fn class_cast_triggers(&mut self, id: SkillId, hits: &mut Vec<Hit>) {
        if self.classes.proc_guard {
            return;
        }
        self.class_cast_summoning(id);
        self.class_trigger(0, id, None, false, false, hits);
        self.class_trigger(7, id, None, false, false, hits);
        for (_, e, rank) in self.class_effects() {
            if e.tag == 18 && e.words[4] == 7 && e.matches(6, id) {
                let cap = self.max_hp() * e.f(2);
                if self.hero_shield < cap {
                    self.hero_shield = (self.hero_shield + self.max_hp() * e.f(1) * rank).min(cap);
                }
            }
        }
    }
    fn class_free_cast(&mut self, id: SkillId, hits: &mut Vec<Hit>) {
        let rank = self.skill_levels[id.index()];
        let guard = self.classes.proc_guard;
        self.classes.proc_guard = true;
        self.skill_levels[id.index()] = rank.max(1);
        self.cast_once(id, hits);
        self.skill_levels[id.index()] = rank;
        self.classes.proc_guard = guard;
    }
    fn class_trigger(
        &mut self,
        event: u32,
        id: SkillId,
        target: Option<EntityId>,
        critical: bool,
        killed: bool,
        hits: &mut Vec<Hit>,
    ) {
        if self.classes.proc_guard {
            return;
        }
        for (key, e, rank) in self.class_effects() {
            if e.tag == 15 {
                let trigger = e.words[4];
                if (trigger == event || (event == 1 && trigger == 2 && critical))
                    && e.matches(6, id)
                {
                    self.classes.stat_buffs.insert(
                        key,
                        (
                            ((e.words[0] >> 8) & 255) as usize,
                            self.ticks + seconds_to_ticks(e.f(3)),
                            e.f(1) * rank,
                        ),
                    );
                }
                continue;
            }
            if !matches!(e.tag, 0 | 1) {
                continue;
            }
            let trigger = e.words[8];
            let fires = (trigger == 9 && event == 9 && self.hp < self.max_hp() * e.f(9))
                || (trigger != 9 && trigger == event)
                || (event == 1
                    && ((trigger == 2 && critical)
                        || (trigger == 6 && killed)
                        || (trigger == 3 && critical)));
            let fires = fires || (event == 4 && trigger == 4);
            if !fires
                || !e.matches(10, id)
                || self
                    .classes
                    .ready
                    .get(&key)
                    .is_some_and(|t| *t > self.ticks)
            {
                continue;
            }
            let should = if e.tag == 1 {
                let counter = self.classes.counters.entry(key).or_default();
                *counter += 1;
                if *counter >= e.words[1].max(1) {
                    *counter = 0;
                    true
                } else {
                    false
                }
            } else {
                self.rng.f32() < e.f(1) * rank
            };
            if should {
                self.classes.ready.insert(
                    key,
                    self.ticks + seconds_to_ticks(e.f(2)).max(if trigger == 3 { 1 } else { 0 }),
                );
                if let Some(skill) = e.skill(16).or_else(|| (e.words[4] == 1).then_some(id)) {
                    self.class_free_cast(skill, hits);
                }
            }
        }
        let _ = target;
    }
    pub(super) fn class_adjust_hit(&self, hit: Hit) -> Hit {
        self.class_adjust_damage(hit, true)
    }
    pub(super) fn class_adjust_summon_hit(&self, hit: Hit) -> Hit {
        self.class_adjust_damage(hit, false)
    }
    fn class_adjust_damage(&self, mut hit: Hit, hero_spell: bool) -> Hit {
        if !self.extra_class() {
            return hit;
        }
        let b = self.talents.bonuses();
        if let Some(e) = self.enemies.iter().find(|e| e.id == hit.target) {
            if e.root > 0.
                || e.slow > 0.
                || self
                    .classes
                    .fears
                    .get(&e.id)
                    .is_some_and(|end| *end > self.ticks)
                || self.talent_stunned(e.id)
            {
                hit.damage *= 1. + b.source_stats[18];
            }
            if e.boss || e.elite || self.guardian_status(e.id) == Some(GuardianStatus::Awake) {
                hit.damage *= 1. + b.source_stats[19];
            }
            if e.hp < e.max_hp * 0.3 {
                hit.damage *= 1. + b.source_stats[20];
            }
            if self
                .classes
                .marks
                .iter()
                .any(|(s, id, _)| *s == SkillId::HuntersMark && *id == e.id)
            {
                hit.damage *= 1.
                    + (self.reactive_damage_multiplier(SkillId::HuntersMark).sqrt() * 0.2).min(0.4);
            }
            if let Some(&(end, _, vuln)) = self.classes.statuses.get(&e.id) {
                if end > self.ticks {
                    hit.damage *= 1. + vuln;
                }
            }
            for (_, effect, rank) in self.class_effects() {
                if hero_spell && effect.tag == 5 && effect.matches(4, hit.skill) {
                    hit.damage += e.max_hp * effect.f(1) * rank;
                }
            }
        }
        hit
    }
    pub(super) fn class_on_hit(&mut self, hit: Hit, position: Vec2, max_hp: f32, killed: bool) {
        if !self.extra_class() {
            return;
        }
        let mut extra = Vec::new();
        let def = hit.skill.definition();
        if !killed {
            match def.status {
                4 => {
                    self.classes
                        .fears
                        .insert(hit.target, self.ticks + seconds_to_ticks(def.status_amount));
                }
                3 => self.talent_stun(
                    hit.target,
                    def.status_amount
                        * if self.enemies.iter().any(|e| e.id == hit.target && e.boss) {
                            0.3
                        } else {
                            1.
                        },
                ),

                7 => {
                    self.classes.buffs.push(Buff {
                        skill: hit.skill,
                        strength: def.status_amount,
                        until: self.ticks + seconds_to_ticks(def.status_duration.max(3.)),
                        next: 0,
                        total: def.status_duration.max(3.),
                    });
                }
                11 => {
                    self.classes.statuses.insert(
                        hit.target,
                        (
                            self.ticks + seconds_to_ticks(def.status_duration),
                            def.status_amount,
                            0.,
                        ),
                    );
                }
                _ => {}
            }
        }
        match def.status {
            5 => self.class_heal(hit.damage * def.status_amount, &mut extra),
            6 => self.class_heal(self.max_hp() * def.status_amount, &mut extra),
            _ => {}
        }
        self.class_reactive_hit(hit, position, killed, &mut extra);
        if !self.classes.proc_guard {
            self.class_trigger(
                1,
                hit.skill,
                Some(hit.target),
                hit.critical,
                killed,
                &mut extra,
            );
            if hit.skill.definition().behavior == SpellBehavior::TargetDot {
                self.class_trigger(
                    4,
                    hit.skill,
                    Some(hit.target),
                    hit.critical,
                    killed,
                    &mut extra,
                );
            }
            self.class_special_hit(hit, position, max_hp, killed, &mut extra);
            for (key, e, rank) in self.class_effects() {
                if self
                    .classes
                    .ready
                    .get(&key)
                    .is_some_and(|t| *t > self.ticks)
                {
                    continue;
                }
                match e.tag {
                    4 if e.matches(8, hit.skill)
                        && (e.words[4] == 0
                            || self.classes.dots.iter().any(|d| {
                                d.target == hit.target
                                    && d.skill.definition().spell_id == e.words[4]
                            })) =>
                    {
                        for (target, _) in self.class_targets(position, e.f(2), 0) {
                            if target != hit.target {
                                extra.push(Hit {
                                    target,
                                    damage: hit.damage * e.f(1) * rank,
                                    attack_id: None,
                                    ..hit
                                });
                            }
                        }
                    }
                    6 if e.matches(6, hit.skill) => {
                        for (target, _) in self.class_targets(position, 10., e.words[1] + 1) {
                            if target != hit.target {
                                extra.push(Hit {
                                    target,
                                    damage: hit.damage * e.f(2) * rank,
                                    attack_id: None,
                                    ..hit
                                });
                            }
                        }
                    }
                    7 if !killed && e.matches(6, hit.skill) && self.rng.f32() < e.f(1) * rank => {
                        for _ in 0..e.words[2] {
                            extra.push(Hit {
                                damage: hit.damage * e.f(3),
                                attack_id: None,
                                ..hit
                            });
                        }
                    }
                    8 if !killed
                        && self.class_hit_trigger(e.words[6], hit, killed)
                        && e.matches(8, hit.skill)
                        && self.rng.f32() < e.f(1) * rank =>
                    {
                        match e.words[2] {
                            1 => {
                                if let Some(enemy) =
                                    self.enemies.iter_mut().find(|n| n.id == hit.target)
                                {
                                    enemy.slow = e.f(4);
                                    enemy.slow_mult = 1. - e.f(3);
                                }
                            }
                            2 => {
                                if let Some(enemy) =
                                    self.enemies.iter_mut().find(|n| n.id == hit.target)
                                {
                                    enemy.root = e.f(3);
                                }
                            }
                            4 => {
                                self.classes
                                    .fears
                                    .insert(hit.target, self.ticks + seconds_to_ticks(e.f(3)));
                            }
                            3 => self.talent_stun(hit.target, e.f(3)),
                            5 => self.class_heal(hit.damage * e.f(3), &mut extra),
                            6 => self.class_heal(self.max_hp() * e.f(3), &mut extra),
                            u32::MAX => {
                                self.classes.statuses.insert(
                                    hit.target,
                                    (self.ticks + seconds_to_ticks(e.f(4)), 0., e.f(3) * rank),
                                );
                            }
                            _ => {}
                        }
                    }
                    9 if !killed
                        && e.matches(6, hit.skill)
                        && (e.words[4] != 2 || hit.critical) =>
                    {
                        let interval = 1. / (1. + self.bonuses().dot_haste);
                        self.class_dot(
                            SkillId::RUNTIME
                                .into_iter()
                                .find(|id| id.definition().spell_id == e.words[1])
                                .unwrap_or(hit.skill),
                            hit.target,
                            hit.damage * e.f(2) * rank / (e.f(3) / interval).round().max(1.),
                            e.f(3),
                            interval,
                            true,
                        );
                    }
                    10 if killed && e.matches(2, hit.skill) => {
                        self.cooldowns[hit.skill.index()] = 0.;
                        self.classes
                            .ready
                            .insert(key, self.ticks + seconds_to_ticks(e.f(1)));
                    }
                    11 if killed
                        && (if e.words[0] >> 8 != 0 {
                            self.classes
                                .dots
                                .iter()
                                .any(|d| d.target == hit.target && e.matches(6, d.skill))
                        } else {
                            e.matches(6, hit.skill)
                        }) =>
                    {
                        self.events.push(Event::SourceSpellVisual {
                            spell_id: e.words[3],
                            origin: position,
                            target: position,
                            duration: 0.7,
                        });
                        for (target, _) in self.class_targets(position, e.f(2), 0) {
                            extra.push(Hit {
                                target,
                                damage: max_hp * e.f(1) * rank,
                                attack_id: None,
                                ..hit
                            });
                        }
                    }
                    // Source 145943bbc: the listed player buff must still be active;
                    // a sliding one-second window limits secondary holy explosions.
                    12 if self.classes.buffs.iter().any(|b| {
                        b.until > self.ticks && b.skill.definition().spell_id == e.words[1]
                    }) =>
                    {
                        let window = self.classes.proc_windows.entry(key).or_default();
                        window.retain(|t| self.ticks.saturating_sub(*t) < seconds_to_ticks(1.));
                        if e.words[5] == 0 || window.len() < e.words[5] as usize {
                            window.push(self.ticks);
                            self.events.push(Event::SourceSpellVisual {
                                spell_id: e.words[4],
                                origin: position,
                                target: position,
                                duration: 0.7,
                            });
                            for (target, _) in self.class_targets(position, e.f(3), 0) {
                                extra.push(Hit {
                                    target,
                                    damage: hit.damage * e.f(2) * rank,
                                    attack_id: None,
                                    ..hit
                                });
                            }
                        }
                    }
                    17 if hit.critical && e.matches(6, hit.skill) => {
                        self.class_heal(self.max_hp() * e.f(1) * rank, &mut extra);
                        self.classes
                            .ready
                            .insert(key, self.ticks + seconds_to_ticks(e.f(2)));
                    }
                    18 if e.words[4] == 1 && e.matches(6, hit.skill) => {
                        let cap = self.max_hp() * e.f(2);
                        if self.hero_shield < cap {
                            self.hero_shield =
                                (self.hero_shield + self.max_hp() * e.f(1) * rank).min(cap);
                        }
                        self.classes.ready.insert(key, self.ticks + 1);
                    }
                    _ => {}
                }
            }
        }
        self.class_secondary(extra);
    }
    fn class_secondary(&mut self, hits: Vec<Hit>) {
        let old = self.classes.proc_guard;
        self.classes.proc_guard = true;
        for hit in hits {
            self.apply_hit(hit)
        }
        self.classes.proc_guard = old;
    }
    fn class_hit_trigger(&self, trigger: u32, hit: Hit, killed: bool) -> bool {
        // Original predicate dispatcher 145943590 separates event types from
        // spell filters; in particular 8 is incoming melee, not every spell hit.
        match trigger {
            0 | 5 => true,
            1 | 6 => killed,
            2 | 3 => hit.critical,
            4 => self
                .classes
                .dots
                .iter()
                .any(|d| d.target == hit.target && d.skill == hit.skill),
            _ => false,
        }
    }
    pub(super) fn class_received_damage(
        &mut self,
        source: EntityId,
        absorbed: f32,
        shield_before: f32,
    ) {
        if !self.extra_class() {
            return;
        }
        let mut hits = Vec::new();
        self.class_trigger(
            8,
            self.config.class_id.initial_skill(),
            Some(source),
            false,
            false,
            &mut hits,
        );
        self.class_trigger(
            9,
            self.config.class_id.initial_skill(),
            Some(source),
            false,
            false,
            &mut hits,
        );
        self.classes.shield_absorbed += absorbed;
        self.classes.shield_peak = self.classes.shield_peak.max(shield_before);
        let buffs = self.classes.buffs.clone();
        for b in buffs {
            if b.until > self.ticks && b.skill.definition().status == 13 {
                self.class_hit(b.skill, source, b.strength, None, &mut hits);
            }
        }
        for (_, effect, rank) in self.class_effects() {
            if effect.tag == 8
                && effect.words[6] == 8
                && self
                    .equipment
                    .amulet()
                    .and_then(|a| a.id.spell_amulet())
                    .is_some_and(|a| {
                        self.classes
                            .buffs
                            .iter()
                            .any(|b| b.skill == a.skill && b.until > self.ticks)
                    })
                && self.rng.f32() < effect.f(1) * rank
                && effect.words[2] == 3
            {
                self.talent_stun(source, effect.f(3));
            }
        }
        if shield_before > 0. && self.hero_shield <= 0. {
            for (_, e, rank) in self.class_effects() {
                if e.tag == 3 {
                    let amount =
                        self.classes.shield_absorbed.min(self.classes.shield_peak) * e.f(1) * rank;
                    self.events.push(Event::SourceSpellVisual {
                        spell_id: e.words[3],
                        origin: self.position,
                        target: self.position,
                        duration: 0.7,
                    });
                    for (target, _) in self.class_targets(self.position, e.f(2), 0) {
                        self.class_hit(
                            self.config.class_id.initial_skill(),
                            target,
                            amount,
                            None,
                            &mut hits,
                        );
                    }
                }
            }
            self.class_trigger(
                10,
                self.config.class_id.initial_skill(),
                None,
                false,
                false,
                &mut hits,
            );
        }
        if self.hero_shield <= 0. {
            self.classes.shield_absorbed = 0.;
            self.classes.shield_peak = 0.;
            self.classes
                .buffs
                .retain(|b| b.skill != SkillId::PowerWordShield);
        }
        self.class_secondary(hits);
    }
    pub(super) fn class_incoming_multiplier(&self, source: EntityId) -> f32 {
        if self.classes.immune_until > self.ticks
            || self
                .classes
                .buffs
                .iter()
                .any(|b| b.until > self.ticks && b.skill.definition().status == 12)
        {
            return 0.;
        }
        self.classes
            .statuses
            .get(&source)
            .filter(|(end, _, _)| *end > self.ticks)
            .map_or(1., |(_, weak, _)| 1. - weak)
    }
    pub(super) fn class_prevent_death(&mut self) -> bool {
        if !self.extra_class() {
            return false;
        }
        for (key, e, _) in self.class_effects() {
            if e.tag == 19
                && self
                    .classes
                    .ready
                    .get(&key)
                    .is_none_or(|t| *t <= self.ticks)
            {
                self.hp = self.max_hp() * e.f(2);
                self.classes.immune_until = self.ticks + seconds_to_ticks(e.f(3));
                self.classes
                    .ready
                    .insert(key, self.ticks + seconds_to_ticks(e.f(1)));
                let mut hits = Vec::new();
                self.class_trigger(
                    11,
                    self.config.class_id.initial_skill(),
                    None,
                    false,
                    false,
                    &mut hits,
                );
                self.class_secondary(hits);
                return true;
            }
        }
        false
    }
    pub(super) fn tick_class_buffs(&mut self, hits: &mut Vec<Hit>) {
        if !self.extra_class() {
            return;
        }
        // Source145906258 integrates the remaining heal pool before expiring
        // buffs, before this frame's casts. The last frame consumes the rest;
        // full health still spends the pool (and can convert overheal to shield).
        let mut healing = 0.;
        for b in &mut self.classes.buffs {
            if b.skill.definition().status == 6 && b.next <= self.ticks {
                let remaining = b.until.saturating_sub(self.ticks) as f32 * FIXED_DT;
                let portion = (FIXED_DT / remaining.max(FIXED_DT)).min(1.) * b.strength;
                b.strength = (b.strength - portion).max(0.);
                healing += portion;
            }
        }
        if healing > 0. {
            self.class_heal(healing, hits);
        }
        if self
            .classes
            .buffs
            .iter()
            .any(|b| b.skill == SkillId::PowerWordShield && b.until <= self.ticks)
        {
            self.hero_shield = 0.;
            self.classes.shield_absorbed = 0.;
            self.classes.shield_peak = 0.;
        }
        self.classes.buffs.retain(|b| b.until > self.ticks);
    }
    pub(super) fn tick_classes(&mut self, hits: &mut Vec<Hit>) {
        if !self.extra_class() {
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
impl Simulation {
    fn class_begin_pets(&mut self) {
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
    /// Collision-only Myth adapter. The original pet data has no actor capsule;
    /// this conservative scaled footprint keeps imported WMO holes and solids
    /// authoritative without consuming any gameplay random numbers.
    fn class_summon_radius(scale: f32) -> f32 {
        0.35 * scale.abs().max(0.25)
    }

    fn class_summon_spawn_position(&self, desired: Vec2, scale: f32) -> Option<Vec2> {
        self.grounded_spawn_near(desired, self.position, Self::class_summon_radius(scale))
    }

    fn class_summon_move(&self, old: Vec2, desired: Vec2, scale: f32) -> Vec2 {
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

    fn class_spawn_pet(&mut self, pet: SourcePetDefinition, until: u64) -> bool {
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
    fn class_pet_target(&self, summon: &Summon, current: Option<EntityId>) -> Option<EntityId> {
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
    fn class_move_pet(&mut self, index: usize) {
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
    fn tick_infernal_pulses(&mut self) {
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
    fn class_place_totem(&mut self, skill: SkillId, s: &SkillSnapshot, hits: &mut Vec<Hit>) {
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
    fn tick_class_summons(&mut self, hits: &mut Vec<Hit>) {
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

    fn class_succubus_kill(&mut self, summon: &Summon) {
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
    fn class_pet_contact(&mut self, summon: &Summon, hit: Hit, delay: f32, extra: bool) {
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
}

/// Literal travel table in original pet helper145971ef4..14597208d.
/// The default leaves flight time zero (e.g. Searing Pain), not 24 yd/s.
fn source_pet_missile_speed(spell_id: u32) -> f32 {
    match spell_id {
        3606 => 19.,
        116 | 10181 => 28.,
        133 | 6353 | 6789 | 11366 => 24.,
        403 | 686 | 2812 | 5197 | 7269 | 27383 => 20.,
        1510 | 2643 | 6996 => 30.,
        75 | 1978 | 3044 | 5116 | 6917 | 19434 => 40.,
        _ => 0.,
    }
}
impl Simulation {
    fn class_special_hit(
        &mut self,
        hit: Hit,
        _position: Vec2,
        _max_hp: f32,
        killed: bool,
        hits: &mut Vec<Hit>,
    ) {
        for (key, e, rank) in self.class_effects() {
            match e.tag {
                14 if killed => {
                    let old: Vec<_> = self
                        .classes
                        .dots
                        .iter()
                        .filter(|d| d.target == hit.target && e.matches(2, d.skill))
                        .cloned()
                        .collect();
                    for dot in old {
                        let origin = _position;
                        if let Some((target, _)) = self
                            .class_targets(origin, 80., 0)
                            .into_iter()
                            .min_by(|a, b| a.1.distance(origin).total_cmp(&b.1.distance(origin)))
                        {
                            let mut spread = dot;
                            spread.target = target;
                            self.classes.dots.push(spread);
                        }
                    }
                }
                35 if hit.skill == SkillId::DeathCoil && !killed => {
                    let damage: f32 = self
                        .classes
                        .dots
                        .iter()
                        .filter(|d| d.target == hit.target && d.skill == SkillId::DrainLife)
                        .map(|d| d.damage * d.remaining as f32)
                        .sum();
                    if damage > 0. {
                        hits.push(Hit {
                            damage: damage * e.f(1) * rank,
                            attack_id: None,
                            ..hit
                        });
                    }
                }

                _ => {}
            }
            let _ = key;
        }
    }
    fn class_cast_summoning(&mut self, id: SkillId) {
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
    fn tick_class_summoning(&mut self) {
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

#[cfg(test)]
mod tests;
