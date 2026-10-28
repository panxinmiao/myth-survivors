//! Simulation effects rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(in crate::simulation) fn class_move_feared(&mut self, id: EntityId) -> bool {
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

    pub(super) fn uses_source_effects(&self) -> bool {
        !matches!(self.config.class_id, ClassId::Mage | ClassId::Warrior)
    }

    pub(in crate::simulation) fn class_power_type(&self) -> u8 {
        match self.classes.form {
            Some(9634) => 1,
            Some(768) => 3,
            _ => self.config.class_id.power_type(),
        }
    }

    pub(in crate::simulation) fn class_summons(&self) -> Vec<SummonSnapshot> {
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

    pub(super) fn class_effects(&self) -> Vec<(usize, SourceEffect, f32)> {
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

    pub(in crate::simulation) fn begin_class_talents(&mut self) {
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

    pub(in crate::simulation) fn class_runtime_bonuses(
        &self,
        mut base: EquipmentBonuses,
    ) -> EquipmentBonuses {
        if !self.uses_source_effects() {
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

    pub(super) fn class_heal(&mut self, amount: f32, hits: &mut Vec<Hit>) {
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

    pub(in crate::simulation) fn class_received_damage(
        &mut self,
        source: EntityId,
        absorbed: f32,
        shield_before: f32,
    ) {
        if !self.uses_source_effects() {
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

    pub(in crate::simulation) fn class_incoming_multiplier(&self, source: EntityId) -> f32 {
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

    pub(in crate::simulation) fn class_prevent_death(&mut self) -> bool {
        if !self.uses_source_effects() {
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

    pub(in crate::simulation) fn tick_class_buffs(&mut self, hits: &mut Vec<Hit>) {
        if !self.uses_source_effects() {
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
            if !self.racial_expire_class_shield() {
                self.hero_shield = 0.;
            }
            self.classes.shield_absorbed = 0.;
            self.classes.shield_peak = 0.;
        }
        self.classes.buffs.retain(|b| b.until > self.ticks);
    }
}
