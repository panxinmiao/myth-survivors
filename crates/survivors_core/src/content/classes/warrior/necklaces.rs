// Source data migrated without re-extraction; pinned SHA0258 evidence in content/classes-source.json.
#![allow(clippy::excessive_precision)]
use crate::{
    JewelryDefinition, JewelryEffect, JewelryKind, SkillId, SourceEffect, SpellAmuletDefinition,
    SpellAmuletProc,
};
pub const DEFINITIONS: [SpellAmuletDefinition; 11] = [
    SpellAmuletDefinition {
        skill: crate::SkillId::Cleave,
        modifiers: &[(2, 4.0), (0, 0.5)],
        proc: SpellAmuletProc::Burn {
            fraction: 0.800000011920929,
            seconds: 6.0,
            spell_id: 12721,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Whirlwind,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ThunderClap,
        modifiers: &[(3, 0.6000000238418579), (0, 0.3499999940395355)],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::MortalStrike,
        modifiers: &[(2, 4.0), (0, 0.5)],
        proc: SpellAmuletProc::Burn {
            fraction: 0.800000011920929,
            seconds: 6.0,
            spell_id: 12721,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Execute,
        modifiers: &[(0, 0.44999998807907104)],
        proc: SpellAmuletProc::KillReset { interval: 0.5 },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::DemoralizingShout,
        modifiers: &[
            (3, 0.6000000238418579),
            (0, 0.3499999940395355),
            (6, 0.3499999940395355),
        ],
        proc: SpellAmuletProc::Stun {
            chance: 1.0,
            seconds: 1.5,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::BattleShout,
        modifiers: &[(4, 1.0), (1, 0.3499999940395355), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Bloodthirst,
        modifiers: &[(2, 4.0), (0, 0.5)],
        proc: SpellAmuletProc::Burn {
            fraction: 0.800000011920929,
            seconds: 6.0,
            spell_id: 12721,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Rend,
        modifiers: &[(2, 3.0), (0, 0.8999999761581421)],
        proc: SpellAmuletProc::BleedDeathExplosion {
            fraction: 0.20000000298023224,
            radius: 7.0,
            spell_id: 772,
            cap: 2,
        },
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::ShieldSlam,
        modifiers: &[(2, 4.0), (0, 0.5), (6, 1.0)],
        proc: SpellAmuletProc::None,
    },
    SpellAmuletDefinition {
        skill: crate::SkillId::Bloodrage,
        modifiers: &[(0, 0.6000000238418579), (3, 0.4000000059604645), (6, 0.5)],
        proc: SpellAmuletProc::None,
    },
];
pub const JEWELRY: [JewelryDefinition; 11] = [
    JewelryDefinition {
        key: "legendary:cleave",
        name_en: "Medallion of the Bladestorm: Cleave",
        name_zh: "剑刃风暴徽章: 顺劈斩",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:whirlwind",
        name_en: "Heart of the Earthshaker: Whirlwind",
        name_zh: "撼地者之心: 旋风斩",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:thunder_clap",
        name_en: "Heart of the Earthshaker: Thunder Clap",
        name_zh: "撼地者之心: 雷霆一击",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:mortal_strike",
        name_en: "Medallion of the Bladestorm: Mortal Strike",
        name_zh: "剑刃风暴徽章: 致死打击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:execute",
        name_en: "The Reaper's Amulet: Execute",
        name_zh: "收割者护符: 斩杀",
        icon: "INV_Jewelry_Necklace_27Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:demo_shout",
        name_en: "Heart of the Earthshaker: Demoralizing Shout",
        name_zh: "撼地者之心: 挫志怒吼",
        icon: "INV_Jewelry_Necklace_AhnQiraj_03",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:battle_shout",
        name_en: "The Eternal Talisman: Battle Shout",
        name_zh: "永恒护符: 战斗怒吼",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:bloodthirst",
        name_en: "Medallion of the Bladestorm: Bloodthirst",
        name_zh: "剑刃风暴徽章: 嗜血",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:rend",
        name_en: "Pendant of the Plague: Rend",
        name_zh: "瘟疫坠饰: 撕裂",
        icon: "INV_Jewelry_Necklace_28Naxxramas",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:shield_slam",
        name_en: "Medallion of the Bladestorm: Shield Slam",
        name_zh: "剑刃风暴徽章: 盾牌猛击",
        icon: "INV_Jewelry_Necklace_18",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
    JewelryDefinition {
        key: "legendary:bloodrage",
        name_en: "Charm of the Fated Hour: Bloodrage",
        name_zh: "命定时刻护符: 血性狂暴",
        icon: "INV_Jewelry_Necklace_21",
        kind: JewelryKind::Amulet,
        effect: JewelryEffect::Amulet,
        base_value: 1.0,
    },
];
pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[];

pub(crate) fn extra_procs(skill: crate::SkillId) -> &'static [SpellAmuletProc] {
    match skill {
        crate::SkillId::Execute => &[SpellAmuletProc::Splash {
            fraction: 0.5,
            radius: 6.0,
        }],
        crate::SkillId::Bloodthirst => &[SpellAmuletProc::FirstHitShield {
            fraction: 0.30000001192092896,
            cap: 0.30000001192092896,
        }],
        _ => &[],
    }
}
