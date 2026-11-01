//! Original shared amulet procs. Secondary damage never recursively procs an amulet.
use super::*;

#[derive(Clone, Debug, PartialEq)]
struct Burn {
    item: JewelryId,
    spell_id: u32,
    target: EntityId,
    remaining: f32,
    ticks: u32,
    next_tick: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct AmuletRuntime {
    burns: Vec<Burn>,
    pub(super) cheat_death_ready: u64,
    splashes: Vec<u64>,
    explosions: Vec<u64>,
    secondary: bool,
    shield_absorbed: f32,
    shield_peak: f32,
    reset_ready: u64,
    first_hit_shields: Vec<(u64, EntityId)>,
}
impl AmuletRuntime {
    pub(super) fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf29ce484222325_u64;
        let mut add = |n| {
            h ^= n;
            h = h.wrapping_mul(0x100000001b3);
        };
        add(self.cheat_death_ready);
        add(self.reset_ready);
        for &(tick, target) in &self.first_hit_shields {
            add(tick);
            add(target);
        }
        add(u64::MAX - 1);
        add(self.secondary as u64);
        add(self.shield_absorbed.to_bits() as u64);
        add(self.shield_peak.to_bits() as u64);
        for b in &self.burns {
            add(b.item.index() as u64);
            add(b.spell_id as u64);
            add(b.target);
            add(b.remaining.to_bits() as u64);
            add(b.ticks as u64);
            add(b.next_tick);
        }
        for t in &self.splashes {
            add(*t);
        }
        add(u64::MAX);
        for t in &self.explosions {
            add(*t);
        }
        h
    }
}

impl Simulation {
    // The source event carries a first-hit-of-this-cast flag. Keep a marker for
    // each immediate cast, including echoes in the same tick, not one per tick.
    pub(super) fn amulet_first_hit(&mut self, skill: SkillId, target: EntityId) {
        self.amulet_runtime
            .first_hit_shields
            .retain(|(tick, _)| *tick == self.ticks);
        if self
            .equipment
            .amulet()
            .and_then(|i| i.id.spell_amulet())
            .is_some_and(|d| {
                d.skill == skill
                    && d.procs()
                        .any(|p| matches!(p, SpellAmuletProc::FirstHitShield { .. }))
            })
        {
            self.amulet_runtime
                .first_hit_shields
                .push((self.ticks, target));
        }
    }
    fn amulet_power(&self, proc: AmuletProc) -> Option<(JewelryId, f32)> {
        let item = self.equipment.amulet()?;
        (item.id.amulet()?.proc == proc).then(|| (item.id, amulet_rank_scale(item.id, item.rank)))
    }

    /// VA 0x145909aab..0x145909af5: before consumable Soulstones, restore 50% HP.
    /// This shared amulet has no immunity payload and its 60s cooldown is not rank-scaled.
    pub(super) fn amulet_prevent_death(&mut self) -> bool {
        if self.hp > 0.0
            || self.ticks < self.amulet_runtime.cheat_death_ready
            || self.amulet_power(AmuletProc::CheatDeath).is_none()
        {
            return false;
        }
        self.amulet_runtime.cheat_death_ready = self.ticks + 3600;
        self.hp = self.max_hp() * 0.5;
        true
    }

    pub(super) fn amulet_after_hit(
        &mut self,
        target: EntityId,
        position: Vec2,
        damage: f32,
        critical: bool,
    ) {
        if self.amulet_runtime.secondary || self.talent_proc_active() {
            return;
        }
        if let Some((item, scale)) = self
            .amulet_power(AmuletProc::CriticalBurn)
            .filter(|_| critical)
        {
            // Effect9: carry remaining Ignite damage into four one-second ticks.
            // Storage1458bd70f sets next_tick=now; enemyAI145955822 consumes on
            // the next enemy update. The fixed-step adapter schedules +1 tick.
            if self.enemies.iter().any(|e| e.id == target) {
                let damage = damage * 0.8 * scale;
                if let Some(burn) = self
                    .amulet_runtime
                    .burns
                    .iter_mut()
                    .find(|b| b.target == target && b.spell_id == 12654)
                {
                    burn.item = item;
                    burn.remaining += damage;
                    burn.ticks = 4;
                    burn.next_tick = self.ticks + 1;
                } else {
                    self.amulet_runtime.burns.push(Burn {
                        item,
                        spell_id: 12654,
                        target,
                        remaining: damage,
                        ticks: 4,
                        next_tick: self.ticks + 1,
                    });
                }
            }
        }
        if let Some((item, scale)) = self.amulet_power(AmuletProc::Chain) {
            // Effect6 calls the source nearby-enemy helper with radius10 and excludes the victim.
            let nearest = self
                .enemies
                .iter()
                .filter(|e| e.id != target && e.position.distance(position) < 10.0)
                .min_by(|a, b| {
                    a.position
                        .distance(position)
                        .total_cmp(&b.position.distance(position))
                        .then(a.id.cmp(&b.id))
                })
                .map(|e| e.id);
            if let Some(id) = nearest {
                self.amulet_damage(item, id, damage * 0.3 * scale, 0);
            }
        }
        if let Some((item, scale)) = self
            .amulet_power(AmuletProc::CriticalSplash)
            .filter(|_| critical)
        {
            self.amulet_runtime
                .splashes
                .retain(|t| self.ticks.saturating_sub(*t) < 60);
            if self.amulet_runtime.splashes.len() < 6 {
                self.amulet_runtime.splashes.push(self.ticks);
                let ids: Vec<_> = self
                    .enemies
                    .iter()
                    .filter(|e| e.id != target && e.position.distance(position) < 5.0)
                    .map(|e| e.id)
                    .collect();
                for id in ids {
                    self.amulet_damage(item, id, damage * 0.3 * scale, 0);
                }
            }
        }
    }

