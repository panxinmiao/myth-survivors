//! Stable original content identities, independent from assets and UI selection.
use crate::{Config, SkillId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClassId {
    #[default]
    Mage,
    Warrior,
    Paladin,
    Hunter,
    Rogue,
    Priest,
    Shaman,
    Warlock,
    Druid,
}
impl ClassId {
    pub const ALL: [Self; 9] = [
        Self::Mage,
        Self::Warrior,
        Self::Paladin,
        Self::Hunter,
        Self::Rogue,
        Self::Priest,
        Self::Shaman,
        Self::Warlock,
        Self::Druid,
    ];
    pub const fn raw(self) -> u8 {
        match self {
            Self::Mage => 8,
            Self::Warrior => 1,
            Self::Paladin => 2,
            Self::Hunter => 3,
            Self::Rogue => 4,
            Self::Priest => 5,
            Self::Shaman => 7,
            Self::Warlock => 9,
            Self::Druid => 11,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Mage => "mage",
            Self::Warrior => "warrior",
            Self::Paladin => "paladin",
            Self::Hunter => "hunter",
            Self::Rogue => "rogue",
            Self::Priest => "priest",
            Self::Shaman => "shaman",
            Self::Warlock => "warlock",
            Self::Druid => "druid",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Mage => "法师",
            Self::Warrior => "战士",
            Self::Paladin => "圣骑士",
            Self::Hunter => "猎人",
            Self::Rogue => "潜行者",
            Self::Priest => "牧师",
            Self::Shaman => "萨满祭司",
            Self::Warlock => "术士",
            Self::Druid => "德鲁伊",
        }
    }
    pub const fn power_type(self) -> u8 {
        match self {
            Self::Mage => 0,
            Self::Warrior => 1,
            Self::Paladin => 0,
            Self::Hunter => 0,
            Self::Rogue => 3,
            Self::Priest => 0,
            Self::Shaman => 0,
            Self::Warlock => 0,
            Self::Druid => 0,
        }
    }
    pub const fn base_hp(self) -> f32 {
        match self {
            Self::Mage => 215.0,
            Self::Warrior => 230.0,
            Self::Paladin => 245.0,
            Self::Hunter => 240.0,
            Self::Rogue => 190.0,
            Self::Priest => 170.0,
            Self::Shaman => 195.0,
            Self::Warlock => 165.0,
            Self::Druid => 205.0,
        }
    }
    pub const fn gear_slot_count(self) -> usize {
        match self {
            Self::Mage => 9,
            Self::Warrior => 9,
            Self::Paladin => 9,
            Self::Hunter => 9,
            Self::Rogue => 10,
            Self::Priest => 9,
            Self::Shaman => 10,
            Self::Warlock => 9,
            Self::Druid => 9,
        }
    }
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            8 => Some(Self::Mage),
            1 => Some(Self::Warrior),
            2 => Some(Self::Paladin),
            3 => Some(Self::Hunter),
            4 => Some(Self::Rogue),
            5 => Some(Self::Priest),
            7 => Some(Self::Shaman),
            9 => Some(Self::Warlock),
            11 => Some(Self::Druid),
            _ => None,
        }
    }
    pub fn skills(self) -> &'static [SkillId] {
        match self {
            Self::Mage => &SkillId::MAGE,
            Self::Warrior => &SkillId::WARRIOR,
            Self::Paladin => &SkillId::PALADIN,
            Self::Hunter => &SkillId::HUNTER,
            Self::Rogue => &SkillId::ROGUE,
            Self::Priest => &SkillId::PRIEST,
            Self::Shaman => &SkillId::SHAMAN,
            Self::Warlock => &SkillId::WARLOCK,
            Self::Druid => &SkillId::DRUID,
        }
    }
    pub const fn initial_skill(self) -> SkillId {
        match self {
            Self::Mage => SkillId::Fireball,
            Self::Warrior => SkillId::Cleave,
            Self::Paladin => SkillId::Consecration,
            Self::Hunter => SkillId::AutoShot,
            Self::Rogue => SkillId::SinisterStrike,
            Self::Priest => SkillId::Smite,
            Self::Shaman => SkillId::LightningBolt,
            Self::Warlock => SkillId::ShadowBolt,
            Self::Druid => SkillId::Wrath,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegionId {
    #[default]
    Elwynn,
    Duskwood,
    WarsongGulch,
    Ungoro,
    ArathiBasin,
    Feralas,
    GurubashiArena,
    ScarletMonastery,
    AlteracValley,
    BlackrockMountain,
    AhnQiraj,
    Naxxramas,
}
impl RegionId {
    pub const ALL: [Self; 12] = [
        Self::Elwynn,
        Self::Duskwood,
        Self::WarsongGulch,
        Self::Ungoro,
        Self::ArathiBasin,
        Self::Feralas,
        Self::GurubashiArena,
        Self::ScarletMonastery,
        Self::AlteracValley,
        Self::BlackrockMountain,
        Self::AhnQiraj,
        Self::Naxxramas,
    ];
    pub const fn raw(self) -> u8 {
        self as u8
    }
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Elwynn),
            1 => Some(Self::Duskwood),
            2 => Some(Self::WarsongGulch),
            3 => Some(Self::Ungoro),
            4 => Some(Self::ArathiBasin),
            5 => Some(Self::Feralas),
            6 => Some(Self::GurubashiArena),
            7 => Some(Self::ScarletMonastery),
            8 => Some(Self::AlteracValley),
            9 => Some(Self::BlackrockMountain),
            10 => Some(Self::AhnQiraj),
            11 => Some(Self::Naxxramas),
            _ => None,
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Elwynn => "elwynn",
            Self::Duskwood => "duskwood",
            Self::WarsongGulch => "wsg",
            Self::Ungoro => "ungoro",
            Self::ArathiBasin => "ab",
            Self::Feralas => "feralas",
            Self::GurubashiArena => "arena",
            Self::ScarletMonastery => "sm",
            Self::AlteracValley => "av",
            Self::BlackrockMountain => "brm",
            Self::AhnQiraj => "aq",
            Self::Naxxramas => "naxx",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Elwynn => "艾尔文森林",
            Self::Duskwood => "暮色森林",
            Self::WarsongGulch => "战歌峡谷",
            Self::Ungoro => "安戈洛环形山",
            Self::ArathiBasin => "阿拉希盆地",
            Self::Feralas => "菲拉斯",
            Self::GurubashiArena => "古拉巴什竞技场",
            Self::ScarletMonastery => "血色修道院",
            Self::AlteracValley => "奥特兰克山谷",
            Self::BlackrockMountain => "黑石山",
            Self::AhnQiraj => "安其拉之门",
            Self::Naxxramas => "纳克萨玛斯",
        }
    }
    #[allow(clippy::approx_constant)] // Exact SHA0258 zone headings, not calculated PI angles.
    pub const fn heading(self) -> f32 {
        match self {
            Self::Elwynn => 1.6,
            Self::Duskwood => 0.0,
            Self::WarsongGulch => 1.57,
            Self::Ungoro => 1.6,
            Self::ArathiBasin => 4.0,
            Self::Feralas => 6.05,
            Self::GurubashiArena => 0.0,
            Self::ScarletMonastery => 0.0,
            Self::AlteracValley => 1.0,
            Self::BlackrockMountain => 1.6,
            Self::AhnQiraj => 3.14,
            Self::Naxxramas => 0.0,
        }
    }
    pub const fn battlefield_radius(self) -> f32 {
        match self {
            Self::Elwynn => 120.0,
            Self::Duskwood => 120.0,
            Self::WarsongGulch => 120.0,
            Self::Ungoro => 120.0,
            Self::ArathiBasin => 127.5,
            Self::Feralas => 120.0,
            Self::GurubashiArena => 32.0,
            Self::ScarletMonastery => 150.0,
            Self::AlteracValley => 135.0,
            Self::BlackrockMountain => 120.0,
            Self::AhnQiraj => 120.0,
            Self::Naxxramas => 44.0,
        }
    }
    pub const fn hp_multiplier(self) -> f32 {
        match self {
            Self::Elwynn => 0.82,
            Self::Duskwood => 0.97,
            Self::WarsongGulch => 1.17,
            Self::Ungoro => 1.32,
            Self::ArathiBasin => 1.5,
            Self::Feralas => 2.05,
            Self::GurubashiArena => 2.95,
            Self::ScarletMonastery => 2.33,
            Self::AlteracValley => 2.95,
            Self::BlackrockMountain => 4.14,
            Self::AhnQiraj => 3.26,
            Self::Naxxramas => 6.25,
        }
    }
    pub const fn late_hp_factor(self) -> f32 {
        match self {
            Self::Elwynn => 0.0,
            Self::Duskwood => 0.0,
            Self::WarsongGulch => 0.0,
            Self::Ungoro => 0.0,
            Self::ArathiBasin => 0.0,
            Self::Feralas => 0.0,
            Self::GurubashiArena => 0.06,
            Self::ScarletMonastery => 0.12,
            Self::AlteracValley => 0.18,
            Self::BlackrockMountain => 0.25,
            Self::AhnQiraj => 0.32,
            Self::Naxxramas => 0.4,
        }
    }
    pub const fn gear_quality(self) -> u8 {
        match self {
            Self::Elwynn => 0,
            Self::Duskwood => 0,
            Self::WarsongGulch => 1,
            Self::Ungoro => 1,
            Self::ArathiBasin => 2,
            Self::Feralas => 2,
            Self::GurubashiArena => 3,
            Self::ScarletMonastery => 3,
            Self::AlteracValley => 5,
            Self::BlackrockMountain => 5,
            Self::AhnQiraj => 4,
            Self::Naxxramas => 4,
        }
    }
    pub const fn gear_drop_chance(self) -> f32 {
        match self {
            Self::Elwynn => 0.6,
            Self::Duskwood => 0.6,
            Self::WarsongGulch => 0.5,
            Self::Ungoro => 0.5,
            Self::ArathiBasin => 0.4,
            Self::Feralas => 0.4,
            Self::GurubashiArena => 0.3,
            Self::ScarletMonastery => 0.3,
            Self::AlteracValley => 0.25,
            Self::BlackrockMountain => 0.25,
            Self::AhnQiraj => 0.2,
            Self::Naxxramas => 0.2,
        }
    }
    pub const fn gear_drop_slots(self) -> [usize; 5] {
        match self {
            Self::Elwynn => [0, 1, 2, 3, 8],
            Self::Duskwood => [4, 5, 6, 7, 8],
            Self::WarsongGulch => [0, 1, 2, 3, 8],
            Self::Ungoro => [4, 5, 6, 7, 8],
            Self::ArathiBasin => [0, 1, 2, 3, 8],
            Self::Feralas => [4, 5, 6, 7, 8],
            Self::GurubashiArena => [0, 1, 2, 3, 8],
            Self::ScarletMonastery => [4, 5, 6, 7, 8],
            Self::AlteracValley => [0, 1, 2, 3, 8],
            Self::BlackrockMountain => [4, 5, 6, 7, 8],
            Self::AhnQiraj => [0, 1, 2, 3, 8],
            Self::Naxxramas => [4, 5, 6, 7, 8],
        }
    }
    pub const fn guardian_entries(self) -> [u32; 3] {
        match self {
            Self::Elwynn => [609, 610, 611],
            Self::Duskwood => [709, 710, 711],
            Self::WarsongGulch => [106, 107, 111],
            Self::Ungoro => [1209, 1210, 1211],
            Self::ArathiBasin => [1509, 1510, 1511],
            Self::Feralas => [809, 810, 811],
            Self::GurubashiArena => [909, 910, 911],
            Self::ScarletMonastery => [1309, 1310, 1311],
            Self::AlteracValley => [306, 307, 311],
            Self::BlackrockMountain => [1009, 1010, 1011],
            Self::AhnQiraj => [1109, 1110, 1111],
            Self::Naxxramas => [1412, 1413, 1414],
        }
    }
}
impl Config {
    pub fn for_content(class_id: ClassId, region_id: RegionId) -> Self {
        let mut config = Self {
            class_id,
            region_id,
            ..Self::default()
        };
        // SHA-pinned class records in classes-source.json.
        config.hero_hp = class_id.base_hp();
        config.zone_multiplier = region_id.hp_multiplier();
        config.battlefield_radius = Some(region_id.battlefield_radius());
        config.arena_half_size = region_id.battlefield_radius() + 16.;
        config.enemy_types = crate::encounter::region_enemies(region_id);
        config.bosses = crate::encounter::region_bosses(region_id);
        config.victory_seconds = config.bosses.last().map_or(960., |b| b.spawn_seconds);
        config
    }
}
