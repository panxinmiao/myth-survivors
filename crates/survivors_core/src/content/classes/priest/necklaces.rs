// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::Smite,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ShadowWordPain,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::MindBlast,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyNova,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::PowerWordShield,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Renew,
        modifiers: &[(0, 0.6000000238418579), (1, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::HolyFire,
        modifiers: &[(2, 1.0), (0, 0.20000000298023224)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::MindFlay,
        modifiers: &[(3, 0.6000000238418579), (0, 0.30000001192092896)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::PsychicScream,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DevouringPlague,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Lightwell,
        modifiers: &[(0, 0.6000000238418579)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:smite",
        name_en: "Eye of the Splitting Sky: Smite",
        name_zh: "裂空之眼: 惩击",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:sw_pain",
        name_en: "Pendant of the Plague: Shadow Word: Pain",
        name_zh: "瘟疫坠饰: 暗言术：痛",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:mind_blast",
        name_en: "Eye of the Splitting Sky: Mind Blast",
        name_zh: "裂空之眼: 心灵震爆",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_nova",
        name_en: "Heart of the Earthshaker: Holy Nova",
        name_zh: "撼地者之心: 神圣新星",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:pw_shield",
        name_en: "The Eternal Talisman: Power Word: Shield",
        name_zh: "永恒护符: 真言术：盾",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:renew",
        name_en: "The Eternal Talisman: Renew",
        name_zh: "永恒护符: 恢复",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:holy_fire",
        name_en: "Eye of the Splitting Sky: Holy Fire",
        name_zh: "裂空之眼: 神圣之火",
        icon: "INV_Jewelry_Necklace_16",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:mind_flay",
        name_en: "Breath of the Black Dragon: Mind Flay",
        name_zh: "黑龙之息: 精神鞭笞",
        icon: "INV_Jewelry_Necklace_19",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:psychic_scream",
        name_en: "Heart of the Earthshaker: Psychic Scream",
        name_zh: "撼地者之心: 心灵尖啸",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:devouring_plague",
        name_en: "Pendant of the Plague: Devouring Plague",
        name_zh: "瘟疫坠饰: 噬灵瘟疫",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:lightwell",
        name_en: "Charm of the Fated Hour: Lightwell",
        name_zh: "命定时刻护符: 光束泉",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[
    (
        crate::SkillId::Smite,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784730, 1, 5, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["smite"],
                strings: &[(16, "smite")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784730, 1, 5, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["smite"],
                strings: &[(16, "smite")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187784730, 1, 5, 0, 0, 0, 0, 0,
                ],
                skills: &["smite"],
                strings: &[(32, "smite")],
            },
        ],
    ),
    (
        crate::SkillId::ShadowWordPain,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784735, 1, 7, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["sw_pain"],
                strings: &[(16, "sw_pain")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784735, 1, 7, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["sw_pain"],
                strings: &[(16, "sw_pain")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 589, 2, 0, 1, 0, 1187784735, 1, 7, 0, 0, 0, 0, 0,
                ],
                skills: &["sw_pain"],
                strings: &[(32, "sw_pain")],
            },
        ],
    ),
    (
        crate::SkillId::MindBlast,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784742, 1, 10, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_blast"],
                strings: &[(16, "mind_blast")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784742, 1, 10, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_blast"],
                strings: &[(16, "mind_blast")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187784742, 1, 10, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_blast"],
                strings: &[(32, "mind_blast")],
            },
        ],
    ),
    (
        crate::SkillId::HolyNova,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784752, 1, 9, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_nova"],
                strings: &[(16, "holy_nova")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784752, 1, 9, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_nova"],
                strings: &[(16, "holy_nova")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187784752, 1, 9, 0, 0, 0,
                ],
                skills: &["holy_nova"],
                strings: &[(40, "holy_nova")],
            },
        ],
    ),
    (
        crate::SkillId::PowerWordShield,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784761, 1, 9, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["pw_shield"],
                strings: &[(16, "pw_shield")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784761, 1, 9, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["pw_shield"],
                strings: &[(16, "pw_shield")],
            },
            SourceEffect {
                tag: 3,
                words: [
                    259, 1056964608, 1092616192, 15237, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &[],
                strings: &[],
            },
        ],
    ),
    (
        crate::SkillId::Renew,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784770, 1, 5, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["renew"],
                strings: &[(16, "renew")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784770, 1, 5, 0, 1051931443, 1, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["renew"],
                strings: &[(16, "renew")],
            },
            SourceEffect {
                tag: 15,
                words: [
                    3599, 1028443341, 1, 1092616192, 7, 0, 1, 0, 1187784770, 1, 5, 0, 0, 0, 0, 0,
                ],
                skills: &["renew"],
                strings: &[(32, "renew")],
            },
        ],
    ),
    (
        crate::SkillId::HolyFire,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784775, 1, 9, 0, 1065353216, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_fire"],
                strings: &[(16, "holy_fire")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784775, 1, 9, 0, 1045220557, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_fire"],
                strings: &[(16, "holy_fire")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 2, 1050253722, 0, 0, 0, 1, 0, 1187784775, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["holy_fire"],
                strings: &[(32, "holy_fire")],
            },
        ],
    ),
    (
        crate::SkillId::MindFlay,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784784, 1, 9, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_flay"],
                strings: &[(16, "mind_flay")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784784, 1, 9, 0, 1050253722, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_flay"],
                strings: &[(16, "mind_flay")],
            },
            SourceEffect {
                tag: 9,
                words: [
                    9, 12654, 1056964608, 1082130432, 0, 0, 1, 0, 1187784784, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["mind_flay"],
                strings: &[(32, "mind_flay")],
            },
        ],
    ),
    (
        crate::SkillId::PsychicScream,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784793, 1, 14, 0, 1058642330, 3, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["psychic_scream"],
                strings: &[(16, "psychic_scream")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784793, 1, 14, 0, 1051931443, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["psychic_scream"],
                strings: &[(16, "psychic_scream")],
            },
            SourceEffect {
                tag: 8,
                words: [
                    8, 1065353216, 3, 1069547520, 0, 0, 0, 0, 1, 0, 1187784793, 1, 14, 0, 0, 0,
                ],
                skills: &["psychic_scream"],
                strings: &[(40, "psychic_scream")],
            },
        ],
    ),
    (
        crate::SkillId::DevouringPlague,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784807, 1, 16, 0, 1077936128, 2, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["devouring_plague"],
                strings: &[(16, "devouring_plague")],
            },
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187784807, 1, 16, 0, 1063675494, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["devouring_plague"],
                strings: &[(16, "devouring_plague")],
            },
            SourceEffect {
                tag: 11,
                words: [
                    267, 1045220557, 1088421888, 2944, 2, 0, 1, 0, 1187784807, 1, 16, 0, 0, 0, 0, 0,
                ],
                skills: &["devouring_plague"],
                strings: &[(32, "devouring_plague")],
            },
        ],
    ),
    (
        crate::SkillId::Lightwell,
        &[
            SourceEffect {
                tag: 37,
                words: [
                    37, 0, 1, 0, 1187729427, 1, 9, 0, 1058642330, 0, 0, 0, 0, 0, 0, 0,
                ],
                skills: &["lightwell"],
                strings: &[(16, "lightwell")],
            },
            SourceEffect {
                tag: 6,
                words: [
                    6, 3, 1050253722, 0, 0, 0, 1, 0, 1187729427, 1, 9, 0, 0, 0, 0, 0,
                ],
                skills: &["lightwell"],
                strings: &[(32, "lightwell")],
            },
        ],
    ),
];
