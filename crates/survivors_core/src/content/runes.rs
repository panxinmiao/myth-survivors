//! Battlefield runes recovered from the pinned original client's local simulation.
//! See `scripts/extract_original_runes.py` for the source records.
use crate::{EntityId, Vec2};

pub const RUNE_FIRST_SPAWN_SECONDS: f32 = 40.0;
pub const RUNE_SPAWN_INTERVAL_SECONDS: f32 = 45.0;
pub const RUNE_MAX_PICKUPS: usize = 2;
pub const RUNE_PICKUP_RADIUS: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RuneKind {
    Speed,
    Berserking,
    Restoration,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuneDefinition {
    pub name: &'static str,
    pub name_zh: &'static str,
    pub object_entry: u32,
    /// GameObjectDisplayInfo ID, not a CreatureDisplayInfo ID.
    pub display_id: u32,
    pub spell_id: u32,
    /// Seconds. Restoration is instantaneous and has no timed buff.
    pub duration: f32,
    /// Additive movement/damage bonus, or fraction of maximum HP restored.
    pub magnitude: f32,
}

impl RuneKind {
    pub const ALL: [Self; 3] = [Self::Speed, Self::Berserking, Self::Restoration];

    pub const fn definition(self) -> RuneDefinition {
        match self {
            Self::Speed => RuneDefinition {
                name: "Speed Rune",
                name_zh: "速度符文",
                object_entry: 9006,
                display_id: 5931,
                spell_id: 23451,
                duration: 10.0,
                magnitude: 0.6,
            },
            Self::Berserking => RuneDefinition {
                name: "Berserker Rune",
                name_zh: "狂暴符文",
                object_entry: 9007,
                display_id: 5995,
                spell_id: 23505,
                duration: 15.0,
                magnitude: 0.5,
            },
            Self::Restoration => RuneDefinition {
                name: "Restoration Rune",
                name_zh: "恢复符文",
                object_entry: 9008,
                display_id: 5991,
                spell_id: 23493,
                duration: 0.0,
                magnitude: 0.5,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunePickupSnapshot {
    pub id: EntityId,
    pub kind: RuneKind,
    pub position: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuneBuffSnapshot {
    pub kind: RuneKind,
    pub duration: f32,
    pub remaining: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuneSnapshot {
    pub pickups: Vec<RunePickupSnapshot>,
    pub buffs: Vec<RuneBuffSnapshot>,
    pub next_spawn_remaining: f32,
}
