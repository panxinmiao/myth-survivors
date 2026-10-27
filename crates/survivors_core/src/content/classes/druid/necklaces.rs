// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 12] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::Wrath,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Moonfire,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Starfire,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Hurricane,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::InsectSwarm,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::EntanglingRoots,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Rejuvenation,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Regrowth,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Thorns,
        modifiers: &[(0, 0.6000000238418579)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Swipe,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Shred,
        modifiers: &[(2, 4.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FaerieFire,
        modifiers: &[(0, 0.6000000238418579), (3, 0.4000000059604645)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 12] = [
    JewelryDefinition {
        key: "legendary:wrath",
        name_en: "Eye of the Splitting Sky: Wrath",
        name_zh: "裂空之眼: 愤怒",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:moonfire",
        name_en: "Pendant of the Plague: Moonfire",
        name_zh: "瘟疫坠饰: 月火术",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:starfire",
        name_en: "Eye of the Splitting Sky: Starfire",
        name_zh: "裂空之眼: 星火术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:hurricane",
        name_en: "Amulet of the Inferno: Hurricane",
        name_zh: "炼狱护符: 飓风",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:insect_swarm",
        name_en: "Pendant of the Plague: Insect Swarm",
        name_zh: "瘟疫坠饰: 虫群",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:entangling_roots",
        name_en: "Eye of the Splitting Sky: Entangling Roots",
        name_zh: "裂空之眼: 纠缠根须",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:rejuvenation",
        name_en: "The Eternal Talisman: Rejuvenation",
        name_zh: "永恒护符: 回春术",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:regrowth",
        name_en: "The Eternal Talisman: Regrowth",
        name_zh: "永恒护符: 愈合",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:thorns",
        name_en: "The Eternal Talisman: Thorns",
        name_zh: "永恒护符: 荆棘术",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:swipe",
        name_en: "Heart of the Earthshaker: Swipe",
        name_zh: "撼地者之心: 挥击",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:shred",
        name_en: "Medallion of the Bladestorm: Shred",
        name_zh: "剑刃风暴徽章: 撕碎",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:faerie_fire",
        name_en: "Charm of the Fated Hour: Faerie Fire",
        name_zh: "命定时刻护符: 精灵之火",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::Wrath,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786434, 1, 5, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["wrath"],
                strings: &[(16, "wrath")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786434, 1, 5, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["wrath"],
                strings: &[(16, "wrath")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786434, 1, 5, 0, 0, 0, 0, 0,
                ],
                skills: &["wrath"],
                strings: &[(32, "wrath")],
            },
        ],
    ),
    (
        crate::SkillId::Moonfire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786439, 1, 8, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["moonfire"],
                strings: &[(16, "moonfire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786439, 1, 8, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["moonfire"],
                strings: &[(16, "moonfire")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 8921, 2, 0, 1, 0, 1187786439, 1, 8, 0, 0, 0, 0, 0,
                ],
                skills: &["moonfire"],
                strings: &[(32, "moonfire")],
            },
        ],
    ),
    (
        crate::SkillId::Starfire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786447, 1, 8, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["starfire"],
                strings: &[(16, "starfire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786447, 1, 8, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["starfire"],
                strings: &[(16, "starfire")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786447, 1, 8, 0, 0, 0, 0, 0,
                ],
                skills: &["starfire"],
                strings: &[(32, "starfire")],
            },
        ],
    ),
    (
        crate::SkillId::Hurricane,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786455, 1, 9, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hurricane"],
                strings: &[(16, "hurricane")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786455, 1, 9, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hurricane"],
                strings: &[(16, "hurricane")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786455, 1, 9, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hurricane"],
                strings: &[(16, "hurricane")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187786455, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["hurricane"],
                strings: &[(32, "hurricane")],
            },
        ],
    ),
    (
        crate::SkillId::InsectSwarm,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786464, 1, 12, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["insect_swarm"],
                strings: &[(16, "insect_swarm")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786464, 1, 12, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["insect_swarm"],
                strings: &[(16, "insect_swarm")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 5570, 2, 0, 1, 0, 1187786464, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["insect_swarm"],
                strings: &[(32, "insect_swarm")],
            },
        ],
    ),
    (
        crate::SkillId::EntanglingRoots,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786476, 1, 16, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["entangling_roots"],
                strings: &[(16, "entangling_roots")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786476, 1, 16, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["entangling_roots"],
                strings: &[(16, "entangling_roots")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786476, 1, 16, 0, 0, 0, 0, 0,
                ],
                skills: &["entangling_roots"],
                strings: &[(32, "entangling_roots")],
            },
        ],
    ),
    (
        crate::SkillId::Rejuvenation,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786492, 1, 12, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rejuvenation"],
                strings: &[(16, "rejuvenation")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786492, 1, 12, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rejuvenation"],
                strings: &[(16, "rejuvenation")],
            },
            SourceEffect {
                tag: 15,
                words: [
                    3599, 1028443341, 1, 1094713344, 7, 0, 1, 0, 1187786492, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["rejuvenation"],
                strings: &[(32, "rejuvenation")],
            },
        ],
    ),
    (
        crate::SkillId::Regrowth,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786504, 1, 8, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["regrowth"],
                strings: &[(16, "regrowth")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786504, 1, 8, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["regrowth"],
                strings: &[(16, "regrowth")],
            },
            SourceEffect {
                tag: 18,
                words: [
                    18, 1053609165, 1053609165, 0, 7, 0, 1, 0, 1187786504, 1, 8, 0, 0, 0, 0, 0,
                ],
                skills: &["regrowth"],
                strings: &[(32, "regrowth")],
            },
        ],
    ),
    (
        crate::SkillId::Thorns,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786512, 1, 6, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["thorns"],
                strings: &[(16, "thorns")],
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
        crate::SkillId::Swipe,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786518, 1, 5, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["swipe"],
                strings: &[(16, "swipe")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786518, 1, 5, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["swipe"],
                strings: &[(16, "swipe")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187786518, 1, 5, 0, 0, 0,
                ],
                skills: &["swipe"],
                strings: &[(40, "swipe")],
            },
        ],
    ),
    (
        crate::SkillId::Shred,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786534, 1, 5, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["shred"],
                strings: &[(16, "shred")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786534, 1, 5, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["shred"],
                strings: &[(16, "shred")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1056964608, 0, 0, 0, 1, 0, 1187786534, 1, 5, 0, 0, 0, 0, 0,
                ],
                skills: &["shred"],
                strings: &[(32, "shred")],
            },
        ],
    ),
    (
        crate::SkillId::FaerieFire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786523, 1, 11, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["faerie_fire"],
                strings: &[(16, "faerie_fire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786523, 1, 11, 0, 1053609165, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["faerie_fire"],
                strings: &[(16, "faerie_fire")],
            },
            SourceEffect {
                tag: 13,
                words: [
                    13, 1056964608, 1187786523, 1, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[(8, "faerie_fire")],
            },
        ],
    ),
];
