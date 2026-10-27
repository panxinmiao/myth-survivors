//! Fixed Human racial data recovered from the installed client.
//! Proof: artifacts/progression-restoration/racial-human-original.json.
use crate::EquipmentBonuses;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacialDefinition {
    pub key: &'static str,
    pub name: &'static str,
    pub name_zh: &'static str,
    pub icon: &'static str,
    pub spell_id: u32,
    pub base_cooldown: f32,
    pub base_duration: f32,
}

pub const HUMAN_PERCEPTION: RacialDefinition = RacialDefinition {
    key: "perception",
    name: "Perception",
    name_zh: "感知",
    icon: "Spell_Nature_Sleep",
    spell_id: 20600,
    base_cooldown: 30.0,
    base_duration: 10.0,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacialSnapshot {
    pub definition: RacialDefinition,
    /// Effective cooldown for the next successful cast, including global haste.
    pub cooldown: f32,
    pub cooldown_remaining: f32,
    pub duration: f32,
    pub active_remaining: f32,
    /// Current Perception magnitude; zero while inactive.
    pub damage_bonus: f32,
    /// Human Spirit, Diplomacy and the currently active Perception modifier.
    pub stats: EquipmentBonuses,
    pub cast_sequence: u64,
}
