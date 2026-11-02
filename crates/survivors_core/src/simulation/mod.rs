use menilla_movement::{mover::MoverState, wrap_yaw, BodyWorld, Capsule};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::ground::GroundSurface;
use crate::*;

mod amulet_runtime;
pub(crate) mod boss_horde;
mod classes;
use classes::warrior;
mod combat;
mod encounters;
pub mod equipment_runtime;
pub(crate) mod ground;
pub mod guardians;
mod melee;
mod movement;
mod readback;
mod spells;
mod upgrades;

mod racial_runtime;
mod rune_runtime;
mod talents_runtime;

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
    level: u32,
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
    /// Noncausal presentation provenance, never used by settlement or fingerprint.
    control_auras: Vec<ControlAura>,
    polymorph_until: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlKind {
    Slow,
    Root,
}
#[derive(Clone, Copy, Debug)]
struct ControlAura {
    spell_id: u32,
    kind: ControlKind,
    until: u64,
}
impl Enemy {
    fn note_control(&mut self, now: u64, spell_id: u32, kind: ControlKind, duration: f32) {
        if self.hp <= 0. || duration <= 0. {
            return;
        }
        self.control_auras.retain(|a| a.until > now);
        let until = now + seconds_to_ticks(duration);
        if let Some(aura) = self
            .control_auras
            .iter_mut()
            .find(|a| a.spell_id == spell_id && a.kind == kind)
        {
            aura.until = aura.until.max(until);
        } else {
            self.control_auras.push(ControlAura {
                spell_id,
                kind,
                until,
            });
        }
    }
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
    caster: ProjectileCaster,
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
    melee: melee::MeleeRuntime,
    warrior: warrior::WarriorRuntime,
    classes: classes::ClassRuntime,
    phase: Phase,
    run_id: u64,
    rng: Rng,
    movement: Vec2,
    locomotion: LocomotionSnapshot,
    position: Vec2,
    ground: GroundSurface,
    body_world: Arc<BodyWorld>,
    capsule: Capsule,
    mover: MoverState,
    swim_state: menilla_movement::swim::SwimState,
    swim_control: menilla_movement::swim::Control,
    liquid_subject: menilla_movement::liquid_world::LiquidSubject,
    hero_room_reach: Option<f32>,
    mover_ticks: u64,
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
    cooldown_revisions: [u64; crate::SKILL_STORAGE_COUNT],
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

    pub fn with_config(seed: u64, config: Config) -> Self {
        Self::with_config_observed(seed, config, |_| ())
    }

    /// The host may observe immutable geometry preparation with scoped guards.
    /// No clock or platform dependency is required by the simulation.
    pub fn with_config_observed<G>(
        seed: u64,
        mut config: Config,
        mut observe: impl FnMut(&'static str) -> G,
    ) -> Self {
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
        let ground_stage = observe("ground_index");
        config.ground_triangles.retain(crate::ground::valid);
        let ground = GroundSurface::new(&config.ground_triangles, config.arena_half_size);
        drop(ground_stage);
        let body_stage = observe("body_world");
        let body_world = BodyWorld::shared(&config.body_geometry)
            .expect("authored source body geometry must be valid");
        drop(body_stage);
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
            melee: Default::default(),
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
            body_world,
            capsule: Capsule::player(),
            mover: MoverState::default(),
            swim_state: Default::default(),
            swim_control: Default::default(),
            liquid_subject: Default::default(),
            hero_room_reach: None,
            mover_ticks: 0,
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
            cooldown_revisions: [0; crate::SKILL_STORAGE_COUNT],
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
        let spawn_stage = observe("spawn_support");
        simulation.position = simulation.collide(
            simulation.config.start_position,
            simulation.config.start_position,
            HERO_RADIUS,
        );
        simulation.ground_y = simulation.floor(simulation.position).unwrap_or(0.0);
        simulation.feet_y = simulation.ground_y;
        drop(spawn_stage);
        simulation.hp = simulation.max_hp();
        simulation
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Source body geometry fact supplied by the host; it changes neither the
    /// authoritative position nor the capsule, movement rules or input state.
    pub fn set_hero_room_reach(&mut self, reach: Option<f32>) {
        self.hero_room_reach = reach.filter(|value| value.is_finite());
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
            Command::CancelPitchHandoff => self.swim_control.mouse_pitch = None,
            Command::SwimControl(input) => {
                if input.mouse_pitch.is_some_and(|pitch| !pitch.is_finite()) {
                    return Err(CommandError::InvalidMovement);
                }
                self.swim_control = if self.phase == Phase::Playing {
                    // Render input can arrive before the next fixed step. Held
                    // controls update now; the latest handoff survives until
                    // move_hero consumes it once, or clear_held_movement cancels.
                    menilla_movement::swim::Control {
                        mouse_pitch: input.mouse_pitch.or(self.swim_control.mouse_pitch),
                        ..input
                    }
                } else {
                    Default::default()
                };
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
        self.mover = MoverState::default();
        self.swim_state = Default::default();
        self.swim_control = Default::default();
        self.liquid_subject = Default::default();
        self.hero_room_reach = None;
        self.mover_ticks = 0;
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
        self.melee = Default::default();
        self.warrior = Default::default();
        self.classes = Default::default();
        self.cooldowns = [0.15; crate::SKILL_STORAGE_COUNT];
        self.cooldown_revisions = [0; crate::SKILL_STORAGE_COUNT];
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

    fn tick(&mut self) {
        self.ticks += 1;
        self.expire_racial();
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
