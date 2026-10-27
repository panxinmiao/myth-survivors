// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 12] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::ShadowBolt,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Corruption,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Immolate,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::CurseOfAgony,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::RainOfFire,
        modifiers: &[(3, 0.5), (4, 1.0), (0, 0.5)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Hellfire,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DeathCoil,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SearingPain,
        modifiers: &[(2, 4.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DrainLife,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Fear,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::SoulFire,
        modifiers: &[(0, 0.6000000238418579), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DemonicEmpowerment,
        modifiers: &[(4, 1.0), (1, 0.3499999940395355), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 12] = [
    JewelryDefinition {
        key: "legendary:shadow_bolt",
        name_en: "Eye of the Splitting Sky: Shadow Bolt",
        name_zh: "裂空之眼: 暗影箭",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:corruption",
        name_en: "Pendant of the Plague: Corruption",
        name_zh: "瘟疫坠饰: 腐蚀术",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:immolate",
        name_en: "Pendant of the Plague: Immolate",
        name_zh: "瘟疫坠饰: 献祭",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:curse_of_agony",
        name_en: "Pendant of the Plague: Curse of Agony",
        name_zh: "瘟疫坠饰: 痛苦诅咒",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:rain_of_fire",
        name_en: "Amulet of the Inferno: Rain of Fire",
        name_zh: "炼狱护符: 火焰之雨",
        icon: "INV_Jewelry_Necklace_AhnQiraj_04",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:hellfire",
        name_en: "Heart of the Earthshaker: Hellfire",
        name_zh: "撼地者之心: 地狱烈焰",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:death_coil",
        name_en: "Eye of the Splitting Sky: Death Coil",
        name_zh: "裂空之眼: 死亡缠绕",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:searing_pain",
        name_en: "Stormcaller's Amulet: Searing Pain",
        name_zh: "唤暴者护符: 灼热之痛",
        icon: "INV_Jewelry_Necklace_AhnQiraj_02",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:drain_life",
        name_en: "Pendant of the Plague: Drain Life",
        name_zh: "瘟疫坠饰: 吸取生命",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:fear",
        name_en: "Eye of the Splitting Sky: Fear",
        name_zh: "裂空之眼: 恐惧术",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:soul_fire",
        name_en: "Charm of the Fated Hour: Soulfire",
        name_zh: "命定时刻护符: 灵魂之火",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:demonic_empowerment",
        name_en: "The Legionlord's Medallion: Demonic Empowerment",
        name_zh: "军团领主徽章: 恶魔增效",
        icon: "INV_Jewelry_Necklace_13",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::ShadowBolt,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786002, 1, 11, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["shadow_bolt"],
                strings: &[(16, "shadow_bolt")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786002, 1, 11, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["shadow_bolt"],
                strings: &[(16, "shadow_bolt")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786002, 1, 11, 0, 0, 0, 0, 0,
                ],
                skills: &["shadow_bolt"],
                strings: &[(32, "shadow_bolt")],
            },
        ],
    ),
    (
        crate::SkillId::Corruption,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786013, 1, 10, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["corruption"],
                strings: &[(16, "corruption")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786013, 1, 10, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["corruption"],
                strings: &[(16, "corruption")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 172, 2, 0, 1, 0, 1187786013, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["corruption"],
                strings: &[(32, "corruption")],
            },
        ],
    ),
    (
        crate::SkillId::Immolate,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786023, 1, 8, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["immolate"],
                strings: &[(16, "immolate")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786023, 1, 8, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["immolate"],
                strings: &[(16, "immolate")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 348, 2, 0, 1, 0, 1187786023, 1, 8, 0, 0, 0, 0, 0,
                ],
                skills: &["immolate"],
                strings: &[(32, "immolate")],
            },
        ],
    ),
    (
        crate::SkillId::CurseOfAgony,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786031, 1, 14, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["curse_of_agony"],
                strings: &[(16, "curse_of_agony")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786031, 1, 14, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["curse_of_agony"],
                strings: &[(16, "curse_of_agony")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 980, 2, 0, 1, 0, 1187786031, 1, 14, 0, 0, 0, 0, 0,
                ],
                skills: &["curse_of_agony"],
                strings: &[(32, "curse_of_agony")],
            },
        ],
    ),
    (
        crate::SkillId::RainOfFire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786045, 1, 12, 0, 1056964608, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rain_of_fire"],
                strings: &[(16, "rain_of_fire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786045, 1, 12, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rain_of_fire"],
                strings: &[(16, "rain_of_fire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786045, 1, 12, 0, 1056964608, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["rain_of_fire"],
                strings: &[(16, "rain_of_fire")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    11, 1050253722, 1088421888, 11113, 2, 0, 1, 0, 1187786045, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["rain_of_fire"],
                strings: &[(32, "rain_of_fire")],
            },
        ],
    ),
    (
        crate::SkillId::Hellfire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187728876, 1, 8, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hellfire"],
                strings: &[(16, "hellfire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187728876, 1, 8, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["hellfire"],
                strings: &[(16, "hellfire")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187728876, 1, 8, 0, 0, 0,
                ],
                skills: &["hellfire"],
                strings: &[(40, "hellfire")],
            },
        ],
    ),
    (
        crate::SkillId::DeathCoil,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786057, 1, 10, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["death_coil"],
                strings: &[(16, "death_coil")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786057, 1, 10, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["death_coil"],
                strings: &[(16, "death_coil")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786057, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["death_coil"],
                strings: &[(32, "death_coil")],
            },
        ],
    ),
    (
        crate::SkillId::SearingPain,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786067, 1, 12, 0, 1082130432, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["searing_pain"],
                strings: &[(16, "searing_pain")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786067, 1, 12, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["searing_pain"],
                strings: &[(16, "searing_pain")],
            },
            SourceEffect {
                tag: 7,
                words: [
                    7, 1050253722, 1, 1065353216, 0, 0, 1, 0, 1187786067, 1, 12, 0, 0, 0, 0, 0,
                ],
                skills: &["searing_pain"],
                strings: &[(32, "searing_pain")],
            },
        ],
    ),
    (
        crate::SkillId::DrainLife,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786079, 1, 10, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["drain_life"],
                strings: &[(16, "drain_life")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786079, 1, 10, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["drain_life"],
                strings: &[(16, "drain_life")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 689, 2, 0, 1, 0, 1187786079, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["drain_life"],
                strings: &[(32, "drain_life")],
            },
        ],
    ),
    (
        crate::SkillId::Fear,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786089, 1, 4, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["fear"],
                strings: &[(16, "fear")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786089, 1, 4, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["fear"],
                strings: &[(16, "fear")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187786089, 1, 4, 0, 0, 0, 0, 0,
                ],
                skills: &["fear"],
                strings: &[(32, "fear")],
            },
        ],
    ),
    (
        crate::SkillId::SoulFire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786093, 1, 9, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["soul_fire"],
                strings: &[(16, "soul_fire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786093, 1, 9, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["soul_fire"],
                strings: &[(16, "soul_fire")],
            },
        ],
    ),
    (
        crate::SkillId::DemonicEmpowerment,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786102, 1, 19, 0, 1065353216, 4, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["demonic_empowerment"],
                strings: &[(16, "demonic_empowerment")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786102, 1, 19, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["demonic_empowerment"],
                strings: &[(16, "demonic_empowerment")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187786102, 1, 19, 0, 1065353216, 6, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["demonic_empowerment"],
                strings: &[(16, "demonic_empowerment")],
            },
        ],
    ),
];
