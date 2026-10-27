// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::Consecration,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Exorcism,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HammerOfWrath,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyShock,
        modifiers: &[(2, 4.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyWrath,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Judgement,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HammerOfJustice,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyLight,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DivineShield,
        modifiers: &[(4, 1.0), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyShield,
        modifiers: &[(4, 1.0), (0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Redemption,
        modifiers: &[(0, 0.6000000238418579), (3, 0.4000000059604645), (6, 0.5)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:consecration",
        name_en: "Amulet of the Inferno: Consecration",
        name_zh: "炼狱护符: 奉献",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:exorcism",
        name_en: "Eye of the Splitting Sky: Exorcism",
        name_zh: "裂空之眼: 驱邪术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:hammer_of_wrath",
        name_en: "Eye of the Splitting Sky: Hammer of Wrath",
        name_zh: "裂空之眼: 愤怒之锤",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_shock",
        name_en: "Stormcaller's Amulet: Holy Shock",
        name_zh: "唤暴者护符: 神圣震击",
        icon: "INV_Jewelry_Necklace_AhnQiraj_02",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_wrath",
        name_en: "Heart of the Earthshaker: Holy Wrath",
        name_zh: "撼地者之心: 神圣愤怒",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:judgement",
        name_en: "Eye of the Splitting Sky: Judgement",
        name_zh: "裂空之眼: 审判",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:hammer_of_justice",
        name_en: "Eye of the Splitting Sky: Hammer of Justice",
        name_zh: "裂空之眼: 制裁之锤",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_light",
        name_en: "The Eternal Talisman: Holy Light",
        name_zh: "永恒护符: 圣光术",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:divine_shield",
        name_en: "The Eternal Talisman: Divine Shield",
        name_zh: "永恒护符: 圣盾术",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_shield",
        name_en: "The Eternal Talisman: Holy Shield",
        name_zh: "永恒护符: 神圣之盾",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:redemption",
        name_en: "Charm of the Fated Hour: Redemption",
        name_zh: "命定时刻护符: 救赎",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::Consecration,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783469, 1, 12, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["consecration"],
                strings: &[(16, "consecration")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783469, 1, 12, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["consecration"],
                strings: &[(16, "consecration")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783469, 1, 12, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["consecration"],
                strings: &[(16, "consecration")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187783469, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["consecration"],
                strings: &[(32, "consecration")],
            },
        ],
    ),
    (
        crate::SkillId::Exorcism,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783481, 1, 8, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["exorcism"],
                strings: &[(16, "exorcism")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783481, 1, 8, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["exorcism"],
                strings: &[(16, "exorcism")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783481, 1, 8, 0, 0, 0, 0, 0,
                ],
                skills: &["exorcism"],
                strings: &[(32, "exorcism")],
            },
        ],
    ),
    (
        crate::SkillId::HammerOfWrath,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783489, 1, 15, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_wrath"],
                strings: &[(16, "hammer_of_wrath")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783489, 1, 15, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_wrath"],
                strings: &[(16, "hammer_of_wrath")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783489, 1, 15, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_wrath"],
                strings: &[(32, "hammer_of_wrath")],
            },
        ],
    ),
    (
        crate::SkillId::HolyShock,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783504, 1, 10, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shock"],
                strings: &[(16, "holy_shock")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783504, 1, 10, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shock"],
                strings: &[(16, "holy_shock")],
            },
            SourceEffect {
                tag: 7,
                words: [
                    7, 1050253722, 1, 1065353216, 0, 0, 1, 0, 1187783504, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shock"],
                strings: &[(32, "holy_shock")],
            },
        ],
    ),
    (
        crate::SkillId::HolyWrath,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783514, 1, 10, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_wrath"],
                strings: &[(16, "holy_wrath")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783514, 1, 10, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_wrath"],
                strings: &[(16, "holy_wrath")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187783514, 1, 10, 0, 0, 0,
                ],
                skills: &["holy_wrath"],
                strings: &[(40, "holy_wrath")],
            },
        ],
    ),
    (
        crate::SkillId::Judgement,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783524, 1, 9, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["judgement"],
                strings: &[(16, "judgement")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783524, 1, 9, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["judgement"],
                strings: &[(16, "judgement")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783524, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["judgement"],
                strings: &[(32, "judgement")],
            },
        ],
    ),
    (
        crate::SkillId::HammerOfJustice,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783533, 1, 17, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_justice"],
                strings: &[(16, "hammer_of_justice")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783533, 1, 17, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_justice"],
                strings: &[(16, "hammer_of_justice")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783533, 1, 17, 0, 0, 0, 0, 0,
                ],
                skills: &["hammer_of_justice"],
                strings: &[(32, "hammer_of_justice")],
            },
        ],
    ),
    (
        crate::SkillId::HolyLight,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783550, 1, 10, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_light"],
                strings: &[(16, "holy_light")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783550, 1, 10, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_light"],
                strings: &[(16, "holy_light")],
            },
            SourceEffect {
                tag: 18,
                words: [
                    18, 1053609165, 1053609165, 0, 7, 0, 1, 0, 1187783550, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_light"],
                strings: &[(32, "holy_light")],
            },
        ],
    ),
    (
        crate::SkillId::DivineShield,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783560, 1, 13, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["divine_shield"],
                strings: &[(16, "divine_shield")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783560, 1, 13, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["divine_shield"],
                strings: &[(16, "divine_shield")],
            },
            SourceEffect {
                tag: 12,
                words: [
                    12, 642, 1045220557, 1088421888, 15237, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::HolyShield,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783573, 1, 11, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shield"],
                strings: &[(16, "holy_shield")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783573, 1, 11, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shield"],
                strings: &[(16, "holy_shield")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783573, 1, 11, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_shield"],
                strings: &[(16, "holy_shield")],
            },
            SourceEffect {
                tag: 12,
                words: [
                    12, 20925, 1045220557, 1088421888, 15237, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::Redemption,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783584, 1, 10, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["redemption"],
                strings: &[(16, "redemption")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783584, 1, 10, 0, 1053609165, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["redemption"],
                strings: &[(16, "redemption")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783584, 1, 10, 0, 1056964608, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["redemption"],
                strings: &[(16, "redemption")],
            },
        ],
    ),
];
