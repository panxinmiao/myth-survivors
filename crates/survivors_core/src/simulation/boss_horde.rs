//! Original-client boss actions and horde formations. See artifacts/content-restoration.
//! Content numbers come from SHA-guarded PE records; collision uses Myth's core surface.
use super::*;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossActionKind {
    Cast,
    Charge,
    Blink,
    Summon,
    Phase,
    Enrage,
    Hatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HazardShape {
    Circle { radius: f32 },
    Ring { inner: f32, outer: f32 },
    Cone { radius: f32, angle: f32 },
    Line { length: f32, width: f32 },
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(boss: BossId) -> (Simulation, EntityId) {
        let mut sim = Simulation::with_config(
            91,
            Config {
                max_enemies: 0,
                bosses: vec![],
                ..Config::default()
            },
        );
        sim.phase = Phase::Playing;
        sim.waiting_for_movement = false;
        sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
        let spec = elwynn_bosses().into_iter().find(|b| b.id == boss).unwrap();
        let id = sim.add_boss(Vec2::new(15.0, 0.0), &spec);
        sim.tick_boss_hordes();
        sim.events.clear();
        (sim, id)
    }
    #[test]
    fn hazard_geometry_keeps_ring_hole_cone_back_and_line_sides_safe() {
        let d = Vec2::new(1.0, 0.0);
        assert!(!HazardShape::Ring {
            inner: 6.0,
            outer: 16.0
        }
        .contains(Vec2::new(5.0, 0.0), d));
        assert!(HazardShape::Ring {
            inner: 6.0,
            outer: 16.0
        }
        .contains(Vec2::new(8.0, 0.0), d));
        let cone = HazardShape::Cone {
            radius: 10.0,
            angle: 90f32.to_radians(),
        };
        assert!(cone.contains(Vec2::new(5.0, 0.0), d));
        assert!(!cone.contains(Vec2::new(-5.0, 0.0), d));
        assert!(!HazardShape::Line {
            length: 12.0,
            width: 4.0
        }
        .contains(Vec2::new(5.0, 2.1), d));
    }
    #[test]
    fn hogger_sequence_keeps_delay_and_does_not_start_at_spawn() {
        let (mut sim, id) = fixture(BossId::Hogger);
        assert!(sim.boss_horde.hazards.is_empty());
        for _ in 0..325 {
            sim.ticks += 1;
            sim.tick_boss_hordes();
        }
        assert!(sim.boss_horde.hazards.iter().any(
            |h| h.snapshot.owner == id && matches!(h.snapshot.shape, HazardShape::Line { .. })
        ));
        assert!(sim
            .boss_horde
            .actions
            .iter()
            .any(|a| a.owner == id && matches!(a.action, Action::Cone { .. })));
    }
    #[test]
    fn stun_blocks_boss_new_abilities_and_horde_rush_contact() {
        let (mut sim, id) = fixture(BossId::Hogger);
        sim.boss_horde.bosses[0].cooldowns.fill(0.0);
        sim.talent_stun(id, 1.0);
        sim.tick_boss_hordes();
        assert!(sim.boss_horde.hazards.is_empty());
        assert!(sim.boss_horde.actions.is_empty());
        let start = sim.enemies[0].position;
        sim.position = start;
        sim.enemies[0].attack_cd = 0.0;
        let hp = sim.hp;
        let mut travel = BossHordeState::default();
        travel.travel.push(Travel {
            owner: id,
            start: 0,
            end: 600,
            destination: start + Vec2::new(10.0, 0.0),
            speed: 7.0,
            rush: true,
        });
        sim.tick_enemy_travel(&mut travel);
        assert_eq!(sim.enemies[0].position, start);
        assert_eq!(sim.hp, hp);
        sim.ticks = 60;
        sim.tick_enemy_travel(&mut travel);
        assert_ne!(sim.enemies[0].position, start);
        assert!(sim.hp < hp);
        sim.tick_boss_hordes();
        assert!(!sim.boss_horde.hazards.is_empty());
    }
    #[test]
    fn each_smite_threshold_changes_once_and_enrage_preserves_original_factors() {
        let (mut sim, id) = fixture(BossId::MrSmite);
        sim.enemies[0].hp = sim.enemies[0].max_hp * 0.65;
        sim.tick_boss_hordes();
        let b = &sim.boss_horde.bosses[0];
        assert_eq!((b.main, b.off), (1390, 1390));
        assert_eq!(b.phases, 1);
        sim.events.clear();
        sim.tick_boss_hordes();
        assert!(!sim.events.iter().any(|e| matches!(
            e,
            Event::BossAction {
                kind: BossActionKind::Phase,
                ..
            }
        )));
        sim.ticks += seconds_to_ticks(1.0);
        sim.enemies[0].hp = sim.enemies[0].max_hp * 0.29;
        sim.tick_boss_hordes();
        let b = &sim.boss_horde.bosses[0];
        assert_eq!((b.main, b.off), (1726, 0));
        assert_eq!(b.phases, 3);
        assert!(b.enraged);
        assert_eq!(sim.enemy_damage_multiplier(id), 1.4);
        assert_eq!(sim.enemy_speed_multiplier(id), 1.25);
    }
    #[test]
    fn whirlwind_tracks_owner_and_has_five_pulses_not_six() {
        let (mut sim, id) = fixture(BossId::MrSmite);
        sim.position = sim.enemies[0].position;
        let mut state = std::mem::take(&mut sim.boss_horde);
        sim.perform_boss_action(
            &mut state,
            id,
            Action::Whirl {
                spell: 1680,
                radius: 5.0,
                duration: 2.5,
                mult: 0.35,
            },
        );
        let hp = sim.hp;
        let damage = state.hazards[0].snapshot.damage;
        assert_eq!(state.bosses[0].move_until, seconds_to_ticks(1.0));
        for _ in 0..210 {
            sim.ticks += 1;
            sim.tick_enemy_hazards(&mut state);
        }
        assert!((sim.hp - (hp - 5.0 * damage)).abs() < 0.001);
        assert!(state.hazards.is_empty());
        assert_eq!(
            sim.events
                .iter()
                .filter(|e| matches!(e, Event::EnemyHazardTriggered { .. }))
                .count(),
            5
        );
    }
    #[test]
    fn revival_pulse_cancels_later_same_tick_hazards_after_owner_death() {
        let (mut sim, id) = fixture(BossId::Hogger);
        sim.position = Vec2::new(10.0, 0.0);
        sim.hp = 1.0;
        sim.enemies[0].hp = 100.0;
        let soulstone = crate::JewelryId::from_key("soulstone").unwrap();
        let revision = sim
            .equipment
            .open_offer(crate::EquipmentSource::Cache, &[(soulstone, 0)])
            .unwrap()
            .revision;
        sim.equipment.choose(0, revision).unwrap();
        let mut state = std::mem::take(&mut sim.boss_horde);
        for _ in 0..2 {
            sim.new_hazard(
                &mut state,
                id,
                BossId::Hogger,
                15237,
                sim.position,
                Vec2::new(1.0, 0.0),
                HazardShape::Circle { radius: 12.0 },
                0.0,
                10.0,
                false,
                0.0,
                0.0,
            );
        }
        sim.tick_enemy_hazards(&mut state);
        assert!(sim.enemies.is_empty());
        assert!(state.hazards.is_empty());
        assert_eq!(sim.hp, sim.max_hp() * 0.5);
        assert_eq!(
            sim.events
                .iter()
                .filter(|e| matches!(e, Event::EnemyHazardTriggered { .. }))
                .count(),
            1
        );
    }
    #[test]
    fn eggs_are_destructible_owner_bound_and_hatch_only_when_alive() {
        let (mut sim, id) = fixture(BossId::MotherFang);
        sim.config.max_enemies = 120;
        let mut state = std::mem::take(&mut sim.boss_horde);
        sim.perform_boss_action(
            &mut state,
            id,
            Action::Eggs {
                count: 3,
                entry: 9600,
                hatch_index: 0,
                radius: 6.0,
                hp_fraction: 0.03,
                lifetime: 10.0,
                hatch_count: 2,
            },
        );
        assert_eq!(state.eggs.len(), 3);
        let dead = state.eggs[0].id;
        sim.enemies.retain(|e| e.id != dead);
        sim.ticks = seconds_to_ticks(10.0);
        sim.tick_eggs(&mut state);
        assert_eq!(
            sim.enemies.iter().filter(|e| e.archetype_id == 600).count(),
            4
        );
        assert!(state.eggs.is_empty());
        sim.perform_boss_action(
            &mut state,
            id,
            Action::Eggs {
                count: 1,
                entry: 9600,
                hatch_index: 0,
                radius: 6.0,
                hp_fraction: 0.03,
                lifetime: 10.0,
                hatch_count: 2,
            },
        );
        sim.enemies.retain(|e| e.id != id);
        sim.tick_eggs(&mut state);
        assert!(!sim.enemies.iter().any(|e| e.archetype_id == 9600));
    }
    #[test]
    fn horde_rng_excludes_previous_and_respects_normal_actor_cap() {
        let (mut sim, _) = fixture(BossId::Hogger);
        sim.config.max_enemies = 120;
        sim.enemies.clear();
        let mut state = BossHordeState::default();
        let mut seen = [false; 4];
        for wave in 0..30 {
            let previous = state.last_pattern;
            sim.ticks = seconds_to_ticks(60.0 + wave as f32 * 60.0);
            sim.spawn_original_horde(&mut state);
            assert_ne!(state.last_pattern, previous);
            seen[state.last_pattern.unwrap() as usize] = true;
            assert!(sim.enemies.len() <= sim.actor_cap());
            sim.enemies.clear();
        }
        assert!(seen.into_iter().all(|v| v));
    }
    #[test]
    fn pause_freezes_casts_and_restart_clears_all_delayed_state() {
        let (mut sim, _) = fixture(BossId::Hogger);
        for _ in 0..325 {
            sim.ticks += 1;
            sim.tick_boss_hordes();
        }
        sim.command(Command::TogglePause).unwrap();
        let hash = sim.state_hash();
        for _ in 0..100 {
            sim.step(0.25);
        }
        assert_eq!(sim.state_hash(), hash);
        sim.command(Command::Restart).unwrap();
        assert!(sim.boss_horde.hazards.is_empty());
        assert!(sim.boss_horde.actions.is_empty());
        assert!(sim.boss_horde.bosses.is_empty());
        assert_eq!(sim.boss_horde.next_horde, seconds_to_ticks(60.0));
    }
}
impl HazardShape {
    fn contains(self, delta: Vec2, direction: Vec2) -> bool {
        let distance = delta.length();
        match self {
            Self::Circle { radius } => distance <= radius,
            Self::Ring { inner, outer } => distance >= inner && distance <= outer,
            Self::Cone { radius, angle } => {
                distance <= radius
                    && (distance < 0.5 || dot(delta.normalized(), direction) >= (angle * 0.5).cos())
            }
            Self::Line { length, width } => {
                let forward = dot(delta, direction);
                forward >= 0.0
                    && forward <= length
                    && (delta.x * direction.z - delta.z * direction.x).abs() <= width * 0.5
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnemyHazardSnapshot {
    pub id: EntityId,
    pub owner: EntityId,
    pub boss_id: Option<BossId>,
    pub spell_id: u32,
    pub position: Vec2,
    pub direction: Vec2,
    pub shape: HazardShape,
    /// Time until the first hit; zero while the whirlwind is active.
    pub remaining: f32,
    /// Active lifetime, independent of the first-hit countdown above.
    pub active_remaining: f32,
    pub cast_time: f32,
    pub active: bool,
    pub damage: f32,
    /// Safe towers/crystals use a helpful decal, not the harmful telegraph tint.
    pub safe: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct BossCombatSnapshot {
    pub id: EntityId,
    pub boss_id: BossId,
    pub phase: u8,
    pub enraged: bool,
    pub casting_remaining: f32,
    pub main_hand_display: u32,
    pub off_hand_display: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct HordeSnapshot {
    pub next_seconds: f32,
    pub last_pattern: Option<u8>,
    pub waves_spawned: u32,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Region(RegionAction),
    Wards {
        count: u32,
        hp_fraction: f32,
        lifetime: f32,
        radius: f32,
    },
    ChaseOrbs {
        spell: u32,
        count: u32,
        radius: f32,
        speed: f32,
        duration: f32,
        mult: f32,
    },
    ExpandingRings {
        spell: u32,
        count: u32,
        step: f32,
        cast: f32,
        spacing: f32,
        mult: f32,
    },
    Volley {
        spell: u32,
        count: u32,
    },
    Pull {
        spell: u32,
        cast: f32,
    },
    PullLand,
    DrainBeam {
        spell: u32,
        range: f32,
        cast: f32,
        duration: f32,
        mult: f32,
        heal_fraction: f32,
    },
    Sequence {
        spacing: f32,
        actions: Vec<Action>,
    },
    Replace {
        spell: u32,
        main: u32,
        off: u32,
        abilities: Vec<Ability>,
    },
    Summon(u32),
    Eggs {
        entry: u32,
        hatch_index: u32,
        count: u32,
        radius: f32,
        hp_fraction: f32,
        lifetime: f32,
        hatch_count: u32,
    },
    Circle {
        spell: u32,
        radius: f32,
        mult: f32,
        knockback: f32,
    },
    Cone {
        spell: u32,
        radius: f32,
        angle: f32,
        cast: f32,
        mult: f32,
    },
    Target {
        spell: u32,
        impact: u32,
        radius: f32,
        cast: f32,
        mult: f32,
    },
    Scatter {
        spell: u32,
        count: u32,
        radius: f32,
        spread: f32,
        cast: f32,
        mult: f32,
    },
    Ring {
        spell: u32,
        inner: f32,
        outer: f32,
        cast: f32,
        mult: f32,
    },
    Whirl {
        spell: u32,
        radius: f32,
        duration: f32,
        mult: f32,
    },
    Ground {
        spell: u32,
        radius: f32,
        cast: f32,
        mult: f32,
        duration: f32,
        dot: f32,
    },
    Charge {
        spell: u32,
    },
    Blink {
        spell: u32,
        offset: f32,
    },
}
impl Action {
    pub(super) fn passive(&self) -> bool {
        if let Self::Region(action) = self {
            return action.passive();
        }
        matches!(
            self,
            Self::Summon(_)
                | Self::Volley { .. }
                | Self::Eggs { .. }
                | Self::Wards { .. }
                | Self::Replace { .. }
        )
    }
    pub(super) fn duration(&self) -> f32 {
        match self {
            Self::Region(action) => action.duration(),
            Self::ChaseOrbs { duration, .. } => 1. + duration * 0.5,
            Self::ExpandingRings {
                count,
                cast,
                spacing,
                ..
            } => *cast + *count as f32 * *spacing,
            Self::Volley { .. } => 0.,
            Self::Pull { cast, .. } => *cast,
            Self::PullLand => 0.,
            Self::DrainBeam { cast, .. } => *cast,
            Self::Sequence { spacing, actions } => actions
                .last()
                .map_or(0.0, |a| spacing * (actions.len() - 1) as f32 + a.duration()),
            Self::Replace { .. } | Self::Summon(_) | Self::Eggs { .. } | Self::Wards { .. } => 0.0,
            Self::Circle { .. } => 1.3,
            Self::Cone { cast, .. }
            | Self::Target { cast, .. }
            | Self::Ring { cast, .. }
            | Self::Ground { cast, .. } => *cast,
            Self::Scatter { cast, count, .. } => *cast + *count as f32 * 0.35,
            Self::Whirl { duration, .. } => 1.0 + duration,
            Self::Charge { .. } => 1.6,
            Self::Blink { .. } => 0.5,
        }
    }
}
#[derive(Clone, Debug)]
pub(super) struct Ability {
    pub(super) action: Action,
    pub(super) cooldown: f32,
}
#[derive(Clone, Debug)]
struct PhaseAction {
    threshold: f32,
    action: Action,
}
#[derive(Clone, Debug)]
struct BossRuntime {
    id: EntityId,
    boss_id: BossId,
    phases: u32,
    enraged: bool,
    abilities: Vec<Ability>,
    cooldowns: Vec<f32>,
    lock_until: u64,
    move_until: u64,
    whirlwind_until: u64,
    main: u32,
    off: u32,
}
#[derive(Clone, Debug)]
struct ScheduledAction {
    owner: EntityId,
    tick: u64,
    action: Action,
}
#[derive(Clone, Debug)]
struct Hazard {
    snapshot: EnemyHazardSnapshot,
    first: u64,
    next: u64,
    end: u64,
    interval: u64,
    follow: bool,
    knockback: f32,
    motion: HazardMotion,
    visible_from: u64,
    rule: HazardRule,
}
#[derive(Clone, Debug)]
enum HazardMotion {
    Static,
    Chase(f32),
    Beam { range: f32, heal_fraction: f32 },
    Rotate(f32),
}
#[derive(Clone, Debug)]
struct Travel {
    owner: EntityId,
    start: u64,
    end: u64,
    destination: Vec2,
    speed: f32,
    rush: bool,
}
#[derive(Clone, Debug)]
struct Egg {
    id: EntityId,
    owner: EntityId,
    expire: u64,
    count: u32,
    hatch_index: u32,
}
#[derive(Clone, Debug)]
struct Ward {
    id: EntityId,
    owner: EntityId,
    expire: u64,
    heal_fraction: f32,
    next_heal: u64,
}
#[derive(Clone, Debug)]
struct EncounterCast {
    owner: EntityId,
    spell: u32,
    end: u64,
    duration: f32,
}
#[derive(Clone, Debug)]
pub(crate) struct BossHordeState {
    bosses: Vec<BossRuntime>,
    actions: Vec<ScheduledAction>,
    hazards: Vec<Hazard>,
    travel: Vec<Travel>,
    eggs: Vec<Egg>,
    wards: Vec<Ward>,
    protections: Vec<Protection>,
    casts: Vec<EncounterCast>,
    next_horde: u64,
    last_pattern: Option<u8>,
    waves: u32,
}
impl BossHordeState {
    pub(super) fn cancel_owner(&mut self, id: EntityId) {
        self.actions.retain(|a| a.owner != id);
        self.hazards.retain(|h| h.snapshot.owner != id);
        self.travel.retain(|t| t.owner != id);
        self.casts.retain(|cast| cast.owner != id);
    }
}
impl Default for BossHordeState {
    fn default() -> Self {
        Self {
            bosses: vec![],
            actions: vec![],
            hazards: vec![],
            travel: vec![],
            eggs: vec![],
            wards: vec![],
            protections: vec![],
            casts: vec![],
            next_horde: seconds_to_ticks(60.0),
            last_pattern: None,
            waves: 0,
        }
    }
}
fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.z * b.z
}
fn direction(angle: f32) -> Vec2 {
    Vec2::new(angle.cos(), angle.sin())
}
fn facing(delta: Vec2) -> Vec2 {
    if delta.length_squared() > 1e-6 {
        delta.normalized()
    } else {
        Vec2::new(1.0, 0.0)
    }
}
fn boss_scale(id: BossId) -> f32 {
    crate::encounter::actor_scale(id.original_id())
}
include!("boss_horde_data.rs");
include!("duskwood_actions.rs");
include!("region_actions.rs");
include!("all_region_actions_data.rs");

fn content_abilities(id: BossId) -> Vec<Ability> {
    if id.index() < BossId::ELWYNN.len() {
        original_abilities(id)
    } else if id.index() < 10 {
        duskwood_abilities(id)
    } else {
        all_region_abilities(id)
    }
}
fn content_phases(id: BossId) -> Vec<PhaseAction> {
    if id.index() < BossId::ELWYNN.len() {
        original_phases(id)
    } else if id.index() < 10 {
        duskwood_phases(id)
    } else {
        all_region_phases(id)
    }
}

impl BossId {
    /// Cold presentation dependencies of the existing phase actions. This does
    /// not execute a phase or infer an item template from its display identity.
    pub fn equipment_displays(self) -> Vec<[u32; 2]> {
        content_phases(self)
            .into_iter()
            .filter_map(|phase| match phase.action {
                Action::Replace { main, off, .. } => Some([main, off]),
                _ => None,
            })
            .collect()
    }
}

impl Simulation {
    fn begin_encounter_cast(
        &self,
        state: &mut BossHordeState,
        owner: EntityId,
        spell: u32,
        duration: f32,
    ) {
        // Source announce parameters describe the cast bar. A later grid or
        // lane impact cannot extend it, and a passive aura cannot interrupt it.
        if duration <= 0. || spell == 0 {
            return;
        }
        state.casts.retain(|cast| cast.owner != owner);
        state.casts.push(EncounterCast {
            owner,
            spell,
            end: self.ticks + seconds_to_ticks(duration),
            duration,
        });
    }
    pub(super) fn encounter_cast_snapshot(&self, owner: EntityId) -> Option<EnemyCastSnapshot> {
        self.boss_horde
            .casts
            .iter()
            .find(|cast| cast.owner == owner && cast.end > self.ticks)
            .map(|cast| EnemyCastSnapshot {
                spell_id: cast.spell,
                remaining: cast.end.saturating_sub(self.ticks) as f32 / 60.,
                total: cast.duration,
            })
    }
    pub(crate) fn boss_movement_locked(&self, id: EntityId) -> bool {
        self.boss_horde
            .bosses
            .iter()
            .any(|b| b.id == id && self.ticks < b.move_until)
            || self.boss_horde.eggs.iter().any(|e| e.id == id)
            || self
                .boss_horde
                .travel
                .iter()
                .any(|t| t.owner == id && self.ticks >= t.start && self.ticks < t.end)
    }
    pub(crate) fn enemy_damage_multiplier(&self, id: EntityId) -> f32 {
        if self
            .boss_horde
            .bosses
            .iter()
            .any(|b| b.id == id && b.enraged)
        {
            1.4
        } else {
            1.0
        }
    }
    pub(crate) fn enemy_speed_multiplier(&self, id: EntityId) -> f32 {
        self.boss_horde.bosses.iter().find(|b|b.id==id).map_or(1.0,|b|if b.enraged{1.25}else{1.0}*if self.ticks<b.whirlwind_until{1.35}else{1.0})
    }
    pub(crate) fn tick_boss_hordes(&mut self) {
        // One aggregate owns every delayed action, so normal pause/restart applies.
        let mut state = std::mem::take(&mut self.boss_horde);
        self.tick_wards(&mut state);
        let alive = |id| self.enemies.iter().any(|e| e.id == id && e.hp > 0.0);
        state.bosses.retain(|b| alive(b.id));
        state.actions.retain(|a| alive(a.owner));
        state.hazards.retain(|h| alive(h.snapshot.owner));
        state.travel.retain(|t| alive(t.owner));
        state
            .casts
            .retain(|cast| alive(cast.owner) && cast.end > self.ticks);
        for e in self.enemies.iter().filter(|e| e.boss && e.hp > 0.0) {
            if !state.bosses.iter().any(|b| b.id == e.id) {
                let boss_id = e.boss_id.unwrap();
                let abilities = content_abilities(boss_id);
                let cooldowns = abilities.iter().map(|a| a.cooldown * 0.6).collect();
                state.bosses.push(BossRuntime {
                    id: e.id,
                    boss_id,
                    abilities,
                    cooldowns,
                    phases: 0,
                    enraged: false,
                    lock_until: 0,
                    move_until: 0,
                    whirlwind_until: 0,
                    main: 0,
                    off: 0,
                });
            }
        }
        self.tick_enemy_travel(&mut state);
        self.tick_enemy_hazards(&mut state);
        self.tick_eggs(&mut state);
        let due: Vec<_> = state
            .actions
            .iter()
            .filter(|a| a.tick <= self.ticks)
            .cloned()
            .collect();
        state.actions.retain(|a| a.tick > self.ticks);
        for a in due {
            self.perform_boss_action(&mut state, a.owner, a.action);
        }
        let mut casts = vec![];
        for b in &mut state.bosses {
            // Actor +0x1c8 skips the entire original AI block while physically
            // casting, including cooldown subtraction (VA 0x1459563b2).
            if self.ticks < b.move_until || self.talent_stunned(b.id) {
                continue;
            }
            let Some(enemy) = self.enemies.iter().find(|e| e.id == b.id && e.hp > 0.0) else {
                continue;
            };
            let fraction = enemy.hp / enemy.max_hp;
            if !b.enraged && fraction < 0.3 {
                b.enraged = true;
                self.events.push(Event::BossAction {
                    id: b.id,
                    boss_id: b.boss_id,
                    kind: BossActionKind::Enrage,
                    spell_id: 0,
                    position: enemy.position,
                    target: enemy.position,
                    cast_time: 0.0,
                });
            }
            let mut exclusive = false;
            for (i, p) in content_phases(b.boss_id).into_iter().enumerate() {
                if b.phases & (1 << i) == 0 && fraction < p.threshold {
                    b.phases |= 1 << i;
                    exclusive |= !p.action.passive();
                    self.events.push(Event::BossAction {
                        id: b.id,
                        boss_id: b.boss_id,
                        kind: BossActionKind::Phase,
                        spell_id: 0,
                        position: enemy.position,
                        target: enemy.position,
                        cast_time: 0.0,
                    });
                    casts.push((b.id, p.action));
                }
            }
            for (a, cd) in b.abilities.iter().zip(&mut b.cooldowns) {
                *cd -= FIXED_DT;
                if *cd <= 0.0 && (a.action.passive() || (!exclusive && self.ticks >= b.lock_until))
                {
                    exclusive |= !a.action.passive();
                    *cd = a.cooldown * if b.enraged { 0.7 } else { 1.0 };
                    casts.push((b.id, a.action.clone()));
                }
            }
        }
        for (owner, action) in casts {
            self.perform_boss_action(&mut state, owner, action);
        }
        if self.ticks >= state.next_horde {
            self.spawn_original_horde(&mut state);
            state.next_horde =
                self.ticks + seconds_to_ticks((60.0 - 1.5 * self.elapsed() / 60.0).max(35.0));
        }
        self.boss_horde = state;
    }

    pub(super) fn perform_boss_action(
        &mut self,
        state: &mut BossHordeState,
        owner: EntityId,
        action: Action,
    ) {
        if self.talent_stunned(owner) {
            return;
        }
        let Some(e) = self.enemies.iter().find(|e| e.id == owner && e.hp > 0.0) else {
            return;
        };
        let boss_id = e.boss_id;
        if boss_id.is_none() && !self.is_guardian(owner) {
            return;
        }
        let origin = e.position;
        let max_hp = e.max_hp;
        let owner_radius = e.radius;
        let to_hero = self.position - origin;
        let dir = facing(to_hero);
        let damage = e.damage
            * if state.bosses.iter().any(|b| b.id == owner && b.enraged) {
                1.4
            } else {
                1.0
            };
        if !action.passive() {
            if let Some(b) = state.bosses.iter_mut().find(|b| b.id == owner) {
                b.lock_until = b
                    .lock_until
                    .max(self.ticks + seconds_to_ticks(action.duration() + 0.4));
            }
        }
        let movement_duration = match &action {
            Action::Region(action) => action.movement_duration(),
            Action::Pull { cast, .. } => *cast,
            Action::DrainBeam { cast, .. } => *cast,
            Action::Circle { .. } => 1.3,
            Action::Cone { cast, .. } => cast + 0.3,
            Action::Ring { cast, .. } | Action::Ground { cast, .. } => *cast,
            Action::Whirl { .. } => 1.0,
            Action::Replace { .. } => 1.0,
            Action::Charge { .. } => 1.0 + ((to_hero.length() + 6.0) / 40.0),
            _ => 0.0,
        };
        if movement_duration > 0.0 {
            // The original cast helper cancels an in-flight movement spline.
            state.travel.retain(|t| t.owner != owner);
            // VA 14592bd12..52 sets both the absolute movement lock and the
            // remaining melee timer to max(old, cast duration + 0.3). Charge
            // initializes its own travel fields instead of calling this helper.
            if !matches!(&action, Action::Charge { .. }) {
                if let Some(e) = self.enemies.iter_mut().find(|e| e.id == owner) {
                    e.attack_cd = e.attack_cd.max(movement_duration + 0.3);
                }
            }
        }
        if let Some(b) = state.bosses.iter_mut().find(|b| b.id == owner) {
            b.move_until = b
                .move_until
                .max(self.ticks + seconds_to_ticks(movement_duration));
            if let Action::Whirl { duration, .. } = &action {
                b.whirlwind_until = self.ticks + seconds_to_ticks(1.0 + duration);
            }
        }
        self.guardian_lock(
            owner,
            if action.passive() {
                0.
            } else {
                action.duration() + 0.4
            },
            movement_duration,
        );
        let announce =
            |this: &mut Self, state: &mut BossHordeState, kind, spell_id, cast_time, target| {
                this.begin_encounter_cast(state, owner, spell_id, cast_time);
                if let Some(boss_id) = boss_id {
                    this.events.push(Event::BossAction {
                        id: owner,
                        boss_id,
                        kind,
                        spell_id,
                        position: origin,
                        target,
                        cast_time,
                    })
                } else {
                    this.events.push(Event::EnemyCastStarted {
                        id: owner,
                        spell_id,
                        position: origin,
                        target,
                        cast_time,
                    });
                }
            };
        match action {
            Action::Region(action) => {
                self.perform_region_action(state, owner, boss_id, origin, dir, damage, action)
            }
            Action::Wards {
                count,
                hp_fraction,
                lifetime,
                radius,
            } => {
                announce(self, state, BossActionKind::Summon, 0, 0., origin);
                for i in 0..count {
                    let point = origin + direction(TAU * i as f32 / count.max(1) as f32) * radius;
                    let Some(pos) = self.grounded_spawn_near(point, origin, 0.55) else {
                        continue;
                    };
                    let spec = EnemyArchetype {
                        id: 9609,
                        name: "Restless Spirit",
                        name_zh: "躁动的灵魂",
                        speed: 0.,
                        damage: 0.,
                        xp: 0.,
                        radius: 0.55,
                        spawn_cost: 0.,
                        ..EnemyArchetype::default()
                    };
                    let id = self.add_enemy(pos, &spec);
                    let ward = self.enemies.last_mut().unwrap();
                    ward.hp = (max_hp * hp_fraction).max(1.);
                    ward.max_hp = ward.hp;
                    ward.summoned_by = Some(owner);
                    state.wards.push(Ward {
                        id,
                        owner,
                        expire: self.ticks + seconds_to_ticks(lifetime),
                        heal_fraction: 0.,
                        next_heal: self.ticks + seconds_to_ticks(1.),
                    });
                }
            }
            Action::ChaseOrbs {
                spell,
                count,
                radius,
                speed,
                duration,
                mult,
            } => {
                announce(self, state, BossActionKind::Cast, spell, 1., origin);
                for i in 0..count {
                    let a = dir.z.atan2(dir.x)
                        + (i as f32 - (count.saturating_sub(1) as f32) * 0.5) * 1.2;
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        origin + direction(a) * 3.,
                        direction(a),
                        HazardShape::Circle { radius },
                        1.,
                        damage * mult,
                        false,
                        duration,
                        0.,
                    );
                    state.hazards.last_mut().unwrap().motion = HazardMotion::Chase(speed);
                }
            }
            Action::ExpandingRings {
                spell,
                count,
                step,
                cast,
                spacing,
                mult,
            } => {
                announce(self, state, BossActionKind::Cast, spell, cast, origin);
                for i in 0..count {
                    let outer = step * (i + 1) as f32;
                    let shape = if i == 0 {
                        HazardShape::Circle { radius: outer }
                    } else {
                        HazardShape::Ring {
                            inner: step * i as f32,
                            outer,
                        }
                    };
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        origin,
                        dir,
                        shape,
                        cast + spacing * i as f32,
                        damage * mult,
                        false,
                        0.,
                        0.,
                    );
                    if i > 0 {
                        let hazard = state.hazards.last_mut().unwrap();
                        hazard.visible_from = hazard
                            .first
                            .saturating_sub(seconds_to_ticks((spacing * 2.).min(1.4)));
                    }
                }
            }
            Action::Volley { spell, count } => {
                announce(self, state, BossActionKind::Cast, spell, 0., self.position);
                for i in 0..count {
                    let point = if i == 0 {
                        self.position
                    } else {
                        let a = TAU * i as f32 / count.max(1) as f32 + self.rng.f32();
                        let r = self.rng.range(2., 6.);
                        self.position + direction(a) * r
                    };
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        point,
                        dir,
                        HazardShape::Circle { radius: 2.5 },
                        (origin.distance(point) / 20.).max(0.6),
                        damage * 0.45,
                        false,
                        0.,
                        0.,
                    );
                }
            }
            Action::Pull { spell, cast } => {
                if to_hero.length() <= 30. {
                    announce(
                        self,
                        state,
                        BossActionKind::Cast,
                        spell,
                        cast,
                        self.position,
                    );
                    state.actions.push(ScheduledAction {
                        owner,
                        tick: self.ticks + seconds_to_ticks(cast),
                        action: Action::PullLand,
                    });
                }
            }
            Action::PullLand => {
                let mut destination = origin + dir * (owner_radius + 1.5);
                if let Some(radius) = self.config.battlefield_radius {
                    let delta = destination - self.config.start_position;
                    if delta.length() > radius {
                        destination = self.config.start_position + delta.normalized() * radius;
                    }
                }
                self.position = self.collide(self.position, destination, HERO_RADIUS);
                let toward = origin - self.position;
                self.locomotion.facing = toward.x.atan2(toward.z);
                if let Some(y) = self.floor(self.position) {
                    self.ground_y = y;
                    if !self.jump.airborne {
                        self.feet_y = y;
                    }
                }
            }
            Action::DrainBeam {
                spell,
                range,
                cast,
                duration,
                mult,
                heal_fraction,
            } => {
                if to_hero.length() <= range {
                    announce(
                        self,
                        state,
                        BossActionKind::Cast,
                        spell,
                        cast,
                        self.position,
                    );
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        origin,
                        dir,
                        HazardShape::Line {
                            length: to_hero.length(),
                            width: 1.6,
                        },
                        cast,
                        damage * mult,
                        false,
                        duration,
                        0.,
                    );
                    state.hazards.last_mut().unwrap().motion = HazardMotion::Beam {
                        range,
                        heal_fraction,
                    };
                }
            }
            Action::Sequence { spacing, actions } => {
                for (i, a) in actions.into_iter().enumerate() {
                    if i == 0 {
                        self.perform_boss_action(state, owner, a)
                    } else {
                        state.actions.push(ScheduledAction {
                            owner,
                            tick: self.ticks + seconds_to_ticks(spacing * i as f32),
                            action: a,
                        });
                    }
                }
            }
            Action::Replace {
                spell,
                main,
                off,
                abilities,
            } => {
                if let Some(b) = state.bosses.iter_mut().find(|b| b.id == owner) {
                    // Phase replacement has a separate initializer from spawn:
                    // VA 0x1459d65a0 multiplies CD by 0.5 and adds one second.
                    b.cooldowns = abilities.iter().map(|a| a.cooldown * 0.5 + 1.0).collect();
                    b.abilities = abilities;
                    b.main = main;
                    b.off = off;
                    b.move_until = b.move_until.max(self.ticks + seconds_to_ticks(1.0));
                }
                announce(self, state, BossActionKind::Phase, spell, 1.0, origin);
            }
            Action::Summon(count) => {
                announce(self, state, BossActionKind::Summon, 0, 0.0, origin);
                for i in 0..count {
                    let Some(archetype) = self
                        .config
                        .enemy_types
                        .get(usize::from(i % 3 == 2))
                        .map(|s| s.id)
                    else {
                        continue;
                    };
                    self.boss_summon(
                        archetype,
                        origin + direction(i as f32 / count as f32 * TAU) * 5.0,
                    );
                }
            }
            Action::Eggs {
                entry,
                hatch_index,
                count,
                radius,
                hp_fraction,
                lifetime,
                hatch_count,
            } => {
                announce(self, state, BossActionKind::Summon, 0, 0.0, origin);
                for i in 0..count {
                    let angle = dir.z.atan2(dir.x)
                        + ((i as f32 + 0.5) - count as f32 * 0.5) * PI / count as f32;
                    let distance = radius * self.rng.range(0.6, 1.0);
                    let Some(pos) =
                        self.grounded_spawn_near(origin + direction(angle) * distance, origin, 0.5)
                    else {
                        continue;
                    };
                    let spec = EnemyArchetype {
                        id: entry,
                        speed: 0.0,
                        damage: 0.0,
                        xp: 0.0,
                        radius: 0.5,
                        spawn_cost: 0.0,
                        ..EnemyArchetype::default()
                    };
                    let id = self.add_enemy(pos, &spec);
                    let egg = self.enemies.last_mut().unwrap();
                    egg.hp = (max_hp * hp_fraction).max(1.0);
                    egg.max_hp = egg.hp;
                    state.eggs.push(Egg {
                        id,
                        owner,
                        expire: self.ticks + seconds_to_ticks(lifetime),
                        count: hatch_count,
                        hatch_index,
                    });
                }
            }
            Action::Circle {
                spell,
                radius,
                mult,
                knockback,
            } => {
                announce(self, state, BossActionKind::Cast, spell, 1.3, origin);
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    origin,
                    dir,
                    HazardShape::Circle { radius },
                    1.3,
                    damage * mult,
                    true,
                    0.0,
                    knockback,
                );
            }
            Action::Cone {
                spell,
                radius,
                angle,
                cast,
                mult,
            } => {
                announce(
                    self,
                    state,
                    BossActionKind::Cast,
                    spell,
                    cast,
                    origin + dir * radius,
                );
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    origin,
                    dir,
                    HazardShape::Cone {
                        radius,
                        angle: angle.to_radians(),
                    },
                    cast,
                    damage * mult,
                    false,
                    0.0,
                    0.0,
                );
            }
            Action::Target {
                spell,
                impact,
                radius,
                cast,
                mult,
            } => {
                announce(
                    self,
                    state,
                    BossActionKind::Cast,
                    spell,
                    cast,
                    self.position,
                );
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    impact,
                    self.position,
                    dir,
                    HazardShape::Circle { radius },
                    cast,
                    damage * mult,
                    false,
                    0.0,
                    0.0,
                );
            }
            Action::Scatter {
                spell,
                count,
                radius,
                spread,
                cast,
                mult,
            } => {
                announce(
                    self,
                    state,
                    BossActionKind::Cast,
                    spell,
                    cast,
                    self.position,
                );
                let target = self.position;
                for i in 0..count {
                    let pos = if i == 0 {
                        target
                    } else {
                        let a = self.rng.range(0.0, TAU);
                        let r = self.rng.range(radius, spread.max(radius + 1.0));
                        target + direction(a) * r
                    };
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        pos,
                        dir,
                        HazardShape::Circle { radius },
                        cast + 0.35 * i as f32,
                        damage * mult,
                        false,
                        0.0,
                        0.0,
                    );
                }
            }
            Action::Ring {
                spell,
                inner,
                outer,
                cast,
                mult,
            } => {
                announce(self, state, BossActionKind::Cast, spell, cast, origin);
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    origin,
                    dir,
                    HazardShape::Ring { inner, outer },
                    cast,
                    damage * mult,
                    true,
                    0.0,
                    0.0,
                );
            }
            Action::Whirl {
                spell,
                radius,
                duration,
                mult,
            } => {
                announce(self, state, BossActionKind::Cast, spell, 1.0, origin);
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    origin,
                    dir,
                    HazardShape::Circle { radius },
                    1.0,
                    damage * mult,
                    true,
                    duration,
                    0.0,
                );
            }
            Action::Ground {
                spell,
                radius,
                cast,
                mult,
                duration,
                dot,
            } => {
                announce(
                    self,
                    state,
                    BossActionKind::Cast,
                    spell,
                    cast,
                    self.position,
                );
                let target = self.position;
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    target,
                    dir,
                    HazardShape::Circle { radius },
                    cast,
                    damage * mult,
                    false,
                    0.,
                    0.,
                );
                if duration > 0. && dot > 0. {
                    self.new_hazard(
                        state,
                        owner,
                        boss_id,
                        spell,
                        target,
                        dir,
                        HazardShape::Circle { radius },
                        cast + 0.5,
                        damage * dot,
                        false,
                        (duration - 0.5).max(0.),
                        0.,
                    );
                }
            }
            Action::Charge { spell } => {
                let end = self.collide(
                    origin,
                    origin + dir * (to_hero.length() + 6.0),
                    owner_radius,
                );
                let length = origin.distance(end).max(4.0);
                let width = (boss_id
                    .map_or_else(|| self.guardian_scale(owner).unwrap_or(1.), boss_scale)
                    * 1.2)
                    .clamp(4.0, 7.0);
                announce(self, state, BossActionKind::Charge, spell, 1.0, end);
                self.new_hazard(
                    state,
                    owner,
                    boss_id,
                    spell,
                    origin,
                    dir,
                    HazardShape::Line { length, width },
                    1.0,
                    damage * 2.0,
                    false,
                    0.0,
                    0.0,
                );
                state.travel.push(Travel {
                    owner,
                    start: self.ticks + seconds_to_ticks(1.0),
                    end: self.ticks + seconds_to_ticks(1.0 + length / 40.0),
                    destination: end,
                    speed: 40.0,
                    rush: false,
                });
            }
            Action::Blink { spell, offset } => {
                let target =
                    self.collide(self.position, self.position + dir * offset, owner_radius);
                announce(self, state, BossActionKind::Blink, spell, 0.0, target);
                if let Some(e) = self.enemies.iter_mut().find(|e| e.id == owner) {
                    e.position = target;
                }
            }
        }
    }
    // Keep the recovered action's independent geometry, timing and effect fields
    // explicit at each dispatch site so they remain auditable against source data.
    #[allow(clippy::too_many_arguments)]
    fn new_hazard(
        &mut self,
        state: &mut BossHordeState,
        owner: EntityId,
        boss_id: impl Into<Option<BossId>>,
        spell_id: u32,
        position: Vec2,
        direction: Vec2,
        shape: HazardShape,
        cast: f32,
        damage: f32,
        follow: bool,
        duration: f32,
        knockback: f32,
    ) {
        let first = self.ticks + seconds_to_ticks(cast);
        let end = first + seconds_to_ticks(duration);
        state.hazards.push(Hazard {
            snapshot: EnemyHazardSnapshot {
                id: self.serial(),
                owner,
                boss_id: boss_id.into(),
                spell_id,
                position,
                direction,
                shape,
                remaining: cast,
                active_remaining: 0.,
                cast_time: cast,
                active: false,
                damage,
                safe: false,
            },
            first,
            next: first,
            end,
            interval: if duration > 0.0 {
                seconds_to_ticks(0.5)
            } else {
                0
            },
            follow,
            knockback,
            motion: HazardMotion::Static,
            visible_from: self.ticks,
            rule: HazardRule::Normal,
        });
    }
    fn tick_enemy_hazards(&mut self, state: &mut BossHordeState) {
        // Safe circles sharing a group resolve once, rather than damaging once
        // for every tower the player did not enter.
        let safe_groups: Vec<_> = state
            .hazards
            .iter()
            .filter_map(|h| {
                if let HazardRule::SafeGroup(group) = h.rule {
                    Some((
                        group,
                        h.snapshot
                            .shape
                            .contains(self.position - h.snapshot.position, h.snapshot.direction),
                    ))
                } else {
                    None
                }
            })
            .collect();
        let mut resolved_safe_groups = Vec::new();
        let mut summons = Vec::new();
        let mut crystals = Vec::new();
        for h in &mut state.hazards {
            // A prior hazard/travel attack may trigger a revival pulse which
            // kills this owner in the same tick. Cancel its remaining actions.
            if !self
                .enemies
                .iter()
                .any(|e| e.id == h.snapshot.owner && e.hp > 0.0)
            {
                continue;
            }
            if h.follow {
                if let Some(e) = self.enemies.iter().find(|e| e.id == h.snapshot.owner) {
                    h.snapshot.position = e.position;
                }
            }
            match h.rule {
                HazardRule::StandStill { lock } | HazardRule::Bomb { lock, .. }
                    if self.ticks < lock =>
                {
                    h.snapshot.position = self.position
                }
                HazardRule::StandStill { lock }
                    if self.ticks >= lock
                        && self.ticks < h.first
                        && !h.snapshot.shape.contains(
                            self.position - h.snapshot.position,
                            h.snapshot.direction,
                        ) =>
                {
                    h.next = self.ticks;
                    h.end = self.ticks;
                }
                _ => {}
            }
            match h.motion {
                HazardMotion::Static => {}
                HazardMotion::Rotate(rate) => {
                    if self.ticks > h.first {
                        h.snapshot.direction = direction(
                            h.snapshot.direction.z.atan2(h.snapshot.direction.x) + rate * FIXED_DT,
                        );
                    }
                }
                HazardMotion::Chase(speed) => {
                    if self.ticks >= h.first {
                        let delta = self.position - h.snapshot.position;
                        h.snapshot.direction = facing(delta);
                        h.snapshot.position +=
                            h.snapshot.direction * (speed * FIXED_DT).min(delta.length());
                    }
                }
                HazardMotion::Beam { range, .. } => {
                    let origin = self
                        .enemies
                        .iter()
                        .find(|e| e.id == h.snapshot.owner)
                        .unwrap()
                        .position;
                    let delta = self.position - origin;
                    if delta.length() > range {
                        h.end = self.ticks;
                        h.next = u64::MAX;
                        continue;
                    }
                    h.snapshot.position = origin;
                    h.snapshot.direction = facing(delta);
                    h.snapshot.shape = HazardShape::Line {
                        length: delta.length(),
                        width: 1.6,
                    };
                }
            }
            if self.ticks >= h.next && (h.interval == 0 || self.ticks < h.end) && h.next <= h.end {
                self.events.push(Event::EnemyHazardTriggered {
                    id: h.snapshot.id,
                    owner: h.snapshot.owner,
                    spell_id: h.snapshot.spell_id,
                    position: h.snapshot.position,
                    direction: h.snapshot.direction,
                    shape: h.snapshot.shape,
                    active_remaining: h.end.saturating_sub(self.ticks) as f32 * FIXED_DT,
                });
                let inside = h
                    .snapshot
                    .shape
                    .contains(self.position - h.snapshot.position, h.snapshot.direction);
                let hurts = match h.rule {
                    HazardRule::SafeGroup(group) => {
                        let first = !resolved_safe_groups.contains(&group);
                        resolved_safe_groups.push(group);
                        first && !safe_groups.iter().any(|(g, safe)| *g == group && *safe)
                    }
                    HazardRule::StandStill { .. } => !inside,
                    HazardRule::Crystal { duration } => {
                        if inside {
                            crystals.push((h.snapshot.owner, duration));
                        }
                        false
                    }
                    _ => inside,
                };
                if let HazardRule::Summon(index) = h.rule {
                    summons.push((index, h.snapshot.position));
                }
                if let HazardRule::Bomb { enemy_damage, .. } = h.rule {
                    let targets: Vec<_> = self
                        .enemies
                        .iter()
                        .filter(|e| {
                            h.snapshot
                                .shape
                                .contains(e.position - h.snapshot.position, h.snapshot.direction)
                        })
                        .map(|e| e.id)
                        .collect();
                    for id in targets {
                        if let Some(i) = self.enemies.iter().position(|e| e.id == id) {
                            let damage = self.ward_damage_with(
                                id,
                                enemy_damage,
                                &state.protections,
                                &state.wards,
                            );
                            let amount = damage.min(self.enemies[i].hp).max(0.);
                            self.enemies[i].hp -= amount;
                            self.damage_done += amount as f64;
                            self.events.push(Event::EnemyHazardHit {
                                owner: h.snapshot.owner,
                                target: id,
                                spell_id: h.snapshot.spell_id,
                                position: self.enemies[i].position,
                                damage: amount,
                            });
                            self.resolve_enemy_death(i);
                        }
                    }
                }
                if hurts {
                    self.receive_damage(h.snapshot.damage, h.snapshot.owner);
                    if let HazardMotion::Beam { heal_fraction, .. } = h.motion {
                        if let Some(owner) =
                            self.enemies.iter_mut().find(|e| e.id == h.snapshot.owner)
                        {
                            owner.hp =
                                (owner.hp + h.snapshot.damage * heal_fraction).min(owner.max_hp);
                        }
                    }
                    if h.knockback > 0.0 {
                        let dir = facing(self.position - h.snapshot.position);
                        self.position = self.collide(
                            self.position,
                            self.position + dir * h.knockback,
                            HERO_RADIUS,
                        );
                        if let Some(y) = self.floor(self.position) {
                            self.ground_y = y;
                            if !self.jump.airborne {
                                self.feet_y = y;
                            }
                        }
                    }
                }
                h.next = if h.interval == 0 {
                    u64::MAX
                } else {
                    h.next + h.interval
                };
            }
        }
        for (index, pos) in summons {
            if let Some(entry) = self.config.enemy_types.get(index as usize).map(|e| e.id) {
                self.boss_summon(entry, pos);
            }
        }
        for (owner, duration) in crystals {
            let status = Self::region_status(state, owner);
            status.shield_until = 0;
            status.weak_until = self.ticks + seconds_to_ticks(duration);
        }
        state.hazards.retain(|h| {
            self.ticks < h.end
                && self
                    .enemies
                    .iter()
                    .any(|e| e.id == h.snapshot.owner && e.hp > 0.0)
        });
    }
    fn tick_enemy_travel(&mut self, state: &mut BossHordeState) {
        let mut done = vec![];
        for t in &state.travel {
            if self.ticks < t.start {
                continue;
            }
            let Some(i) = self.enemies.iter().position(|e| e.id == t.owner) else {
                continue;
            };
            let e = &self.enemies[i];
            if t.rush && e.polymorph_until > self.ticks {
                continue;
            }
            if self.ticks >= t.end || e.position.distance(t.destination) < 0.5 {
                done.push(t.owner);
                continue;
            }
            if self.talent_stunned(t.owner) {
                continue;
            }
            // Rush monsters are still rootable/slowable; boss charge uses the fixed 40 yd/s.
            let speed = if t.rush {
                if e.root > 0.0 {
                    0.0
                } else {
                    t.speed * e.slow_mult
                }
            } else {
                t.speed
            };
            let delta = t.destination - e.position;
            let pos = self.collide(
                e.position,
                e.position + delta.normalized() * (speed * FIXED_DT).min(delta.length()),
                e.radius,
            );
            let e = &mut self.enemies[i];
            e.position = pos;
            if t.rush {
                e.attack_cd -= FIXED_DT;
                e.root = (e.root - FIXED_DT).max(0.0);
                e.slow = (e.slow - FIXED_DT).max(0.0);
                if e.slow == 0.0 {
                    e.slow_mult = 1.0;
                }
                if e.attack_cd <= 0.0 && pos.distance(self.position) <= e.attack_range {
                    let damage = e.damage;
                    e.attack_cd = e.attack_interval;
                    self.receive_damage(damage, t.owner);
                }
            }
        }
        state.travel.retain(|t| {
            !done.contains(&t.owner) && self.enemies.iter().any(|e| e.id == t.owner && e.hp > 0.0)
        });
    }
    fn tick_eggs(&mut self, state: &mut BossHordeState) {
        let mut removed = vec![];
        for egg in &state.eggs {
            let Some(e) = self.enemies.iter().find(|e| e.id == egg.id && e.hp > 0.0) else {
                removed.push(egg.id);
                continue;
            };
            let pos = e.position;
            let owner = self
                .enemies
                .iter()
                .find(|e| e.id == egg.owner && e.hp > 0.0)
                .map(|e| e.boss_id);
            if owner.is_none() || self.ticks >= egg.expire {
                removed.push(egg.id);
                if let Some(boss_id) = owner {
                    if let Some(boss_id) = boss_id {
                        self.events.push(Event::BossAction {
                            id: egg.owner,
                            boss_id,
                            kind: BossActionKind::Hatch,
                            spell_id: 0,
                            position: pos,
                            target: pos,
                            cast_time: 0.0,
                        });
                    }
                    for i in 0..egg.count {
                        let Some(archetype) = self
                            .config
                            .enemy_types
                            .get(egg.hatch_index as usize)
                            .map(|s| s.id)
                        else {
                            continue;
                        };
                        self.boss_summon(
                            archetype,
                            pos + direction(TAU * i as f32 / egg.count as f32) * 1.5,
                        );
                    }
                }
            }
        }
        self.enemies.retain(|e| !removed.contains(&e.id));
        state.eggs.retain(|e| !removed.contains(&e.id));
    }
    fn boss_summon(&mut self, archetype: u32, position: Vec2) -> Option<EntityId> {
        if self.enemies.len() >= self.actor_cap() {
            return None;
        }
        let spec = self
            .config
            .enemy_types
            .iter()
            .find(|e| e.id == archetype)?
            .clone();
        let pos = self.grounded_spawn_near(position, self.position, spec.radius)?;
        Some(self.add_enemy(pos, &spec))
    }
    pub(super) fn ward_adjusted_damage(&self, target: EntityId, damage: f32) -> f32 {
        self.ward_damage_with(
            target,
            damage,
            &self.boss_horde.protections,
            &self.boss_horde.wards,
        )
    }
    fn ward_damage_with(
        &self,
        target: EntityId,
        damage: f32,
        protections: &[Protection],
        wards: &[Ward],
    ) -> f32 {
        // 14594f322..14594f350: weakness takes precedence, then timed shield,
        // then an alive behavior-2 object. Constants are 1.5 and 0.25.
        if let Some(p) = protections.iter().find(|p| p.owner == target) {
            if self.ticks < p.weak_until {
                return (damage * 1.5).max(1.);
            }
            if self.ticks < p.shield_until {
                return (damage * 0.25).max(1.);
            }
        }
        if self.enemies.iter().any(|e| {
            e.summoned_by == Some(target)
                && e.hp > 0.
                && (e.archetype_id == 9609
                    || wards.iter().any(|w| w.id == e.id && w.heal_fraction == 0.))
        }) {
            (damage * 0.25).max(1.)
        } else {
            damage
        }
    }
    fn tick_wards(&mut self, state: &mut BossHordeState) {
        state
            .protections
            .retain(|p| self.enemies.iter().any(|e| e.id == p.owner && e.hp > 0.));
        for w in &mut state.wards {
            if w.heal_fraction > 0.
                && self.ticks >= w.next_heal
                && self.ticks < w.expire
                && self.enemies.iter().any(|e| e.id == w.id && e.hp > 0.)
            {
                // 145955e86 advances the object timer by one second;
                // 145959aac -> 1459226b0 heals a fraction of owner's max HP.
                w.next_heal = self.ticks + seconds_to_ticks(1.);
                if let Some(e) = self
                    .enemies
                    .iter_mut()
                    .find(|e| e.id == w.owner && e.hp > 0.)
                {
                    e.hp = (e.hp + e.max_hp * w.heal_fraction).min(e.max_hp);
                }
            }
        }
        let remove: Vec<_> = state
            .wards
            .iter()
            .filter(|w| {
                self.ticks >= w.expire || !self.enemies.iter().any(|e| e.id == w.owner && e.hp > 0.)
            })
            .map(|w| w.id)
            .collect();
        self.enemies.retain(|e| !remove.contains(&e.id));
        state
            .wards
            .retain(|w| self.enemies.iter().any(|e| e.id == w.id));
    }
    fn horde_point(
        &self,
        center: Vec2,
        angle: f32,
        start: f32,
        min: f32,
        radius: f32,
    ) -> Option<Vec2> {
        let mut distance = start;
        while distance >= min {
            let p = center + direction(angle) * distance;
            if !self.blocked(p, radius)
                && (self.config.ground_triangles.is_empty() || self.floor(p).is_some())
            {
                return Some(p);
            }
            distance -= 2.0;
        }
        None
    }
    fn spawn_original_horde(&mut self, state: &mut BossHordeState) {
        if self.config.enemy_density == 0.0 || self.config.max_enemies == 0 {
            return;
        }
        let minute = self.elapsed() / 60.0;
        let eligible: Vec<_> = self
            .config
            .enemy_types
            .iter()
            .filter(|e| !e.elite && e.first_seconds <= self.elapsed())
            .cloned()
            .collect();
        if eligible.is_empty() {
            return;
        }
        let cheap: Vec<_> = eligible
            .iter()
            .filter(|e| e.spawn_cost <= 1.2)
            .cloned()
            .collect();
        let pool = if cheap.is_empty() { &eligible } else { &cheap };
        let patterns: Vec<_> = (0u8..4)
            .filter(|p| Some(*p) != state.last_pattern)
            .collect();
        let pattern = patterns[(self.rng.next() % patterns.len() as u64) as usize];
        state.last_pattern = Some(pattern);
        state.waves += 1;
        let mut spec = pool[(self.rng.next() % pool.len() as u64) as usize].clone();
        if pattern == 1 {
            spec = pool
                .iter()
                .max_by(|a, b| a.speed.total_cmp(&b.speed))
                .unwrap()
                .clone();
        }
        if pattern == 3 {
            if let Some(chosen) = self.choose_enemy(minute, false) {
                spec = chosen;
            }
        }
        let factor = 0.6 * self.config.enemy_density / 100.0;
        let count = match pattern {
            0 => ((12.0 + 2.5 * minute) * factor) as u32,
            3 => ((5.0 + 0.8 * minute) * factor) as u32,
            _ => ((10.0 + 2.0 * minute) * factor) as u32,
        }
        .max(if pattern == 3 { 2 } else { 1 });
        let heading = if self.movement.length_squared() > 0.08 {
            self.movement.z.atan2(self.movement.x)
        } else {
            self.rng.range(0.0, TAU)
        };
        let mut positions = vec![];
        let mut rush = None;
        match pattern {
            0 => {
                for i in 0..count {
                    if let Some(p) = self.horde_point(
                        self.position,
                        TAU * i as f32 / count as f32,
                        26.0,
                        8.0,
                        spec.radius,
                    ) {
                        positions.push(p);
                    }
                }
            }
            2 => {
                for i in 0..count {
                    if let Some(p) = self.horde_point(
                        self.position,
                        heading - 1.2 + (i as f32 + 0.5) * 2.4 / count as f32,
                        30.0,
                        10.0,
                        spec.radius,
                    ) {
                        positions.push(p);
                    }
                }
            }
            3 => {
                let angle = self.rng.range(0.0, TAU);
                if let Some(anchor) =
                    self.horde_point(self.position, angle, 32.0, 14.0, spec.radius)
                {
                    for i in 0..count {
                        let p =
                            anchor + direction(i as f32 * 2.4) * (1.0 + 1.6 * (i as f32).sqrt());
                        positions.push(if self.blocked(p, spec.radius) {
                            anchor
                        } else {
                            p
                        });
                    }
                }
            }
            _ => {
                let angle = heading
                    + if self.rng.next() & 1 == 0 {
                        -1.57
                    } else {
                        1.57
                    }
                    + self.rng.range(-0.4, 0.4);
                if let Some(anchor) =
                    self.horde_point(self.position, angle + PI, 34.0, 14.0, spec.radius)
                {
                    let dir = direction(angle);
                    let across = Vec2::new(-dir.z, dir.x);
                    let columns = count.div_ceil(2);
                    let distance = 2.0 * anchor.distance(self.position) + 12.0;
                    let speed = spec.speed * 1.05 * 1.4;
                    for i in 0..count {
                        let p = anchor
                            + across * ((i % columns) as f32 - (columns - 1) as f32 * 0.5) * 2.6
                            - dir * (i / columns) as f32 * 4.0;
                        if !self.blocked(p, spec.radius) {
                            positions.push(p);
                        }
                    }
                    rush = Some((dir * distance, distance / speed + 4.0, speed));
                }
            }
        }
        let mut actual = 0;
        for p in positions {
            if self.enemies.len() >= self.actor_cap() {
                break;
            }
            let id = self.add_enemy(p, &spec);
            actual += 1;
            if let Some((delta, duration, speed)) = rush {
                state.travel.push(Travel {
                    owner: id,
                    start: self.ticks,
                    end: self.ticks + seconds_to_ticks(duration),
                    destination: p + delta,
                    speed,
                    rush: true,
                });
            }
        }
        self.events.push(Event::HordeSpawned {
            pattern,
            count: actual,
        });
    }
    pub(crate) fn enemy_hazard_snapshots(&self) -> Vec<EnemyHazardSnapshot> {
        self.boss_horde
            .hazards
            .iter()
            .filter(|h| self.ticks >= h.visible_from)
            .map(|h| {
                let mut s = h.snapshot.clone();
                s.remaining = (h.first.saturating_sub(self.ticks) as f32) * FIXED_DT;
                s.active = self.ticks >= h.first;
                s.active_remaining = if s.active {
                    h.end.saturating_sub(self.ticks) as f32 * FIXED_DT
                } else {
                    0.
                };
                s
            })
            .collect()
    }
    pub(crate) fn boss_combat_snapshots(&self) -> Vec<BossCombatSnapshot> {
        self.boss_horde
            .bosses
            .iter()
            .map(|b| BossCombatSnapshot {
                id: b.id,
                boss_id: b.boss_id,
                phase: b.phases.count_ones() as u8,
                enraged: b.enraged,
                casting_remaining: b.move_until.saturating_sub(self.ticks) as f32 * FIXED_DT,
                main_hand_display: b.main,
                off_hand_display: b.off,
            })
            .collect()
    }
    pub(crate) fn enemy_aura_snapshots(&self) -> Vec<EnemyAuraSnapshot> {
        self.boss_horde
            .protections
            .iter()
            .filter(|p| {
                p.shield_spell > 0
                    && p.shield_until > self.ticks
                    && self.enemies.iter().any(|e| e.id == p.owner && e.hp > 0.)
            })
            .map(|p| EnemyAuraSnapshot {
                owner: p.owner,
                spell_id: p.shield_spell,
                remaining: p.shield_until.saturating_sub(self.ticks) as f32 * FIXED_DT,
            })
            .collect()
    }
    pub(crate) fn horde_snapshot(&self) -> HordeSnapshot {
        HordeSnapshot {
            next_seconds: self.boss_horde.next_horde.saturating_sub(self.ticks) as f32 * FIXED_DT,
            last_pattern: self.boss_horde.last_pattern,
            waves_spawned: self.boss_horde.waves,
        }
    }
    pub(super) fn hash_boss_hordes(&self, h: &mut Fingerprint) {
        // Canonical Debug text contains every delayed action and its parameters;
        // ordered Vec fields and no pointers/maps make this deterministic.
        for byte in format!("{:?}", self.boss_horde).bytes() {
            h.u64(byte as u64);
        }
    }
}

#[cfg(test)]
#[path = "duskwood_tests.rs"]
mod duskwood_tests;

#[cfg(test)]
#[path = "region_actions_tests.rs"]
mod region_actions_tests;
