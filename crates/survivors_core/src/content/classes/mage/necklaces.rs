// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 13] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::Fireball,
        modifiers: &[(2, 1.0), (0, 0.2)],
        proc: SpellAmuletProc::Chain {
            targets: 2,
            fraction: 0.3,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Frostbolt,
        modifiers: &[(2, 1.0), (0, 0.2)],
        proc: SpellAmuletProc::Chain {
            targets: 2,
            fraction: 0.3,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ArcaneMissiles,
        modifiers: &[(2, 4.0), (0, 0.2)],
        proc: SpellAmuletProc::Repeat {
            chance: 0.3,
            count: 1,
            fraction: 1.0,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FrostNova,
        modifiers: &[(3, 0.6), (0, 0.35)],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ArcaneExplosion,
        modifiers: &[(3, 0.6), (0, 0.35)],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Blizzard,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::DeathExplosion {
            fraction: 0.3,
            radius: 7.0,
            spell_id: 11113,
            cap: 2,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Flamestrike,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::DeathExplosion {
            fraction: 0.3,
            radius: 7.0,
            spell_id: 11113,
            cap: 2,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FireBlast,
        modifiers: &[(2, 4.0), (0, 0.2)],
        proc: SpellAmuletProc::Repeat {
            chance: 0.3,
            count: 1,
            fraction: 1.0,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ConeOfCold,
        modifiers: &[(3, 0.6), (0, 0.3)],
        proc: SpellAmuletProc::Burn {
            fraction: 0.5,
            seconds: 4.0,
            spell_id: 12654,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::BlastWave,
        modifiers: &[(3, 0.6), (0, 0.35)],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Pyroblast,
        modifiers: &[(2, 1.0), (0, 0.2)],
        proc: SpellAmuletProc::Chain {
            targets: 2,
            fraction: 0.3,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::IceBarrier,
        modifiers: &[(0, 0.6), (1, 0.35), (6, 1.0)],
        proc: SpellAmuletProc::ShieldBurst {
            fraction: 0.5,
            radius: 1e+01,
            spell_id: 122,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Polymorph,
        modifiers: &[(0, 0.6), (3, 0.4)],
        proc: SpellAmuletProc::RepeatExplosion(0.5),
    },
];
pub const JEWELRY: [JewelryDefinition; 13] = [
    JewelryDefinition {
        key: "legendary:fireball",
        name_en: "Eye of the Splitting Sky: Fireball",
        name_zh: "裂空之眼: 火球术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:frostbolt",
        name_en: "Eye of the Splitting Sky: Frostbolt",
        name_zh: "裂空之眼: 寒冰箭",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:arcane_missiles",
        name_en: "Stormcaller's Amulet: Arcane Missiles",
        name_zh: "唤暴者护符: 奥术飞弹",
        icon: "INV_Jewelry_Necklace_AhnQiraj_02",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:frost_nova",
        name_en: "Heart of the Earthshaker: Frost Nova",
        name_zh: "撼地者之心: 冰霜新星",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:arcane_explosion",
        name_en: "Heart of the Earthshaker: Arcane Explosion",
        name_zh: "撼地者之心: 魔爆术",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:blizzard",
        name_en: "Amulet of the Inferno: Blizzard",
        name_zh: "炼狱护符: 暴风雪",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:flamestrike",
        name_en: "Amulet of the Inferno: Flamestrike",
        name_zh: "炼狱护符: 烈焰风暴",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:fire_blast",
        name_en: "Stormcaller's Amulet: Fire Blast",
        name_zh: "唤暴者护符: 火焰冲击",
        icon: "INV_Jewelry_Necklace_AhnQiraj_02",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:cone_of_cold",
        name_en: "Breath of the Black Dragon: Cone of Cold",
        name_zh: "黑龙之息: 冰锥术",
        icon: "INV_Jewelry_Necklace_19",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:blast_wave",
        name_en: "Heart of the Earthshaker: Blast Wave",
        name_zh: "撼地者之心: 冲击波",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:pyroblast",
        name_en: "Eye of the Splitting Sky: Pyroblast",
        name_zh: "裂空之眼: 炎爆术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:ice_barrier",
        name_en: "The Eternal Talisman: Ice Barrier",
        name_zh: "永恒护符: 寒冰护体",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:polymorph",
        name_en: "Charm of the Fated Hour: Polymorph",
        name_zh: "命定时刻护符: 变形术",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[];
