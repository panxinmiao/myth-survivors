use super::*;

#[derive(Clone, Debug)]
pub(super) struct RuneRuntime {
    next_spawn_tick: u64,
    pickups: Vec<RunePickupSnapshot>,
    // Restoration is instantaneous. Speed and Berserking may coexist.
    active_until: [u64; 2],
}

impl Default for RuneRuntime {
    fn default() -> Self {
        Self {
            next_spawn_tick: seconds_to_ticks(RUNE_FIRST_SPAWN_SECONDS),
            pickups: Vec::new(),
            active_until: [0; 2],
        }
    }
}

impl Simulation {
    pub(super) fn rune_bonuses(&self) -> EquipmentBonuses {
        EquipmentBonuses {
            movement_speed: if self.ticks < self.runes.active_until[RuneKind::Speed as usize] {
                RuneKind::Speed.definition().magnitude
            } else {
                0.0
            },
            damage: if self.ticks < self.runes.active_until[RuneKind::Berserking as usize] {
                RuneKind::Berserking.definition().magnitude
            } else {
                0.0
            },
            ..Default::default()
        }
    }

    pub(super) fn rune_snapshot(&self) -> RuneSnapshot {
        RuneSnapshot {
            pickups: self.runes.pickups.clone(),
            buffs: [RuneKind::Speed, RuneKind::Berserking]
                .into_iter()
                .filter_map(|kind| {
                    let remaining = self.runes.active_until[kind as usize]
                        .saturating_sub(self.ticks) as f32
                        / 60.0;
                    (remaining > 0.0).then_some(RuneBuffSnapshot {
                        kind,
                        duration: kind.definition().duration,
                        remaining,
                    })
                })
                .collect(),
            next_spawn_remaining: self.runes.next_spawn_tick.saturating_sub(self.ticks) as f32
                / 60.0,
        }
    }

    fn random_rune_position(&mut self) -> Option<Vec2> {
        // The source uses its navigation/terrain helper with 15..40 yard bounds.
        // Myth adapts placement to imported collision/ground, with bounded retries.
        for _ in 0..12 {
            let angle = self.rng.f32() * std::f32::consts::TAU;
            let distance = self.rng.range(15.0, 40.0);
            let p = self.position + Vec2::new(angle.cos(), angle.sin()) * distance;
            if self
                .config
                .battlefield_radius
                .is_some_and(|radius| p.distance(self.config.start_position) > radius)
                || self.blocked(p, HERO_RADIUS)
                || self.floor(p).is_none()
            {
                continue;
            }
            return Some(p);
        }
        None
    }

    pub(super) fn step_runes(&mut self) {
        if self.phase != Phase::Playing {
            return;
        }
        if self.ticks >= self.runes.next_spawn_tick {
            // A full battlefield still consumes this scheduled attempt.
            self.runes.next_spawn_tick = self.ticks + seconds_to_ticks(RUNE_SPAWN_INTERVAL_SECONDS);
            if self.runes.pickups.len() < RUNE_MAX_PICKUPS {
                // Integer rejection avoids the slight bias of f32 * 3 indexing.
                let bound = RuneKind::ALL.len() as u64;
                let kind = loop {
                    let sample = self.rng.next();
                    if sample >= bound.wrapping_neg() % bound {
                        break RuneKind::ALL[(sample % bound) as usize];
                    }
                };
                if let Some(position) = self.random_rune_position() {
                    let id = self.serial();
                    self.runes
                        .pickups
                        .push(RunePickupSnapshot { id, kind, position });
                }
            }
        }
        let mut index = 0;
        while index < self.runes.pickups.len() {
            if self.runes.pickups[index].position.distance(self.position) > RUNE_PICKUP_RADIUS {
                index += 1;
                continue;
            }
            let pickup = self.runes.pickups.remove(index);
            let definition = pickup.kind.definition();
            let healed = if pickup.kind == RuneKind::Restoration {
                let previous_hp = self.hp;
                self.hp = (self.hp + self.max_hp() * definition.magnitude).min(self.max_hp());
                self.hp - previous_hp
            } else {
                // Source replaces matching spell IDs; repeated pickups refresh, not stack.
                self.runes.active_until[pickup.kind as usize] =
                    self.ticks + seconds_to_ticks(definition.duration);
                0.0
            };
            self.events.push(Event::RuneCollected {
                id: pickup.id,
                kind: pickup.kind,
                position: pickup.position,
                healed,
            });
        }
    }

    pub(super) fn hash_runes(&self, hash: &mut Fingerprint) {
        hash.u64(self.runes.next_spawn_tick);
        for until in self.runes.active_until {
            hash.u64(until);
        }
        hash.u64(self.runes.pickups.len() as u64);
        for pickup in &self.runes.pickups {
            hash.u64(pickup.id);
            hash.u64(pickup.kind as u64);
            hash.vec(pickup.position);
        }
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
    fn advance(sim: &mut Simulation, ticks: usize) {
        for _ in 0..ticks {
            sim.step(FIXED_DT);
        }
    }
    fn put(sim: &mut Simulation, kind: RuneKind, distance: f32) -> EntityId {
        let id = sim.serial();
        sim.runes.pickups.push(RunePickupSnapshot {
            id,
            kind,
            position: sim.position + Vec2::new(distance, 0.0),
        });
        id
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0001, "{a} != {b}");
    }

