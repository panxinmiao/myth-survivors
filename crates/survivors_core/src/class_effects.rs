//! Source effect records shared by the seven added class runtimes.
//! Numeric payloads come from the pinned client; timer and spatial execution are Myth adapters.
use crate::{EquipmentBonuses, SkillId, TalentBonuses, TalentProfile};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceEffect {
    pub tag: u32,
    pub words: [u32; 16],
    pub skills: &'static [&'static str],
    pub strings: &'static [(u8, &'static str)],
}
impl SourceEffect {
    pub fn f(self, index: usize) -> f32 {
        f32::from_bits(self.words[index])
    }
    pub fn string(self, offset: u8) -> Option<&'static str> {
        self.strings.iter().find(|v| v.0 == offset).map(|v| v.1)
    }
    pub fn skill(self, offset: u8) -> Option<SkillId> {
        let key = self.string(offset)?;
        SkillId::RUNTIME
            .into_iter()
            .find(|s| s.definition().key == key)
    }
    pub fn matches(self, filter_word: usize, skill: SkillId) -> bool {
        let filter = self.words[filter_word];
        match filter & 255 {
            0 => true,
            1 | 2 => {
                self.skills.contains(&skill.definition().key)
                    || self.string(((filter_word + 2) * 4) as u8) == Some(skill.definition().key)
            }
            3 => skill.school() == ((filter >> 8) & 255) as u8,
            4 => skill.source_behavior() == ((filter >> 8) & 255) as u8,
            6 => false, // Pet damage uses a separate source from hero spell hits.
            _ => false,
        }
    }
}
#[path = "all_class_effects.rs"]
mod data;
pub(crate) use data::TALENT_EFFECTS;
pub(crate) fn active_effects(profile: &TalentProfile) -> Vec<(usize, SourceEffect, f32)> {
    let ranks = profile.ranks();
    TALENT_EFFECTS
        .iter()
        .filter(|(class, _, _)| *class == profile.class_id().raw())
        .flat_map(|(_, index, effects)| {
            let rank = ranks[*index];
            effects
                .iter()
                .enumerate()
                .filter(move |_| rank > 0)
                .map(move |(offset, e)| (*index * 16 + offset, *e, f32::from(rank)))
        })
        .collect()
}
pub(crate) fn passive_bonuses(profile: &TalentProfile) -> TalentBonuses {
    let mut out = TalentBonuses::default();
    for (_, e, rank) in active_effects(profile) {
        if e.tag == 36 {
            let v = e.f(1) * rank;
            let tag = e.words[2] as usize;
            if tag < out.source_stats.len() {
                out.source_stats[tag] += v;
            }
            add_stat(&mut out.stats, tag, v);
        } else if e.tag == 37 {
            for id in SkillId::RUNTIME
                .into_iter()
                .filter(|id| id.class_id() == profile.class_id())
            {
                if !e.matches(2, id) {
                    continue;
                }
                let v = e.f(8) * rank;
                let i = id.index();
                match e.words[9] {
                    0 => out.damage[i] += v,
                    1 => out.cooldown_reduction[i] += v,
                    2 => out.extra_targets[i] += (v + 0.0001).floor() as u32,
                    3 => out.area[i] += v,
                    4 => out.duration[i] += v,
                    5 => out.max_hp_damage[i] += v,
                    6 => out.buff_strength[i] += v,
                    _ => {}
                }
            }
        }
    }
    out
}
pub(crate) fn add_stat(out: &mut EquipmentBonuses, tag: usize, v: f32) {
    match tag {
        0 => out.damage += v,
        1 => out.cooldown_haste += v,
        2 => out.max_health += v,
        3 => out.crit_chance += v,
        4 => out.crit_damage += v,
        5 => out.damage_reduction += v,
        6 => out.regeneration += v,
        7 => out.movement_speed += v,
        8 => out.area += v,
        9 => out.pickup_multiplier *= 1. + v,
        10 => out.experience += v,
        11 => out.gold += v,
        12 => out.luck += v,
        13 => out.double_cast += v,
        14 => out.lifesteal += v,
        15 => out.heal_on_kill += v,
        22 => out.melee_reflect += v,
        23 => out.buff_strength += v,
        _ => {}
    }
}