    /// Called after removing the dead entity. Effect11 explodes for maxHP*15%, 6 yards, <=4/s.
    pub(super) fn amulet_enemy_died(&mut self, dead: &Enemy) {
        if !self.amulet_runtime.secondary && self.warrior_has_rend(dead.id) {
            if let Some(item) = self.equipment.amulet() {
                if let Some(SpellAmuletProc::BleedDeathExplosion {
                    fraction,
                    radius,
                    spell_id,
                    cap,
                }) = item.id.spell_amulet().map(|d| d.proc)
                {
                    self.amulet_runtime
                        .explosions
                        .retain(|t| self.ticks.saturating_sub(*t) < 60);
                    if self.amulet_runtime.explosions.len() < cap as usize {
                        self.amulet_runtime.explosions.push(self.ticks);
                        self.amulet_burst(
                            item.id,
                            dead.position,
                            radius,
                            dead.max_hp * fraction * amulet_rank_scale(item.id, item.rank),
                            spell_id,
                        );
                    }
                }
            }
        }
        if self.amulet_runtime.secondary || self.talent_proc_active() {
            return;
        }
        let Some((item, scale)) = self.amulet_power(AmuletProc::DeathExplosion) else {
            return;
        };
        self.amulet_runtime
            .explosions
            .retain(|t| self.ticks.saturating_sub(*t) < 60);
        if self.amulet_runtime.explosions.len() >= 4 {
            return;
        }
        self.amulet_runtime.explosions.push(self.ticks);
        self.events.push(Event::AmuletBurst {
            item,
            position: dead.position,
            radius: 6.0,
            spell_id: 11113,
        });
        let ids: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| e.position.distance(dead.position) < 6.0)
            .map(|e| e.id)
            .collect();
        for id in ids {
            self.amulet_damage(item, id, dead.max_hp * 0.15 * scale, 11113);
        }
    }

    /// Only ordinary melee contacts call this. Source xmm6 preserves incoming damage
    /// before reduction/absorb (VA145908d3d,145908e16,145909673).
    pub(super) fn amulet_melee_reflect(&mut self, source: EntityId, incoming_damage: f32) {
        let multiplier = self.bonuses().melee_reflect;
        let Some(item) = self
            .equipment
            .amulet()
            .filter(|_| multiplier > 0.0 && incoming_damage > 0.0)
        else {
            return;
        };
        self.amulet_damage(item.id, source, incoming_damage * multiplier, 467);
    }

    fn amulet_damage(&mut self, item: JewelryId, target: EntityId, damage: f32, spell_id: u32) {
        let damage = self.ward_adjusted_damage(target, damage);
        let Some(index) = self.enemies.iter().position(|e| e.id == target) else {
            return;
        };
        let position = self.enemies[index].position;
        self.enemies[index].hp = (self.enemies[index].hp - damage).max(0.0);
        self.damage_done += f64::from(damage);
        self.events.push(Event::AmuletHit {
            item,
            target,
            position,
            damage,
            spell_id,
        });
        self.hp = (self.hp + damage * self.bonuses().lifesteal).min(self.max_hp());
        self.amulet_runtime.secondary = true;
        self.resolve_enemy_death(index);
        self.amulet_runtime.secondary = false;
    }

    /// Source1459644e0 uses secondary context3 for both explosion passes.
    /// Preserve the ordinary spell hit event/critical display while preventing
    /// talent/amulet recursion and re-polymorphing the affected enemies.
    pub(super) fn polymorph_explosion_hit(&mut self, target: EntityId, damage: f32) {
        let Some(index) = self.enemies.iter().position(|e| e.id == target) else {
            return;
        };
        let (damage, critical) = self.roll_damage(damage);
        let damage = self.ward_adjusted_damage(target, damage);
        let position = self.enemies[index].position;
        self.enemies[index].hp = (self.enemies[index].hp - damage).max(0.0);
        self.damage_done += f64::from(damage);
        self.events.push(Event::Hit {
            target,
            position,
            damage,
            critical,
            skill: SkillId::Polymorph,
        });
        self.hp = (self.hp + damage * self.bonuses().lifesteal).min(self.max_hp());
        let previous = self.amulet_runtime.secondary;
        self.amulet_runtime.secondary = true;
        self.resolve_enemy_death(index);
        self.amulet_runtime.secondary = previous;
    }

    pub(super) fn step_amulets(&mut self) {
        let mut due = Vec::new();
        for burn in &mut self.amulet_runtime.burns {
            if self.ticks >= burn.next_tick && burn.ticks > 0 {
                let damage = burn.remaining / burn.ticks as f32;
                burn.remaining -= damage;
                burn.ticks -= 1;
                burn.next_tick += 60;
                due.push((burn.item, burn.spell_id, burn.target, damage));
            }
        }
        self.amulet_runtime
            .burns
            .retain(|b| b.ticks > 0 && self.enemies.iter().any(|e| e.id == b.target));
        for (item, spell_id, target, damage) in due {
            self.amulet_damage(item, target, damage, spell_id);
        }
    }

    /// Effects6/7/8/9/11 are spell-filtered. The source's secondary context3
    /// excludes both talent and amulet recursion; this shares that guard.
    pub(super) fn spell_amulet_after_hit(
        &mut self,
        hit: Hit,
        position: Vec2,
        max_hp: f32,
        killed: bool,
    ) {
        if self.amulet_runtime.secondary || self.talent_proc_active() {
            return;
        }
        let Some(item) = self.equipment.amulet() else {
            return;
        };
        let Some(def) = item.id.spell_amulet().filter(|d| d.skill == hit.skill) else {
            return;
        };
        let scale = amulet_rank_scale(item.id, item.rank);
        for proc in def.procs() {
            self.spell_amulet_proc(proc, item, scale, hit, position, max_hp, killed);
        }
    }
    // Keep the source effect, scaling and hit-event payload explicit at this
    // dispatch boundary so composite records remain auditable independently.
    #[allow(clippy::too_many_arguments)]
    fn spell_amulet_proc(
        &mut self,
        proc: SpellAmuletProc,
        item: EquippedJewelry,
        scale: f32,
        hit: Hit,
        position: Vec2,
        max_hp: f32,
        killed: bool,
    ) {
        match proc {
            SpellAmuletProc::KillReset { interval }
                if killed && self.ticks >= self.amulet_runtime.reset_ready =>
            {
                self.cooldowns[hit.skill.index()] = 0.;
                self.cooldown_written(hit.skill);
                self.amulet_runtime.reset_ready = self.ticks + seconds_to_ticks(interval);
            }
            SpellAmuletProc::Splash { fraction, radius } => {
                let targets: Vec<_> = self
                    .enemies
                    .iter()
                    .filter(|e| e.id != hit.target && e.position.distance(position) < radius)
                    .map(|e| e.id)
                    .collect();
                for id in targets {
                    self.amulet_damage(
                        item.id,
                        id,
                        hit.damage * fraction * scale,
                        hit.skill.definition().spell_id,
                    );
                }
            }
            SpellAmuletProc::FirstHitShield { fraction, cap } => {
                // Trigger1: 14594362a checks hit + first-hit flag (+0x20), not kill.
                let Some(index) = self
                    .amulet_runtime
                    .first_hit_shields
                    .iter()
                    .position(|&(tick, target)| tick == self.ticks && target == hit.target)
                else {
                    return;
                };
                self.amulet_runtime.first_hit_shields.remove(index);
                // Source145944790 skips a grant when current absorb already
                // exceeds this effect's cap; it never truncates another shield.
                let limit = self.max_hp() * cap * scale;
                if self.hero_shield < limit {
                    self.hero_shield =
                        (self.hero_shield + self.max_hp() * fraction * scale).min(limit);
                }
            }
            SpellAmuletProc::Chain { targets, fraction } => {
                let mut nearby: Vec<_> = self
                    .enemies
                    .iter()
                    .filter(|e| e.id != hit.target && e.position.distance(position) < 10.0)
                    .map(|e| (e.position.distance(position), e.id))
                    .collect();
                nearby.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                for (_, target) in nearby.into_iter().take(targets as usize) {
                    self.amulet_damage(
                        item.id,
                        target,
                        hit.damage * fraction * scale,
                        hit.skill.definition().spell_id,
                    );
                }
            }
            SpellAmuletProc::Repeat {
                chance,
                count,
                fraction,
            } => {
                // VA145944f6a..1459450d2: chance scales, count and damage factor do not.
                if self.rng.f32() < chance * scale {
                    for _ in 0..count {
                        self.amulet_damage(
                            item.id,
                            hit.target,
                            hit.damage * fraction,
                            hit.skill.definition().spell_id,
                        );
                    }
                }
            }
            SpellAmuletProc::Stun { chance, seconds } => {
                if self.rng.f32() >= chance * scale {
                    return;
                }
                let Some(enemy) = self.enemies.iter().find(|e| e.id == hit.target) else {
                    return;
                };
                self.talent_stun(hit.target, seconds * if enemy.boss { 0.3 } else { 1.0 });
            }
            SpellAmuletProc::Burn {
                fraction,
                seconds,
                spell_id,
            } => {
                if self.enemies.iter().any(|e| e.id == hit.target) {
                    let ticks = seconds.round().max(1.0) as u32;
                    if let Some(burn) = self
                        .amulet_runtime
                        .burns
                        .iter_mut()
                        .find(|b| b.target == hit.target && b.spell_id == spell_id)
                    {
                        burn.item = item.id;
                        burn.remaining += hit.damage * fraction * scale;
                        burn.ticks = ticks;
                        burn.next_tick = self.ticks + 1;
                    } else {
                        self.amulet_runtime.burns.push(Burn {
                            item: item.id,
                            spell_id,
                            target: hit.target,
                            remaining: hit.damage * fraction * scale,
                            ticks,
                            next_tick: self.ticks + 1,
                        });
                    }
                }
            }
            SpellAmuletProc::DeathExplosion {
                fraction,
                radius,
                spell_id,
                cap,
            } if killed => {
                self.amulet_runtime
                    .explosions
                    .retain(|t| self.ticks.saturating_sub(*t) < 60);
                if self.amulet_runtime.explosions.len() < cap as usize {
                    self.amulet_runtime.explosions.push(self.ticks);
                    self.amulet_burst(
                        item.id,
                        position,
                        radius,
                        max_hp * fraction * scale,
                        spell_id,
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn amulet_shield_created(&mut self, amount: f32) {
        self.amulet_runtime.shield_peak = amount;
        self.amulet_runtime.shield_absorbed = 0.0;
    }

    /// VA145909076..145909141: accumulate absorption, clamp to peak shield,
    /// reset on break, then emit event6. Filter10 means shield-break, not a cap.
    pub(super) fn amulet_shield_absorbed(&mut self, before: f32, absorbed: f32) {
        if absorbed <= 0.0 {
            return;
        }
        self.amulet_runtime.shield_peak = self.amulet_runtime.shield_peak.max(before);
        self.amulet_runtime.shield_absorbed += absorbed;
        if self.hero_shield > 0.0 {
            return;
        }
        let total = self
            .amulet_runtime
            .shield_absorbed
            .min(self.amulet_runtime.shield_peak);
        self.amulet_runtime.shield_absorbed = 0.0;
        self.amulet_runtime.shield_peak = 0.0;
        let Some(item) = self.equipment.amulet() else {
            return;
        };
        let Some(def) = item.id.spell_amulet() else {
            return;
        };
        if let SpellAmuletProc::ShieldBurst {
            fraction,
            radius,
            spell_id,
        } = def.proc
        {
            // VA145944ebb..145944eca also applies the global damage multiplier.
            let global = 1.0 + 0.03 * self.level.saturating_sub(1) as f32 + self.bonuses().damage;
            self.amulet_burst(
                item.id,
                self.position,
                radius,
                total * fraction * amulet_rank_scale(item.id, item.rank) * global,
                spell_id,
            );
        }
    }

    fn amulet_burst(
        &mut self,
        item: JewelryId,
        position: Vec2,
        radius: f32,
        damage: f32,
        spell_id: u32,
    ) {
        self.events.push(Event::AmuletBurst {
            item,
            position,
            radius,
            spell_id,
        });
        let targets: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| e.position.distance(position) < radius)
            .map(|e| e.id)
            .collect();
        for target in targets {
            self.amulet_damage(item, target, damage, spell_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn game(key: &str) -> Simulation {
        let mut s = Simulation::with_config(
            42,
            Config {
                max_enemies: 0,
                bosses: vec![],
                obstacles: vec![],
                ..Config::default()
            },
        );
        s.begin();
        s.waiting_for_movement = false;
        equip(&mut s, key);
        s
    }
    fn equip(s: &mut Simulation, key: &str) {
        let id = JewelryId::from_key(key).unwrap();
        let r = s
            .equipment
            .open_offer(EquipmentSource::Cache, &[(id, 0)])
            .unwrap()
            .revision;
        s.equipment.choose(0, r).unwrap();
    }
    fn enemy(s: &mut Simulation, x: f32, hp: f32) -> EntityId {
        let id = s.add_enemy(Vec2::new(x, 0.0), &elwynn_enemies()[0]);
        let e = s.enemies.last_mut().unwrap();
        e.hp = hp;
        e.max_hp = hp;
        e.speed = 0.0;
        id
    }
    fn hp(s: &Simulation, id: EntityId) -> f32 {
        s.enemies.iter().find(|e| e.id == id).map_or(0.0, |e| e.hp)
    }
    #[test]
    fn hakkar_crit_burn_refresh_preserves_remaining_damage_and_runs_four_seconds() {
        let mut s = game("eye_of_hakkar");
        let target = enemy(&mut s, 1.0, 1000.0);
        s.amulet_after_hit(target, Vec2::new(1.0, 0.0), 100.0, false);
        assert!(s.amulet_runtime.burns.is_empty());
        s.amulet_after_hit(target, Vec2::new(1.0, 0.0), 100.0, true);
        s.ticks = 1;
        s.step_amulets();
        assert_eq!(hp(&s, target), 980.0);
        s.amulet_after_hit(target, Vec2::new(1.0, 0.0), 100.0, true);
        for tick in [2, 62, 122, 182] {
            s.ticks = tick;
            s.step_amulets();
        }
        assert_eq!(hp(&s, target), 840.0);
        assert!(s.amulet_runtime.burns.is_empty());
    }
    #[test]
    fn chain_selects_one_other_nearest_target_within_ten_yards_without_recursion() {
        let mut s = game("enlightenment");
        let primary = enemy(&mut s, 0.0, 1000.0);
        let nearest = enemy(&mut s, 3.0, 1000.0);
        let far = enemy(&mut s, 9.0, 1000.0);
        s.amulet_after_hit(primary, Vec2::ZERO, 100.0, false);
        assert_eq!(hp(&s, primary), 1000.0);
        assert_eq!(hp(&s, nearest), 970.0);
        assert_eq!(hp(&s, far), 1000.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletHit { .. }))
                .count(),
            1
        );
    }
    #[test]
    fn onyxia_requires_crit_and_caps_six_splashes_per_second() {
        let mut s = game("onyxia_tooth");
        let primary = enemy(&mut s, 0.0, 1000.0);
        let nearby = enemy(&mut s, 4.0, 1000.0);
        let outside = enemy(&mut s, 5.0, 1000.0);
        s.amulet_after_hit(primary, Vec2::ZERO, 100.0, false);
        assert_eq!(hp(&s, nearby), 1000.0);
        for _ in 0..10 {
            s.amulet_after_hit(primary, Vec2::ZERO, 100.0, true);
        }
        assert_eq!(hp(&s, nearby), 820.0);
        assert_eq!(hp(&s, outside), 1000.0);
        s.ticks = 60;
        s.amulet_after_hit(primary, Vec2::ZERO, 100.0, true);
        assert_eq!(hp(&s, nearby), 790.0);
    }
    #[test]
    fn fire_lord_uses_dead_max_hp_and_secondary_kills_do_not_explode_again() {
        let mut s = game("fire_lord");
        let dead = enemy(&mut s, 0.0, 100.0);
        let fragile = enemy(&mut s, 2.0, 10.0);
        let durable = enemy(&mut s, 4.0, 100.0);
        s.enemies[0].hp = 0.0;
        s.resolve_enemy_death(0);
        assert_eq!(hp(&s, dead), 0.0);
        assert_eq!(hp(&s, fragile), 0.0);
        assert_eq!(hp(&s, durable), 85.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletBurst { .. }))
                .count(),
            1
        );
    }
    #[test]
    fn fallen_dragon_precedes_soulstone_and_cooldown_survives_neck_replacement() {
        let mut s = game("fallen_dragon");
        equip(&mut s, "soulstone");
        let revivals = s.equipment.revivals();
        s.receive_damage(10000.0, 0);
        assert_eq!(s.hp, s.max_hp() * 0.5);
        assert_eq!(s.equipment.revivals(), revivals);
        equip(&mut s, "mark_of_fordring");
        equip(&mut s, "fallen_dragon");
        s.receive_damage(10000.0, 0);
        assert_eq!(s.equipment.revivals(), revivals - 1);
        s.ticks = 3600;
        s.receive_damage(10000.0, 0);
        assert_eq!(s.hp, s.max_hp() * 0.5);
        s.begin();
        assert_eq!(s.amulet_runtime, AmuletRuntime::default());
    }
    #[test]
    fn steadfast_reflects_raw_melee_even_when_shield_absorbs_it_and_never_ranged() {
        let mut s = game("steadfast_might");
        let attacker = enemy(&mut s, 0.0, 1000.0);
        s.enemies[0].attack_cd = 0.0;
        s.enemies[0].damage = 100.0;
        s.hero_shield = 1000.0;
        s.move_enemies();
        assert_eq!(hp(&s, attacker), 900.0);
        let health = s.hp;
        s.receive_damage(100.0, attacker);
        assert_eq!(hp(&s, attacker), 900.0);
        assert_eq!(s.hp, health);
    }
    #[test]
    fn necklace_extra_target_changes_real_spell_snapshot_and_swap_removes_it() {
        let mut s = game("vek_nilash");
        assert_eq!(s.skill(SkillId::Fireball).target_count, 2);
        equip(&mut s, "mark_of_fordring");
        assert_eq!(s.skill(SkillId::Fireball).target_count, 1);
    }
    fn hit(target: EntityId, skill: SkillId, damage: f32) -> Hit {
        Hit {
            attack_id: None,
            target,
            skill,
            damage,
            critical: false,
        }
    }
    fn close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
    }
    #[test]
    fn splitting_sky_affects_only_its_spell_and_chains_to_two_without_proc_recursion() {
        let mut s = game("legendary:fireball");
        let primary = enemy(&mut s, 0.0, 1000.0);
        let a = enemy(&mut s, 2.0, 1000.0);
        let b = enemy(&mut s, 3.0, 1000.0);
        let c = enemy(&mut s, 4.0, 1000.0);
        s.spell_amulet_after_hit(
            hit(primary, SkillId::Frostbolt, 100.0),
            Vec2::ZERO,
            1000.0,
            false,
        );
        assert_eq!(hp(&s, a), 1000.0);
        s.apply_hit(hit(primary, SkillId::Fireball, 100.0));
        close(hp(&s, primary), 900.0);
        close(hp(&s, a), 970.0);
        close(hp(&s, b), 970.0);
        close(hp(&s, c), 1000.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletHit { .. }))
                .count(),
            2
        );
    }
    #[test]
    fn stormcaller_repeats_same_target_once_without_another_critical_roll() {
        let mut s = game("legendary:arcane_missiles");
        let primary = enemy(&mut s, 0.0, 1000.0);
        let other = enemy(&mut s, 2.0, 1000.0);
        // Select a deterministic source RNG value below the recovered 30% threshold.
        let seed = (1..1000).find(|n| Rng(*n).f32() < 0.3).unwrap();
        s.rng = Rng(seed);
        let mut expected_rng = Rng(seed);
        expected_rng.f32();
        s.spell_amulet_after_hit(
            hit(primary, SkillId::ArcaneMissiles, 100.0),
            Vec2::ZERO,
            1000.0,
            false,
        );
        close(hp(&s, primary), 900.0);
        close(hp(&s, other), 1000.0);
        assert_eq!(s.rng.0, expected_rng.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletHit { .. }))
                .count(),
            1
        );
    }
    #[test]
    fn earthshaker_stun_keeps_boss_duration_reduction_and_does_not_require_crit() {
        let mut s = game("legendary:frost_nova");
        let ordinary = enemy(&mut s, 1.0, 1000.0);
        let boss = enemy(&mut s, 2.0, 1000.0);
        s.enemies.last_mut().unwrap().boss = true;
        for id in [ordinary, boss] {
            s.spell_amulet_after_hit(hit(id, SkillId::FrostNova, 20.0), Vec2::ZERO, 1000.0, false);
        }
        assert!(s.talent_stunned(ordinary) && s.talent_stunned(boss));
        s.ticks = 28;
        assert!(s.talent_stunned(ordinary));
        assert!(!s.talent_stunned(boss));
        s.ticks = 91;
        assert!(!s.talent_stunned(ordinary));
    }
    #[test]
    fn cone_legendary_burns_noncritical_hits_and_remains_attributed_after_neck_swap() {
        let mut s = game("legendary:cone_of_cold");
        let target = enemy(&mut s, 1.0, 1000.0);
        s.spell_amulet_after_hit(
            hit(target, SkillId::ConeOfCold, 100.0),
            Vec2::ZERO,
            1000.0,
            false,
        );
        equip(&mut s, "mark_of_fordring");
        for tick in [1, 61, 121, 181] {
            s.ticks = tick;
            s.step_amulets();
        }
        close(hp(&s, target), 950.0);
        let original = JewelryId::from_key("legendary:cone_of_cold").unwrap();
        assert_eq!(s.events.iter().filter(|e| matches!(e,Event::AmuletHit { item, spell_id:12654, .. } if *item == original)).count(),4);
    }
    #[test]
    fn inferno_requires_matching_spell_kill_and_caps_two_explosions_per_second() {
        let mut s = game("legendary:blizzard");
        let nearby = enemy(&mut s, 1.0, 1000.0);
        let outside = enemy(&mut s, 8.0, 1000.0);
        s.spell_amulet_after_hit(hit(99, SkillId::Fireball, 100.0), Vec2::ZERO, 100.0, true);
        s.spell_amulet_after_hit(hit(99, SkillId::Blizzard, 100.0), Vec2::ZERO, 100.0, false);
        assert_eq!(hp(&s, nearby), 1000.0);
        for _ in 0..5 {
            s.spell_amulet_after_hit(hit(99, SkillId::Blizzard, 100.0), Vec2::ZERO, 100.0, true);
        }
        close(hp(&s, nearby), 940.0);
        close(hp(&s, outside), 1000.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletBurst { .. }))
                .count(),
            2
        );
    }
    #[test]
    fn eternal_talisman_bursts_accumulated_absorb_on_break_not_raw_incoming_damage() {
        let mut s = game("legendary:ice_barrier");
        let nearby = enemy(&mut s, 2.0, 1000.0);
        let outside = enemy(&mut s, 10.0, 1000.0);
        s.hero_shield = 100.0;
        s.amulet_shield_created(100.0);
        s.receive_damage(40.0, nearby);
        close(hp(&s, nearby), 1000.0);
        s.receive_damage(100.0, nearby);
        close(hp(&s, nearby), 950.0);
        close(hp(&s, outside), 1000.0);
        assert_eq!(s.amulet_runtime.shield_absorbed, 0.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::AmuletBurst { spell_id: 122, .. }))
                .count(),
            1
        );
    }
    #[test]
    fn legendary_snapshot_scales_only_matching_spell_and_polymorph_keeps_source_twelve_percent() {
        let mut base = game("mark_of_fordring");
        base.equipment.reset();
        base.skill_levels.fill(1);
        let blizzard = base.skill(SkillId::Blizzard);
        let fireball = base.skill(SkillId::Fireball);
        equip(&mut base, "legendary:blizzard");
        let changed = base.skill(SkillId::Blizzard);
        close(changed.damage, blizzard.damage * 1.5);
        close(changed.radius, blizzard.radius * 1.5);
        close(changed.duration, blizzard.duration * 2.0);
        assert_eq!(base.skill(SkillId::Fireball), fireball);
        equip(&mut base, "legendary:polymorph");
        let target = enemy(&mut base, 1.0, 1000.0);
        for (range, expected) in [(0.06..0.12, true), (0.12..0.18, false)] {
            let seed = (1..10000).find(|n| range.contains(&Rng(*n).f32())).unwrap();
            for key in ["legendary:polymorph", "mark_of_fordring"] {
                equip(&mut base, key);
                base.enemies[0].polymorph_until = 0;
                base.cooldowns[SkillId::Polymorph.index()] = 0.0;
                base.rng = Rng(seed);
                close(base.skill(SkillId::Polymorph).proc_chance, 0.12);
                base.try_polymorph(target);
                assert_eq!(base.enemies[0].polymorph_until > 0, expected);
            }
        }
    }
    #[test]
    fn necklace_and_talent_passives_add_before_owned_spell_multiplier() {
        let mut s = game("legendary:arcane_explosion");
        s.equipment.reset();
        s.skill_levels[SkillId::ArcaneExplosion.index()] = 1;
        let base = s.skill(SkillId::ArcaneExplosion);
        let mut talents = TalentProfile::from_snapshot(TalentProfileSnapshot {
            total_xp: 10000,
            ..Default::default()
        })
        .unwrap();
        for _ in 0..5 {
            talents.learn(0).unwrap();
        }
        talents.learn(2).unwrap();
        s.talents = talents;
        equip(&mut s, "legendary:arcane_explosion");
        let actual = s.skill(SkillId::ArcaneExplosion);
        close(actual.damage, base.damage * (1.0 + 0.25 + 0.35));
        close(actual.radius, base.radius * (1.0 + 0.12 + 0.60));
    }
    #[test]
    fn fated_hour_repeats_explosion_once_same_tick_with_scaled_fraction_and_no_sheep_recursion() {
        for rank in [1, 2] {
            let mut s = game("legendary:polymorph");
            if rank == 2 {
                equip(&mut s, "legendary:polymorph");
            }
            s.skill_levels[SkillId::Polymorph.index()] = 1;
            let a = enemy(&mut s, 0.0, 10000.0);
            let b = enemy(&mut s, 1.0, 10000.0);
            let outside = enemy(&mut s, 100.0, 10000.0);
            s.enemies[1].polymorph_until = 600;
            let seed = (1..10000)
                .find(|seed| {
                    let mut rng = Rng(*seed);
                    (0..4).all(|_| rng.f32() >= 0.05)
                })
                .unwrap();
            s.rng = Rng(seed);
            let mut expected_rng = s.rng;
            for _ in 0..4 {
                expected_rng.f32();
            }
            let damage = s.skill(SkillId::Polymorph).damage.min(10000.0 * 0.15);
            let fraction = if rank == 1 { 0.5 } else { 0.6 };
            let tick = s.ticks;
            s.events.clear();
            s.pop_polymorph(Vec2::ZERO, 10000.0);
            close(hp(&s, a), 10000.0 - damage * (1.0 + fraction));
            close(hp(&s, b), 10000.0 - damage * (1.0 + fraction));
            close(hp(&s, outside), 10000.0);
            assert_eq!(s.ticks, tick);
            assert_eq!(s.rng.0, expected_rng.0);
            assert_eq!(
                s.events
                    .iter()
                    .filter(|e| matches!(e, Event::SpellBurst { .. }))
                    .count(),
                2
            );
            assert_eq!(
                s.events
                    .iter()
                    .filter(|e| matches!(
                        e,
                        Event::Hit {
                            skill: SkillId::Polymorph,
                            ..
                        }
                    ))
                    .count(),
                4
            );
            assert_eq!(s.enemies[1].polymorph_until, 0);
            assert_eq!(s.skill(SkillId::Polymorph).proc_chance, 0.12);
        }
    }
    #[test]
    fn repeated_explosion_rolls_its_own_critical_and_ignores_targets_killed_by_first_pass() {
        let mut s = game("legendary:polymorph");
        s.skill_levels[SkillId::Polymorph.index()] = 1;
        let survivor = enemy(&mut s, 0.0, 10000.0);
        let seed = (1..100000)
            .find(|seed| {
                let mut rng = Rng(*seed);
                rng.f32() >= 0.05 && rng.f32() < 0.05
            })
            .unwrap();
        s.rng = Rng(seed);
        let damage = s.skill(SkillId::Polymorph).damage.min(10000.0 * 0.15);
        s.events.clear();
        s.pop_polymorph(Vec2::ZERO, 10000.0);
        close(hp(&s, survivor), 10000.0 - damage * 2.0);
        let hits: Vec<_> = s
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Hit {
                    target,
                    damage,
                    critical,
                    skill: SkillId::Polymorph,
                    ..
                } if *target == survivor => Some((*damage, *critical)),
                _ => None,
            })
            .collect();
        assert_eq!(hits, vec![(damage, false), (damage, true)]);
        let mut killed = game("legendary:polymorph");
        killed.skill_levels[SkillId::Polymorph.index()] = 1;
        let fragile = enemy(&mut killed, 0.0, 1.0);
        enemy(&mut killed, 1.0, 10000.0);
        killed.events.clear();
        killed.pop_polymorph(Vec2::ZERO, 10000.0);
        assert!(!killed.enemies.iter().any(|e| e.id == fragile));
        assert_eq!(
            killed
                .events
                .iter()
                .filter(|e| matches!(e, Event::Hit { target, .. } if *target == fragile))
                .count(),
            1
        );
        equip(&mut s, "mark_of_fordring");
        s.events.clear();
        s.pop_polymorph(Vec2::ZERO, 10000.0);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::SpellBurst { .. }))
                .count(),
            1
        );
    }
}