    #[test]
    fn schedule_starts_at_40_then_every_45_and_full_cap_consumes_attempt() {
        let mut sim = fixture();
        start_clock(&mut sim);
        advance(&mut sim, 2399);
        assert!(sim.runes.pickups.is_empty());
        advance(&mut sim, 1);
        assert_eq!(sim.runes.pickups.len(), 1);
        near(sim.rune_snapshot().next_spawn_remaining, 45.0);
        let distance = sim.runes.pickups[0].position.distance(sim.position);
        assert!((15.0..=40.0).contains(&distance));
        advance(&mut sim, 2700);
        assert_eq!(sim.runes.pickups.len(), 2);
        let original = sim.runes.pickups.clone();
        advance(&mut sim, 2700);
        assert_eq!(sim.runes.pickups, original);
        near(sim.rune_snapshot().next_spawn_remaining, 45.0);
        sim.position = original[0].position;
        sim.step_runes();
        assert!(sim.runes.pickups.len() < 2);
        let count = sim.runes.pickups.len();
        advance(&mut sim, 2699);
        assert_eq!(sim.runes.pickups.len(), count);
        advance(&mut sim, 1);
        assert_eq!(sim.runes.pickups.len(), count + 1);
    }

    #[test]
    fn exact_pickup_radius_restore_clamp_and_once_only_receipt() {
        let mut sim = fixture();
        sim.hp = 10.0;
        let id = put(&mut sim, RuneKind::Restoration, 3.01);
        sim.step_runes();
        assert_eq!(sim.hp, 10.0);
        sim.runes.pickups[0].position = sim.position + Vec2::new(3.0, 0.0);
        sim.step_runes();
        near(sim.hp, 10.0 + sim.max_hp() * 0.5);
        assert!(sim.rune_snapshot().buffs.is_empty());
        sim.step_runes();
        assert_eq!(
            sim.events
                .iter()
                .filter(|event| matches!(event,
            Event::RuneCollected { id: receipt, .. } if *receipt == id))
                .count(),
            1
        );
        put(&mut sim, RuneKind::Restoration, 0.0);
        sim.step_runes();
        near(sim.hp, sim.max_hp());
        let hp = sim.hp;
        put(&mut sim, RuneKind::Restoration, 0.0);
        sim.step_runes();
        near(sim.hp, hp);
        assert!(matches!(
            sim.events.last(),
            Some(Event::RuneCollected { healed: 0.0, .. })
        ));
    }

    #[test]
    fn speed_and_berserking_coexist_refresh_without_stacking_and_expire() {
        let mut sim = fixture();
        put(&mut sim, RuneKind::Speed, 0.0);
        put(&mut sim, RuneKind::Berserking, 0.0);
        let before = sim.bonuses();
        sim.step_runes();
        near(sim.hero_speed(), sim.config.hero_speed * 1.6);
        near(sim.bonuses().damage - before.damage, 0.5);
        near(sim.bonuses().cooldown_haste, before.cooldown_haste);
        assert_eq!(sim.rune_snapshot().buffs.len(), 2);
        sim.ticks += 300;
        put(&mut sim, RuneKind::Speed, 0.0);
        sim.step_runes();
        near(sim.rune_snapshot().buffs[0].remaining, 10.0);
        near(sim.rune_bonuses().movement_speed, 0.6);
        sim.ticks = 899;
        assert_eq!(sim.rune_snapshot().buffs.len(), 2);
        sim.ticks = 900;
        assert!(sim.rune_snapshot().buffs.is_empty());
        near(sim.rune_bonuses().damage, 0.0);
        near(sim.hero_speed(), sim.config.hero_speed);
    }

    #[test]
    fn pre_movement_pause_upgrade_and_restart_preserve_or_clear_authoritative_clock() {
        let mut sim = fixture();
        advance(&mut sim, 120);
        near(sim.rune_snapshot().next_spawn_remaining, 40.0);
        put(&mut sim, RuneKind::Speed, 0.0);
        start_clock(&mut sim);
        advance(&mut sim, 1);
        let snapshot = sim.rune_snapshot();
        sim.command(Command::TogglePause).unwrap();
        advance(&mut sim, 600);
        assert_eq!(sim.rune_snapshot(), snapshot);
        sim.command(Command::TogglePause).unwrap();
        sim.phase = Phase::LevelUp;
        advance(&mut sim, 600);
        assert_eq!(sim.rune_snapshot(), snapshot);
        sim.command(Command::Restart).unwrap();
        assert!(sim.rune_snapshot().buffs.is_empty());
        assert!(sim.rune_snapshot().pickups.is_empty());
        near(sim.rune_snapshot().next_spawn_remaining, 40.0);
    }

    #[test]
    fn seeded_schedule_is_deterministic_and_does_not_place_inside_blocked_ground() {
        let mut a = fixture();
        let mut b = fixture();
        start_clock(&mut a);
        start_clock(&mut b);
        advance(&mut a, 5100);
        for _ in 0..2550 {
            b.step(FIXED_DT * 2.0);
        }
        assert_eq!(a.rune_snapshot(), b.rune_snapshot());
        assert_eq!(a.state_hash(), b.state_hash());
        a.config.obstacles.push(Obstacle {
            center: a.position,
            half_size: Vec2::new(100.0, 100.0),
        });
        assert_eq!(a.random_rune_position(), None);
    }
}
