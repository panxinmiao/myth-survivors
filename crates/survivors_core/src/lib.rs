//! Renderer-free survivors rules, adapted from OutThisLife/azeroth-survivors-re
//! dd5e330d7dbdcd25e0989535d71c49198a31819b, survivors/{mod,data,abilities,enemies,hud}.rs.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! State belongs to `Simulation`; clients submit commands and consume snapshots/events.
//! Positions use planar x/z plus an authoritative vertical jump arc, with no render handles
//! or WoW data dependency. Optional ground triangles are ordinary level geometry.

mod class_effects;
mod class_pets_data;
mod content;
pub use class_effects::{SourceEffect, SOURCE_VISUAL_SPELLS};
pub use class_pets_data::{SourcePetDefinition, SOURCE_PETS};
mod encounter;
pub use content::*;
mod ground;
mod simulation;
pub use simulation::equipment_runtime::{LootKind, LootPickupSnapshot, LootSnapshot};
mod gear;
pub use gear::*;
mod equipment;
pub use equipment::*;
mod progression;
mod racial;
pub use progression::*;
mod runes;
mod spells;
mod talents;
pub use encounter::{
    elwynn_bosses, elwynn_enemies, BossEncounter, BossId, BossProgress, EnemyArchetype,
    RangedAttack,
};
pub use racial::*;
pub use runes::*;
pub use simulation::boss_horde::{
    BossActionKind, BossCombatSnapshot, EnemyHazardSnapshot, HazardShape, HordeSnapshot,
    BOSS_VISUAL_SPELLS,
};
pub use simulation::guardians::{
    GuardianLairSnapshot, GuardianSnapshot, GuardianStatus, GUARDIAN_MODEL_SCALE,
};
pub use simulation::Simulation;
pub use spells::{SpellBehavior, SpellDefinition};
pub use talents::*;

