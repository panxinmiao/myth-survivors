//! Source racial execution; the same gate/effect dispatcher serves all eight races.
//! The racial rule records come from `scripts/extract_original_racial.py`.
use super::*;

#[derive(Clone, Debug)]
struct RacialControl {
    target: EntityId,
    window_start: u64,
    until: u64,
    immune_until: u64,
}

#[derive(Clone, Debug)]
pub(super) struct RacialRuntime {
    ready_tick: u64,
    cooldown_revision: u64,
    active_until: u64,
    cast_sequence: u64,
    shield_remaining: f32,
    class_shield_remaining: f32,
    controls: Vec<RacialControl>,
}
impl Default for RacialRuntime {
    fn default() -> Self {
        Self {
            ready_tick: 30,
            cooldown_revision: 0,
            active_until: 0,
            cast_sequence: 0,
            shield_remaining: 0.0,
            class_shield_remaining: 0.0,
            controls: Vec::new(),
        }
    }
}

impl Simulation {
    pub(in crate::simulation) fn racial_debuffs(&self) -> Vec<ClassDebuffSnapshot> {
        let definition = self.config.race_id.racial();
        if self.racial.controls.is_empty() || definition.effect != RacialEffect::AreaControl {
            return Vec::new();
        }
        let live: std::collections::HashSet<_> = self
            .enemies
            .iter()
            .filter(|e| e.hp > 0.)
            .map(|e| e.id)
            .collect();
        self.racial
            .controls
            .iter()
            .filter(|c| c.until > self.ticks && live.contains(&c.target))
            .map(|c| ClassDebuffSnapshot {
                spell_id: definition.spell_id,
                target: c.target,
                remaining: c.until.saturating_sub(self.ticks) as f32 * FIXED_DT,
            })
            .collect()
    }
    /// Menu transaction only. Appearance memory belongs to the client/profile.
    /// Config itself accepts legacy race/class combinations for replay compatibility.
    pub fn select_race(&mut self, race: RaceId) -> Result<(), CommandError> {
        if self.phase != Phase::Menu {
            return Err(CommandError::WrongPhase);
        }
        if !race.allows_class(self.config.class_id) {
            return Err(CommandError::InvalidChoice);
        }
        self.config.race_id = race;
        self.racial = RacialRuntime::default();
        self.hero_shield = 0.0;
        self.classes.absorb_aura = None;
        self.hp = self.max_hp();
        Ok(())
    }

