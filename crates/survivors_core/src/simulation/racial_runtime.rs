//! Human Perception is an automatically triggered source skill, not a UI timer.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct RacialRuntime {
    ready_tick: u64,
    active_until: u64,
    cast_sequence: u64,
}
impl Default for RacialRuntime {
    fn default() -> Self {
        Self {
            ready_tick: 30,
            active_until: 0,
            cast_sequence: 0,
        }
    }
}

impl Simulation {
    pub(super) fn racial_bonuses(&self, buff_strength: f32) -> EquipmentBonuses {
        EquipmentBonuses {
            experience: 0.1,
            gold: 0.2,
            // Source stat-tag8 is additive to the global damage accumulator.
            damage: if self.ticks < self.racial.active_until {
                0.15 * (1.0 + buff_strength)
            } else {
                0.0
            },
            ..Default::default()
        }
    }
    pub(super) fn racial_snapshot(&self) -> RacialSnapshot {
        let bonuses = self.bonuses();
        let stats = self.racial_bonuses(bonuses.buff_strength);
        RacialSnapshot {
            definition: HUMAN_PERCEPTION,
            cooldown: (HUMAN_PERCEPTION.base_cooldown * 1.4 * bonuses.cooldown_multiplier())
                .max(0.25),
            cooldown_remaining: self.racial.ready_tick.saturating_sub(self.ticks) as f32 / 60.0,
            duration: HUMAN_PERCEPTION.base_duration * 1.4,
            active_remaining: self.racial.active_until.saturating_sub(self.ticks) as f32 / 60.0,
            damage_bonus: stats.damage,
            stats,
            cast_sequence: self.racial.cast_sequence,
        }
    }
    pub(super) fn step_racial(&mut self) {
        if self.ticks < self.racial.ready_tick {
            return;
        }
        // The original self-buff dispatcher queries up to eight enemies in
        // thirty yards and fails when empty. Only existence matters here.
        if !self
            .enemies
            .iter()
            .any(|e| e.hp > 0.0 && e.position.distance(self.position) <= 30.0)
        {
            self.racial.ready_tick = self.ticks + 30;
            return;
        }
        let racial = self.racial_snapshot();
        self.racial.ready_tick = self.ticks + seconds_to_ticks(racial.cooldown);
        self.racial.active_until = self.ticks + seconds_to_ticks(racial.duration);
        self.racial.cast_sequence = self.racial.cast_sequence.wrapping_add(1);
        self.events.push(Event::RacialActivated {
            spell_id: HUMAN_PERCEPTION.spell_id,
            position: self.position,
            duration: racial.duration,
            damage_bonus: self.racial_bonuses(self.bonuses().buff_strength).damage,
        });
    }
    pub(super) fn hash_racial(&self, h: &mut Fingerprint) {
        h.u64(self.racial.ready_tick);
        h.u64(self.racial.active_until);
        h.u64(self.racial.cast_sequence);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