pub const FIXED_DT: f32 = 1.0 / 60.0;
/// No gameplay rank cap; this is only the representation's overflow boundary.
pub const MAX_SKILL_LEVEL: u32 = u32::MAX;
pub const MAX_HERO_LEVEL: u32 = 99;
pub const MAX_SPELL_SLOTS: usize = 6;
/// Pinned benilla 7a403d05 player/state.rs, in yards and seconds.
pub const JUMP_SPEED: f32 = 7.955_547;
pub const GRAVITY: f32 = 19.291_105;
pub const TERMINAL_FALL_SPEED: f32 = 60.148_003;
pub const RUN_BACK_RATIO: f32 = 4.5 / 7.0;
pub const WALK_RATIO: f32 = 2.5 / 7.0;
pub const TURN_RATE: f32 = std::f32::consts::PI;
pub const TURN_RATE_MOVING: f32 = 0.75;
pub const REROLLS_PER_RUN: u8 = 3;
pub const FALL_FAR_DROP: f32 = 0.111_11;
pub const FALL_FAR_TIME: f32 = 0.5;
pub const STEP_SLOPE_RATIO: f32 = 1.849_399;
pub const STEP_SNAP_SLACK: f32 = 0.027_777_8;
pub type EntityId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub z: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, z: 0.0 };
    pub const fn new(x: f32, z: f32) -> Self {
        Self { x, z }
    }
    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.z * self.z
    }
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-6 && len.is_finite() {
            self / len
        } else {
            Self::ZERO
        }
    }
    pub(crate) fn finite(self) -> bool {
        self.x.is_finite() && self.z.is_finite()
    }
}
impl std::ops::Add for Vec2 {
    type Output = Self;
    fn add(self, r: Self) -> Self {
        Self::new(self.x + r.x, self.z + r.z)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Self;
    fn sub(self, r: Self) -> Self {
        Self::new(self.x - r.x, self.z - r.z)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, r: f32) -> Self {
        Self::new(self.x * r, self.z * r)
    }
}
impl std::ops::Div<f32> for Vec2 {
    type Output = Self;
    fn div(self, r: f32) -> Self {
        Self::new(self.x / r, self.z / r)
    }
}
impl std::ops::AddAssign for Vec2 {
    fn add_assign(&mut self, r: Self) {
        *self = *self + r;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Menu,
    Playing,
    LevelUp,
    EquipmentChoice,
    Paused,
    Won,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkillId {
    Frostbolt,
    FrostNova,
    Blizzard,
    Fireball,
    FireBlast,
    Flamestrike,
    ArcaneMissiles,
    ArcaneExplosion,
    ConeOfCold,
    BlastWave,
    Pyroblast,
    IceBarrier,
    Polymorph,
    Cleave,
    Whirlwind,
    ThunderClap,
    MortalStrike,
    Execute,
    DemoralizingShout,
    BattleShout,
    Bloodthirst,
    Rend,
    ShieldSlam,
    Bloodrage,
    Consecration,
    Exorcism,
    HammerOfWrath,
    HolyShock,
    HolyWrath,
    Judgement,
    HammerOfJustice,
    HolyLight,
    DivineShield,
    HolyShield,
    Redemption,
    AutoShot,
    ArcaneShot,
    MultiShot,
    SerpentSting,
    Volley,
    ExplosiveTrap,
    ConcussiveShot,
    AimedShot,
    ImmolationTrap,
    FrostTrap,
    HuntersMark,
    SinisterStrike,
    Eviscerate,
    BladeFlurry,
    Rupture,
    KidneyShot,
    Gouge,
    GhostlyStrike,
    AdrenalineRush,
    Backstab,
    SliceAndDice,
    SealFate,
    Smite,
    ShadowWordPain,
    MindBlast,
    HolyNova,
    PowerWordShield,
    Renew,
    HolyFire,
    MindFlay,
    PsychicScream,
    DevouringPlague,
    Lightwell,
    LightningBolt,
    ChainLightning,
    EarthShock,
    FlameShock,
    FrostShock,
    LightningShield,
    MagmaTotem,
    SearingTotem,
    FireNova,
    HealingWave,
    CallOfFlame,
    ShadowBolt,
    Corruption,
    Immolate,
    CurseOfAgony,
    RainOfFire,
    Hellfire,
    DeathCoil,
    SearingPain,
    DrainLife,
    Fear,
    SoulFire,
    DemonicEmpowerment,
    Wrath,
    Moonfire,
    Starfire,
    Hurricane,
    InsectSwarm,
    EntanglingRoots,
    Rejuvenation,
    Regrowth,
    Thorns,
    Swipe,
    Shred,
    FaerieFire,
    /// Talent-only auxiliary spell; never enters the 103-spell choice pool.
    Penance,
}
pub const SKILL_STORAGE_COUNT: usize = 104;
impl SkillId {
    pub const RUNTIME: [Self; SKILL_STORAGE_COUNT] = {
        let mut values = [Self::Penance; SKILL_STORAGE_COUNT];
        let mut i = 0;
        while i < Self::ALL.len() {
            values[i] = Self::ALL[i];
            i += 1;
        }
        values
    };
    pub const MAGE: [Self; 13] = [
        Self::Frostbolt,
        Self::FrostNova,
        Self::Blizzard,
        Self::Fireball,
        Self::FireBlast,
        Self::Flamestrike,
        Self::ArcaneMissiles,
        Self::ArcaneExplosion,
        Self::ConeOfCold,
        Self::BlastWave,
        Self::Pyroblast,
        Self::IceBarrier,
        Self::Polymorph,
    ];
    pub const WARRIOR: [Self; 11] = [
        Self::Cleave,
        Self::Whirlwind,
        Self::ThunderClap,
        Self::MortalStrike,
        Self::Execute,
        Self::DemoralizingShout,
        Self::BattleShout,
        Self::Bloodthirst,
        Self::Rend,
        Self::ShieldSlam,
        Self::Bloodrage,
    ];
    pub const PALADIN: [Self; 11] = [
        Self::Consecration,
        Self::Exorcism,
        Self::HammerOfWrath,
        Self::HolyShock,
        Self::HolyWrath,
        Self::Judgement,
        Self::HammerOfJustice,
        Self::HolyLight,
        Self::DivineShield,
        Self::HolyShield,
        Self::Redemption,
    ];
    pub const HUNTER: [Self; 11] = [
        Self::AutoShot,
        Self::ArcaneShot,
        Self::MultiShot,
        Self::SerpentSting,
        Self::Volley,
        Self::ExplosiveTrap,
        Self::ConcussiveShot,
        Self::AimedShot,
        Self::ImmolationTrap,
        Self::FrostTrap,
        Self::HuntersMark,
    ];
    pub const ROGUE: [Self; 11] = [
        Self::SinisterStrike,
        Self::Eviscerate,
        Self::BladeFlurry,
        Self::Rupture,
        Self::KidneyShot,
        Self::Gouge,
        Self::GhostlyStrike,
        Self::AdrenalineRush,
        Self::Backstab,
        Self::SliceAndDice,
        Self::SealFate,
    ];
    pub const PRIEST: [Self; 11] = [
        Self::Smite,
        Self::ShadowWordPain,
        Self::MindBlast,
        Self::HolyNova,
        Self::PowerWordShield,
        Self::Renew,
        Self::HolyFire,
        Self::MindFlay,
        Self::PsychicScream,
        Self::DevouringPlague,
        Self::Lightwell,
    ];
    pub const SHAMAN: [Self; 11] = [
        Self::LightningBolt,
        Self::ChainLightning,
        Self::EarthShock,
        Self::FlameShock,
        Self::FrostShock,
        Self::LightningShield,
        Self::MagmaTotem,
        Self::SearingTotem,
        Self::FireNova,
        Self::HealingWave,
        Self::CallOfFlame,
    ];
    pub const WARLOCK: [Self; 12] = [
        Self::ShadowBolt,
        Self::Corruption,
        Self::Immolate,
        Self::CurseOfAgony,
        Self::RainOfFire,
        Self::Hellfire,
        Self::DeathCoil,
        Self::SearingPain,
        Self::DrainLife,
        Self::Fear,
        Self::SoulFire,
        Self::DemonicEmpowerment,
    ];
    pub const DRUID: [Self; 12] = [
        Self::Wrath,
        Self::Moonfire,
        Self::Starfire,
        Self::Hurricane,
        Self::InsectSwarm,
        Self::EntanglingRoots,
        Self::Rejuvenation,
        Self::Regrowth,
        Self::Thorns,
        Self::Swipe,
        Self::Shred,
        Self::FaerieFire,
    ];
    pub const ALL: [Self; 103] = [
        Self::Frostbolt,
        Self::FrostNova,
        Self::Blizzard,
        Self::Fireball,
        Self::FireBlast,
        Self::Flamestrike,
        Self::ArcaneMissiles,
        Self::ArcaneExplosion,
        Self::ConeOfCold,
        Self::BlastWave,
        Self::Pyroblast,
        Self::IceBarrier,
        Self::Polymorph,
        Self::Cleave,
        Self::Whirlwind,
        Self::ThunderClap,
        Self::MortalStrike,
        Self::Execute,
        Self::DemoralizingShout,
        Self::BattleShout,
        Self::Bloodthirst,
        Self::Rend,
        Self::ShieldSlam,
        Self::Bloodrage,
        Self::Consecration,
        Self::Exorcism,
        Self::HammerOfWrath,
        Self::HolyShock,
        Self::HolyWrath,
        Self::Judgement,
        Self::HammerOfJustice,
        Self::HolyLight,
        Self::DivineShield,
        Self::HolyShield,
        Self::Redemption,
        Self::AutoShot,
        Self::ArcaneShot,
        Self::MultiShot,
        Self::SerpentSting,
        Self::Volley,
        Self::ExplosiveTrap,
        Self::ConcussiveShot,
        Self::AimedShot,
        Self::ImmolationTrap,
        Self::FrostTrap,
        Self::HuntersMark,
        Self::SinisterStrike,
        Self::Eviscerate,
        Self::BladeFlurry,
        Self::Rupture,
        Self::KidneyShot,
        Self::Gouge,
        Self::GhostlyStrike,
        Self::AdrenalineRush,
        Self::Backstab,
        Self::SliceAndDice,
        Self::SealFate,
        Self::Smite,
        Self::ShadowWordPain,
        Self::MindBlast,
        Self::HolyNova,
        Self::PowerWordShield,
        Self::Renew,
        Self::HolyFire,
        Self::MindFlay,
        Self::PsychicScream,
        Self::DevouringPlague,
        Self::Lightwell,
        Self::LightningBolt,
        Self::ChainLightning,
        Self::EarthShock,
        Self::FlameShock,
        Self::FrostShock,
        Self::LightningShield,
        Self::MagmaTotem,
        Self::SearingTotem,
        Self::FireNova,
        Self::HealingWave,
        Self::CallOfFlame,
        Self::ShadowBolt,
        Self::Corruption,
        Self::Immolate,
        Self::CurseOfAgony,
        Self::RainOfFire,
        Self::Hellfire,
        Self::DeathCoil,
        Self::SearingPain,
        Self::DrainLife,
        Self::Fear,
        Self::SoulFire,
        Self::DemonicEmpowerment,
        Self::Wrath,
        Self::Moonfire,
        Self::Starfire,
        Self::Hurricane,
        Self::InsectSwarm,
        Self::EntanglingRoots,
        Self::Rejuvenation,
        Self::Regrowth,
        Self::Thorns,
        Self::Swipe,
        Self::Shred,
        Self::FaerieFire,
    ];
    pub const fn class_id(self) -> ClassId {
        match self as usize {
            0..=12 => ClassId::Mage,
            13..=23 => ClassId::Warrior,
            24..=34 => ClassId::Paladin,
            35..=45 => ClassId::Hunter,
            46..=56 => ClassId::Rogue,
            57..=67 => ClassId::Priest,
            68..=78 => ClassId::Shaman,
            79..=90 => ClassId::Warlock,
            91..=102 => ClassId::Druid,
            103 => ClassId::Priest,
            _ => unreachable!(),
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Frostbolt => "Frostbolt",
            Self::FrostNova => "Frost Nova",
            Self::Blizzard => "Blizzard",
            Self::Fireball => "Fireball",
            Self::FireBlast => "Fire Blast",
            Self::Flamestrike => "Flamestrike",
            Self::ArcaneMissiles => "Arcane Missiles",
            Self::ArcaneExplosion => "Arcane Explosion",
            Self::ConeOfCold => "Cone of Cold",
            Self::BlastWave => "Blast Wave",
            Self::Pyroblast => "Pyroblast",
            Self::IceBarrier => "Ice Barrier",
            Self::Polymorph => "Polymorph",
            Self::Cleave => "Cleave",
            Self::Whirlwind => "Whirlwind",
            Self::ThunderClap => "Thunder Clap",
            Self::MortalStrike => "Mortal Strike",
            Self::Execute => "Execute",
            Self::DemoralizingShout => "Demoralizing Shout",
            Self::BattleShout => "Battle Shout",
            Self::Bloodthirst => "Bloodthirst",
            Self::Rend => "Rend",
            Self::ShieldSlam => "Shield Slam",
            Self::Bloodrage => "Bloodrage",
            Self::Consecration => "Consecration",
            Self::Exorcism => "Exorcism",
            Self::HammerOfWrath => "Hammer of Wrath",
            Self::HolyShock => "Holy Shock",
            Self::HolyWrath => "Holy Wrath",
            Self::Judgement => "Judgement",
            Self::HammerOfJustice => "Hammer of Justice",
            Self::HolyLight => "Holy Light",
            Self::DivineShield => "Divine Shield",
            Self::HolyShield => "Holy Shield",
            Self::Redemption => "Redemption",
            Self::AutoShot => "Auto Shot",
            Self::ArcaneShot => "Arcane Shot",
            Self::MultiShot => "Multi-Shot",
            Self::SerpentSting => "Serpent Sting",
            Self::Volley => "Volley",
            Self::ExplosiveTrap => "Explosive Trap",
            Self::ConcussiveShot => "Concussive Shot",
            Self::AimedShot => "Aimed Shot",
            Self::ImmolationTrap => "Immolation Trap",
            Self::FrostTrap => "Frost Trap",
            Self::HuntersMark => "Hunter's Mark",
            Self::SinisterStrike => "Sinister Strike",
            Self::Eviscerate => "Eviscerate",
            Self::BladeFlurry => "Blade Flurry",
            Self::Rupture => "Rupture",
            Self::KidneyShot => "Kidney Shot",
            Self::Gouge => "Gouge",
            Self::GhostlyStrike => "Ghostly Strike",
            Self::AdrenalineRush => "Adrenaline Rush",
            Self::Backstab => "Backstab",
            Self::SliceAndDice => "Slice and Dice",
            Self::SealFate => "Seal Fate",
            Self::Smite => "Smite",
            Self::ShadowWordPain => "Shadow Word: Pain",
            Self::MindBlast => "Mind Blast",
            Self::HolyNova => "Holy Nova",
            Self::PowerWordShield => "Power Word: Shield",
            Self::Renew => "Renew",
            Self::HolyFire => "Holy Fire",
            Self::MindFlay => "Mind Flay",
            Self::PsychicScream => "Psychic Scream",
            Self::DevouringPlague => "Devouring Plague",
            Self::Lightwell => "Lightwell",
            Self::LightningBolt => "Lightning Bolt",
            Self::ChainLightning => "Chain Lightning",
            Self::EarthShock => "Earth Shock",
            Self::FlameShock => "Flame Shock",
            Self::FrostShock => "Frost Shock",
            Self::LightningShield => "Lightning Shield",
            Self::MagmaTotem => "Magma Totem",
            Self::SearingTotem => "Searing Totem",
            Self::FireNova => "Fire Nova",
            Self::HealingWave => "Healing Wave",
            Self::CallOfFlame => "Call of Flame",
            Self::ShadowBolt => "Shadow Bolt",
            Self::Corruption => "Corruption",
            Self::Immolate => "Immolate",
            Self::CurseOfAgony => "Curse of Agony",
            Self::RainOfFire => "Rain of Fire",
            Self::Hellfire => "Hellfire",
            Self::DeathCoil => "Death Coil",
            Self::SearingPain => "Searing Pain",
            Self::DrainLife => "Drain Life",
            Self::Fear => "Fear",
            Self::SoulFire => "Soulfire",
            Self::DemonicEmpowerment => "Demonic Empowerment",
            Self::Wrath => "Wrath",
            Self::Moonfire => "Moonfire",
            Self::Starfire => "Starfire",
            Self::Hurricane => "Hurricane",
            Self::InsectSwarm => "Insect Swarm",
            Self::EntanglingRoots => "Entangling Roots",
            Self::Rejuvenation => "Rejuvenation",
            Self::Regrowth => "Regrowth",
            Self::Thorns => "Thorns",
            Self::Swipe => "Swipe",
            Self::Shred => "Shred",
            Self::FaerieFire => "Faerie Fire",
            Self::Penance => "Penance",
        }
    }
    pub const fn index(self) -> usize {
        self as usize
    }
    pub fn definition(self) -> &'static SpellDefinition {
        match self.index() {
            0..=12 => &spells::SPELLS[self.index()],
            13..=23 => &spells::warrior::WARRIOR_SPELLS[self.index() - 13],
            103 => &spells::PENANCE,
            _ => &spells::extra::EXTRA_SPELLS[self.index() - 24],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeKind {
    Skill(SkillId),
    Heal,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    LearnTalent {
        index: usize,
    },
    UnlearnTalent {
        index: usize,
    },
    ResetTalents,
    ContinueEndless,
    SelectTalentLoadout {
        index: u8,
    },
    EquipGear {
        id: GearId,
    },
    UnequipGear {
        slot: usize,
    },
    ReturnToMenu,
    Start,
    /// Legacy world-space movement, retaining the original analog speed behavior.
    Move(Vec2),
    /// Local movement and independent authoritative facing, as in pinned benilla.
    Locomotion(MovementInput),
    /// A press edge, consumed once on the next fixed step; not a held auto-hop.
    Jump,
    ChooseEquipment {
        index: usize,
        revision: u64,
    },
    RerollEquipment {
        revision: u64,
    },
    SkipEquipment {
        revision: u64,
    },
    SkipUpgrade {
        offer_revision: u64,
    },
    ChooseUpgrade {
        index: usize,
        offer_revision: u64,
    },
    RerollUpgrade {
        offer_revision: u64,
    },
    TogglePause,
    Restart,
}

/// Net local controls. Positive axes mean forward, right strafe, and left turn.
/// Nonzero finite axes become signs, matching the source's digital movement flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovementInput {
    pub forward: f32,
    pub strafe: f32,
    pub turn: f32,
    /// Optional absolute yaw in radians, applied once on command receipt. Yaw 0
    /// faces -Z; positive yaw turns left. Clients set turn=0 during mouse steering.
    pub facing: Option<f32>,
    pub walking: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocomotionSnapshot {
    /// False for world-space analog Move commands (for scripted drivers).
    pub active: bool,
    pub facing: f32,
    pub forward: f32,
    pub strafe: f32,
    pub turn: f32,
    pub walking: bool,
    /// Held keyboard turn or explicit mouse facing, for presentation body chase.
    pub turning: bool,
    /// Achieved world-space displacement / fixed step, including collisions.
    pub velocity: Vec2,
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    WrongPhase,
    InvalidMovement,
    AlreadyAirborne,
    InvalidChoice,
    StaleOffer,
    NoRerolls,
    SkipLocked,
}
impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CommandError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub center: Vec2,
    pub half_size: Vec2,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Arena {
    pub half_size: f32,
    pub battlefield_radius: Option<f32>,
    pub obstacles: Vec<Obstacle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub class_id: ClassId,
    pub region_id: RegionId,
    pub arena_half_size: f32,
    /// Original circular battlefield: return beyond radius+10 to radius+6.
    /// None leaves rectangular geometry fixtures unconstrained by that rule.
    pub battlefield_radius: Option<f32>,
    /// Generic planar spawn supplied by the level adapter, without an asset dependency.
    pub start_position: Vec2,
    pub obstacles: Vec<Obstacle>,
    /// Immutable XYZ ground triangles; empty selects a flat plane at Y=0.
    /// The core samples this geometry itself, without render callbacks or asset handles.
    /// Ground movement always selects the highest reachable support and falls
    /// when leaving a known ledge beyond the source slope-snap distance.
    pub ground_triangles: Vec<[[f32; 3]; 3]>,
    pub victory_seconds: f32,
    /// Authoritative encounter schedule; short custom tables are useful for tests.
    pub bosses: Vec<BossEncounter>,
    pub enemy_types: Vec<EnemyArchetype>,
    /// Original Elwynn zone scaling. Run multiplier is 1 for this unmodified run.
    pub zone_multiplier: f32,
    pub run_multiplier: f32,
    /// Optional lower ceiling for fixtures. Original density cap is 50..120
    /// total alive actors, including bosses and elites.
    pub max_enemies: usize,
    /// Original density option in percent.
    pub enemy_density: f32,
    pub spawn_radius: f32,
    pub hero_hp: f32,
    pub hero_speed: f32,
    /// Scenario multiplier; racial and equipment experience use player bonuses.
    pub xp_rate: f32,
    /// Explicit adapter for the original permanent skip unlock flag (+0x2a6).
    /// Default remains locked until its progression condition is restored.
    pub skip_unlocked: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            class_id: ClassId::Mage,
            region_id: RegionId::Elwynn,
            arena_half_size: 136.0,
            battlefield_radius: Some(120.0),
            start_position: Vec2::ZERO,
            obstacles: vec![
                Obstacle {
                    center: Vec2::new(-9.0, -5.0),
                    half_size: Vec2::new(1.8, 2.6),
                },
                Obstacle {
                    center: Vec2::new(10.0, 7.0),
                    half_size: Vec2::new(2.4, 1.6),
                },
                Obstacle {
                    center: Vec2::new(-10.0, 11.0),
                    half_size: Vec2::new(1.8, 1.8),
                },
                Obstacle {
                    center: Vec2::new(8.0, -12.0),
                    half_size: Vec2::new(2.0, 1.8),
                },
            ],
            ground_triangles: Vec::new(),
            victory_seconds: 960.0,
            bosses: elwynn_bosses(),
            enemy_types: elwynn_enemies(),
            zone_multiplier: 0.82,
            run_multiplier: 1.0,
            max_enemies: 120,
            enemy_density: 100.0,
            spawn_radius: 19.0,
            hero_hp: 215.0,
            hero_speed: 7.0,
            xp_rate: 1.0,
            skip_unlocked: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummonKind {
    Pet,
    Totem,
    GameObject,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SummonSnapshot {
    pub id: EntityId,
    pub skill: SkillId,
    pub display_id: u32,
    pub position: Vec2,
    pub facing: f32,
    pub scale: f32,
    pub remaining: Option<f32>,
    pub kind: SummonKind,
}
#[derive(Clone, Debug, PartialEq)]
pub struct HeroSnapshot {
    /// Source PowerType: 0 mana, 1 rage, 3 energy.
    pub power_type: u8,
    /// Source spell granting the persistent form (resolved through client DBC).
    pub form_spell_id: Option<u32>,
    /// Mana for Mage; rage for Warrior. Rage is earned only while Bloodrage is owned.
    pub power: f32,
    pub max_power: f32,
    pub battle_shout_remaining: f32,
    pub position: Vec2,
    /// Ground at the current XZ; actual feet Y is `ground_y + jump.height`.
    pub ground_y: f32,
    pub jump: JumpSnapshot,
    pub locomotion: LocomotionSnapshot,
    pub hp: f32,
    pub max_hp: f32,
    pub shield: f32,
    pub speed: f32,
    pub level: u32,
    pub xp: f32,
    pub xp_to_next: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JumpSnapshot {
    pub height: f32,
    pub vertical_speed: f32,
    /// Frozen world-space momentum during a moving jump. A standing launch can
    /// accept one walk-speed nudge; later turns and key releases do not steer it.
    pub horizontal_velocity: Vec2,
    pub airborne: bool,
    pub elapsed: f32,
    /// True launch feet height and initial vertical speed (0 for a step-off).
    pub launch_y: f32,
    pub launch_speed: f32,
    /// Source FALLINGFAR latch; cleared on landing, preserved in Landed event.
    pub falling_far: bool,
    /// Increments on each accepted takeoff; reset only with a new run.
    pub sequence: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ReactiveDetailsSnapshot {
    Redemption {
        chance: f32,
        per_second: f32,
        max_chain_depth: u8,
    },
    HuntersMark {
        damage_increase: f32,
        retarget_delay: f32,
    },
    SealFate {
        points: u8,
        critical_points: u8,
        points_per_second: f32,
        execute_threshold: f32,
        execute_multiplier: f32,
    },
    Lightwell {
        summon_range: f32,
        pulse_interval: f32,
        max_instances: u8,
    },
    CallOfFlame,
    SoulFire {
        shards: u8,
        shard_interval: f32,
        projectile_speed: f32,
    },
    FaerieFire {
        hit_fraction: f32,
        targets_per_hit: u8,
        per_second: f32,
    },
}
impl ReactiveDetailsSnapshot {
    pub(crate) fn for_skill(id: SkillId, cooldown: f32, damage_multiplier: f32) -> Option<Self> {
        Some(match id {
            SkillId::Redemption => Self::Redemption {
                chance: (0.1 * id.definition().cooldown * 1.4 / cooldown.max(0.25)).min(0.2),
                per_second: 2.,
                max_chain_depth: 2,
            },
            SkillId::HuntersMark => Self::HuntersMark {
                damage_increase: (damage_multiplier.sqrt() * 0.2).min(0.4),
                retarget_delay: 1.,
            },
            SkillId::SealFate => Self::SealFate {
                points: 5,
                critical_points: 2,
                points_per_second: 5. / cooldown.max(0.25),
                execute_threshold: 0.3,
                execute_multiplier: 2.,
            },
            SkillId::Lightwell => Self::Lightwell {
                summon_range: 25.,
                pulse_interval: 1.,
                max_instances: 3,
            },
            SkillId::CallOfFlame => Self::CallOfFlame,
            SkillId::SoulFire => Self::SoulFire {
                shards: 5,
                shard_interval: cooldown / 5.,
                projectile_speed: 24.,
            },
            SkillId::FaerieFire => Self::FaerieFire {
                hit_fraction: (damage_multiplier.sqrt() * 0.8).min(1.2),
                targets_per_hit: 2,
                per_second: 4.,
            },
            _ => return None,
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SkillSnapshot {
    /// Rule-owned parameters used by both reactive dispatch and the source tooltip.
    pub reactive: Option<ReactiveDetailsSnapshot>,
    pub status_amount: f32,
    pub status_duration: f32,
    pub periodic_ticks: u32,
    /// Rule-owned maximum simultaneous target DoT layers.
    pub dot_stack_cap: u32,
    pub id: SkillId,
    pub level: u32,
    pub cooldown_remaining: f32,
    pub cooldown: f32,
    pub damage: f32,
    pub absorb: f32,
    pub radius: f32,
    pub duration: f32,
    pub range: f32,
    pub projectile_speed: f32,
    pub tick_interval: f32,
    pub target_count: u32,
    /// Trigger probability for reactive spells, including equipped spell passives.
    pub proc_chance: f32,
    /// Highest acquired quality and cumulative multiplicative damage fraction
    /// above the base value, excluding the independent hero-level modifier.
    pub rarity: UpgradeRarity,
    pub damage_bonus: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EnemySnapshot {
    pub id: EntityId,
    pub position: Vec2,
    pub hp: f32,
    pub max_hp: f32,
    pub radius: f32,
    pub boss: bool,
    pub boss_id: Option<BossId>,
    pub archetype_id: u32,
    pub elite: bool,
    pub casting: Option<EnemyCastSnapshot>,
    pub attack_range: f32,
    pub attack_cooldown_remaining: f32,
    pub speed: f32,
    pub root_remaining: f32,
    pub slow_remaining: f32,
    pub polymorph_remaining: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemyCastSnapshot {
    pub spell_id: u32,
    pub remaining: f32,
    pub total: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GemSnapshot {
    pub id: EntityId,
    pub position: Vec2,
    pub xp: f32,
    pub pulled: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSnapshot {
    pub id: EntityId,
    pub skill: SkillId,
    /// Original GO identity and deadline; presentation must not infer the target.
    pub target: EntityId,
    pub origin: Vec2,
    pub total: f32,
    pub position: Vec2,
    pub target_position: Vec2,
    pub remaining: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AreaSnapshot {
    pub id: EntityId,
    pub skill: SkillId,
    pub position: Vec2,
    pub radius: f32,
    pub remaining: f32,
    pub duration: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct UpgradeChoice {
    pub kind: UpgradeKind,
    pub title: String,
    pub description: String,
    pub title_zh: String,
    pub description_zh: String,
    pub rarity: UpgradeRarity,
    pub action: UpgradeAction,
    pub current_level: u32,
    pub next_level: u32,
    pub max_level: u32,
    /// Relative damage increment awarded by this exact offer, consumed once.
    pub damage_bonus: f32,
    pub preview: Option<SkillSnapshot>,
    pub trait_effects: Vec<UpgradeTraitEffect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpgradeTraitEffect {
    pub kind: UpgradeTrait,
    /// Absolute selected-trait increment: positive cooldown reduction, target
    /// count, or fraction added to area/duration. Damage is a relative multiplier.
    pub bonus: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeTrait {
    Damage,
    Cooldown,
    Targets,
    Area,
    Duration,
}
impl UpgradeTrait {
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Damage => "伤害",
            Self::Cooldown => "冷却缩减",
            Self::Targets => "目标数量",
            Self::Area => "范围",
            Self::Duration => "持续时间",
        }
    }
}

/// Quality is rolled with the offer; bonuses follow the extracted damage trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UpgradeRarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}
impl UpgradeRarity {
    pub const fn damage_bonus(self) -> f32 {
        match self {
            Self::Common => 0.18,
            Self::Uncommon => 0.25,
            Self::Rare => 0.34,
            Self::Epic => 0.46,
            Self::Legendary => 0.65,
        }
    }
    pub const fn learning_bonus(self) -> f32 {
        match self {
            Self::Common => 0.0,
            Self::Uncommon => 0.18,
            Self::Rare => 0.25,
            Self::Epic => 0.34,
            Self::Legendary => 0.46,
        }
    }
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Common => "普通",
            Self::Uncommon => "优秀",
            Self::Rare => "精良",
            Self::Epic => "史诗",
            Self::Legendary => "传说",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeAction {
    LearnSkill,
    EnhanceSkill,
    Recover,
}
impl UpgradeAction {
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::LearnSkill => "新法术",
            Self::EnhanceSkill => "强化技能",
            Self::Recover => "恢复生命",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct UpgradeOffer {
    pub revision: u64,
    pub choices: Vec<UpgradeChoice>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RunResult {
    pub won: bool,
    pub elapsed: f32,
    pub level: u32,
    pub kills: u32,
    pub damage_done: f64,
    pub damage_taken: f64,
    pub gold_earned: u32,
    pub caches_opened: u32,
    pub gear_drops: Vec<GearId>,
    pub new_gear_drops: Vec<GearId>,
    /// Original raw elite counter includes lair guardians. guardian_kills is
    /// an additional overlapping category, not an extra number of unique kills.
    pub elite_kills: u32,
    pub guardian_kills: u32,
    pub boss_defeated: bool,
    pub bosses_defeated: u32,
    pub bosses_total: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassBuffSnapshot {
    pub skill: SkillId,
    pub remaining: f32,
    pub total: f32,
    pub strength: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DotEffectSnapshot {
    pub skill: SkillId,
    pub target: EntityId,
    /// Time until the last active layer's final scheduled tick.
    pub remaining: f32,
    pub stacks: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub enemy_auras: Vec<EnemyAuraSnapshot>,
    pub summons: Vec<SummonSnapshot>,
    pub class_buffs: Vec<ClassBuffSnapshot>,
    pub dot_effects: Vec<DotEffectSnapshot>,
    pub class_id: ClassId,
    pub region_id: RegionId,
    pub phase: Phase,
    pub hero: HeroSnapshot,
    pub skills: Vec<SkillSnapshot>,
    pub waiting_for_movement: bool,
    pub enemies: Vec<EnemySnapshot>,
    pub gems: Vec<GemSnapshot>,
    pub projectiles: Vec<ProjectileSnapshot>,
    pub areas: Vec<AreaSnapshot>,
    pub offer: Option<UpgradeOffer>,
    pub rerolls_remaining: u8,
    /// Zero while a shared free reroll remains; then 100,300,900...
    pub reroll_cost: u32,
    /// Original UI displays base reward before gold-gain multiplier. None if locked.
    pub skip_gold: Option<u32>,
    pub arena: Arena,
    pub elapsed: f32,
    pub victory_seconds: f32,
    pub kills: u32,
    pub damage_done: f64,
    pub boss_spawned: bool,
    pub boss_defeated: bool,
    pub bosses: Vec<BossProgress>,
    pub enemy_hazards: Vec<EnemyHazardSnapshot>,
    pub boss_combat: Vec<BossCombatSnapshot>,
    pub horde: HordeSnapshot,
    pub guardians: GuardianSnapshot,
    pub equipment: EquipmentSnapshot,
    pub gear: GearProfileSnapshot,
    pub talents: TalentSnapshot,
    pub racial: RacialSnapshot,
    pub runes: RuneSnapshot,
    pub endless: bool,
    pub loot: LootSnapshot,
    pub seed: u64,
    pub run_id: u64,
    pub result: Option<RunResult>,
}

/// Authored enemy auras whose lifetime is owned by the simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemyAuraSnapshot {
    pub owner: EntityId,
    pub spell_id: u32,
    pub remaining: f32,
}

/// A confirmed direct melee contact, retained even if the target died this tick.
/// Presentation can select sound/material without querying a despawned actor.
#[derive(Clone, Debug, PartialEq)]
pub struct MeleeHitOutcome {
    pub target: EntityId,
    pub position: Vec2,
    pub creature_source_id: u32,
    pub damage: f32,
    pub critical: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    SummonAttack {
        summon: EntityId,
        target: EntityId,
        spell_id: u32,
    },
    /// Source pet missile travel is scheduled by the core, not a visual timer.
    SummonMissile {
        id: u64,
        summon: EntityId,
        spell_id: u32,
        origin: Vec2,
        target: EntityId,
        target_position: Vec2,
        duration: f32,
    },
    /// A real summon contact. Never also emits a hero spell Hit for this contact.
    SummonHit {
        summon: EntityId,
        spell_id: u32,
        target: EntityId,
        position: Vec2,
        damage: f32,
        critical: bool,
    },
    SourceSpellVisual {
        spell_id: u32,
        origin: Vec2,
        target: Vec2,
        duration: f32,
    },
    /// Immediately precedes its Cast event. IDs are run-local presentation IDs;
    /// they never allocate entity IDs or consume gameplay RNG.
    MeleeAttackStarted {
        attack_id: u64,
        skill: SkillId,
    },
    /// Direct contacts only: periodic bleeds, reflected damage and triggered
    /// secondary hits never acquire their parent's animation sound identity.
    MeleeAttackResolved {
        attack_id: u64,
        skill: SkillId,
        hits: Vec<MeleeHitOutcome>,
    },
    RuneCollected {
        id: EntityId,
        kind: RuneKind,
        position: Vec2,
        healed: f32,
    },
    RacialActivated {
        spell_id: u32,
        position: Vec2,
        duration: f32,
        damage_bonus: f32,
    },
    AmuletHit {
        item: JewelryId,
        target: EntityId,
        position: Vec2,
        damage: f32,
        spell_id: u32,
    },
    AmuletBurst {
        item: JewelryId,
        position: Vec2,
        radius: f32,
        spell_id: u32,
    },
    GuardianSpawned {
        id: EntityId,
        lair: usize,
        archetype_id: u32,
        position: Vec2,
    },
    GuardianAwakened {
        id: EntityId,
        lair: usize,
        archetype_id: u32,
    },
    GuardianDefeated {
        id: EntityId,
        lair: usize,
        kills: u32,
        gold: u32,
    },
    TalentPetCast {
        origin: Vec2,
        target: Vec2,
    },
    RevivalPulse {
        position: Vec2,
        radius: f32,
        damage: f32,
    },
    RevivalHit {
        target: EntityId,
        position: Vec2,
        damage: f32,
    },
    GearGranted {
        id: GearId,
    },
    /// One persistent-loot receipt per actual drop, including already-owned items.
    GearLooted {
        id: GearId,
        is_new: bool,
    },
    GearEquipped {
        slot: usize,
        id: Option<GearId>,
    },
    EnemyHazardTriggered {
        id: EntityId,
        owner: EntityId,
        spell_id: u32,
        position: Vec2,
        direction: Vec2,
        /// Geometry survives instant hazards which leave the snapshot this tick.
        shape: HazardShape,
        /// Remaining active lifetime; zero for an instantaneous impact.
        active_remaining: f32,
    },
    SpellBurst {
        skill: SkillId,
        position: Vec2,
        radius: f32,
    },
    /// Original client sends every Arcane volley SMSG_SPELL_GO immediately; the
    /// .12-second index delay belongs only to damage resolution. Read-only visual
    /// routing carries exact chosen targets, so the renderer never guesses them.
    MissileVisual {
        id: EntityId,
        skill: SkillId,
        origin: Vec2,
        target: EntityId,
        target_position: Vec2,
        duration: f32,
    },
    GoldCollected {
        amount: u32,
        total: u32,
    },
    CacheOpened {
        cost: u32,
    },
    EquipmentOffered {
        source: EquipmentSource,
        revision: u64,
    },
    EquipmentEquipped {
        id: JewelryId,
        quality: u8,
        rank: u32,
    },
    BossAction {
        id: EntityId,
        boss_id: BossId,
        kind: BossActionKind,
        spell_id: u32,
        position: Vec2,
        target: Vec2,
        cast_time: f32,
    },
    HordeSpawned {
        pattern: u8,
        count: u32,
    },
    EnemyAttack {
        id: EntityId,
        position: Vec2,
        damage: f32,
    },
    EnemyCastStarted {
        id: EntityId,
        spell_id: u32,
        position: Vec2,
        target: Vec2,
        cast_time: f32,
    },
    Started {
        run_id: u64,
    },
    Jumped {
        position: Vec2,
        ground_y: f32,
        sequence: u64,
    },
    Fell {
        position: Vec2,
        ground_y: f32,
        sequence: u64,
    },
    Landed {
        position: Vec2,
        ground_y: f32,
        impact_speed: f32,
        sequence: u64,
        falling_far: bool,
        air_time: f32,
    },
    Cast {
        skill: SkillId,
        origin: Vec2,
        target: Vec2,
        radius: f32,
        duration: f32,
    },
    /// Emitted when a periodic payload actually reaches a living target and
    /// adds/replaces a layer, distinct from its subsequent damage ticks.
    DotApplied {
        skill: SkillId,
        target: EntityId,
        position: Vec2,
    },
    /// Actual periodic damage. Presentation must not replay the spell's
    /// initial impact for each tick; use dot_effects for its continuing aura.
    PeriodicHit {
        target: EntityId,
        position: Vec2,
        damage: f32,
        critical: bool,
        skill: SkillId,
    },
    Hit {
        target: EntityId,
        position: Vec2,
        damage: f32,
        critical: bool,
        skill: SkillId,
    },
    /// An enemy hazard can damage other enemies (for example Living Bomb).
    /// It is not a player spell hit and must not proc player talents.
    EnemyHazardHit {
        owner: EntityId,
        target: EntityId,
        spell_id: u32,
        position: Vec2,
        damage: f32,
    },
    EnemyDied {
        id: EntityId,
        position: Vec2,
        boss: bool,
        boss_id: Option<BossId>,
        archetype_id: u32,
    },
    HeroHurt {
        damage: f32,
        hp: f32,
    },
    GemCollected {
        id: EntityId,
        xp: f32,
    },
    LevelUp {
        level: u32,
    },
    OfferChanged {
        revision: u64,
    },
    UpgradeChosen {
        revision: u64,
        index: usize,
    },
    BossSpawned {
        id: EntityId,
        boss_id: BossId,
    },
    RunEnded {
        won: bool,
    },
}

/// Original `wenilla-rogue` XP helper: n = current hero level - 1.
pub fn xp_to_next(level: u32) -> f32 {
    let n = level.clamp(1, MAX_HERO_LEVEL) as f32 - 1.0;
    (5.0 + 4.0 * n + 0.35 * n * n).round()
}