impl SkillId {
    pub fn source_behavior(self) -> u8 {
        use crate::SpellBehavior::*;
        match self.definition().behavior {
            Projectile => 0,
            RepeatedTargets => 1,
            SelfArea => 2,
            GroundArea => 3,
            Chain => 4,
            Melee => 5,
            TargetDot => 6,
            Execute => 7,
            Cone => 8,
            Barrier | Buff => 9,
            Totem => 10,
            Polymorph | Reactive => 11,
        }
    }
    pub const fn school(self) -> u8 {
        const SCHOOLS: [u8; 104] = [
            4, 4, 4, 2, 2, 2, 6, 6, 4, 2, 2, 4, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1,
            1, 1, 1, 1, 1, 1, 0, 6, 0, 3, 6, 2, 6, 0, 2, 4, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
            5, 5, 1, 1, 1, 1, 5, 5, 5, 1, 3, 3, 3, 2, 4, 3, 2, 2, 2, 3, 2, 5, 5, 2, 5, 2, 2, 5, 2,
            5, 5, 2, 5, 3, 6, 6, 3, 3, 3, 3, 3, 3, 0, 0, 3, 1,
        ];
        SCHOOLS[self.index()]
    }
}

pub const SOURCE_VISUAL_SPELLS: &[u32] = &[
    116, 133, 172, 686, 2098, 6353, 8349, 1079, 1822, 2818, 5676, 11113, 12654, 12721, 13812,
    14914, 15237, 17616, 21070, 8187, 3606, 25912,
];

/// Literal source effect parameters projected for necklace tooltips.
pub(crate) fn effect_description(e: SourceEffect, scale: f32) -> Option<String> {
    Some(match e.tag {
        3 => format!(
            "护盾破碎时对{:.0}码内敌人造成吸收量{:.0}%的伤害",
            e.f(2),
            e.f(1) * scale * 100.
        ),
        4 => format!(
            "命中对{:.0}码内其他敌人额外造成{:.0}%伤害",
            e.f(2),
            e.f(1) * scale * 100.
        ),
        6 => format!(
            "跳向附近另外{}个敌人，造成{:.0}%伤害",
            e.words[1],
            e.f(2) * scale * 100.
        ),
        7 => format!(
            "{:.0}%几率额外命中{}次，每次造成{:.0}%伤害",
            e.f(1) * scale * 100.,
            e.words[2],
            e.f(3) * 100.
        ),
        8 => match e.words[2] {
            1 => format!(
                "{:.0}%几率减速{:.0}%，持续{:.1}秒",
                e.f(1) * scale * 100.,
                e.f(3) * 100.,
                e.f(4)
            ),
            2 => format!("{:.0}%几率定身{:.1}秒", e.f(1) * scale * 100., e.f(3)),
            3 => format!("{:.0}%几率昏迷{:.1}秒", e.f(1) * scale * 100., e.f(3)),
            4 => format!("{:.0}%几率恐惧{:.1}秒", e.f(1) * scale * 100., e.f(3)),
            5 => format!("恢复造成伤害的{:.0}%生命", e.f(3) * scale * 100.),
            6 => format!("命中恢复{:.1}%最大生命", e.f(3) * scale * 100.),
            _ => return None,
        },
        9 => format!(
            "在{:.0}秒内额外造成{:.0}%持续伤害",
            e.f(3),
            e.f(2) * scale * 100.
        ),
        10 => format!("击杀重置冷却，每{:.1}秒最多一次", e.f(1)),
        11 => format!(
            "{}死亡时爆炸，对{:.0}码内敌人造成其最大生命的{:.0}%伤害",
            if e.words[0] >> 8 != 0 {
                "受影响的敌人"
            } else {
                "该技能击杀的敌人"
            },
            e.f(2),
            e.f(1) * scale * 100.
        ),
        12 => format!(
            "效果持续时，命中对{:.0}码内敌人额外造成{:.0}%伤害，每秒最多{}次",
            e.f(3),
            e.f(2) * scale * 100.,
            e.words[5]
        ),
        13 => format!("再次触发，造成{:.0}%伤害", e.f(1) * scale * 100.),
        15 => format!(
            "施放后获得{:.0}%{}，持续{:.0}秒",
            e.f(1) * scale * 100.,
            match e.words[0] >> 8 {
                1 => "急速",
                14 => "生命偷取",
                _ => "效果加成",
            },
            e.f(3)
        ),
        18 => format!(
            "每次施法获得最大生命的{:.0}%护盾，上限{:.0}%",
            e.f(1) * scale * 100.,
            e.f(2) * 100.
        ),
        22 => format!("每次图腾脉冲恢复{:.0}%最大生命", e.f(1) * scale * 100.),
        23 => "连锁伤害不再随跳跃衰减".into(),
        _ => return None,
    })
}
