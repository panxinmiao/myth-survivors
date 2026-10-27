use std::collections::BTreeMap;

use crate::ground::GroundSurface;
use crate::*;

mod amulet_runtime;
pub(crate) mod boss_horde;
mod classes;
pub mod equipment_runtime;
pub mod guardians;
mod mage;
mod racial_runtime;
mod rune_runtime;
mod talents_runtime;
mod warrior;
use equipment_runtime::LootState;

const HERO_RADIUS: f32 = 0.5;

#[derive(Clone, Copy, Debug)]
struct Rng(u64);
impl Rng {
    // Community mod.rs::Rng: xorshift64*, explicit seed replaces the wall clock.
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn f32(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
}

#[derive(Clone, Debug)]
struct Enemy {
    summoned_by: Option<EntityId>,
    id: EntityId,
    position: Vec2,
    hp: f32,
    max_hp: f32,
    radius: f32,
    boss: bool,
    boss_id: Option<BossId>,
    archetype_id: u32,
    elite: bool,
    speed: f32,
    damage: f32,
    xp: f32,
    spawn_cost: f32,
    attack_cd: f32,
    attack_interval: f32,
    attack_range: f32,
    ranged: Option<RangedAttack>,
    casting_until: Option<u64>,
    root: f32,
    slow: f32,
    slow_mult: f32,
    polymorph_until: u64,
}
#[derive(Clone, Debug)]
struct Gem {
    id: EntityId,
    position: Vec2,
    xp: f32,
    pulled: bool,
    spawned_tick: u64,
    arrival_tick: Option<u64>,
}
#[derive(Clone, Debug)]
struct Projectile {
    id: EntityId,
    skill: SkillId,
    radius: f32,
    target: EntityId,
    origin: Vec2,
    target_position: Vec2,
    remaining: f32,
    total: f32,
    released: bool,
    damage: f32,
    critical: bool,
}
#[derive(Clone, Debug)]
struct Area {
    id: EntityId,
    skill: SkillId,
    position: Vec2,
    radius: f32,
    remaining: f32,
    duration: f32,
    age_ticks: u32,
    lifetime_ticks: u32,
    pulse_interval_seconds: f32,
    pulse_count: u32,
    pulses_fired: u32,
    damage: f32,
}
#[derive(Clone, Copy, Debug)]
struct Hit {
    /// Presentation-only association, never copied onto triggered hits.
    attack_id: Option<u64>,
    target: EntityId,
    skill: SkillId,
    damage: f32,
    critical: bool,
}

/// The only mutable gameplay authority. Snapshots cannot mutate the simulation.
pub struct Simulation {
    seed: u64,
    config: Config,
    warrior: warrior::WarriorRuntime,
    classes: classes::ClassRuntime,
    phase: Phase,
    run_id: u64,
    rng: Rng,
    movement: Vec2,
    locomotion: LocomotionSnapshot,
    position: Vec2,
    ground: GroundSurface,
    ground_y: f32,
    feet_y: f32,
    jump: JumpSnapshot,
    jump_pending: bool,
    air_direction_set: bool,
    hp: f32,
    hero_shield: f32,
    equipment: EquipmentState,
    gear: GearProfile,
    talents: TalentProfile,
    talent_runtime: talents_runtime::TalentRuntimeState,
    racial: racial_runtime::RacialRuntime,
    runes: rune_runtime::RuneRuntime,
    loot: LootState,
    amulet_runtime: amulet_runtime::AmuletRuntime,
    boss_horde: boss_horde::BossHordeState,
    guardians: guardians::GuardianState,
    level: u32,
    xp: f32,
    ticks: u64,
    accumulator: f64,
    next_id: EntityId,
    offer_revision: u64,
    offer: Option<UpgradeOffer>,
    rerolls_remaining: u8,
    pending_levels: u32,
    skill_levels: [u32; crate::SKILL_STORAGE_COUNT],
    cooldowns: [f32; crate::SKILL_STORAGE_COUNT],
    skill_order: Vec<SkillId>,
    skill_rarities: [UpgradeRarity; crate::SKILL_STORAGE_COUNT],
    skill_damage_bonus: [f32; crate::SKILL_STORAGE_COUNT],
    skill_damage_traits: [u32; crate::SKILL_STORAGE_COUNT],
    skill_cooldown_mult: [f32; crate::SKILL_STORAGE_COUNT],
    skill_target_count: [u32; crate::SKILL_STORAGE_COUNT],
    skill_area_bonus: [f32; crate::SKILL_STORAGE_COUNT],
    skill_duration_bonus: [f32; crate::SKILL_STORAGE_COUNT],
    waiting_for_movement: bool,
    enemies: Vec<Enemy>,
    gems: Vec<Gem>,
    projectiles: Vec<Projectile>,
    areas: Vec<Area>,
    kills: u32,
    damage_done: f64,
    damage_taken: f64,
    elite_kills: u32,
    endless: bool,
    bosses: Vec<BossProgress>,
    spawn_budget: f64,
    next_elite_tick: u64,
    kill_activity: f32,
    events: Vec<Event>,
    result: Option<RunResult>,
}

impl Simulation {
    pub fn new(seed: u64) -> Self {
        Self::with_config(seed, Config::default())
    }

