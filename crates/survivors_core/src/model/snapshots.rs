//! Renderer-free public domain contract.
use crate::*;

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
    pub swim: SwimSnapshot,
    pub hp: f32,
    pub max_hp: f32,
    pub shield: f32,
    /// Actual untimed absorb aura accepted by Core, separate from the total shield pool.
    pub absorb_aura_spell_id: Option<u32>,
    pub speed: f32,
    pub level: u32,
    pub xp: f32,
    pub xp_to_next: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwimSnapshot {
    pub swimming: bool,
    pub pitch_keys: Option<bool>,
    /// Presented travel pitch, levelled by the source liquid cap; not a camera guess.
    pub pitch: f32,
    pub stroke_speed: f32,
    pub liquid_surface: Option<f32>,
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
    /// Read-only receipt of actual timer writes, never natural countdown/expiry.
    pub cooldown_revision: u64,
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
    /// Survivors NPC level captured from the player at spawn; zero if unspecified.
    pub level: u32,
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
/// The real rule producer; clients must not infer a caster from skill or coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectileCaster {
    Hero,
    TalentPet,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSnapshot {
    pub id: EntityId,
    pub caster: ProjectileCaster,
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

/// A persistent reactive mark, independent of DoT ticks and cast cooldowns.
/// Its presence, not a presentation timer, owns the attached spell State kit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassMarkSnapshot {
    pub skill: SkillId,
    pub target: EntityId,
}

/// A timed debuff which has already reached its target. No client timer
/// or cast event is needed to reconstruct whether its rule is still active.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassDebuffSnapshot {
    pub spell_id: u32,
    pub target: EntityId,
    pub remaining: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub enemy_auras: Vec<EnemyAuraSnapshot>,
    pub summons: Vec<SummonSnapshot>,
    pub class_buffs: Vec<ClassBuffSnapshot>,
    pub class_marks: Vec<ClassMarkSnapshot>,
    pub class_debuffs: Vec<ClassDebuffSnapshot>,
    pub dot_effects: Vec<DotEffectSnapshot>,
    pub class_id: ClassId,
    pub race_id: RaceId,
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
