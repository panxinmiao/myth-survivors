// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::AutoShot,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ArcaneShot,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::MultiShot,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SerpentSting,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Volley,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ExplosiveTrap,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ConcussiveShot,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::AimedShot,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ImmolationTrap,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::FrostTrap,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HuntersMark,
        modifiers: &[(0, 0.6000000238418579), (3, 0.4000000059604645)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:auto_shot",
        name_en: "Eye of the Splitting Sky: Auto Shot",
        name_zh: "裂空之眼: 自动射击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:arcane_shot",
        name_en: "Eye of the Splitting Sky: Arcane Shot",
        name_zh: "裂空之眼: 奥术射击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:multi_shot",
        name_en: "Eye of the Splitting Sky: Multi-Shot",
        name_zh: "裂空之眼: 多重射击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:serpent_sting",
        name_en: "Pendant of the Plague: Serpent Sting",
        name_zh: "瘟疫坠饰: 毒蛇钉刺",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:volley",
        name_en: "Amulet of the Inferno: Volley",
        name_zh: "炼狱护符: 乱射",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:explosive_trap",
        name_en: "Heart of the Earthshaker: Explosive Trap",
        name_zh: "撼地者之心: 爆炸陷阱",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:concussive_shot",
        name_en: "Eye of the Splitting Sky: Concussive Shot",
        name_zh: "裂空之眼: 震荡射击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:aimed_shot",
        name_en: "Eye of the Splitting Sky: Aimed Shot",
        name_zh: "裂空之眼: 瞄准射击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:immolation_trap",
        name_en: "Amulet of the Inferno: Immolation Trap",
        name_zh: "炼狱护符: 献祭陷阱",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:frost_trap",
        name_en: "Amulet of the Inferno: Frost Trap",
        name_zh: "炼狱护符: 冰霜陷阱",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:hunters_mark",
        name_en: "Charm of the Fated Hour: Hunter's Mark",
        name_zh: "命定时刻护符: 猎人印记",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::AutoShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783897, 1, 9, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["auto_shot"],
                strings: &[(16, "auto_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783897, 1, 9, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["auto_shot"],
                strings: &[(16, "auto_shot")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783897, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["auto_shot"],
                strings: &[(32, "auto_shot")],
            },
        ],
    ),
    (
        crate::SkillId::ArcaneShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783906, 1, 11, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["arcane_shot"],
                strings: &[(16, "arcane_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783906, 1, 11, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["arcane_shot"],
                strings: &[(16, "arcane_shot")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783906, 1, 11, 0, 0, 0, 0, 0,
                ],
                skills: &["arcane_shot"],
                strings: &[(32, "arcane_shot")],
            },
        ],
    ),
    (
        crate::SkillId::MultiShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783917, 1, 10, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["multi_shot"],
                strings: &[(16, "multi_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783917, 1, 10, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["multi_shot"],
                strings: &[(16, "multi_shot")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783917, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["multi_shot"],
                strings: &[(32, "multi_shot")],
            },
        ],
    ),
    (
        crate::SkillId::SerpentSting,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783927, 1, 13, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["serpent_sting"],
                strings: &[(16, "serpent_sting")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783927, 1, 13, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["serpent_sting"],
                strings: &[(16, "serpent_sting")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 1978, 2, 0, 1, 0, 1187783927, 1, 13, 0, 0, 0, 0, 0,
                ],
                skills: &["serpent_sting"],
                strings: &[(32, "serpent_sting")],
            },
        ],
    ),
    (
        crate::SkillId::Volley,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783940, 1, 6, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["volley"],
                strings: &[(16, "volley")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783940, 1, 6, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["volley"],
                strings: &[(16, "volley")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783940, 1, 6, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["volley"],
                strings: &[(16, "volley")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187783940, 1, 6, 0, 0, 0, 0, 0,
                ],
                skills: &["volley"],
                strings: &[(32, "volley")],
            },
        ],
    ),
    (
        crate::SkillId::ExplosiveTrap,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783946, 1, 14, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["explosive_trap"],
                strings: &[(16, "explosive_trap")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783946, 1, 14, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["explosive_trap"],
                strings: &[(16, "explosive_trap")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187783946, 1, 14, 0, 0, 0,
                ],
                skills: &["explosive_trap"],
                strings: &[(40, "explosive_trap")],
            },
        ],
    ),
    (
        crate::SkillId::ConcussiveShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783960, 1, 15, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["concussive_shot"],
                strings: &[(16, "concussive_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783960, 1, 15, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["concussive_shot"],
                strings: &[(16, "concussive_shot")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783960, 1, 15, 0, 0, 0, 0, 0,
                ],
                skills: &["concussive_shot"],
                strings: &[(32, "concussive_shot")],
            },
        ],
    ),
    (
        crate::SkillId::AimedShot,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783975, 1, 10, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["aimed_shot"],
                strings: &[(16, "aimed_shot")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783975, 1, 10, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["aimed_shot"],
                strings: &[(16, "aimed_shot")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187783975, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["aimed_shot"],
                strings: &[(32, "aimed_shot")],
            },
        ],
    ),
    (
        crate::SkillId::ImmolationTrap,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783985, 1, 15, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["immolation_trap"],
                strings: &[(16, "immolation_trap")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783985, 1, 15, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["immolation_trap"],
                strings: &[(16, "immolation_trap")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187783985, 1, 15, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["immolation_trap"],
                strings: &[(16, "immolation_trap")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187783985, 1, 15, 0, 0, 0, 0, 0,
                ],
                skills: &["immolation_trap"],
                strings: &[(32, "immolation_trap")],
            },
        ],
    ),
    (
        crate::SkillId::FrostTrap,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784000, 1, 10, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_trap"],
                strings: &[(16, "frost_trap")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784000, 1, 10, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_trap"],
                strings: &[(16, "frost_trap")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784000, 1, 10, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_trap"],
                strings: &[(16, "frost_trap")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187784000, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["frost_trap"],
                strings: &[(32, "frost_trap")],
            },
        ],
    ),
    (
        crate::SkillId::HuntersMark,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784010, 1, 12, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hunters_mark"],
                strings: &[(16, "hunters_mark")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784010, 1, 12, 0, 1053609165, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hunters_mark"],
                strings: &[(16, "hunters_mark")],
            },
        ],
    ),
];
