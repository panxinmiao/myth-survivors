//! Stable original content identities, independent from assets and UI selection.
use crate::{Config, SkillId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClassId {
    #[default]
    Mage,
    Warrior,
}
impl ClassId {
    pub const ALL: [Self; 2] = [Self::Mage, Self::Warrior];
    pub const fn raw(self) -> u8 {
        match self {
            Self::Mage => 8,
            Self::Warrior => 1,
        }
    }
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            8 => Some(Self::Mage),
            1 => Some(Self::Warrior),
            _ => None,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Mage => "mage",
            Self::Warrior => "warrior",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Mage => "法师",
            Self::Warrior => "战士",
        }
    }
    pub fn skills(self) -> &'static [SkillId] {
        match self {
            Self::Mage => &SkillId::MAGE,
            Self::Warrior => &SkillId::WARRIOR,
        }
    }
    pub const fn initial_skill(self) -> SkillId {
        match self {
            Self::Mage => SkillId::Fireball,
            Self::Warrior => SkillId::Cleave,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegionId {
    #[default]
    Elwynn,
    Duskwood,
}
impl RegionId {
    pub const fn gear_drop_slots(self) -> [usize; 5] {
        match self {
            Self::Elwynn => [0, 1, 2, 3, 8],
            Self::Duskwood => [4, 5, 6, 7, 8],
        }
    }
    pub const ALL: [Self; 2] = [Self::Elwynn, Self::Duskwood];
    pub const fn raw(self) -> u8 {
        match self {
            Self::Elwynn => 0,
            Self::Duskwood => 1,
        }
    }
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Elwynn),
            1 => Some(Self::Duskwood),
            _ => None,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Elwynn => "elwynn",
            Self::Duskwood => "duskwood",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Elwynn => "艾尔文森林",
            Self::Duskwood => "暮色森林",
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
        // Original class base HP records; see warrior-source.json.
        if class_id == ClassId::Warrior {
            config.hero_hp = 230.;
        }
        if region_id == RegionId::Duskwood {
            config.zone_multiplier = 0.97;
            config.enemy_types = crate::encounter::duskwood_enemies();
            config.bosses = crate::encounter::duskwood_bosses();
        }
        config
    }
}