    pub fn with_config(seed: u64, mut config: Config) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        config.arena_half_size = finite(config.arena_half_size, 136.0).clamp(8.0, 500.0);
        config.battlefield_radius = config
            .battlefield_radius
            .filter(|radius| radius.is_finite() && *radius > 0.0);
        if !config.start_position.finite() {
            config.start_position = Vec2::ZERO;
        }
        config.victory_seconds = finite(config.victory_seconds, 960.0).max(FIXED_DT);
        let mut seen = [false; BossId::ALL.len()];
        config.bosses.retain(|boss| {
            let unique = !seen[boss.id.index()];
            seen[boss.id.index()] = true;
            unique
        });
        for boss in &mut config.bosses {
            boss.spawn_seconds = finite(boss.spawn_seconds, config.victory_seconds).max(0.0);
            config.victory_seconds = config.victory_seconds.max(boss.spawn_seconds);
            boss.hp = finite(boss.hp, 1.0).max(1.0);
            boss.damage = finite(boss.damage, 0.0).max(0.0);
            boss.speed = finite(boss.speed, 0.0).max(0.0);
            boss.radius = finite(boss.radius, 1.2).clamp(0.1, 4.0);
            boss.attack_interval = finite(boss.attack_interval, 1.0).max(FIXED_DT);
            boss.attack_range = finite(boss.attack_range, 3.0).max(0.0);
            boss.xp = finite(boss.xp, 25.0).max(0.0);
        }
        config.bosses.sort_by(|a, b| {
            a.spawn_seconds
                .total_cmp(&b.spawn_seconds)
                .then(a.id.cmp(&b.id))
        });
        for enemy in &mut config.enemy_types {
            enemy.hp = finite(enemy.hp, 24.0).max(1.0);
            enemy.speed = finite(enemy.speed, 5.0).max(0.0);
            enemy.damage = finite(enemy.damage, 3.0).max(0.0);
            enemy.attack_interval = finite(enemy.attack_interval, 1.6).max(FIXED_DT);
            enemy.attack_range = finite(enemy.attack_range, 3.0).max(0.0);
            enemy.radius = finite(enemy.radius, 0.55).clamp(0.1, 4.0);
            enemy.xp = finite(enemy.xp, 1.0).max(0.0);
            enemy.spawn_cost = finite(enemy.spawn_cost, 1.0).max(0.01);
            // The source uses +Infinity for encounter-only templates. Keeping
            // that sentinel prevents guardians/summons entering normal waves.
            enemy.first_seconds = if enemy.first_seconds == f32::INFINITY {
                f32::INFINITY
            } else {
                finite(enemy.first_seconds, 0.0).max(0.0)
            };
            if let Some(ranged) = &mut enemy.ranged {
                ranged.range = finite(ranged.range, 18.0).max(0.0);
                ranged.cast_time = finite(ranged.cast_time, 1.6).max(FIXED_DT);
            }
        }
        config.zone_multiplier = finite(config.zone_multiplier, 0.82).max(0.01);
        config.run_multiplier = finite(config.run_multiplier, 1.0).max(0.01);
        config.max_enemies = config.max_enemies.min(512);
        config.enemy_density = finite(config.enemy_density, 100.0).clamp(0.0, 500.0);
        config.spawn_radius =
            finite(config.spawn_radius, 19.0).clamp(1.0, config.arena_half_size * 1.8);
        config.hero_hp = finite(config.hero_hp, 215.0).max(1.0);
        config.hero_speed = finite(config.hero_speed, 7.0).max(0.0);
        config.xp_rate = finite(config.xp_rate, 1.0).max(0.0);
        config.obstacles.retain(|o| {
            o.center.finite() && o.half_size.finite() && o.half_size.x > 0.0 && o.half_size.z > 0.0
        });
        config.ground_triangles.retain(crate::ground::valid);
        let ground = GroundSurface::new(&config.ground_triangles, config.arena_half_size);
        let bosses = config
            .bosses
            .iter()
            .map(|boss| BossProgress {
                id: boss.id,
                spawn_seconds: boss.spawn_seconds,
                spawned: false,
                defeated: false,
                entity_id: None,
                final_boss: boss.final_boss,
            })
            .collect();
        let class_id = config.class_id;
        let mut simulation = Self {
            seed,
            hp: config.hero_hp,
            hero_shield: 0.0,
            equipment: EquipmentState::default(),
            gear: GearProfile::default(),
            talents: TalentProfile::from_snapshot(TalentProfileSnapshot::for_class(
                config.class_id,
            ))
            .expect("empty class talents"),
            talent_runtime: Default::default(),
            racial: Default::default(),
            runes: Default::default(),
            loot: LootState::default(),
            amulet_runtime: Default::default(),
            boss_horde: Default::default(),
            guardians: Default::default(),
            warrior: Default::default(),
            classes: Default::default(),
            config,
            phase: Phase::Menu,
            run_id: 0,
            rng: Rng(seed | 1),
            movement: Vec2::ZERO,
            locomotion: LocomotionSnapshot::default(),
            position: Vec2::ZERO,
            ground,
            ground_y: 0.0,
            feet_y: 0.0,
            jump: JumpSnapshot::default(),
            jump_pending: false,
            air_direction_set: false,
            level: 1,
            xp: 0.0,
            ticks: 0,
            accumulator: 0.0,
            next_id: 1,
            offer_revision: 0,
            offer: None,
            rerolls_remaining: REROLLS_PER_RUN,
            pending_levels: 0,
            skill_levels: initial_skill_levels(class_id),
            cooldowns: [0.15; crate::SKILL_STORAGE_COUNT],
            skill_order: vec![class_id.initial_skill()],
            skill_rarities: [UpgradeRarity::Common; crate::SKILL_STORAGE_COUNT],
            skill_damage_bonus: [0.0; crate::SKILL_STORAGE_COUNT],
            skill_damage_traits: [0; crate::SKILL_STORAGE_COUNT],
            skill_cooldown_mult: [1.0; crate::SKILL_STORAGE_COUNT],
            skill_target_count: base_target_counts(),
            skill_area_bonus: [0.0; crate::SKILL_STORAGE_COUNT],
            skill_duration_bonus: [0.0; crate::SKILL_STORAGE_COUNT],
            waiting_for_movement: true,
            enemies: Vec::new(),
            gems: Vec::new(),
            projectiles: Vec::new(),
            areas: Vec::new(),
            kills: 0,
            damage_done: 0.0,
            damage_taken: 0.0,
            elite_kills: 0,
            endless: false,
            bosses,
            spawn_budget: 0.0,
            next_elite_tick: 240 * 60,
            kill_activity: 0.0,
            events: Vec::new(),
            result: None,
        };
        simulation.position = simulation.collide(
            simulation.config.start_position,
            simulation.config.start_position,
            HERO_RADIUS,
        );
        simulation.ground_y = simulation.floor(simulation.position).unwrap_or(0.0);
        simulation.feet_y = simulation.ground_y;
        simulation
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn command(&mut self, command: Command) -> Result<(), CommandError> {
        match command {
            Command::ContinueEndless => {
                if self.phase != Phase::Won {
                    return Err(CommandError::WrongPhase);
                }
                self.endless = true;
                self.phase = Phase::Playing;
                self.result = None;
                self.clear_held_movement();
                self.accumulator = 0.0;
            }
            Command::LearnTalent { index } => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.talents
                    .learn(index)
                    .map_err(|_| CommandError::InvalidChoice)?;
                self.hp = self.max_hp();
            }
            Command::UnlearnTalent { index } => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.talents
                    .unlearn(index)
                    .map_err(|_| CommandError::InvalidChoice)?;
                self.hp = self.max_hp();
            }
            Command::ResetTalents => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.talents.reset();
                self.hp = self.max_hp();
            }
            Command::SelectTalentLoadout { index } => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.talents
                    .select_loadout(index)
                    .map_err(|_| CommandError::InvalidChoice)?;
                self.hp = self.max_hp();
            }
            Command::ReturnToMenu => {
                self.begin();
                self.phase = Phase::Menu;
                self.events.clear();
            }
            Command::EquipGear { id } => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.gear
                    .equip(id)
                    .map_err(|_| CommandError::InvalidChoice)?;
                self.hp = self.max_hp();
                self.events.push(Event::GearEquipped {
                    slot: id.slot_index(),
                    id: Some(id),
                });
            }
            Command::UnequipGear { slot } => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.gear
                    .unequip(slot)
                    .map_err(|_| CommandError::InvalidChoice)?;
                self.hp = self.max_hp();
                self.events.push(Event::GearEquipped { slot, id: None });
            }
            Command::Start => {
                if self.phase != Phase::Menu {
                    return Err(CommandError::WrongPhase);
                }
                self.begin();
            }
            Command::Restart => self.begin(),
            Command::Move(direction) => {
                if !direction.finite() {
                    return Err(CommandError::InvalidMovement);
                }
                self.movement = if self.phase == Phase::Playing {
                    if direction.length_squared() > 0.0 {
                        self.waiting_for_movement = false;
                    }
                    // Scripted world-space steering deliberately ignores facing
                    // and gait. Switching input APIs cannot leave a turn held.
                    self.locomotion.active = false;
                    self.locomotion.forward = 0.0;
                    self.locomotion.strafe = 0.0;
                    self.locomotion.turn = 0.0;
                    self.locomotion.walking = false;
                    self.locomotion.turning = false;
                    if direction.length_squared() > 1.0 {
                        direction.normalized()
                    } else {
                        direction
                    }
                } else {
                    self.clear_held_movement();
                    Vec2::ZERO
                };
            }
            Command::Locomotion(input) => {
                if !input.forward.is_finite()
                    || !input.strafe.is_finite()
                    || !input.turn.is_finite()
                    || input.facing.is_some_and(|yaw| !yaw.is_finite())
                {
                    return Err(CommandError::InvalidMovement);
                }
                if self.phase == Phase::Playing {
                    if input.forward != 0.0 || input.strafe != 0.0 {
                        self.waiting_for_movement = false;
                    }
                    self.locomotion.active = true;
                    self.locomotion.forward = axis_sign(input.forward);
                    self.locomotion.strafe = axis_sign(input.strafe);
                    self.locomotion.turn = axis_sign(input.turn);
                    self.locomotion.walking = input.walking;
                    self.locomotion.turning = input.turn != 0.0 || input.facing.is_some();
                    if let Some(yaw) = input.facing {
                        // A setter, not a target reapplied by every fixed tick.
                        self.locomotion.facing = wrap_yaw(yaw);
                    }
                } else {
                    // Commands arriving while focus/pause/upgrade blocks control
                    // cannot queue movement or an orientation change for resume.
                    self.clear_held_movement();
                }
            }
            Command::Jump => {
                if self.phase != Phase::Playing {
                    return Err(CommandError::WrongPhase);
                }
                if self.jump.airborne || self.jump_pending {
                    return Err(CommandError::AlreadyAirborne);
                }
                self.jump_pending = true;
            }
            Command::TogglePause => {
                self.phase = match self.phase {
                    Phase::Playing => Phase::Paused,
                    Phase::Paused => Phase::Playing,
                    _ => return Err(CommandError::WrongPhase),
                };
                self.clear_held_movement();
                self.jump_pending = false;
                self.accumulator = 0.0;
            }
            Command::ChooseEquipment { index, revision } => {
                self.choose_equipment(index, revision)?;
            }
            Command::ChooseUpgrade {
                index,
                offer_revision,
            } => {
                // A revision is consumed exactly once, even if another level was already banked.
                if offer_revision != self.offer_revision {
                    return Err(CommandError::StaleOffer);
                }
                if self.phase != Phase::LevelUp {
                    return Err(CommandError::WrongPhase);
                }
                let choice = self
                    .offer
                    .as_ref()
                    .and_then(|o| o.choices.get(index))
                    .cloned()
                    .ok_or(CommandError::InvalidChoice)?;
                match choice.kind {
                    UpgradeKind::Skill(id) => {
                        let i = id.index();
                        if self.skill_levels[i] == 0 {
                            if self.skill_order.len() >= MAX_SPELL_SLOTS {
                                return Err(CommandError::InvalidChoice);
                            }
                            self.skill_order.push(id);
                        }
                        if self.skill_levels[i] > 0 {
                            for effect in &choice.trait_effects {
                                match effect.kind {
                                    UpgradeTrait::Damage => self.skill_damage_traits[i] += 1,
                                    UpgradeTrait::Cooldown => {
                                        self.skill_cooldown_mult[i] =
                                            (self.skill_cooldown_mult[i] - effect.bonus).max(0.2)
                                    }
                                    UpgradeTrait::Targets => {
                                        self.skill_target_count[i] = (self.skill_target_count[i]
                                            + effect.bonus as u32)
                                            .min(id.definition().targets.max(1) + 12)
                                    }
                                    UpgradeTrait::Area => self.skill_area_bonus[i] += effect.bonus,
                                    UpgradeTrait::Duration => {
                                        self.skill_duration_bonus[i] += effect.bonus
                                    }
                                }
                            }
                        }
                        self.skill_levels[i] = choice.next_level;
                        self.skill_damage_bonus[i] =
                            (1.0 + self.skill_damage_bonus[i]) * (1.0 + choice.damage_bonus) - 1.0;
                        self.skill_rarities[i] = self.skill_rarities[i].max(choice.rarity);
                    }
                    UpgradeKind::Heal => self.hp = self.max_hp(),
                }
                self.events.push(Event::UpgradeChosen {
                    revision: offer_revision,
                    index,
                });
                self.offer = None;
                self.offer_revision = self.offer_revision.wrapping_add(1);
                self.pending_levels = self.pending_levels.saturating_sub(1);
                self.accumulator = 0.0;
                if self.pending_levels > 0 {
                    self.roll_offer();
                } else {
                    self.phase = Phase::Playing;
                    self.maybe_open_equipment_offer();
                }
            }
            Command::RerollEquipment { revision } => self.reroll_equipment(revision)?,
            Command::SkipEquipment { revision } => self.skip_equipment(revision)?,
            Command::SkipUpgrade { offer_revision } => self.skip_upgrade(offer_revision)?,
            Command::RerollUpgrade { offer_revision } => {
                if offer_revision != self.offer_revision {
                    return Err(CommandError::StaleOffer);
                }
                if self.phase != Phase::LevelUp {
                    return Err(CommandError::WrongPhase);
                }
                self.pay_reroll()?;
                self.roll_offer();
            }
        }
        Ok(())
    }

    fn begin(&mut self) {
        self.run_id = self.run_id.wrapping_add(1);
        self.rng = Rng(self.seed | 1);
        self.phase = Phase::Playing;
        self.movement = Vec2::ZERO;
        self.locomotion = LocomotionSnapshot::default();
        self.position = self.collide(
            self.config.start_position,
            self.config.start_position,
            HERO_RADIUS,
        );
        self.ground_y = self.floor(self.position).unwrap_or(0.0);
        self.feet_y = self.ground_y;
        self.jump = JumpSnapshot::default();
        self.jump_pending = false;
        self.air_direction_set = false;
        self.equipment.reset();
        self.loot = LootState::default();
        self.amulet_runtime = Default::default();
        self.racial = Default::default();
        self.runes = Default::default();
        self.guardians = Default::default();
        self.boss_horde = Default::default();
        self.hero_shield = 0.0;
        self.hp = self.config.hero_hp;
        self.level = 1;
        self.hp = self.max_hp();
        self.xp = 0.0;
        self.ticks = 0;
        self.accumulator = 0.0;
        self.offer_revision = self.offer_revision.wrapping_add(1);
        self.offer = None;
        self.rerolls_remaining = REROLLS_PER_RUN;
        self.pending_levels = 0;
        self.skill_levels = initial_skill_levels(self.config.class_id);
        self.warrior = Default::default();
        self.classes = Default::default();
        self.cooldowns = [0.15; crate::SKILL_STORAGE_COUNT];
        self.skill_order = vec![self.config.class_id.initial_skill()];
        self.skill_rarities = [UpgradeRarity::Common; crate::SKILL_STORAGE_COUNT];
        self.skill_damage_bonus = [0.0; crate::SKILL_STORAGE_COUNT];
        self.skill_damage_traits = [0; crate::SKILL_STORAGE_COUNT];
        self.skill_cooldown_mult = [1.0; crate::SKILL_STORAGE_COUNT];
        self.skill_target_count = base_target_counts();
        self.skill_area_bonus = [0.0; crate::SKILL_STORAGE_COUNT];
        self.skill_duration_bonus = [0.0; crate::SKILL_STORAGE_COUNT];
        self.begin_talents();
        self.waiting_for_movement = true;
        self.enemies.clear();
        self.gems.clear();
        self.projectiles.clear();
        self.areas.clear();
        self.kills = 0;
        self.damage_done = 0.0;
        self.damage_taken = 0.0;
        self.elite_kills = 0;
        self.endless = false;
        for boss in &mut self.bosses {
            boss.spawned = false;
            boss.defeated = false;
            boss.entity_id = None;
        }
        self.spawn_budget = 0.0;
        self.next_elite_tick = 240 * 60;
        self.kill_activity = 0.0;
        self.result = None;
        self.events.clear();
        self.events.push(Event::Started {
            run_id: self.run_id,
        });
    }

    /// Advance wall time with a 1/60 simulation step. Non-playing time is discarded;
    /// a pause/upgrade never builds a backlog. One call accepts at most 250 ms.
    pub fn step(&mut self, dt: f32) {
        if self.phase != Phase::Playing
            && !(matches!(self.phase, Phase::Won | Phase::Lost) && self.jump.airborne)
        {
            self.accumulator = 0.0;
            return;
        }
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.accumulator += f64::from(dt.min(0.25));
        let fixed = f64::from(FIXED_DT);
        while self.accumulator + 1e-10 >= fixed {
            let was_playing = self.phase == Phase::Playing;
            self.accumulator = (self.accumulator - fixed).max(0.0);
            if self.phase == Phase::Playing {
                if self.waiting_for_movement {
                    // Camera inspection, turning and a standing jump remain
                    // available without advancing the encounter clock or RNG.
                    self.move_hero(true);
                } else {
                    self.tick();
                }
            } else {
                // Outcomes freeze combat, score and elapsed time. An existing arc
                // still settles vertically, so a death never teleports to the floor.
                self.move_hero(false);
            }
            if self.phase != Phase::Playing && (was_playing || !self.jump.airborne) {
                self.accumulator = 0.0;
                break;
            }
        }
    }

    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    fn elapsed(&self) -> f32 {
        (self.ticks as f64 / 60.0) as f32
    }
    fn boss_spawned(&self) -> bool {
        self.bosses.iter().any(|boss| boss.spawned)
    }
    fn boss_defeated(&self) -> bool {
        self.bosses
            .iter()
            .any(|boss| boss.final_boss && boss.defeated)
    }
    pub fn restore_gear(&mut self, snapshot: GearProfileSnapshot) -> Result<(), CommandError> {
        if self.phase != Phase::Menu {
            return Err(CommandError::WrongPhase);
        }
        if snapshot
            .owned
            .iter()
            .chain(snapshot.equipped.iter().flatten())
            .any(|id| id.class_id() != self.config.class_id)
        {
            return Err(CommandError::InvalidChoice);
        }
        let profile =
            GearProfile::from_snapshot(snapshot).map_err(|_| CommandError::InvalidChoice)?;
        self.gear = profile;
        self.hp = self.max_hp();
        Ok(())
    }
    fn bonuses(&self) -> EquipmentBonuses {
        let base = self
            .equipment
            .bonuses()
            .combined(self.gear.bonuses().stats)
            .combined(self.talents.bonuses().stats);
        let base = base
            .combined(self.racial_bonuses(base.buff_strength))
            .combined(self.rune_bonuses());
        self.class_runtime_bonuses(self.warrior_bonuses(base))
    }
    fn max_hp(&self) -> f32 {
        (self.config.hero_hp
            + 9.0 * self.level.saturating_sub(1) as f32
            + self.gear.bonuses().flat_health)
            * (1.0 + self.bonuses().max_health)
    }
    fn hero_speed(&self) -> f32 {
        self.config.hero_speed * self.bonuses().movement_multiplier()
    }
    fn magnet(&self) -> f32 {
        9.0 * self.bonuses().pickup_multiplier
    }
    fn serial(&mut self) -> EntityId {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    // Installed original spell definitions and verified cast-time scaling.
    fn skill(&self, id: SkillId) -> SkillSnapshot {
        let level = self.skill_levels[id.index()];
        self.skill_at(id, level)
    }

    fn skill_at(&self, id: SkillId, level: u32) -> SkillSnapshot {
        self.skill_at_bonus(id, level, self.skill_damage_bonus[id.index()])
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            summons: self.class_summons(),
            class_buffs: self.class_buffs(),
            dot_effects: self.dot_effects(),
            class_id: self.config.class_id,
            region_id: self.config.region_id,
            phase: self.phase,
            hero: HeroSnapshot {
                power_type: self.class_power_type(),
                form_spell_id: self.classes.form,
                power: if self.config.class_id == ClassId::Warrior {
                    self.warrior.rage
                } else {
                    100.
                },
                max_power: 100.,
                battle_shout_remaining: self.warrior_buff_remaining(),
                position: self.position,
                ground_y: self.ground_y,
                jump: self.jump,
                locomotion: self.locomotion,
                hp: self.hp,
                max_hp: self.max_hp(),
                shield: self.hero_shield,
                speed: self.hero_speed(),
                level: self.level,
                xp: self.xp,
                xp_to_next: xp_to_next(self.level),
            },
            skills: self.skill_order.iter().map(|&id| self.skill(id)).collect(),
            waiting_for_movement: self.waiting_for_movement,
            enemies: self
                .enemies
                .iter()
                .map(|e| EnemySnapshot {
                    id: e.id,
                    position: e.position,
                    hp: e.hp,
                    max_hp: e.max_hp,
                    radius: e.radius,
                    boss: e.boss,
                    boss_id: e.boss_id,
                    archetype_id: e.archetype_id,
                    elite: e.elite,
                    attack_range: e.attack_range,
                    attack_cooldown_remaining: e.attack_cd.max(0.0),
                    speed: e.speed,
                    casting: self.encounter_cast_snapshot(e.id).or_else(|| {
                        e.casting_until.and_then(|end| {
                            e.ranged.map(|ranged| EnemyCastSnapshot {
                                spell_id: ranged.spell_id,
                                remaining: end.saturating_sub(self.ticks) as f32 / 60.0,
                                total: ranged.cast_time,
                            })
                        })
                    }),
                    root_remaining: e.root,
                    slow_remaining: e.slow,
                    polymorph_remaining: e.polymorph_until.saturating_sub(self.ticks) as f32 / 60.0,
                })
                .collect(),
            gems: self
                .gems
                .iter()
                .map(|g| GemSnapshot {
                    id: g.id,
                    position: g.position,
                    xp: g.xp,
                    pulled: g.pulled,
                })
                .collect(),
            projectiles: self
                .projectiles
                .iter()
                // Queued instant Fire Blast releases have no travelling missile.
                .filter(|p| p.skill != SkillId::FireBlast && p.released)
                .map(|p| {
                    let target = self
                        .enemies
                        .iter()
                        .find(|e| e.id == p.target)
                        .map_or(p.target_position, |e| e.position);
                    let t = (1.0 - p.remaining / p.total.max(FIXED_DT)).clamp(0.0, 1.0);
                    ProjectileSnapshot {
                        id: p.id,
                        skill: p.skill,
                        target: p.target,
                        origin: p.origin,
                        total: p.total,
                        position: p.origin + (target - p.origin) * t,
                        target_position: target,
                        remaining: p.remaining.max(0.0),
                    }
                })
                .collect(),
            areas: self
                .areas
                .iter()
                .map(|a| AreaSnapshot {
                    id: a.id,
                    skill: a.skill,
                    position: a.position,
                    radius: a.radius,
                    remaining: a.remaining.max(0.0),
                    duration: a.duration,
                })
                .collect(),
            offer: self.offer.clone(),
            rerolls_remaining: self.rerolls_remaining,
            reroll_cost: self.reroll_cost(),
            skip_gold: self
                .config
                .skip_unlocked
                .then(|| skip_base_gold(self.loot.cache_cost)),
            arena: Arena {
                half_size: self.config.arena_half_size,
                battlefield_radius: self.config.battlefield_radius,
                obstacles: self.config.obstacles.clone(),
            },
            elapsed: self.elapsed(),
            victory_seconds: self.config.victory_seconds,
            kills: self.kills,
            damage_done: self.damage_done,
            boss_spawned: self.boss_spawned(),
            boss_defeated: self.boss_defeated(),
            bosses: self.bosses.clone(),
            enemy_hazards: self.enemy_hazard_snapshots(),
            boss_combat: self.boss_combat_snapshots(),
            enemy_auras: self.enemy_aura_snapshots(),
            horde: self.horde_snapshot(),
            guardians: self.guardian_snapshot(),
            equipment: self.equipment.snapshot(),
            gear: self.gear.snapshot(),
            talents: self.talent_snapshot(),
            racial: self.racial_snapshot(),
            runes: self.rune_snapshot(),
            endless: self.endless,
            loot: self.loot.snapshot(),
            seed: self.seed,
            run_id: self.run_id,
            result: self.result.clone(),
        }
    }

    fn tick(&mut self) {
        self.ticks += 1;
        let regen = 0.8 + 0.08 * self.level.saturating_sub(1) as f32 + self.bonuses().regeneration;
        if self.hp > 0.0 {
            self.hp = (self.hp + regen * FIXED_DT).min(self.max_hp());
        }
        self.move_hero(true);
        self.spawn_enemies();
        self.tick_guardians();
        self.tick_boss_hordes();
        self.move_enemies();
        if self.hp <= 0.0 {
            self.finish(false);
            return;
        }
        let mut hits = Vec::new();
        self.step_racial();
        self.step_talents(&mut hits);
        self.tick_class_buffs(&mut hits);
        self.cast_skills(&mut hits);
        self.tick_areas(&mut hits);
        self.tick_projectiles(&mut hits);
        self.tick_warrior(&mut hits);
        self.tick_classes(&mut hits);
        self.apply_queued_hits(hits);
        self.step_amulets();
        self.collect_gems();
        if self.phase == Phase::Playing {
            self.step_runes();
            self.step_equipment_pickups();
        }
        if self.hp <= 0.0 {
            self.finish(false);
        } else if self.boss_defeated() && !self.endless {
            self.finish(true);
        }
    }

    fn floor(&self, p: Vec2) -> Option<f32> {
        self.floor_below(p, f32::INFINITY)
    }

    fn floor_below(&self, p: Vec2, ceiling: f32) -> Option<f32> {
        self.ground
            .sample_below(&self.config.ground_triangles, p, ceiling)
    }

    fn clear_held_movement(&mut self) {
        self.movement = Vec2::ZERO;
        self.locomotion.forward = 0.0;
        self.locomotion.strafe = 0.0;
        self.locomotion.turn = 0.0;
        self.locomotion.turning = false;
        self.locomotion.velocity = Vec2::ZERO;
        self.locomotion.speed = 0.0;
    }

    // Pinned benilla player/controller.rs: facing changes before local axes are
    // rotated, diagonal directions normalize, walking precedes backward speed.
    // Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
    fn update_locomotion(&mut self) {
        if !self.locomotion.active {
            return;
        }
        let translating = self.locomotion.forward != 0.0 || self.locomotion.strafe != 0.0;
        if self.locomotion.turn != 0.0 {
            let rate = TURN_RATE
                * if translating || self.jump.airborne {
                    TURN_RATE_MOVING
                } else {
                    1.0
                };
            self.locomotion.facing =
                wrap_yaw(self.locomotion.facing + self.locomotion.turn * rate * FIXED_DT);
        }
        let (sin, cos) = self.locomotion.facing.sin_cos();
        let forward = Vec2::new(-sin, -cos);
        let right = Vec2::new(cos, -sin);
        let ratio = if self.locomotion.walking {
            WALK_RATIO
        } else if self.locomotion.forward < 0.0 {
            RUN_BACK_RATIO
        } else {
            1.0
        };
        self.movement = (forward * self.locomotion.forward + right * self.locomotion.strafe)
            .normalized()
            * ratio;
    }

    fn record_horizontal_velocity(&mut self, previous: Vec2) {
        self.locomotion.velocity = (self.position - previous) / FIXED_DT;
        self.locomotion.speed = self.locomotion.velocity.length();
    }

    fn begin_arc(&mut self, launch_speed: f32) {
        self.jump = JumpSnapshot {
            height: 0.0,
            vertical_speed: launch_speed,
            horizontal_velocity: self.movement * self.hero_speed(),
            airborne: true,
            elapsed: 0.0,
            launch_y: self.feet_y,
            launch_speed,
            falling_far: false,
            sequence: self.jump.sequence.wrapping_add(1),
        };
        self.air_direction_set = self.movement.length_squared() > 1e-8;
    }

    /// Jump/momentum adapted from pinned benilla player/mover.rs and state.rs.
    /// Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
    fn move_hero(&mut self, allow_control: bool) {
        let previous = self.position;
        if allow_control {
            self.update_locomotion();
        }
        if allow_control && self.jump_pending {
            self.jump_pending = false;
            self.begin_arc(JUMP_SPEED);
            self.events.push(Event::Jumped {
                position: self.position,
                ground_y: self.ground_y,
                sequence: self.jump.sequence,
            });
        }
        if !self.jump.airborne {
            let desired = self.boundary_return(self.collide(
                self.position,
                self.position + self.movement * (self.hero_speed() * FIXED_DT),
                HERO_RADIUS,
            ));
            // Source player step rise H=1. Full capsule/side-wall stepping is
            // outside this slice; triangles describe support surfaces only.
            let floor = self.floor_below(desired, self.feet_y + 1.0);
            // Unknown lower geometry still blocks horizontal travel. A supported
            // lower surface is different: elect a fall rather than teleport down.
            if let Some(floor) = floor {
                let snap = desired.distance(self.position) * STEP_SLOPE_RATIO + STEP_SNAP_SLACK;
                if self.feet_y - floor > snap {
                    self.begin_arc(0.0);
                    self.events.push(Event::Fell {
                        position: self.position,
                        ground_y: self.feet_y,
                        sequence: self.jump.sequence,
                    });
                } else {
                    self.position = desired;
                    self.ground_y = floor;
                    self.feet_y = floor;
                }
            }
            if !self.jump.airborne {
                self.record_horizontal_velocity(previous);
                return;
            }
        }
        // A moving jump keeps its launch momentum. Only a standstill jump may
        // latch one later direction, at the reference's min(walk, run) speed.
        if allow_control && !self.air_direction_set && self.movement.length_squared() > 1e-8 {
            self.jump.horizontal_velocity =
                self.movement.normalized() * (self.hero_speed() * WALK_RATIO);
            self.air_direction_set = true;
        }
        let (velocity, mean) = fall_step(self.jump.vertical_speed, FIXED_DT);
        let next_y = self.feet_y + mean * FIXED_DT;
        let desired = self.boundary_return(self.collide(
            self.position,
            self.position + self.jump.horizontal_velocity * FIXED_DT,
            HERO_RADIUS,
        ));
        let floor = self.floor_below(desired, self.feet_y.max(next_y) + 1e-5);
        if let Some(floor) = floor {
            // A rising body cannot move into uphill ground higher than its feet.
            // Walls remain the existing solid planar blockers in this slice.
            if velocity <= 0.0 || floor <= next_y {
                self.position = desired;
                self.ground_y = floor;
            }
        }
        self.feet_y = next_y;
        self.jump.vertical_speed = velocity;
        self.jump.elapsed += FIXED_DT;
        if self.feet_y <= self.ground_y && velocity <= 0.0 {
            self.feet_y = self.ground_y;
            self.events.push(Event::Landed {
                position: self.position,
                ground_y: self.ground_y,
                impact_speed: -velocity,
                sequence: self.jump.sequence,
                falling_far: self.jump.falling_far,
                // Source arc.rs starts its clock on the first airborne frame.
                air_time: (self.jump.elapsed - FIXED_DT).max(0.0),
            });
            self.jump.height = 0.0;
            self.jump.vertical_speed = 0.0;
            self.jump.horizontal_velocity = Vec2::ZERO;
            self.jump.airborne = false;
            self.jump.elapsed = 0.0;
            self.jump.falling_far = false;
            self.air_direction_set = false;
        } else {
            self.jump.height = (self.feet_y - self.ground_y).max(0.0);
            let far = if self.jump.launch_speed != 0.0 {
                self.feet_y <= self.jump.launch_y - FALL_FAR_DROP
            } else {
                self.jump.elapsed - FIXED_DT >= FALL_FAR_TIME
            };
            self.jump.falling_far |= far;
        }
        self.record_horizontal_velocity(previous);
    }

    fn boundary_return(&self, position: Vec2) -> Vec2 {
        if let Some(radius) = self.config.battlefield_radius {
            if position.length() > radius + 10.0 {
                let return_radius = radius + 6.0;
                let target = position.normalized() * return_radius;
                let safe = |candidate| {
                    !self.blocked(candidate, HERO_RADIUS)
                        && self.floor_below(candidate, self.feet_y + 1.0).is_some()
                };
                if safe(target) {
                    return target;
                }
                // Myth collision adaptation: the original radial return can
                // intersect an imported tree footprint. Search near that target
                // before committing; never insert the hero inside a blocker.
                for ring in 1..=64 {
                    let offset = ring as f32 * 0.5;
                    for index in 0..32 {
                        let angle = index as f32 * std::f32::consts::TAU / 32.0;
                        let mut candidate = target + Vec2::new(angle.cos(), angle.sin()) * offset;
                        if candidate.length() > return_radius {
                            candidate = candidate.normalized() * return_radius;
                        }
                        if safe(candidate) {
                            return candidate;
                        }
                    }
                }
                // No supported insertion near the radial target: retain the
                // last valid in-bounds position and allow a different direction.
                return self.position;
            }
        }
        position
    }

    fn spawn_enemies(&mut self) {
        for index in 0..self.bosses.len() {
            if !self.bosses[index].spawned
                && self.ticks >= seconds_to_ticks(self.bosses[index].spawn_seconds)
            {
                let spec = self.config.bosses[index].clone();
                let Some(pos) = self.spawn_position(spec.radius) else {
                    continue;
                };
                let id = self.add_boss(pos, &spec);
                self.bosses[index].spawned = true;
                self.bosses[index].entity_id = Some(id);
                self.events.push(Event::BossSpawned {
                    id,
                    boss_id: spec.id,
                });
            }
        }
        if self.config.max_enemies == 0 || self.config.enemy_density == 0.0 {
            return;
        }
        // Recovered original spawn budget, minimum density and boss suppression.
        // Time continues past the final spawn until its boss is defeated.
        let minute = self.elapsed() / 60.0;
        let density = self.config.enemy_density / 100.0;
        let boss_factor = if self.enemies.iter().any(|enemy| {
            self.config
                .bosses
                .iter()
                .any(|b| b.final_boss && Some(b.id) == enemy.boss_id)
        }) {
            0.30
        } else if self.enemies.iter().any(|enemy| enemy.boss) {
            0.45
        } else {
            1.0
        };
        let budget_rate =
            (0.9 + 0.32 * minute + 0.025 * minute * minute) * 0.6 * density * boss_factor;
        self.kill_activity *= (-FIXED_DT / 12.0).exp();
        let activity_multiplier =
            ((self.kill_activity / 12.0 * 1.25) / budget_rate.max(0.001)).clamp(1.0, 3.0);
        let budget_rate = budget_rate * activity_multiplier;
        self.spawn_budget += f64::from(budget_rate) / 60.0;
        let actor_cap = self.actor_cap();
        let mut alive = self.enemies.len();
        for _ in 0..8 {
            // The original does not draw gameplay RNG until one whole budget
            // point is available. It then rejects an unaffordable chosen cost.
            if self.spawn_budget < 1.0 {
                break;
            }
            let Some(spec) = self.choose_enemy(minute, false) else {
                break;
            };
            if self.spawn_budget < f64::from(spec.spawn_cost) {
                break;
            }
            if alive >= actor_cap {
                // Original failed-spawn handling retains at most this chosen
                // enemy's cost, not a fixed budget or accumulated wave debt.
                self.spawn_budget = self.spawn_budget.min(f64::from(spec.spawn_cost));
                break;
            }
            let Some(pos) = self.spawn_position(spec.radius) else {
                self.spawn_budget = self.spawn_budget.min(f64::from(spec.spawn_cost));
                break;
            };
            self.spawn_budget -= f64::from(spec.spawn_cost);
            self.add_enemy(pos, &spec);
            alive += 1;
        }
        let minimum = ((4.0 + 1.6 * minute).min(36.0) * density * boss_factor) as usize;
        let ordinary_alive = self
            .enemies
            .iter()
            .filter(|enemy| !enemy.boss && !enemy.elite)
            .count();
        for extra in 0..3 * density.ceil() as usize {
            if ordinary_alive + extra >= minimum || alive >= actor_cap {
                break;
            }
            let Some(spec) = self.choose_enemy(minute, false) else {
                break;
            };
            let Some(pos) = self.spawn_position(spec.radius) else {
                break;
            };
            self.add_enemy(pos, &spec);
            alive += 1;
        }
        if self.ticks >= self.next_elite_tick && alive < actor_cap {
            self.next_elite_tick = self.ticks + seconds_to_ticks((55.0 - 2.5 * minute).max(25.0));
            if let Some(spec) = self.choose_enemy(minute, true) {
                if let Some(pos) = self.spawn_position(spec.radius) {
                    self.add_enemy(pos, &spec);
                }
            }
        }
    }

    fn actor_cap(&self) -> usize {
        ((50.0 * self.config.enemy_density / 100.0) as usize)
            .clamp(50, 120)
            .min(self.config.max_enemies)
    }

    fn choose_enemy(&mut self, minute: f32, elite: bool) -> Option<EnemyArchetype> {
        let eligible: Vec<_> = self
            .config
            .enemy_types
            .iter()
            .filter(|enemy| {
                enemy.elite == elite && self.ticks >= seconds_to_ticks(enemy.first_seconds)
            })
            .map(|enemy| {
                let weight = if elite {
                    1.0
                } else {
                    (1.0 + 0.5 * (minute - enemy.first_seconds / 60.0).max(0.0)).min(4.0)
                        / enemy.spawn_cost.max(0.01)
                };
                (enemy, weight)
            })
            .collect();
        let total: f32 = eligible.iter().map(|(_, weight)| weight).sum();
        if total <= 0.0 {
            return None;
        }
        let mut roll = self.rng.f32() * total;
        for (enemy, weight) in &eligible {
            if roll < *weight {
                return Some((*enemy).clone());
            }
            roll -= *weight;
        }
        eligible.last().map(|(enemy, _)| (*enemy).clone())
    }

    fn spawn_position(&mut self, radius: f32) -> Option<Vec2> {
        let mut pos = Vec2::ZERO;
        for _ in 0..16 {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let r = self.rng.range(
                self.config.spawn_radius * 0.85,
                self.config.spawn_radius * 1.1,
            );
            pos = self.position + Vec2::new(a.cos(), a.sin()) * r;
            let limit = self.config.arena_half_size - radius;
            pos.x = pos.x.clamp(-limit, limit);
            pos.z = pos.z.clamp(-limit, limit);
            if self.can_place_actor(pos, radius)
                && pos.distance(self.position) >= self.config.spawn_radius.min(8.0)
            {
                return Some(pos);
            }
        }
        // A deterministic boundary scan prevents a clamped ring from spawning inside a wall.
        let limit = self.config.arena_half_size - radius;
        for i in 0..32 {
            let a = i as f32 * std::f32::consts::TAU / 32.0;
            let candidate = Vec2::new(a.cos(), a.sin()) * limit;
            if self.can_place_actor(candidate, radius) && candidate.distance(self.position) > 4.0 {
                return Some(candidate);
            }
        }
        self.grounded_spawn_near(pos, self.position, radius)
    }

    fn can_place_actor(&self, position: Vec2, radius: f32) -> bool {
        let limit = (self.config.arena_half_size - radius).max(0.0);
        position.x.abs() <= limit
            && position.z.abs() <= limit
            && !self.blocked(position, radius)
            && [
                Vec2::ZERO,
                Vec2::new(radius, 0.),
                Vec2::new(-radius, 0.),
                Vec2::new(0., radius),
                Vec2::new(0., -radius),
            ]
            .into_iter()
            .all(|offset| self.floor(position + offset).is_some())
    }

    /// Preserve the requested point when valid; otherwise search toward known
    /// ground. This does not invent floor inside WMO holes or consume RNG.
    fn grounded_spawn_near(&self, desired: Vec2, fallback: Vec2, radius: f32) -> Option<Vec2> {
        (0..=64)
            .map(|step| desired + (fallback - desired) * (step as f32 / 64.))
            .find(|&point| self.can_place_actor(point, radius))
    }

    fn add_enemy(&mut self, position: Vec2, spec: &EnemyArchetype) -> EntityId {
        let id = self.serial();
        let minute = self.elapsed() / 60.0;
        let zone = self.config.zone_multiplier * self.config.run_multiplier;
        let hp_curve = 1.0
            + 0.10 * minute
            + 0.036 * minute.powi(2)
            + if spec.elite { 0.00594 } else { 0.00704 } * minute.powi(3);
        // SHA0258 14594e308..33a: the harder zones gain this late-run
        // health factor on ordinary/elite spawns, capped at minute twenty.
        let late_health =
            1.0 + self.config.region_id.late_hp_factor() * (minute / 20.0).clamp(0.0, 1.0).powi(2);
        let hp = spec.hp * if spec.elite { 4.8 } else { 4.95 } * hp_curve * zone * late_health;
        let damage_curve = 1.0 + 0.07 * minute + 0.015 * minute.powi(2) + 0.0002 * minute.powi(3);
        let damage = spec.damage * if spec.elite { 1.0 } else { 1.25 } * damage_curve * zone.sqrt();
        self.enemies.push(Enemy {
            summoned_by: None,
            id,
            position,
            hp,
            max_hp: hp,
            radius: spec.radius,
            boss: false,
            boss_id: None,
            archetype_id: spec.id,
            elite: spec.elite,
            speed: spec.speed * 1.05,
            damage,
            xp: spec.xp,
            spawn_cost: spec.spawn_cost,
            attack_cd: 0.5 * spec.attack_interval,
            attack_interval: spec.attack_interval,
            attack_range: spec.attack_range,
            ranged: spec.ranged,
            casting_until: None,
            root: 0.0,
            slow: 0.0,
            slow_mult: 1.0,
            polymorph_until: 0,
        });
        id
    }

    fn add_boss(&mut self, position: Vec2, spec: &BossEncounter) -> EntityId {
        let id = self.serial();
        let zone = self.config.zone_multiplier * self.config.run_multiplier;
        let hp = spec.hp * 5.75 * zone;
        self.enemies.push(Enemy {
            summoned_by: None,
            id,
            position,
            hp,
            max_hp: hp,
            radius: spec.radius,
            boss: true,
            boss_id: Some(spec.id),
            archetype_id: spec.id.original_id(),
            elite: false,
            speed: spec.speed,
            damage: spec.damage * zone.sqrt(),
            xp: spec.xp,
            spawn_cost: 0.0,
            attack_cd: 1.0,
            attack_interval: spec.attack_interval,
            attack_range: spec.attack_range,
            ranged: None,
            casting_until: None,
            root: 0.0,
            slow: 0.0,
            slow_mult: 1.0,
            polymorph_until: 0,
        });
        id
    }

    fn move_enemies(&mut self) {
        // Community enemies.rs uses 3-unit spatial cells. BTreeMap and ID order replace
        // randomized HashMap traversal so the core has a stable summation order.
        const CELL: f32 = 3.0;
        let bodies: Vec<(Vec2, f32)> = self
            .enemies
            .iter()
            .map(|e| (e.position, e.radius))
            .collect();
        let key = |p: Vec2| ((p.x / CELL).floor() as i32, (p.z / CELL).floor() as i32);
        let mut grid: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (i, &(p, _)) in bodies.iter().enumerate() {
            grid.entry(key(p)).or_default().push(i);
        }
        // A lethal enemy attack may consume a Soulstone and kill actors in the
        // revival pulse. Keep the original spatial snapshot, but resolve every
        // actor by stable identity after those removals instead of reusing indices.
        let actors: Vec<_> = self.enemies.iter().map(|e| e.id).collect();
        for (body_index, actor) in actors.into_iter().enumerate() {
            let Some(i) = self.enemies.iter().position(|e| e.id == actor) else {
                continue;
            };
            if self.talent_stunned(actor) {
                // Stun suspends both movement and attacking; root only stops
                // movement. Other timed controls continue to expire during it.
                let e = &mut self.enemies[i];
                e.root = (e.root - FIXED_DT).max(0.0);
                e.slow = (e.slow - FIXED_DT).max(0.0);
                if e.slow == 0.0 {
                    e.slow_mult = 1.0;
                }
                continue;
            }
            if self.class_move_feared(actor) {
                continue;
            }
            if self.move_dormant_guardian(actor) {
                continue;
            }
            if self.boss_movement_locked(actor) || self.guardian_movement_locked(actor) {
                continue;
            }
            if self.enemies[i].polymorph_until > self.ticks {
                let angle = self.enemies[i].id as f32 * 2.399963 + (self.ticks / 90) as f32 * 1.2;
                let old = self.enemies[i].position;
                self.enemies[i].position = self.collide(
                    old,
                    old + Vec2::new(angle.cos(), angle.sin()) * (1.5 * FIXED_DT),
                    self.enemies[i].radius,
                );
                continue;
            }
            let damage_mult = self.enemy_damage_multiplier(self.enemies[i].id);
            let speed_mult = self.enemy_speed_multiplier(self.enemies[i].id);
            let (position, radius) = bodies[body_index];
            let (cx, cz) = key(position);
            let mut shove = Vec2::ZERO;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cell) = grid.get(&(cx + dx, cz + dz)) {
                        for &j in cell {
                            if body_index == j {
                                continue;
                            }
                            let (other, other_radius) = bodies[j];
                            let delta = position - other;
                            let distance = delta.length();
                            if distance > 1e-4 && distance < radius + other_radius {
                                shove += delta / distance * (radius + other_radius - distance);
                            } else if distance <= 1e-4 {
                                shove +=
                                    Vec2::new((body_index as f32).sin(), (body_index as f32).cos())
                                        * 0.1;
                            }
                        }
                    }
                }
            }
            let e = &mut self.enemies[i];
            e.attack_cd -= FIXED_DT;
            e.root = (e.root - FIXED_DT).max(0.0);
            e.slow = (e.slow - FIXED_DT).max(0.0);
            if e.slow == 0.0 {
                e.slow_mult = 1.0;
            }
            let delta = self.position - e.position;
            let contact = delta.length() <= e.attack_range;
            let in_cast_range = e
                .ranged
                .is_some_and(|ranged| delta.length() <= ranged.range);
            let mut attack = false;
            if let Some(end) = e.casting_until {
                if self.ticks >= end {
                    e.casting_until = None;
                    attack = in_cast_range;
                }
            } else if let Some(ranged) = e.ranged {
                if in_cast_range && e.attack_cd <= 0.0 {
                    e.casting_until = Some(self.ticks + seconds_to_ticks(ranged.cast_time));
                    e.attack_cd = e.attack_interval;
                    self.events.push(Event::EnemyCastStarted {
                        id: e.id,
                        spell_id: ranged.spell_id,
                        position: e.position,
                        target: self.position,
                        cast_time: ranged.cast_time,
                    });
                }
            } else if contact && e.attack_cd <= 0.0 {
                attack = true;
                e.attack_cd = e.attack_interval;
            }
            let movement =
                if !contact && !in_cast_range && e.casting_until.is_none() && e.root == 0.0 {
                    delta.normalized() * (e.speed * speed_mult * e.slow_mult * FIXED_DT)
                } else {
                    Vec2::ZERO
                };
            let desired = e.position + movement + shove * (FIXED_DT * 8.0).min(0.5);
            let old = e.position;
            let damage = e.damage * damage_mult;
            let mut next = self.collide(old, desired, radius);
            // The greybox has solid obstacles; deterministic sidestepping prevents the
            // direct pursuit from remaining pinned to the middle of a rectangular wall.
            if movement.length_squared() > 0.0 && (next - old).length_squared() < 1e-6 {
                let dir = delta.normalized();
                let side = if body_index % 2 == 0 { 1.0 } else { -1.0 };
                next = self.collide(
                    old,
                    old + Vec2::new(-dir.z, dir.x) * (side * self.enemies[i].speed * FIXED_DT),
                    radius,
                );
            }
            self.enemies[i].position = next;
            if attack && damage > 0.0 {
                self.events.push(Event::EnemyAttack {
                    id: self.enemies[i].id,
                    position: self.enemies[i].position,
                    damage,
                });
                let source = self.enemies[i].id;
                // Source reflects raw incoming melee damage before reduction/absorb.
                self.amulet_melee_reflect(source, damage);
                self.receive_damage(damage, source);
                if self.hp == 0.0 {
                    return;
                }
            }
        }
    }

    fn roll_damage(&mut self, damage: f32) -> (f32, bool) {
        let gear = self.bonuses();
        let crit = self.rng.f32() < (0.05 + gear.crit_chance).min(1.0);
        (
            damage * if crit { 2.0 + gear.crit_damage } else { 1.0 },
            crit,
        )
    }

    fn tick_areas(&mut self, hits: &mut Vec<Hit>) {
        let mut pulses = Vec::new();
        for area in &mut self.areas {
            // Source ground spells start at +.25s, have an exact pulse count,
            // and expire .30s after the effective duration. Deriving each pulse
            // deadline from its index avoids cumulative interval-rounding drift.
            if area.age_ticks >= area.lifetime_ticks {
                continue;
            }
            let next_pulse =
                seconds_to_ticks(0.25 + area.pulses_fired as f32 * area.pulse_interval_seconds);
            if area.pulses_fired < area.pulse_count && u64::from(area.age_ticks) >= next_pulse {
                pulses.push((area.skill, area.position, area.radius, area.damage));
                area.pulses_fired += 1;
            }
            area.age_ticks += 1;
            area.remaining = (area.duration - area.age_ticks as f32 / 60.0).max(0.0);
        }
        for (skill, position, radius, damage) in pulses {
            let targets: Vec<_> = self
                .enemies
                .iter()
                .filter(|e| e.position.distance(position) <= radius + e.radius)
                .map(|e| e.id)
                .collect();
            for target in targets {
                let (damage, critical) = self.roll_damage(damage);
                hits.push(Hit {
                    attack_id: None,
                    target,
                    skill,
                    damage,
                    critical,
                });
            }
        }
        self.areas.retain(|a| a.age_ticks < a.lifetime_ticks);
    }

    fn tick_projectiles(&mut self, hits: &mut Vec<Hit>) {
        for projectile in &mut self.projectiles {
            projectile.remaining -= FIXED_DT;
            if !projectile.released && projectile.remaining <= projectile.total {
                projectile.released = true;
                // A queued missile joins the projectile snapshot when released.
                // It is not a second spell cast: replaying Cast here restarted
                // the character gesture and caster kit four times per volley.
            }
        }
        self.projectiles.retain(|p| {
            if p.remaining <= 0.0 {
                let impact = self
                    .enemies
                    .iter()
                    .find(|e| e.id == p.target)
                    .map_or(p.target_position, |e| e.position);
                if p.skill == SkillId::FireBlast
                    && self.enemies.iter().any(|enemy| enemy.id == p.target)
                {
                    self.events.push(Event::Cast {
                        skill: p.skill,
                        origin: p.origin,
                        target: impact,
                        radius: 0.0,
                        duration: 0.5,
                    });
                }
                for enemy in &self.enemies {
                    if enemy.id == p.target
                        || (p.radius > 0.0
                            && enemy.position.distance(impact) <= p.radius + enemy.radius)
                    {
                        hits.push(Hit {
                            attack_id: None,
                            target: enemy.id,
                            skill: p.skill,
                            damage: p.damage,
                            critical: p.critical,
                        });
                    }
                }
                false
            } else {
                true
            }
        });
    }

    fn apply_queued_hits(&mut self, hits: Vec<Hit>) {
        for hit in hits {
            self.apply_hit(hit);
        }
        for (attack_id, (skill, hits)) in std::mem::take(&mut self.warrior.attack_outcomes) {
            self.events.push(Event::MeleeAttackResolved {
                attack_id,
                skill,
                hits,
            });
        }
    }

    fn apply_hit(&mut self, hit: Hit) {
        self.apply_hit_from(hit, None);
    }

    fn apply_hit_from(&mut self, hit: Hit, summon: Option<(EntityId, u32, bool)>) {
        self.apply_hit_resolved(hit, summon, false);
    }

    fn apply_periodic_hit(&mut self, hit: Hit) {
        self.apply_hit_resolved(hit, None, true);
    }

    fn apply_hit_resolved(
        &mut self,
        hit: Hit,
        summon: Option<(EntityId, u32, bool)>,
        periodic: bool,
    ) {
        let attack = hit.attack_id;
        let pet = summon.is_some_and(|(_, _, pet)| pet);
        let mut hit = if pet {
            self.class_adjust_summon_hit(hit)
        } else {
            self.class_adjust_hit(self.warrior_adjust_hit(self.talent_adjust_hit(hit)))
        };
        hit.damage = self.ward_adjusted_damage(hit.target, hit.damage);
        let Some(i) = self.enemies.iter().position(|e| e.id == hit.target) else {
            return;
        };
        let popped = (self.enemies[i].polymorph_until > self.ticks)
            .then(|| (self.enemies[i].position, self.enemies[i].max_hp));
        self.enemies[i].polymorph_until = 0;
        let enemy = &mut self.enemies[i];
        let talent_position = enemy.position;
        let talent_max_hp = enemy.max_hp;
        let talent_killed = enemy.hp <= hit.damage;
        enemy.hp = (enemy.hp - hit.damage).max(0.0);
        let definition = hit.skill.definition();
        if !pet && definition.status == 1 {
            enemy.slow = enemy.slow.max(definition.status_duration);
            enemy.slow_mult = enemy.slow_mult.min(if enemy.boss {
                0.75
            } else {
                1.0 - definition.status_amount
            });
        } else if !pet && definition.status == 2 {
            enemy.root = enemy
                .root
                .max(definition.status_amount * if enemy.boss { 0.3 } else { 1.0 });
        }
        self.damage_done += f64::from(hit.damage);
        self.events
            .push(if let Some((summon, spell_id, _)) = summon {
                Event::SummonHit {
                    summon,
                    spell_id,
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                }
            } else if periodic {
                Event::PeriodicHit {
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                    skill: hit.skill,
                }
            } else {
                Event::Hit {
                    target: enemy.id,
                    position: enemy.position,
                    damage: hit.damage,
                    critical: hit.critical,
                    skill: hit.skill,
                }
            });
        if let Some((_, outcomes)) = attack.and_then(|id| self.warrior.attack_outcomes.get_mut(&id))
        {
            outcomes.push(MeleeHitOutcome {
                target: enemy.id,
                position: enemy.position,
                creature_source_id: enemy
                    .boss_id
                    .map_or(enemy.archetype_id, |id| id.original_id()),
                damage: hit.damage,
                critical: hit.critical,
            });
        }
        self.resolve_enemy_death(i);
        if !pet {
            self.talent_on_hit(hit, talent_position, talent_max_hp, talent_killed);
            self.warrior_on_hit(hit, talent_position, talent_max_hp, talent_killed);
            self.class_on_hit(hit, talent_position, talent_max_hp, talent_killed);
        }
        self.amulet_after_hit(hit.target, talent_position, hit.damage, hit.critical);
        if !pet {
            self.spell_amulet_after_hit(hit, talent_position, talent_max_hp, talent_killed);
        }
        let life = self.bonuses().lifesteal;
        self.hp = (self.hp + hit.damage * life).min(self.max_hp());
        if let Some((position, max_hp)) = popped {
            self.pop_polymorph(position, max_hp);
        } else if hit.skill != SkillId::Polymorph {
            self.try_polymorph(hit.target);
        }
    }

    /// Shared settlement for ordinary spells and non-mage damage such as the
    /// Soulstone pulse. The caller's index is only used before any actor removal.
    fn resolve_enemy_death(&mut self, i: usize) {
        if self.enemies.get(i).is_none_or(|enemy| enemy.hp > 0.0) {
            return;
        }
        let dead = self.enemies.remove(i);
        self.kills += 1;
        // Source Game+0x7a0 includes the elite flag on lair guardians;
        // Game+0x7a4 records their additional guardian identity separately.
        if dead.elite {
            self.elite_kills = self.elite_kills.saturating_add(1);
        }
        if let Some(boss) = self
            .bosses
            .iter_mut()
            .find(|boss| boss.entity_id == Some(dead.id))
        {
            boss.defeated = true;
        }
        let xp = if dead.boss {
            dead.xp + 20.0 * self.bosses.iter().filter(|boss| boss.defeated).count() as f32
        } else if dead.elite {
            dead.xp
        } else {
            self.kill_activity += dead.spawn_cost;
            let raw = dead.xp * 1.65 / (self.config.enemy_density / 100.0).max(0.01);
            raw.floor()
                + if self.rng.f32() < raw.fract() {
                    1.0
                } else {
                    0.0
                }
        };
        self.events.push(Event::EnemyDied {
            id: dead.id,
            position: dead.position,
            boss: dead.boss,
            boss_id: dead.boss_id,
            archetype_id: dead.archetype_id,
        });
        if !self.guardian_enemy_died(dead.id, dead.position) {
            self.equipment_enemy_died(dead.position, dead.elite, dead.boss_id);
            self.drop_xp(dead.position, xp);
        }
        self.hp = (self.hp + self.bonuses().heal_on_kill).min(self.max_hp());
        self.amulet_enemy_died(&dead);
    }

    fn drop_xp(&mut self, position: Vec2, xp: f32) {
        if xp <= 0.0 {
            return;
        }
        if self.gems.iter().filter(|gem| !gem.pulled).count() >= 45 {
            if let Some(nearest) = self
                .gems
                .iter_mut()
                .filter(|gem| !gem.pulled)
                .min_by(|a, b| {
                    a.position
                        .distance(position)
                        .total_cmp(&b.position.distance(position))
                        .then(a.id.cmp(&b.id))
                })
            {
                nearest.xp += xp;
            }
            return;
        }
        let id = self.serial();
        self.gems.push(Gem {
            id,
            position,
            xp,
            pulled: false,
            spawned_tick: self.ticks,
            arrival_tick: None,
        });
    }

    fn collect_gems(&mut self) {
        let magnet = self.magnet();
        let mut collected = Vec::new();
        for gem in &mut self.gems {
            let delta = self.position - gem.position;
            let distance = delta.length();
            let automatic = self.ticks.saturating_sub(gem.spawned_tick) > 360;
            if !gem.pulled && (distance <= magnet || automatic) {
                gem.pulled = true;
                let duration = (distance / if automatic { 32.0 } else { 24.0 }).max(0.12);
                gem.arrival_tick = Some(self.ticks + seconds_to_ticks(duration));
            }
            if !gem.pulled {
                continue;
            }
            let arrival = gem.arrival_tick.unwrap_or(self.ticks);
            if self.ticks >= arrival {
                collected.push((gem.id, gem.xp));
                continue;
            }
            // Rendering follows the current hero toward the authoritative
            // arrival deadline; collection never depends on this interpolation.
            gem.position += delta * (1.0 / (arrival - self.ticks) as f32);
        }
        for (id, raw) in collected {
            let xp = (raw * self.config.xp_rate * (1.0 + self.bonuses().experience))
                .round()
                .max(1.0);
            self.xp += xp;
            self.events.push(Event::GemCollected { id, xp });
            self.gems.retain(|g| g.id != id);
        }
        while self.level < MAX_HERO_LEVEL && self.xp >= xp_to_next(self.level) {
            self.xp -= xp_to_next(self.level);
            self.level += 1;
            self.hp = (self.hp + self.max_hp() * 0.20).min(self.max_hp());
            self.pending_levels += 1;
            self.events.push(Event::LevelUp { level: self.level });
        }
        if self.level == MAX_HERO_LEVEL {
            self.xp = self.xp.min(xp_to_next(self.level));
        }
        if self.pending_levels > 0 {
            self.phase = Phase::LevelUp;
            self.clear_held_movement();
            self.jump_pending = false;
            self.roll_offer();
        }
    }

    fn roll_offer(&mut self) {
        // Original client text specifies three class spells: an unknown spell
        // consumes a slot; an owned spell gains a rank. Selection weights remain
        // explicit slice balance until the original executable is characterized.
        let mut pool: Vec<(SkillId, f32)> = self
            .config
            .class_id
            .skills()
            .iter()
            .filter(|id| self.skill_levels[id.index()] < MAX_SKILL_LEVEL)
            .filter(|id| {
                self.skill_levels[id.index()] > 0 || self.skill_order.len() < MAX_SPELL_SLOTS
            })
            .map(|&id| {
                (
                    id,
                    if self.skill_levels[id.index()] == 0 {
                        1.0
                    } else {
                        1.2
                    },
                )
            })
            .collect();
        let mut choices = Vec::new();
        while choices.len() < 3 && !pool.is_empty() {
            let total: f32 = pool.iter().map(|(_, weight)| weight).sum();
            let mut pick = self.rng.f32() * total;
            let mut index = pool.len() - 1;
            for (i, (_, weight)) in pool.iter().enumerate() {
                if pick < *weight {
                    index = i;
                    break;
                }
                pick -= weight;
            }
            let id = pool.swap_remove(index).0;
            let quality = quality_from_roll(
                quality_weights(self.level, self.bonuses().luck, 0.0),
                self.rng.f32(),
            );
            let rarity = [
                UpgradeRarity::Common,
                UpgradeRarity::Uncommon,
                UpgradeRarity::Rare,
                UpgradeRarity::Epic,
                UpgradeRarity::Legendary,
            ][quality as usize];
            let mut traits = self.available_traits(id);
            for i in (1..traits.len()).rev() {
                let pick = (self.rng.next() % (i as u64 + 1)) as usize;
                traits.swap(i, pick);
            }
            traits.truncate(if rarity == UpgradeRarity::Legendary {
                2
            } else {
                1
            });
            choices.push(self.describe_traits(UpgradeKind::Skill(id), rarity, &traits));
        }
        if choices.is_empty() {
            choices.push(self.describe_with_rarity(UpgradeKind::Heal, UpgradeRarity::Common));
        }
        self.offer_revision = self.offer_revision.wrapping_add(1);
        self.offer = Some(UpgradeOffer {
            revision: self.offer_revision,
            choices,
        });
        self.events.push(Event::OfferChanged {
            revision: self.offer_revision,
        });
    }

    fn describe_with_rarity(&self, kind: UpgradeKind, rarity: UpgradeRarity) -> UpgradeChoice {
        self.describe_traits(kind, rarity, &[UpgradeTrait::Damage])
    }

    fn available_traits(&self, id: SkillId) -> Vec<UpgradeTrait> {
        let i = id.index();
        id.definition()
            .upgrade_tags
            .iter()
            .filter_map(|tag| match tag {
                0 => Some(UpgradeTrait::Damage),
                1 if self.skill_cooldown_mult[i] > 0.20001 => Some(UpgradeTrait::Cooldown),
                2 if self.skill_target_count[i] < id.definition().targets.max(1) + 12 => {
                    Some(UpgradeTrait::Targets)
                }
                3 if self.skill_area_bonus[i] < 3.9999 => Some(UpgradeTrait::Area),
                4 if self.skill_duration_bonus[i] < 4.9999 => Some(UpgradeTrait::Duration),
                _ => None,
            })
            .collect()
    }

    fn describe_traits(
        &self,
        kind: UpgradeKind,
        rarity: UpgradeRarity,
        traits: &[UpgradeTrait],
    ) -> UpgradeChoice {
        let mut choice = UpgradeChoice {
            kind,
            title: String::new(),
            description: String::new(),
            title_zh: String::new(),
            description_zh: String::new(),
            rarity,
            action: UpgradeAction::Recover,
            current_level: 0,
            next_level: 0,
            max_level: 0,
            damage_bonus: 0.0,
            preview: None,
            trait_effects: vec![],
        };
        if let UpgradeKind::Skill(id) = kind {
            let current = self.skill(id);
            let next_level = if current.level == 0 {
                1
            } else {
                current.level.saturating_add(traits.len() as u32)
            };
            let i = id.index();
            let q = rarity as usize;
            let mut damage_multiplier = if current.level == 0 {
                1.0 + rarity.learning_bonus()
            } else {
                1.0
            };
            if current.level > 0 {
                for (trait_index, &kind) in traits.iter().enumerate() {
                    let bonus = match kind {
                        UpgradeTrait::Damage => {
                            rarity.damage_bonus() / (1.0 + 0.5 * self.skill_damage_traits[i] as f32)
                        }
                        UpgradeTrait::Cooldown => {
                            ((self.skill_cooldown_mult[i] - 0.2) / 0.8).max(0.0)
                                * [0.07, 0.10, 0.13, 0.17, 0.23][q]
                        }
                        UpgradeTrait::Targets => [1.0_f32, 1.0, 1.0, 2.0, 2.0][q].min(
                            (id.definition().targets.max(1) + 12)
                                .saturating_sub(self.skill_target_count[i])
                                as f32,
                        ),
                        UpgradeTrait::Area => {
                            ((4.0 - self.skill_area_bonus[i]) * 0.25).max(0.0)
                                * [0.12, 0.18, 0.25, 0.35, 0.50][q]
                        }
                        UpgradeTrait::Duration => {
                            ((5.0 - self.skill_duration_bonus[i]) / 5.0).max(0.0)
                                * [0.15, 0.22, 0.30, 0.40, 0.60][q]
                        }
                    };
                    if kind == UpgradeTrait::Damage {
                        damage_multiplier *= 1.0 + bonus;
                    }
                    let rank = current.level.saturating_add(trait_index as u32 + 1);
                    damage_multiplier *= 1.0 + 0.04 / (1.0 + 0.125 * rank.saturating_sub(2) as f32);
                    choice
                        .trait_effects
                        .push(UpgradeTraitEffect { kind, bonus });
                }
            }
            let bonus = damage_multiplier - 1.0;
            let mut next = self.skill_at_bonus(
                id,
                next_level,
                (1.0 + current.damage_bonus) * damage_multiplier - 1.0,
            );
            for effect in &choice.trait_effects {
                match effect.kind {
                    UpgradeTrait::Damage => {}
                    UpgradeTrait::Cooldown => {
                        next.cooldown = current.cooldown / self.skill_cooldown_mult[i]
                            * (self.skill_cooldown_mult[i] - effect.bonus).max(0.2)
                    }
                    UpgradeTrait::Targets => next.target_count += effect.bonus as u32,
                    UpgradeTrait::Area => {
                        if id == SkillId::ConeOfCold {
                            next.range = current.range / (1.0 + self.skill_area_bonus[i])
                                * (1.0 + self.skill_area_bonus[i] + effect.bonus);
                        }
                        next.radius = current.radius / (1.0 + self.skill_area_bonus[i])
                            * (1.0 + self.skill_area_bonus[i] + effect.bonus)
                    }
                    UpgradeTrait::Duration => {
                        next.duration = current.duration / (1.0 + self.skill_duration_bonus[i])
                            * (1.0 + self.skill_duration_bonus[i] + effect.bonus)
                    }
                }
            }
            choice.title_zh = id.definition().name_zh.into();
            let learn = current.level == 0;
            choice.action = if learn {
                UpgradeAction::LearnSkill
            } else {
                UpgradeAction::EnhanceSkill
            };
            choice.current_level = current.level;
            choice.next_level = next.level;
            choice.max_level = MAX_SKILL_LEVEL;
            choice.damage_bonus = bonus;
            choice.preview = Some(next.clone());
            choice.title = format!("{} {} -> {}", id.name(), current.level, next.level);
            let mut lines = if learn {
                vec![
                    format!("伤害：{:.1}", next.damage),
                    format!("冷却：{:.2} 秒", next.cooldown),
                ]
            } else {
                vec![
                    format!("伤害：{:.1} → {:.1}", current.damage, next.damage),
                    format!("冷却：{:.2} → {:.2} 秒", current.cooldown, next.cooldown),
                ]
            };
            if matches!(
                id,
                SkillId::Fireball
                    | SkillId::Frostbolt
                    | SkillId::FireBlast
                    | SkillId::ArcaneMissiles
                    | SkillId::Pyroblast
            ) {
                if learn {
                    lines.push(format!("目标数量：{}", next.target_count));
                } else if current.target_count != next.target_count {
                    lines.push(format!(
                        "目标数量：{} → {}",
                        current.target_count, next.target_count
                    ));
                }
            }
            for (label, before, after, unit) in [
                ("半径", current.radius, next.radius, "码"),
                ("持续", current.duration, next.duration, "秒"),
            ] {
                if after > 0.0 {
                    lines.push(if learn {
                        format!("{label}：{after:.2} {unit}")
                    } else {
                        format!("{label}：{before:.2} → {after:.2} {unit}")
                    });
                }
            }
            if bonus > 0.0 {
                lines.push(format!("品质加成：+{:.0}% 伤害", bonus * 100.0));
            }
            for effect in &choice.trait_effects {
                if effect.kind != UpgradeTrait::Damage {
                    lines.push(format!("强化{}", effect.kind.label_zh()));
                }
            }
            if id == SkillId::IceBarrier {
                lines.retain(|line| !line.starts_with("伤害") && !line.starts_with("持续"));
                lines.insert(
                    0,
                    format!(
                        "吸收 {:.0} 伤害（生命上限 {:.0}%）\n护盾破碎后重新施放。",
                        next.absorb,
                        100.0 * next.absorb / self.max_hp()
                    ),
                );
            } else if id == SkillId::Polymorph {
                // Keep the exact mechanic and preview numbers without repeating
                // the same damage cap in both prose and the numeric row.
                if let Some(damage) = lines.first_mut() {
                    *damage = damage.replace("伤害：", "爆炸上限：");
                }
                lines.insert(
                    0,
                    "命中12%变羊：最多3只、10秒。\n再受击爆炸：敌人最大生命的15%。首领免疫。"
                        .into(),
                );
            } else if id == SkillId::ArcaneMissiles {
                lines.insert(0, "优先集中攻击首领/精英；目标不足可重复命中。".into());
            } else if id == SkillId::ConeOfCold {
                lines.insert(0, format!("前方120°、{:.1}码：伤害并减速。", next.range));
            }
            choice.description_zh = lines.join("\n");
            choice.description = format!(
                "Damage {:.1} -> {:.1}\nCooldown {:.2}s -> {:.2}s\nQuality bonus +{:.0}% damage",
                current.damage,
                next.damage,
                current.cooldown,
                next.cooldown,
                bonus * 100.0
            );
        } else {
            choice.title = "Second Wind".into();
            choice.description = "All spells are mastered; restore full health".into();
            choice.title_zh = "恢复生命".into();
            choice.description_zh = format!(
                "所有法术已满级\n生命：{:.0} → {:.0}",
                self.hp,
                self.max_hp()
            );
        }
        choice
    }

    fn finish(&mut self, won: bool) {
        self.settle_talents(won);
        self.phase = if won { Phase::Won } else { Phase::Lost };
        self.clear_held_movement();
        self.jump_pending = false;
        self.jump.horizontal_velocity = Vec2::ZERO;
        self.air_direction_set = true;
        self.accumulator = 0.0;
        self.offer = None;
        self.result = Some(RunResult {
            won,
            elapsed: self.elapsed(),
            level: self.level,
            kills: self.kills,
            damage_done: self.damage_done,
            damage_taken: self.damage_taken,
            gold_earned: self.loot.gold_earned,
            caches_opened: self.loot.caches_opened,
            gear_drops: self.loot.run_gear_drops.clone(),
            new_gear_drops: self.loot.new_gear_drops.clone(),
            elite_kills: self.elite_kills,
            guardian_kills: self.guardians.kills,
            boss_defeated: self.boss_defeated(),
            bosses_defeated: self.bosses.iter().filter(|boss| boss.defeated).count() as u32,
            bosses_total: self.bosses.len() as u32,
        });
        self.events.push(Event::RunEnded { won });
    }

    fn blocked(&self, point: Vec2, radius: f32) -> bool {
        self.config.obstacles.iter().any(|o| {
            let nearest = Vec2::new(
                point
                    .x
                    .clamp(o.center.x - o.half_size.x, o.center.x + o.half_size.x),
                point
                    .z
                    .clamp(o.center.z - o.half_size.z, o.center.z + o.half_size.z),
            );
            (point - nearest).length_squared() < radius * radius
        })
    }

    fn collide(&self, old: Vec2, desired: Vec2, radius: f32) -> Vec2 {
        let limit = (self.config.arena_half_size - radius).max(0.0);
        let desired = Vec2::new(
            desired.x.clamp(-limit, limit),
            desired.z.clamp(-limit, limit),
        );
        let mut result = old;
        let x = Vec2::new(desired.x, old.z);
        if !self.blocked(x, radius) {
            result.x = x.x;
        }
        let z = Vec2::new(result.x, desired.z);
        if !self.blocked(z, radius) {
            result.z = z.z;
        }
        result.x = result.x.clamp(-limit, limit);
        result.z = result.z.clamp(-limit, limit);
        result
    }

    /// Rules fingerprint. It excludes the presentation event queue: draining visual events
    /// cannot change deterministic replay. Includes RNG, pending work and current offers.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fingerprint(0xcbf2_9ce4_8422_2325);
        h.u64(self.config.class_id.raw() as u64);
        h.u64(self.config.region_id.raw() as u64);
        self.warrior.fingerprint(&mut h);
        for value in [
            self.config.arena_half_size,
            self.config.victory_seconds,
            self.config.enemy_density,
            self.config.spawn_radius,
            self.config.hero_hp,
            self.config.hero_speed,
            self.config.xp_rate,
            self.config.zone_multiplier,
            self.config.run_multiplier,
        ] {
            h.f32(value);
        }
        for boss in &self.config.bosses {
            h.u64(boss.id as u64);
            for value in [
                boss.spawn_seconds,
                boss.hp,
                boss.damage,
                boss.speed,
                boss.radius,
                boss.attack_interval,
                boss.attack_range,
                boss.xp,
            ] {
                h.f32(value);
            }
            h.u64(boss.final_boss as u64);
        }
        h.u64(0xff10);
        for enemy in &self.config.enemy_types {
            h.u64(enemy.id as u64);
            for value in [
                enemy.hp,
                enemy.damage,
                enemy.attack_interval,
                enemy.attack_range,
                enemy.speed,
                enemy.radius,
                enemy.xp,
                enemy.spawn_cost,
                enemy.first_seconds,
            ] {
                h.f32(value);
            }
            h.u64(enemy.elite as u64);

            if let Some(ranged) = enemy.ranged {
                h.u64(ranged.spell_id as u64);
                h.f32(ranged.range);
                h.f32(ranged.cast_time);
            } else {
                h.u64(0);
            }
        }
        h.u64(0xff11);
        h.u64(self.config.max_enemies as u64);
        h.f32(self.config.battlefield_radius.unwrap_or(0.0));
        h.u64(self.ground.fingerprint);
        h.vec(self.config.start_position);
        for obstacle in &self.config.obstacles {
            h.vec(obstacle.center);
            h.vec(obstacle.half_size);
        }
        h.u64(0xff00);
        h.u64(self.seed);
        h.u64(self.run_id);
        h.u64(self.rng.0);
        h.u64(self.phase as u64);
        h.u64(self.ticks);
        h.u64(self.accumulator.to_bits());
        h.u64(self.next_id);
        h.u64(self.offer_revision);
        h.u64(u64::from(self.rerolls_remaining));
        h.u64(self.pending_levels as u64);
        h.vec(self.movement);
        h.u64(self.locomotion.active as u64);
        h.f32(self.locomotion.facing);
        h.f32(self.locomotion.forward);
        h.f32(self.locomotion.strafe);
        h.f32(self.locomotion.turn);
        h.u64(self.locomotion.walking as u64);
        h.u64(self.locomotion.turning as u64);
        h.vec(self.locomotion.velocity);
        h.f32(self.locomotion.speed);
        h.vec(self.position);
        h.f32(self.ground_y);
        h.f32(self.feet_y);
        h.f32(self.jump.height);
        h.f32(self.jump.vertical_speed);
        h.vec(self.jump.horizontal_velocity);
        h.u64(self.jump.airborne as u64);
        h.f32(self.jump.elapsed);
        h.f32(self.jump.launch_y);
        h.f32(self.jump.launch_speed);
        h.u64(self.jump.falling_far as u64);
        h.u64(self.jump.sequence);
        h.u64(self.jump_pending as u64);
        h.u64(self.air_direction_set as u64);
        h.f32(self.hp);
        h.f32(self.hero_shield);
        h.u64(self.level as u64);
        h.f32(self.xp);
        for level in self.skill_levels {
            h.u64(level as u64);
        }
        for cd in self.cooldowns {
            h.f32(cd);
        }
        h.u64(self.waiting_for_movement as u64);
        for skill in &self.skill_order {
            h.u64(skill.index() as u64);
        }
        h.u64(0xff04);
        for rarity in self.skill_rarities {
            h.u64(rarity as u64);
        }
        for bonus in self.skill_damage_bonus {
            h.f32(bonus);
        }
        for count in self.skill_damage_traits {
            h.u64(u64::from(count));
        }
        for count in self.skill_target_count {
            h.u64(u64::from(count));
        }
        for mult in self.skill_cooldown_mult {
            h.f32(mult);
        }
        for bonus in self.skill_area_bonus {
            h.f32(bonus);
        }
        for bonus in self.skill_duration_bonus {
            h.f32(bonus);
        }
        h.u64(self.kills as u64);
        h.u64(self.damage_done.to_bits());
        h.u64(self.damage_taken.to_bits());
        h.u64(u64::from(self.elite_kills));
        h.u64(self.endless as u64);
        self.hash_talents(&mut h);
        self.classes.fingerprint(&mut h);
        self.hash_racial(&mut h);
        self.hash_runes(&mut h);
        for boss in &self.bosses {
            h.u64(boss.id as u64);
            h.u64(boss.spawned as u64);
            h.u64(boss.defeated as u64);
            h.u64(boss.entity_id.unwrap_or(0));
            h.u64(boss.final_boss as u64);
        }
        h.u64(self.spawn_budget.to_bits());
        h.u64(self.next_elite_tick);
        h.f32(self.kill_activity);
        for enemy in &self.enemies {
            h.u64(enemy.id);
            h.vec(enemy.position);
            for v in [
                enemy.hp,
                enemy.max_hp,
                enemy.radius,
                enemy.speed,
                enemy.damage,
                enemy.xp,
                enemy.spawn_cost,
                enemy.attack_cd,
                enemy.attack_interval,
                enemy.attack_range,
                enemy.root,
                enemy.slow,
                enemy.slow_mult,
            ] {
                h.f32(v);
            }
            h.u64(enemy.boss as u64);
            h.u64(enemy.boss_id.map_or(0, |id| u64::from(id.original_id())));
            h.u64(enemy.archetype_id as u64);
            h.u64(enemy.summoned_by.unwrap_or(0));
            h.u64(enemy.elite as u64);
            h.u64(enemy.polymorph_until);
            h.u64(enemy.casting_until.unwrap_or(0));
            if let Some(ranged) = enemy.ranged {
                h.u64(u64::from(ranged.spell_id));
                h.f32(ranged.range);
                h.f32(ranged.cast_time);
            }
        }
        h.u64(0xff01);
        for gem in &self.gems {
            h.u64(gem.id);
            h.vec(gem.position);
            h.f32(gem.xp);
            h.u64(gem.pulled as u64);
            h.u64(gem.spawned_tick);
            h.u64(gem.arrival_tick.unwrap_or(u64::MAX));
        }
        h.u64(0xff02);
        for p in &self.projectiles {
            h.u64(p.id);
            h.u64(p.skill.index() as u64);
            h.f32(p.radius);
            h.u64(p.target);
            h.vec(p.origin);
            h.vec(p.target_position);
            for v in [p.remaining, p.total, p.damage] {
                h.f32(v);
            }
            h.u64(p.critical as u64);
            h.u64(p.released as u64);
        }
        h.u64(0xff03);
        for a in &self.areas {
            h.u64(a.id);
            h.u64(a.skill.index() as u64);
            h.vec(a.position);
            h.u64(u64::from(a.age_ticks));
            h.u64(u64::from(a.lifetime_ticks));
            h.f32(a.pulse_interval_seconds);
            h.u64(u64::from(a.pulse_count));
            h.u64(u64::from(a.pulses_fired));
            for v in [a.radius, a.remaining, a.duration, a.damage] {
                h.f32(v);
            }
        }
        if let Some(offer) = &self.offer {
            h.u64(offer.revision);
            for choice in &offer.choices {
                h.u64(kind_code(choice.kind));
                h.u64(choice.rarity as u64);
                h.f32(choice.damage_bonus);
                for effect in &choice.trait_effects {
                    h.u64(effect.kind as u64);
                    h.f32(effect.bonus);
                }
            }
        }
        h.u64(self.gear.fingerprint());
        h.u64(self.equipment.fingerprint());
        h.u64(self.loot.fingerprint());
        h.u64(self.amulet_runtime.fingerprint());
        h.u64(self.config.skip_unlocked as u64);
        self.hash_boss_hordes(&mut h);
        self.hash_guardians(&mut h);
        h.0
    }
}

