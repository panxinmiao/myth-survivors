// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::SinisterStrike,
        modifiers: &[(2, 4.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Eviscerate,
        modifiers: &[(0, 0.44999998807907104)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::BladeFlurry,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Rupture,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::KidneyShot,
        modifiers: &[(2, 4.0), (0, 0.5), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Gouge,
        modifiers: &[(2, 4.0), (0, 0.5), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::GhostlyStrike,
        modifiers: &[(2, 4.0), (0, 0.5), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::AdrenalineRush,
        modifiers: &[(4, 1.0), (1, 0.3499999940395355), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Backstab,
        modifiers: &[(0, 0.44999998807907104)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SliceAndDice,
        modifiers: &[(4, 1.0), (1, 0.3499999940395355), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SealFate,
        modifiers: &[(0, 0.6000000238418579), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:sinister_strike",
        name_en: "Medallion of the Bladestorm: Sinister Strike",
        name_zh: "剑刃风暴徽章: 邪恶攻击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:eviscerate",
        name_en: "The Reaper's Amulet: Eviscerate",
        name_zh: "收割者护符: 剔骨",
        icon: "INV_Jewelry_Necklace_27Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:blade_flurry",
        name_en: "Heart of the Earthshaker: Blade Flurry",
        name_zh: "撼地者之心: 剑刃乱舞",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:rupture",
        name_en: "Pendant of the Plague: Rupture",
        name_zh: "瘟疫坠饰: 割裂",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:kidney_shot",
        name_en: "Medallion of the Bladestorm: Kidney Shot",
        name_zh: "剑刃风暴徽章: 肾击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:gouge",
        name_en: "Medallion of the Bladestorm: Gouge",
        name_zh: "剑刃风暴徽章: 凿击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:ghostly_strike",
        name_en: "Medallion of the Bladestorm: Ghostly Strike",
        name_zh: "剑刃风暴徽章: 鬼魅攻击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:adrenaline_rush",
        name_en: "The Eternal Talisman: Adrenaline Rush",
        name_zh: "永恒护符: 冲动",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:backstab",
        name_en: "The Reaper's Amulet: Backstab",
        name_zh: "收割者护符: 背刺",
        icon: "INV_Jewelry_Necklace_27Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:slice_and_dice",
        name_en: "The Eternal Talisman: Slice and Dice",
        name_zh: "永恒护符: 切割",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:seal_fate",
        name_en: "Charm of the Fated Hour: Seal Fate",
        name_zh: "命定时刻护符: 封印命运",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::SinisterStrike,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784313, 1, 15, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["sinister_strike"],
                strings: &[(16, "sinister_strike")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784313, 1, 15, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["sinister_strike"],
                strings: &[(16, "sinister_strike")],
            },
            SourceEffect {
                tag: 9,
                words: [
                    9, 12721, 1061997773, 1086324736, 0, 0, 1, 0, 1187784313, 1, 15, 0, 0, 0, 0, 0,
                ],
                skills: &["sinister_strike"],
                strings: &[(32, "sinister_strike")],
            },
        ],
    ),
    (
        crate::SkillId::Eviscerate,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784328, 1, 10, 0, 1055286886, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["eviscerate"],
                strings: &[(16, "eviscerate")],
            },
            SourceEffect {
                tag: 10,
                words: [
                    10, 1056964608, 1, 0, 1187784328, 1, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["eviscerate"],
                strings: &[(16, "eviscerate")],
            },
            SourceEffect {
                tag: 4,
                words: [
                    4, 1056964608, 1086324736, 0, 0, 0, 0, 0, 1, 0, 1187784328, 1, 10, 0, 0, 0,
                ],
                skills: &["eviscerate"],
                strings: &[(40, "eviscerate")],
            },
        ],
    ),
    (
        crate::SkillId::BladeFlurry,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784338, 1, 12, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["blade_flurry"],
                strings: &[(16, "blade_flurry")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784338, 1, 12, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["blade_flurry"],
                strings: &[(16, "blade_flurry")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187784338, 1, 12, 0, 0, 0,
                ],
                skills: &["blade_flurry"],
                strings: &[(40, "blade_flurry")],
            },
        ],
    ),
    (
        crate::SkillId::Rupture,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784350, 1, 7, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rupture"],
                strings: &[(16, "rupture")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784350, 1, 7, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rupture"],
                strings: &[(16, "rupture")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 1943, 2, 0, 1, 0, 1187784350, 1, 7, 0, 0, 0, 0, 0,
                ],
                skills: &["rupture"],
                strings: &[(32, "rupture")],
            },
        ],
    ),
    (
        crate::SkillId::KidneyShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784357, 1, 11, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["kidney_shot"],
                strings: &[(16, "kidney_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784357, 1, 11, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["kidney_shot"],
                strings: &[(16, "kidney_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784357, 1, 11, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["kidney_shot"],
                strings: &[(16, "kidney_shot")],
            },
        ],
    ),
    (
        crate::SkillId::Gouge,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784368, 1, 5, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["gouge"],
                strings: &[(16, "gouge")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784368, 1, 5, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["gouge"],
                strings: &[(16, "gouge")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784368, 1, 5, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["gouge"],
                strings: &[(16, "gouge")],
            },
        ],
    ),
    (
        crate::SkillId::GhostlyStrike,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784373, 1, 14, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["ghostly_strike"],
                strings: &[(16, "ghostly_strike")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784373, 1, 14, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["ghostly_strike"],
                strings: &[(16, "ghostly_strike")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784373, 1, 14, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["ghostly_strike"],
                strings: &[(16, "ghostly_strike")],
            },
        ],
    ),
    (
        crate::SkillId::AdrenalineRush,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784387, 1, 15, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["adrenaline_rush"],
                strings: &[(16, "adrenaline_rush")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784387, 1, 15, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["adrenaline_rush"],
                strings: &[(16, "adrenaline_rush")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784387, 1, 15, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["adrenaline_rush"],
                strings: &[(16, "adrenaline_rush")],
            },
        ],
    ),
    (
        crate::SkillId::Backstab,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784402, 1, 8, 0, 1055286886, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["backstab"],
                strings: &[(16, "backstab")],
            },
            SourceEffect {
                tag: 10,
                words: [
                    10, 1056964608, 1, 0, 1187784402, 1, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["backstab"],
                strings: &[(16, "backstab")],
            },
            SourceEffect {
                tag: 4,
                words: [
                    4, 1056964608, 1086324736, 0, 0, 0, 0, 0, 1, 0, 1187784402, 1, 8, 0, 0, 0,
                ],
                skills: &["backstab"],
                strings: &[(40, "backstab")],
            },
        ],
    ),
    (
        crate::SkillId::SliceAndDice,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784410, 1, 14, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["slice_and_dice"],
                strings: &[(16, "slice_and_dice")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784410, 1, 14, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["slice_and_dice"],
                strings: &[(16, "slice_and_dice")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784410, 1, 14, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["slice_and_dice"],
                strings: &[(16, "slice_and_dice")],
            },
        ],
    ),
    (
        crate::SkillId::SealFate,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784424, 1, 9, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["seal_fate"],
                strings: &[(16, "seal_fate")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784424, 1, 9, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["seal_fate"],
                strings: &[(16, "seal_fate")],
            },
        ],
    ),
];
