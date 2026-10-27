// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::LightningBolt,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ChainLightning,
        modifiers: &[(2, 4.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::EarthShock,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FlameShock,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FrostShock,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::LightningShield,
        modifiers: &[(0, 0.6000000238418579)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::MagmaTotem,
        modifiers: &[(4, 1.0), (3, 0.5), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SearingTotem,
        modifiers: &[(4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FireNova,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HealingWave,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::CallOfFlame,
        modifiers: &[(0, 0.6000000238418579), (3, 0.4000000059604645)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:lightning_bolt",
        name_en: "Eye of the Splitting Sky: Lightning Bolt",
        name_zh: "裂空之眼: 闪电箭",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:chain_lightning",
        name_en: "Talisman of the Tempest: Chain Lightning",
        name_zh: "暴风护符: 闪电链",
        icon: "INV_Jewelry_Necklace_30Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:earth_shock",
        name_en: "Eye of the Splitting Sky: Earth Shock",
        name_zh: "裂空之眼: 地震术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:flame_shock",
        name_en: "Pendant of the Plague: Flame Shock",
        name_zh: "瘟疫坠饰: 烈焰震击",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:frost_shock",
        name_en: "Eye of the Splitting Sky: Frost Shock",
        name_zh: "裂空之眼: 冰霜震击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:lightning_shield",
        name_en: "The Eternal Talisman: Lightning Shield",
        name_zh: "永恒护符: 闪电之盾",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:magma_totem",
        name_en: "Amulet of the Ancients: Magma Totem",
        name_zh: "先祖护符: 熔岩图腾",
        icon: "INV_Jewelry_Necklace_23",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:searing_totem",
        name_en: "Amulet of the Ancients: Searing Totem",
        name_zh: "先祖护符: 灼热图腾",
        icon: "INV_Jewelry_Necklace_23",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:fire_nova",
        name_en: "Heart of the Earthshaker: Fire Nova",
        name_zh: "撼地者之心: 火焰新星",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:healing_wave",
        name_en: "The Eternal Talisman: Healing Wave",
        name_zh: "永恒护符: 治疗波",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:call_of_flame",
        name_en: "Charm of the Fated Hour: Call of Flame",
        name_zh: "命定时刻护符: 火焰召唤",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::LightningBolt,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785119, 1, 14, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["lightning_bolt"],
                strings: &[(16, "lightning_bolt")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785119, 1, 14, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["lightning_bolt"],
                strings: &[(16, "lightning_bolt")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187785119, 1, 14, 0, 0, 0, 0, 0,
                ],
                skills: &["lightning_bolt"],
                strings: &[(32, "lightning_bolt")],
            },
        ],
    ),
    (
        crate::SkillId::ChainLightning,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785133, 1, 15, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["chain_lightning"],
                strings: &[(16, "chain_lightning")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785133, 1, 15, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["chain_lightning"],
                strings: &[(16, "chain_lightning")],
            },
            SourceEffect {
                tag: 23,
                words: [23, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::EarthShock,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785148, 1, 11, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["earth_shock"],
                strings: &[(16, "earth_shock")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785148, 1, 11, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["earth_shock"],
                strings: &[(16, "earth_shock")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187785148, 1, 11, 0, 0, 0, 0, 0,
                ],
                skills: &["earth_shock"],
                strings: &[(32, "earth_shock")],
            },
        ],
    ),
    (
        crate::SkillId::FlameShock,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785159, 1, 11, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["flame_shock"],
                strings: &[(16, "flame_shock")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785159, 1, 11, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["flame_shock"],
                strings: &[(16, "flame_shock")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 8050, 2, 0, 1, 0, 1187785159, 1, 11, 0, 0, 0, 0, 0,
                ],
                skills: &["flame_shock"],
                strings: &[(32, "flame_shock")],
            },
        ],
    ),
    (
        crate::SkillId::FrostShock,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785170, 1, 11, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_shock"],
                strings: &[(16, "frost_shock")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785170, 1, 11, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_shock"],
                strings: &[(16, "frost_shock")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187785170, 1, 11, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_shock"],
                strings: &[(32, "frost_shock")],
            },
        ],
    ),
    (
        crate::SkillId::LightningShield,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785181, 1, 16, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["lightning_shield"],
                strings: &[(16, "lightning_shield")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1048576000, 3, 1069547520, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::MagmaTotem,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785197, 1, 11, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["magma_totem"],
                strings: &[(16, "magma_totem")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785197, 1, 11, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["magma_totem"],
                strings: &[(16, "magma_totem")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785197, 1, 11, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["magma_totem"],
                strings: &[(16, "magma_totem")],
            },
            SourceEffect {
                tag: 22,
                words: [22, 1008981770, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::SearingTotem,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785208, 1, 13, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["searing_totem"],
                strings: &[(16, "searing_totem")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785208, 1, 13, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["searing_totem"],
                strings: &[(16, "searing_totem")],
            },
            SourceEffect {
                tag: 22,
                words: [22, 1008981770, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::FireNova,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785221, 1, 9, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["fire_nova"],
                strings: &[(16, "fire_nova")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785221, 1, 9, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["fire_nova"],
                strings: &[(16, "fire_nova")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187785221, 1, 9, 0, 0, 0,
                ],
                skills: &["fire_nova"],
                strings: &[(40, "fire_nova")],
            },
        ],
    ),
    (
        crate::SkillId::HealingWave,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785230, 1, 12, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["healing_wave"],
                strings: &[(16, "healing_wave")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785230, 1, 12, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["healing_wave"],
                strings: &[(16, "healing_wave")],
            },
            SourceEffect {
                tag: 18,
                words: [
                    18, 1053609165, 1053609165, 0, 7, 0, 1, 0, 1187785230, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["healing_wave"],
                strings: &[(32, "healing_wave")],
            },
        ],
    ),
    (
        crate::SkillId::CallOfFlame,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785242, 1, 13, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["call_of_flame"],
                strings: &[(16, "call_of_flame")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187785242, 1, 13, 0, 1053609165, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["call_of_flame"],
                strings: &[(16, "call_of_flame")],
            },
            SourceEffect {
                tag: 13,
                words: [
                    13, 1056964608, 1187785242, 1, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[(8, "call_of_flame")],
            },
        ],
    ),
];
