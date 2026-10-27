//! Renderer-free public domain contract.
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeKind {
    Skill(SkillId),
    Heal,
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
