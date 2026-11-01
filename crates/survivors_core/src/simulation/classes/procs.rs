//! Simulation procs rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub fn dot_stack_limit(&self) -> u32 {
        1 + (self.level / 15).min(3)
    }

    pub(super) fn class_cast_triggers(&mut self, id: SkillId, hits: &mut Vec<Hit>) {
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

    pub(super) fn class_free_cast(&mut self, id: SkillId, hits: &mut Vec<Hit>) {
        let rank = self.skill_levels[id.index()];
        let guard = self.classes.proc_guard;
        self.classes.proc_guard = true;
        self.skill_levels[id.index()] = rank.max(1);
        self.cast_once(id, hits);
        self.skill_levels[id.index()] = rank;
        self.classes.proc_guard = guard;
    }

    pub(super) fn class_trigger(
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

    pub(in crate::simulation) fn class_adjust_hit(&self, hit: Hit) -> Hit {
        self.class_adjust_damage(hit, true)
    }

    pub(in crate::simulation) fn class_adjust_summon_hit(&self, hit: Hit) -> Hit {
        self.class_adjust_damage(hit, false)
    }

    pub(super) fn class_adjust_damage(&self, mut hit: Hit, hero_spell: bool) -> Hit {
        if !self.uses_source_effects() {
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

    pub(in crate::simulation) fn class_on_hit(
        &mut self,
        hit: Hit,
        position: Vec2,
        max_hp: f32,
        killed: bool,
    ) {
        if !self.uses_source_effects() {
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
                        self.cooldown_written(hit.skill);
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

    pub(super) fn class_secondary(&mut self, hits: Vec<Hit>) {
        let old = self.classes.proc_guard;
        self.classes.proc_guard = true;
        for hit in hits {
            self.apply_hit(hit)
        }
        self.classes.proc_guard = old;
    }

    pub(super) fn class_hit_trigger(&self, trigger: u32, hit: Hit, killed: bool) -> bool {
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

    pub(super) fn class_special_hit(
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
}