fn initial_skill_levels(class: ClassId) -> [u32; crate::SKILL_STORAGE_COUNT] {
    let mut levels = [0; crate::SKILL_STORAGE_COUNT];
    levels[class.initial_skill().index()] = 1;
    levels
}
fn base_target_counts() -> [u32; crate::SKILL_STORAGE_COUNT] {
    std::array::from_fn(|i| SkillId::RUNTIME[i].definition().targets.max(1))
}

fn seconds_to_ticks(seconds: f32) -> u64 {
    // f32 values such as 0.1 can lie just above an exact frame; the tiny tolerance
    // rounds that encoding noise, while keeping real fractional-frame deadlines.
    (f64::from(seconds) * 60.0 - 0.0001).ceil().max(0.0) as u64
}

fn axis_sign(axis: f32) -> f32 {
    if axis == 0.0 {
        0.0
    } else {
        axis.signum()
    }
}

fn wrap_yaw(yaw: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    // Keep already-normalized setters exact, including default yaw 0.
    if yaw > -PI && yaw <= PI {
        yaw
    } else {
        PI - (PI - yaw).rem_euclid(TAU)
    }
}

// benilla player/mover.rs::fall_step: exact mean speed, including the portion
// before a terminal-velocity clamp. No frame-rate-dependent Euler drift.
fn fall_step(v0: f32, dt: f32) -> (f32, f32) {
    let unclamped = v0 - GRAVITY * dt;
    if unclamped >= -TERMINAL_FALL_SPEED {
        return (unclamped, 0.5 * (v0 + unclamped));
    }
    if v0 <= -TERMINAL_FALL_SPEED {
        return (-TERMINAL_FALL_SPEED, -TERMINAL_FALL_SPEED);
    }
    let t_c = (v0 + TERMINAL_FALL_SPEED) / GRAVITY;
    let displacement = 0.5 * (v0 - TERMINAL_FALL_SPEED) * t_c - TERMINAL_FALL_SPEED * (dt - t_c);
    (-TERMINAL_FALL_SPEED, displacement / dt)
}

struct Fingerprint(u64);
impl Fingerprint {
    fn u64(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
    }
    fn f32(&mut self, value: f32) {
        self.u64(u64::from(value.to_bits()));
    }
    fn vec(&mut self, value: Vec2) {
        self.f32(value.x);
        self.f32(value.z);
    }
}
fn kind_code(kind: UpgradeKind) -> u64 {
    match kind {
        UpgradeKind::Skill(id) => id.index() as u64,
        UpgradeKind::Heal => 0xffff,
    }
}

#[cfg(test)]
mod encounter_tests;
#[cfg(test)]
mod tests;