    pub(super) fn racial_bonuses(&self, buff_strength: f32) -> EquipmentBonuses {
        let definition = self.config.race_id.racial();
        let mut stats = self.config.race_id.passive_bonuses();
        if self.ticks < self.racial.active_until {
            let value = definition.amount * (1.0 + buff_strength);
            match definition.effect {
                RacialEffect::DamageBuff => stats.damage += value,
                RacialEffect::HasteBuff => stats.cooldown_haste += value,
                _ => {}
            }
        }
        stats
    }
    pub(super) fn racial_snapshot(&self) -> RacialSnapshot {
        let definition = self.config.race_id.racial();
        let bonuses = self.bonuses();
        let stats = self.racial_bonuses(bonuses.buff_strength);
        RacialSnapshot {
            cooldown_revision: self.racial.cooldown_revision,
            race_id: self.config.race_id,
            definition,
            cooldown: (definition.base_cooldown * 1.4 * bonuses.cooldown_multiplier()).max(0.25),
            cooldown_remaining: self.racial.ready_tick.saturating_sub(self.ticks) as f32 / 60.0,
            duration: definition.base_duration * 1.4,
            active_remaining: self.racial.active_until.saturating_sub(self.ticks) as f32 / 60.0,
            damage_bonus: if definition.effect == RacialEffect::DamageBuff
                && self.ticks < self.racial.active_until
            {
                definition.amount * (1.0 + bonuses.buff_strength)
            } else {
                0.0
            },
            stats,
            cast_sequence: self.racial.cast_sequence,
            shield_remaining: self.racial.shield_remaining,
            immune: self.racial_immune(),
        }
    }
    pub(super) fn expire_racial(&mut self) {
        if self.ticks >= self.racial.active_until && self.racial.shield_remaining > 0.0 {
            self.hero_shield = (self.hero_shield - self.racial.shield_remaining).max(0.0);
            self.racial.shield_remaining = 0.0;
        }
        self.racial.controls.retain(|control| {
            self.ticks < control.immune_until && self.enemies.iter().any(|e| e.id == control.target)
        });
    }
    pub(super) fn racial_immune(&self) -> bool {
        self.config.race_id.racial().effect == RacialEffect::LowHealthImmunity
            && self.ticks < self.racial.active_until
    }
    pub(super) fn racial_absorb(&mut self, absorbed: f32) {
        let own_absorbed = self.racial.shield_remaining.min(absorbed);
        self.racial.shield_remaining -= own_absorbed;
        self.racial.class_shield_remaining =
            (self.racial.class_shield_remaining - (absorbed - own_absorbed)).max(0.0);
        if self.hero_shield <= 0.
            || (self.config.race_id.racial().effect == RacialEffect::AbsorbShield
                && self.racial.class_shield_remaining <= 0.)
        {
            // Observe the existing pool/owner settlement before hurt procs can
            // create an unrelated absorb pool in the same damage call.
            self.classes.absorb_aura = None;
        }
        if self.config.race_id.racial().effect == RacialEffect::AbsorbShield
            && self.racial.shield_remaining == 0.0
        {
            self.racial.active_until = 0;
        }
    }
    pub(super) fn racial_class_shield_active(&self) -> bool {
        self.racial.class_shield_remaining > 0.
    }
    pub(super) fn racial_replace_class_shield(&mut self, amount: f32) -> bool {
        if self.config.race_id.racial().effect != RacialEffect::AbsorbShield {
            return false;
        }
        self.hero_shield =
            (self.hero_shield - self.racial.shield_remaining - self.racial.class_shield_remaining)
                .max(0.0)
                + amount;
        self.racial.shield_remaining = 0.0;
        self.racial.class_shield_remaining = amount;
        true
    }
    pub(super) fn racial_expire_class_shield(&mut self) -> bool {
        if self.config.race_id.racial().effect != RacialEffect::AbsorbShield {
            return false;
        }
        self.hero_shield = (self.hero_shield - self.racial.class_shield_remaining).max(0.0);
        self.racial.class_shield_remaining = 0.0;
        true
    }
    pub(super) fn racial_prevent_death(&mut self) -> bool {
        if self.config.race_id.racial().effect != RacialEffect::LowHealthImmunity
            || self.ticks < self.racial.ready_tick
        {
            return false;
        }
        // Source receive_damage sets HP=1 before trying the ordinary racial cast,
        // restoring the lethal HP if it fails, before class prevention/revival.
        let before = self.hp;
        self.hp = 1.0;
        if self.try_cast_racial() {
            true
        } else {
            self.hp = before;
            false
        }
    }
    pub(super) fn step_racial(&mut self) {
        if self.ticks < self.racial.ready_tick {
            return;
        }
        if !self.try_cast_racial() {
            self.racial.ready_tick = self.ticks + 30;
            self.racial.cooldown_revision = self.racial.cooldown_revision.wrapping_add(1);
        }
    }
    fn try_cast_racial(&mut self) -> bool {
        let definition = self.config.race_id.racial();
        let radius = definition.radius * (1.0 + self.bonuses().area);
        let radius = if radius > 70.0 {
            70.0 + 10.0 * ((radius - 70.0) / 10.0).ln_1p()
        } else {
            radius
        };
        let mut targets = Vec::new();
        match definition.effect {
            RacialEffect::DamageBuff | RacialEffect::HasteBuff => {
                if !self
                    .enemies
                    .iter()
                    .any(|e| e.hp > 0.0 && e.position.distance(self.position) <= 30.0)
                {
                    return false;
                }
            }
            RacialEffect::LowHealthImmunity => {
                if self.hp > self.max_hp() * 0.35 {
                    return false;
                }
            }
            RacialEffect::AbsorbShield => {
                if self.ticks < self.racial.active_until {
                    return false;
                }
            }
            RacialEffect::AreaControl => {
                // The source query's `8` is an empty slice sentinel, not a cap:
                // all alive centers within the radius are collected and sorted.
                targets = self
                    .enemies
                    .iter()
                    .filter(|e| e.hp > 0.0 && e.position.distance(self.position) <= radius)
                    .map(|e| (e.id, e.position.distance(self.position)))
                    .collect();
                targets.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
                if targets.is_empty() {
                    return false;
                }
            }
        }
        self.racial.active_until = self.ticks + seconds_to_ticks(definition.base_duration * 1.4);
        match definition.effect {
            RacialEffect::AbsorbShield => {
                // Source has one named absorb owner: Stoneform replaces the
                // remaining class shield, preserving unrelated proc shields.
                self.classes.absorb_aura = None;
                self.hero_shield = (self.hero_shield
                    - self.racial.shield_remaining
                    - self.racial.class_shield_remaining)
                    .max(0.0);
                self.racial.class_shield_remaining = 0.0;
                self.racial.shield_remaining =
                    self.max_hp() * definition.amount * 1.4 * (1.0 + self.bonuses().buff_strength);
                self.hero_shield += self.racial.shield_remaining;
            }
            RacialEffect::AreaControl => {
                let damage = definition.base_damage
                    * 0.7
                    * (1.0 + 0.03 * self.level.saturating_sub(1) as f32 + self.bonuses().damage);
                for (target, _) in targets {
                    let (damage, critical) = self.roll_damage(damage);
                    self.apply_racial_hit(target, definition.spell_id, damage, critical);
                    self.apply_racial_control(target, definition.amount);
                }
            }
            _ => {}
        }
        // Source recomputes active stats BEFORE assigning the new cooldown:
        // Berserking reduces its own next cooldown, but not pending spell timers.
        let snapshot = self.racial_snapshot();
        self.racial.ready_tick = self.ticks + seconds_to_ticks(snapshot.cooldown);
        self.racial.cooldown_revision = self.racial.cooldown_revision.wrapping_add(1);
        self.racial.cast_sequence = self.racial.cast_sequence.wrapping_add(1);
        self.events.push(Event::RacialActivated {
            spell_id: definition.spell_id,
            position: self.position,
            duration: snapshot.duration,
            damage_bonus: snapshot.damage_bonus,
        });
        true
    }
    fn apply_racial_control(&mut self, target: EntityId, seconds: f32) {
        let Some(enemy) = self.enemies.iter().find(|e| e.id == target && e.hp > 0.0) else {
            return;
        };
        let seconds = seconds * if enemy.boss { 0.25 } else { 1.0 };
        let control =
            if let Some(index) = self.racial.controls.iter().position(|c| c.target == target) {
                &mut self.racial.controls[index]
            } else {
                self.racial.controls.push(RacialControl {
                    target,
                    window_start: self.ticks,
                    until: self.ticks,
                    immune_until: self.ticks,
                });
                self.racial.controls.last_mut().unwrap()
            };
        if self.ticks >= control.until {
            if self.ticks < control.immune_until {
                return;
            }
            control.window_start = self.ticks;
        }
        control.until = control
            .until
            .max((self.ticks + seconds_to_ticks(seconds)).min(control.window_start + 180));
        control.immune_until = control.until + 120;
    }
    pub(super) fn racial_control_remaining(&self, target: EntityId) -> f32 {
        self.racial
            .controls
            .iter()
            .find(|c| c.target == target)
            .map_or(0.0, |c| c.until.saturating_sub(self.ticks) as f32 / 60.0)
    }
    pub(super) fn hash_racial(&self, h: &mut Fingerprint) {
        h.u64(self.racial.ready_tick);
        h.u64(self.racial.active_until);
        h.u64(self.racial.cast_sequence);
        // Preserve the published Human replay format. Nonhuman identity and new
        // state extend it, so distinct races cannot share a replay fingerprint.
        if self.config.race_id != RaceId::Human {
            h.u64(u64::from(self.config.race_id.raw()));
            h.f32(self.racial.shield_remaining);
            h.f32(self.racial.class_shield_remaining);
            h.u64(self.racial.controls.len() as u64);
            for control in &self.racial.controls {
                h.u64(control.target);
                h.u64(control.window_start);
                h.u64(control.until);
                h.u64(control.immune_until);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cooldown_write_revisions_include_racial_retry_but_not_clock_progress() {
        let mut sim = fixture();
        sim.config.race_id = RaceId::NightElf;
        sim.ticks = 30;
        sim.step_racial(); // full health refuses Shadowmeld, then writes the retry
        assert_eq!(sim.racial_snapshot().cooldown_revision, 1);
        sim.ticks += 1;
        assert_eq!(sim.racial_snapshot().cooldown_revision, 1);
    }
    fn fixture() -> Simulation {
        let mut sim = Simulation::with_config(
            93,
            Config {
                max_enemies: 0,
                bosses: vec![],
                enemy_types: vec![EnemyArchetype::default()],
                obstacles: vec![],
                ..Config::default()
            },
        );
        sim.command(Command::Start).unwrap();
        sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
        sim
    }
    fn start_clock(sim: &mut Simulation) {
        sim.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        sim.command(Command::Move(Vec2::ZERO)).unwrap();
    }
    fn target(sim: &mut Simulation, distance: f32) -> EntityId {
        sim.add_enemy(
            Vec2::new(distance, 0.0),
            &EnemyArchetype {
                hp: 100000.0,
                speed: 0.0,
                damage: 0.0,
                ..EnemyArchetype::default()
            },
        )
    }
    fn advance(sim: &mut Simulation, ticks: usize) {
        for _ in 0..ticks {
            sim.step(FIXED_DT);
        }
    }
    fn equip(sim: &mut Simulation, key: &str) {
        let id = JewelryId::from_key(key).unwrap();
        let revision = sim
            .equipment
            .open_offer(EquipmentSource::Cache, &[(id, 0)])
            .unwrap()
            .revision;
        sim.equipment.choose(0, revision).unwrap();
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0001, "{a} != {b}");
    }

    #[test]
    fn perception_requires_movement_and_nearby_enemy_then_retries_and_casts() {
        let mut sim = fixture();
        let id = target(&mut sim, 30.1);
        advance(&mut sim, 120);
        assert_eq!(sim.ticks, 0);
        assert_eq!(sim.racial_snapshot().cooldown_remaining, 0.5);
        start_clock(&mut sim);
        advance(&mut sim, 29);
        assert_eq!(sim.racial_snapshot().cast_sequence, 0);
        advance(&mut sim, 1);
        assert_eq!(sim.racial_snapshot().cast_sequence, 0);
        assert_eq!(sim.racial_snapshot().cooldown_remaining, 0.5);
        sim.enemies
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap()
            .position = Vec2::new(30.0, 0.0);
        advance(&mut sim, 30);
        let racial = sim.racial_snapshot();
        assert_eq!(racial.cast_sequence, 1);
        assert_eq!(racial.cooldown_remaining, 42.0);
        assert_eq!(racial.active_remaining, 14.0);
        near(racial.damage_bonus, 0.15);
        assert_eq!(
            sim.events
                .iter()
                .filter(|e| matches!(
                    e,
                    Event::RacialActivated {
                        spell_id: 20600,
                        ..
                    }
                ))
                .count(),
            1
        );
    }

    #[test]
    fn perception_pauses_expires_repeats_and_restart_clears_run_state() {
        let mut sim = fixture();
        target(&mut sim, 10.0);
        start_clock(&mut sim);
        advance(&mut sim, 30);
        sim.command(Command::TogglePause).unwrap();
        let paused = sim.racial_snapshot();
        advance(&mut sim, 120);
        assert_eq!(sim.racial_snapshot(), paused);
        sim.command(Command::TogglePause).unwrap();
        sim.phase = Phase::LevelUp;
        advance(&mut sim, 120);
        assert_eq!(sim.racial_snapshot(), paused);
        sim.phase = Phase::Playing;
        advance(&mut sim, 840);
        assert_eq!(sim.racial_snapshot().active_remaining, 0.0);
        assert_eq!(sim.racial_snapshot().damage_bonus, 0.0);
        assert_eq!(sim.racial_snapshot().cooldown_remaining, 28.0);
        // The second activation is determined by authority deadline, not UI modulo.
        sim.ticks = sim.racial.ready_tick - 1;
        sim.step(FIXED_DT);
        assert_eq!(sim.racial_snapshot().cast_sequence, 2);
        near(sim.racial_snapshot().damage_bonus, 0.15);
        sim.command(Command::Restart).unwrap();
        let fresh = sim.racial_snapshot();
        assert_eq!(fresh.cast_sequence, 0);
        assert_eq!(fresh.active_remaining, 0.0);
        assert_eq!(fresh.cooldown_remaining, 0.5);
    }

    #[test]
    fn perception_adds_damage_once_and_obeys_buff_strength_and_global_haste() {
        let mut sim = fixture();
        let id = target(&mut sim, 10.0);
        equip(&mut sim, "spell_power");
        equip(&mut sim, "war_horn");
        equip(&mut sim, "quick_strike");
        let baseline = sim.skill_at(SkillId::Fireball, 1).damage;
        let existing = sim.bonuses();
        start_clock(&mut sim);
        advance(&mut sim, 30);
        let expected_bonus = 0.15 * (1.0 + existing.buff_strength);
        near(sim.bonuses().damage, existing.damage + expected_bonus);
        let expected =
            baseline * (1.0 + existing.damage + expected_bonus) / (1.0 + existing.damage);
        near(sim.skill_at(SkillId::Fireball, 1).damage, expected);
        near(
            sim.racial_snapshot().cooldown,
            42.0 * existing.cooldown_multiplier(),
        );
        sim.skill_levels[SkillId::Fireball.index()] = 1;
        sim.cast_once(SkillId::Fireball, &mut vec![]);
        let projectile = sim.projectiles.last().unwrap();
        assert_eq!(projectile.target, id);
        near(
            projectile.damage,
            expected
                * if projectile.critical {
                    2.0 + existing.crit_damage
                } else {
                    1.0
                },
        );
        sim.step_racial();
        assert_eq!(sim.racial_snapshot().cast_sequence, 1);
        near(sim.bonuses().damage, existing.damage + expected_bonus);
    }

    #[test]
    fn human_passives_add_with_equipment_instead_of_multiplying_twice() {
        let mut sim = fixture();
        assert_eq!(sim.config.xp_rate, 1.0);
        near(sim.bonuses().experience, 0.1);
        near(sim.bonuses().gold, 0.2);
        equip(&mut sim, "insignia");
        equip(&mut sim, "eldre_thalas");
        let equipment = sim.equipment.bonuses();
        near(sim.bonuses().experience, 0.1 + equipment.experience);
        near(sim.bonuses().gold, 0.2 + equipment.gold);
        sim.level = 50; // Keep the fixture's one gem below the next level threshold.
        sim.gems.push(Gem {
            id: 800,
            position: sim.position,
            xp: 100.0,
            pulled: true,
            spawned_tick: 0,
            arrival_tick: Some(0),
        });
        sim.collect_gems();
        assert_eq!(sim.xp, (100.0 * (1.1 + equipment.experience)).round());
        // A one-kill guardian grants base30 gold through the same ordinary pickup path.
        sim.guardian_equipment_reward(sim.position, 1);
        sim.step_equipment_pickups();
        assert_eq!(
            sim.loot.gold_earned,
            (30.0 * (1.2 + equipment.gold)).round() as u32
        );
    }
    fn race_fixture(race: RaceId) -> Simulation {
        let mut sim = fixture();
        sim.config.race_id = race;
        sim.hp = sim.max_hp();
        sim
    }
    #[test]
    fn racial_all_passives_and_catalog_linkage() {
        let expected = [
            (
                RaceId::Human,
                20600,
                0.,
                0.,
                0.,
                0.,
                0.,
                0.,
                0.,
                1.,
                0.1,
                0.2,
                0.,
                0.,
            ),
            (
                RaceId::Orc,
                23234,
                0.1,
                0.,
                0.,
                0.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                0.,
            ),
            (
                RaceId::Dwarf,
                20594,
                0.,
                0.06,
                0.,
                0.,
                0.,
                0.,
                0.,
                1.3,
                0.,
                0.,
                0.,
                0.,
            ),
            (
                RaceId::NightElf,
                20580,
                0.,
                0.,
                0.,
                0.08,
                0.,
                0.05,
                0.,
                1.,
                0.,
                0.,
                0.,
                0.,
            ),
            (
                RaceId::Undead,
                7744,
                0.,
                0.,
                0.,
                0.,
                0.,
                0.04,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
            ),
            (
                RaceId::Tauren,
                20549,
                0.15,
                0.,
                0.,
                0.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                0.,
            ),
            (
                RaceId::Gnome,
                20589,
                0.,
                0.,
                0.08,
                0.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.2,
                0.,
            ),
            (
                RaceId::Troll,
                26635,
                0.,
                0.,
                0.,
                0.,
                0.03,
                0.,
                1.5,
                1.,
                0.,
                0.,
                0.,
                0.,
            ),
        ];
        for (
            race,
            spell,
            hp,
            damage,
            haste,
            speed,
            crit,
            reduction,
            regen,
            pickup,
            xp,
            gold,
            luck,
            kill,
        ) in expected
        {
            let s = race.passive_bonuses();
            assert_eq!(race.racial().spell_id, spell);
            for (a, b) in [
                (s.max_health, hp),
                (s.damage, damage),
                (s.cooldown_haste, haste),
                (s.movement_speed, speed),
                (s.crit_chance, crit),
                (s.damage_reduction, reduction),
                (s.regeneration, regen),
                (s.pickup_multiplier, pickup),
                (s.experience, xp),
                (s.gold, gold),
                (s.luck, luck),
                (s.heal_on_kill, kill),
            ] {
                near(a, b);
            }
            let sim = race_fixture(race);
            near(sim.max_hp(), sim.config.hero_hp * (1. + hp));
            assert_eq!(sim.snapshot().race_id, race);
        }
    }
    #[test]
    fn racial_menu_selection_validates_without_rng_or_persistent_mutation() {
        let mut sim = Simulation::new(7);
        let rng = sim.rng.0;
        let gear = sim.gear.snapshot();
        let talents = sim.talents.snapshot();
        assert_eq!(
            sim.select_race(RaceId::Tauren),
            Err(CommandError::InvalidChoice)
        );
        sim.select_race(RaceId::Gnome).unwrap();
        assert_eq!(sim.config.race_id, RaceId::Gnome);
        near(sim.hp, sim.max_hp());
        assert_eq!(sim.rng.0, rng);
        assert_eq!(sim.gear.snapshot(), gear);
        assert_eq!(sim.talents.snapshot(), talents);
        sim.command(Command::Start).unwrap();
        assert_eq!(
            sim.select_race(RaceId::Human),
            Err(CommandError::WrongPhase)
        );
    }
    #[test]
    fn racial_damage_and_haste_buffs_share_gate_and_own_cooldown_order() {
        for race in [RaceId::Orc, RaceId::Troll] {
            let mut sim = race_fixture(race);
            start_clock(&mut sim);
            advance(&mut sim, 30);
            assert_eq!(sim.racial.cast_sequence, 0);
            target(&mut sim, 5.);
            sim.cooldowns[SkillId::Fireball.index()] = 27.;
            advance(&mut sim, 30);
            assert_eq!(sim.racial.cast_sequence, 1);
            near(sim.cooldowns[SkillId::Fireball.index()], 27.); // no owned spell; pending timer not rescaled
            if race == RaceId::Orc {
                near(sim.racial_snapshot().damage_bonus, 0.35);
                near(sim.racial_snapshot().cooldown_remaining, 56.);
                near(sim.racial_snapshot().active_remaining, 16.8);
            } else {
                near(sim.bonuses().cooldown_haste, 0.3);
                near(sim.racial_snapshot().cooldown, 49. / 1.3);
                near(sim.racial_snapshot().active_remaining, 14.);
            }
        }
    }
    #[test]
    fn racial_stoneform_has_no_enemy_gate_consumes_own_shield_first_and_expires_only_its_remainder()
    {
        let mut sim = race_fixture(RaceId::Dwarf);
        start_clock(&mut sim);
        sim.hero_shield = 20.;
        advance(&mut sim, 30);
        let own = sim.max_hp() * 0.42;
        near(sim.hero_shield, own + 20.);
        near(sim.racial.shield_remaining, own);
        sim.receive_damage(10., 0);
        near(sim.racial.shield_remaining, own - 10.);
        let until = sim.racial.active_until;
        sim.ticks = until;
        sim.expire_racial();
        near(sim.hero_shield, 20.);
        near(sim.racial.shield_remaining, 0.);
        sim.ticks = sim.racial.ready_tick;
        sim.step_racial();
        near(sim.hero_shield, own + 20.);
        sim.receive_damage(own + 5., 0);
        near(sim.hero_shield, 15.);
        assert_eq!(sim.racial.active_until, 0);
    }
    #[test]
    fn racial_immunity_low_health_and_lethal_safety_precede_shields_and_revivals() {
        for race in [RaceId::NightElf, RaceId::Undead] {
            let mut sim = race_fixture(race);
            sim.ticks = 30;
            sim.hp = sim.max_hp() * 0.351;
            sim.step_racial();
            assert_eq!(sim.racial.cast_sequence, 0);
            sim.ticks = 60;
            sim.hp = sim.max_hp() * 0.35;
            sim.step_racial();
            assert!(sim.racial_immune());
            let hp = sim.hp;
            sim.hero_shield = 17.;
            sim.events.clear();
            sim.receive_damage(9999., 0);
            near(sim.hp, hp);
            near(sim.hero_shield, 17.);
            assert!(sim.events.is_empty());
            sim.ticks = sim.racial.ready_tick;
            sim.hp = sim.max_hp();
            equip(&mut sim, "soulstone");
            let revivals = sim.equipment.bonuses();
            sim.receive_damage(9999., 0);
            near(sim.hp, 1.);
            assert!(sim.racial_immune());
            assert_eq!(sim.equipment.bonuses(), revivals);
            assert!(!sim
                .events
                .iter()
                .any(|e| matches!(e, Event::RevivalPulse { .. })));
            sim.ticks = sim.racial.active_until;
            sim.receive_damage(9999., 0);
            assert!(sim
                .events
                .iter()
                .any(|e| matches!(e, Event::RevivalPulse { .. })));
        }
    }
    #[test]
    fn racial_area_damage_hits_all_centers_once_then_applies_source_control() {
        for race in [RaceId::Tauren, RaceId::Gnome] {
            let mut sim = race_fixture(race);
            let targets: Vec<_> = (0..10)
                .map(|i| target(&mut sim, 1. + i as f32 * 0.1))
                .collect();
            let edge = target(&mut sim, 8.);
            let outside = target(&mut sim, 8.01);
            let boss = target(&mut sim, 3.);
            sim.enemies.iter_mut().find(|e| e.id == boss).unwrap().boss = true;
            sim.ticks = 30;
            sim.step_racial();
            assert_eq!(sim.racial.cast_sequence, 1);
            let hits: Vec<_> = sim
                .events
                .iter()
                .filter_map(|e| {
                    if let Event::RacialHit {
                        target,
                        damage,
                        critical,
                        ..
                    } = e
                    {
                        Some((*target, *damage, *critical))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(hits.len(), 12);
            assert!(!hits.iter().any(|h| h.0 == outside));
            assert!(hits.iter().any(|h| h.0 == edge));
            for (_, damage, crit) in hits {
                near(
                    damage,
                    race.racial().base_damage * 0.7 * if crit { 2. } else { 1. },
                );
            }
            for id in targets {
                near(sim.racial_control_remaining(id), 2.);
            }
            near(sim.racial_control_remaining(boss), 0.5);
        }
    }
    #[test]
    fn racial_control_cannot_chain_forever_and_blocks_attacks_while_active() {
        let mut sim = race_fixture(RaceId::Tauren);
        let id = target(&mut sim, 0.5);
        sim.enemies[0].damage = 50.;
        sim.ticks = 30;
        sim.apply_racial_control(id, 2.);
        let aura = sim
            .snapshot()
            .class_debuffs
            .into_iter()
            .find(|a| a.target == id)
            .unwrap();
        assert_eq!(aura.spell_id, RaceId::Tauren.racial().spell_id);
        near(aura.remaining, sim.racial_control_remaining(id));
        let hp = sim.hp;
        sim.move_enemies();
        near(sim.hp, hp);
        sim.ticks = 120;
        sim.apply_racial_control(id, 2.);
        assert_eq!(sim.racial.controls[0].until, 210); // 3s from first contact
        sim.ticks = 209;
        sim.apply_racial_control(id, 2.);
        assert_eq!(sim.racial.controls[0].until, 210);
        sim.ticks = 210;
        sim.apply_racial_control(id, 2.);
        near(sim.racial_control_remaining(id), 0.);
        sim.ticks = 330;
        sim.expire_racial();
        sim.apply_racial_control(id, 2.);
        near(sim.racial_control_remaining(id), 2.);
    }
    #[test]
    fn racial_restart_and_pause_keep_authoritative_timers() {
        for race in RaceId::ALL {
            let mut sim = race_fixture(race);
            target(&mut sim, 2.);
            sim.hp = sim.max_hp() * 0.2;
            start_clock(&mut sim);
            advance(&mut sim, 30);
            assert_eq!(sim.racial.cast_sequence, 1, "{race:?}");
            sim.command(Command::TogglePause).unwrap();
            let paused = sim.racial_snapshot();
            advance(&mut sim, 120);
            assert_eq!(sim.racial_snapshot(), paused);
            sim.command(Command::Restart).unwrap();
            assert_eq!(sim.racial.cast_sequence, 0);
            assert_eq!(sim.racial.shield_remaining, 0.);
            assert!(sim.racial.controls.is_empty());
            near(sim.hp, sim.max_hp());
        }
    }

    #[test]
    fn racial_stoneform_replaces_class_shield_without_old_expiry_erasing_new_shield() {
        let mut sim = Simulation::with_config(
            10,
            Config {
                class_id: ClassId::Priest,
                race_id: RaceId::Dwarf,
                max_enemies: 0,
                bosses: vec![],
                ..Config::default()
            },
        );
        sim.command(Command::Start).unwrap();
        let mut hits = vec![];
        sim.skill_levels[SkillId::PowerWordShield.index()] = 1;
        assert!(sim.cast_once(SkillId::PowerWordShield, &mut hits));
        let class_shield = sim.hero_shield;
        sim.hero_shield += 20.; // unrelated absorb pool
        sim.receive_damage(10., 0);
        near(sim.racial.class_shield_remaining, class_shield - 10.);
        sim.ticks = 30;
        sim.step_racial();
        let own = sim.racial.shield_remaining;
        near(sim.hero_shield, own + 20.);
        assert!(sim.racial_expire_class_shield());
        near(sim.hero_shield, own + 20.);
        sim.ticks = sim.racial.active_until;
        sim.expire_racial();
        near(sim.hero_shield, 20.);
    }
    #[test]
    fn racial_guardians_keep_full_control_duration_but_bosses_get_one_quarter() {
        let mut sim = Simulation::with_config(
            11,
            Config {
                race_id: RaceId::Tauren,
                obstacles: vec![],
                bosses: vec![],
                ..Config::default()
            },
        );
        sim.phase = Phase::Playing;
        sim.waiting_for_movement = false;
        sim.ticks = seconds_to_ticks(20.);
        sim.tick_guardians();
        let id = sim
            .guardian_snapshot()
            .lairs
            .iter()
            .find_map(|l| l.entity_id)
            .unwrap();
        assert!(!sim.enemies.iter().find(|e| e.id == id).unwrap().boss);
        sim.apply_racial_control(id, 2.);
        near(sim.racial_control_remaining(id), 2.);
    }
    #[test]
    fn racial_class_shield_replaces_stoneform_without_phantom_expiry_subtraction() {
        let mut sim = Simulation::with_config(
            10,
            Config {
                class_id: ClassId::Priest,
                race_id: RaceId::Dwarf,
                max_enemies: 0,
                bosses: vec![],
                ..Config::default()
            },
        );
        sim.command(Command::Start).unwrap();
        sim.skill_levels[SkillId::PowerWordShield.index()] = 1;
        sim.ticks = 30;
        sim.step_racial();
        sim.hero_shield += 20.;
        let mut hits = vec![];
        assert!(sim.cast_once(SkillId::PowerWordShield, &mut hits));
        let class_shield = sim.racial.class_shield_remaining;
        assert!(class_shield > 0.);
        assert!(!sim.cast_once(SkillId::PowerWordShield, &mut hits));
        near(sim.hero_shield, class_shield + 20.);
        near(sim.racial.shield_remaining, 0.);
        sim.ticks = sim.racial.active_until;
        sim.expire_racial();
        near(sim.hero_shield, class_shield + 20.);
        sim.receive_damage(10., 0);
        near(sim.racial.class_shield_remaining, class_shield - 10.);
        sim.racial_expire_class_shield();
        near(sim.hero_shield, 20.);
    }
    #[test]
    fn racial_identity_survives_config_clone_restart_and_return_to_menu() {
        for race in RaceId::ALL {
            let config = Config {
                class_id: ClassId::Warrior,
                race_id: race,
                max_enemies: 0,
                bosses: vec![],
                ..Config::default()
            };
            let cloned = config.clone();
            assert_eq!(cloned, config);
            let mut sim = Simulation::with_config(123, cloned);
            assert_eq!(sim.snapshot().race_id, race);
            sim.command(Command::Start).unwrap();
            target(&mut sim, 1.);
            sim.hp = sim.max_hp() * 0.2;
            sim.ticks = 30;
            sim.step_racial();
            assert_eq!(sim.racial.cast_sequence, 1);
            sim.command(Command::Restart).unwrap();
            assert_eq!(sim.config().race_id, race);
            assert_eq!(sim.snapshot().racial.race_id, race);
            assert_eq!(sim.racial.ready_tick, 30);
            assert_eq!(sim.racial.active_until, 0);
            assert_eq!(sim.racial.class_shield_remaining, 0.);
            near(sim.hp, sim.max_hp());
            sim.command(Command::ReturnToMenu).unwrap();
            assert_eq!(sim.config().race_id, race);
            sim.select_race(RaceId::Tauren).unwrap();
            let restored = Simulation::with_config(123, sim.config().clone());
            assert_eq!(restored.snapshot().race_id, RaceId::Tauren);
            near(restored.hp, restored.max_hp());
        }
    }
    #[test]
    fn racial_nonhuman_fingerprint_covers_identity_timers_shield_and_control() {
        let mut hashes = std::collections::BTreeSet::new();
        for race in RaceId::ALL {
            let sim = Simulation::with_config(
                123,
                Config {
                    race_id: race,
                    class_id: ClassId::Warrior,
                    ..Config::default()
                },
            );
            assert!(hashes.insert(sim.state_hash()), "{race:?}");
        }
        let mut sim = race_fixture(RaceId::Dwarf);
        let base = sim.state_hash();
        sim.racial.shield_remaining = 1.;
        assert_ne!(sim.state_hash(), base);
        sim.racial.shield_remaining = 0.;
        sim.racial.class_shield_remaining = 1.;
        assert_ne!(sim.state_hash(), base);
        sim.racial.class_shield_remaining = 0.;
        sim.racial.active_until = 10;
        assert_ne!(sim.state_hash(), base);
        sim.racial.active_until = 0;
        assert_eq!(sim.state_hash(), base);
        sim.racial.controls.push(RacialControl {
            target: 42,
            window_start: 1,
            until: 120,
            immune_until: 240,
        });
        let controlled = sim.state_hash();
        assert_ne!(controlled, base);
        sim.racial.controls[0].window_start += 1;
        assert_ne!(sim.state_hash(), controlled);
        sim.racial.controls[0].window_start -= 1;
        sim.racial.controls[0].immune_until += 1;
        assert_ne!(sim.state_hash(), controlled);
    }
    #[test]
    fn racial_lethal_hit_settles_normal_guardian_and_boss_loot_only_once() {
        for kind in 0..3 {
            let mut sim = Simulation::with_config(
                77,
                Config {
                    race_id: RaceId::Tauren,
                    class_id: ClassId::Warrior,
                    max_enemies: if kind == 1 { 120 } else { 0 },
                    obstacles: vec![],
                    ..Config::default()
                },
            );
            sim.command(Command::Start).unwrap();
            let id = match kind {
                0 => target(&mut sim, 2.),
                1 => {
                    sim.ticks = seconds_to_ticks(20.);
                    sim.tick_guardians();
                    sim.guardian_snapshot()
                        .lairs
                        .iter()
                        .find_map(|l| l.entity_id)
                        .unwrap()
                }
                _ => {
                    sim.ticks = seconds_to_ticks(180.);
                    sim.spawn_enemies();
                    sim.bosses.iter().find_map(|b| b.entity_id).unwrap()
                }
            };
            sim.events.clear();
            sim.apply_racial_hit(id, 20549, 1_000_000., false);
            assert_eq!(sim.kills, 1);
            assert_eq!(
                sim.events
                    .iter()
                    .filter(|e| matches!(e, Event::EnemyDied { id: dead, .. } if *dead == id))
                    .count(),
                1
            );
            if kind == 1 {
                assert_eq!(sim.guardians.kills, 1);
                assert_eq!(sim.loot.snapshot().pending_rewards, 1);
                assert!(sim.gems.is_empty());
            } else if kind == 2 {
                assert_eq!(sim.bosses.iter().filter(|b| b.defeated).count(), 1);
                assert!(sim
                    .loot
                    .snapshot()
                    .pickups
                    .iter()
                    .any(|p| p.kind == LootKind::Gold));
            }
            let settled = sim.state_hash();
            let loot = sim.loot.snapshot();
            let events = sim.events.len();
            sim.apply_racial_hit(id, 20549, 1_000_000., false);
            assert_eq!(sim.state_hash(), settled);
            assert_eq!(sim.loot.snapshot(), loot);
            assert_eq!(sim.events.len(), events);
        }
    }
}
