//! Renderer-free public domain contract.
use crate::*;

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

/// The actual encounter attack arm, independent of render/sound classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyAttackKind {
    Melee,
    Ranged { spell_id: u32 },
}

/// Values from the existing incoming-damage settlement. `damage` is the same
/// post-reduction/absorb amount as HeroHurt, before the HP/overkill cap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DamageTakenOutcome {
    pub damage: f32,
    pub absorbed: f32,
    pub immune: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Confirmed application to an actual unit. The Cast's destination remains
    /// a point; presentation must not reconstruct identity from that point.
    SpellApplied {
        skill: SkillId,
        target: EntityId,
        position: Vec2,
    },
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
    /// Confirmed racial contact, with source spell identity (never a fake class skill).
    RacialHit {
        spell_id: u32,
        target: EntityId,
        position: Vec2,
        damage: f32,
        critical: bool,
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
        skill: SkillId,
        projectile: EntityId,
        target_id: EntityId,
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
    /// Published after the same EnemyAttack's existing reflect/receive path.
    /// This receipt does not advance or defer any combat result.
    EnemyAttackResolved {
        id: EntityId,
        position: Vec2,
        kind: EnemyAttackKind,
        outcome: DamageTakenOutcome,
        /// Backward journal distance to the exact HeroHurt emitted by this
        /// receive_damage call; stable when fixed-step event batches concatenate.
        hurt_event_back: Option<u32>,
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
