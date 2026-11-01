//! SHA-bound racial rules extracted by `scripts/extract_original_racial.py`.
use crate::{EquipmentBonuses, RaceId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RacialEffect {
    DamageBuff,
    HasteBuff,
    AbsorbShield,
    LowHealthImmunity,
    /// Both source status2 and status3 use the same capped control executor.
    AreaControl,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacialDefinition {
    pub key: &'static str,
    pub name: &'static str,
    pub name_zh: &'static str,
    pub icon: &'static str,
    pub spell_id: u32,
    pub base_cooldown: f32,
    pub base_duration: f32,
    pub effect: RacialEffect,
    pub status_tag: u8,
    pub amount: f32,
    pub base_damage: f32,
    pub radius: f32,
}

pub const HUMAN_PERCEPTION: RacialDefinition = RacialDefinition {
    key: "perception",
    name: "Perception",
    name_zh: "感知",
    icon: "Spell_Nature_Sleep",
    spell_id: 20600,
    effect: RacialEffect::DamageBuff,
    status_tag: 8,
    base_cooldown: 30.0,
    base_duration: 10.0,
    amount: 0.15,
    base_damage: 0.0,
    radius: 0.0,
};

pub const ORC_BLOOD_FURY: RacialDefinition = RacialDefinition {
    key: "blood_fury",
    name: "Blood Fury",
    name_zh: "血性狂乱",
    icon: "Racial_Orc_BerserkerStrength",
    spell_id: 23234,
    effect: RacialEffect::DamageBuff,
    status_tag: 8,
    base_cooldown: 40.0,
    base_duration: 12.0,
    amount: 0.35,
    base_damage: 0.0,
    radius: 0.0,
};

pub const DWARF_STONEFORM: RacialDefinition = RacialDefinition {
    key: "stoneform",
    name: "Stoneform",
    name_zh: "石像形态",
    icon: "Spell_Shadow_UnholyStrength",
    spell_id: 20594,
    effect: RacialEffect::AbsorbShield,
    status_tag: 7,
    base_cooldown: 45.0,
    base_duration: 8.0,
    amount: 0.3,
    base_damage: 0.0,
    radius: 0.0,
};

pub const NIGHTELF_SHADOWMELD: RacialDefinition = RacialDefinition {
    key: "shadowmeld",
    name: "Shadowmeld",
    name_zh: "影遁",
    icon: "Ability_Ambush",
    spell_id: 20580,
    effect: RacialEffect::LowHealthImmunity,
    status_tag: 12,
    base_cooldown: 75.0,
    base_duration: 3.0,
    amount: 0.0,
    base_damage: 0.0,
    radius: 0.0,
};

pub const UNDEAD_WILL_OF_THE_FORSAKEN: RacialDefinition = RacialDefinition {
    key: "will_of_the_forsaken",
    name: "Will of the Forsaken",
    name_zh: "亡灵意志",
    icon: "Spell_Shadow_RaiseDead",
    spell_id: 7744,
    effect: RacialEffect::LowHealthImmunity,
    status_tag: 12,
    base_cooldown: 60.0,
    base_duration: 4.0,
    amount: 0.0,
    base_damage: 0.0,
    radius: 0.0,
};

pub const TAUREN_WAR_STOMP: RacialDefinition = RacialDefinition {
    key: "war_stomp",
    name: "War Stomp",
    name_zh: "战争践踏",
    icon: "Ability_WarStomp",
    spell_id: 20549,
    effect: RacialEffect::AreaControl,
    status_tag: 3,
    base_cooldown: 15.0,
    base_duration: 0.0,
    amount: 2.0,
    base_damage: 12.0,
    radius: 8.0,
};

pub const GNOME_ESCAPE_ARTIST: RacialDefinition = RacialDefinition {
    key: "escape_artist",
    name: "Escape Artist",
    name_zh: "逃命专家",
    icon: "Ability_Rogue_Trip",
    spell_id: 20589,
    effect: RacialEffect::AreaControl,
    status_tag: 2,
    base_cooldown: 20.0,
    base_duration: 0.0,
    amount: 2.0,
    base_damage: 6.0,
    radius: 8.0,
};

pub const TROLL_BERSERKING: RacialDefinition = RacialDefinition {
    key: "berserking",
    name: "Berserking",
    name_zh: "狂暴",
    icon: "Racial_Troll_Berserk",
    spell_id: 26635,
    effect: RacialEffect::HasteBuff,
    status_tag: 9,
    base_cooldown: 35.0,
    base_duration: 10.0,
    amount: 0.3,
    base_damage: 0.0,
    radius: 0.0,
};

impl RaceId {
    pub const fn racial(self) -> RacialDefinition {
        match self {
            Self::Human => HUMAN_PERCEPTION,
            Self::Orc => ORC_BLOOD_FURY,
            Self::Dwarf => DWARF_STONEFORM,
            Self::NightElf => NIGHTELF_SHADOWMELD,
            Self::Undead => UNDEAD_WILL_OF_THE_FORSAKEN,
            Self::Tauren => TAUREN_WAR_STOMP,
            Self::Gnome => GNOME_ESCAPE_ARTIST,
            Self::Troll => TROLL_BERSERKING,
        }
    }

    pub fn passive_bonuses(self) -> EquipmentBonuses {
        let mut stats = EquipmentBonuses::default();
        // Source race-stat tags differ from the shared talent-stat tags.
        let values: &[(usize, f32)] = match self {
            Self::Human => &[(10, 0.1), (11, 0.2)],
            Self::Orc => &[(2, 0.1)],
            Self::Dwarf => &[(0, 0.06), (9, 0.3)],
            Self::NightElf => &[(7, 0.08), (5, 0.05)],
            Self::Undead => &[(15, 1.0), (5, 0.04)],
            Self::Tauren => &[(2, 0.15)],
            Self::Gnome => &[(1, 0.08), (12, 0.2)],
            Self::Troll => &[(6, 1.5), (3, 0.03)],
        };
        for &(tag, value) in values {
            crate::class_effects::add_stat(&mut stats, tag, value);
        }
        stats
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RacialSnapshot {
    /// Read-only receipt of actual racial timer writes.
    pub cooldown_revision: u64,
    pub race_id: RaceId,
    pub definition: RacialDefinition,
    /// Effective cooldown for the next successful cast, including global haste.
    pub cooldown: f32,
    pub cooldown_remaining: f32,
    pub duration: f32,
    pub active_remaining: f32,
    /// Current damage buff magnitude; zero while inactive.
    pub damage_bonus: f32,
    /// Selected race passives and the currently active timed modifier.
    pub stats: EquipmentBonuses,
    pub cast_sequence: u64,
    pub shield_remaining: f32,
    pub immune: bool,
}
