//! Shared amulet records from file 0x70054f0; source effects are not jewelry increments.
use super::{
    EquipmentBonuses, EquippedJewelry, JewelryDefinition, JewelryEffect, JewelryId, JewelryKind,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AmuletProc {
    None,
    CriticalBurn,
    Chain,
    ExtraTarget,
    CheatDeath,
    CriticalSplash,
    DeathExplosion,
    SpellSpecific,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmuletDefinition {
    pub quality: u8,
    pub scaling_tier: u8,
    pub modifiers: &'static [(u8, f32)],
    pub proc: AmuletProc,
}

/// VA 0x14583d200: rank one is unscaled; repeated choices asymptotically approach 3x.
pub fn amulet_rank_scale(id: JewelryId, rank: u32) -> f32 {
    let Some(def) = id.amulet() else { return 1.0 };
    let gain = [0.6, 0.5, 0.35, 0.25, 0.2][def.scaling_tier as usize];
    3.0 - 2.0 * (1.0_f32 - 0.5 * gain).powf(rank.saturating_sub(1) as f32)
}

impl EquipmentBonuses {
    pub(super) fn add_amulet(&mut self, item: EquippedJewelry) {
        let Some(def) = item.id.amulet() else { return };
        let scale = amulet_rank_scale(item.id, item.rank);
        for &(tag, base) in def.modifiers {
            let v = base * scale;
            match tag {
                0 => self.damage += v,
                1 => self.cooldown_haste += v,
                2 => self.max_health += v,
                3 => self.crit_chance += v,
                4 => self.crit_damage += v,
                5 => self.damage_reduction += v,
                6 => self.regeneration += v,
                7 => self.movement_speed += v,
                11 => self.gold += v,
                12 => self.luck += v,
                13 => self.double_cast += v,
                14 => self.lifesteal += v,
                15 => self.heal_on_kill += v,
                22 => self.melee_reflect += v,
                _ => unreachable!("validated shared amulet stat"),
            }
        }
        if def.proc == AmuletProc::ExtraTarget {
            self.extra_targets += (scale + 0.0001).floor() as u32;
        }
    }
}

pub fn amulet_description(item: EquippedJewelry) -> Vec<String> {
    if item.id.spell_amulet().is_some() {
        return spell_amulet_description(item);
    }
    let Some(def) = item.id.amulet() else {
        return Vec::new();
    };
    let scale = amulet_rank_scale(item.id, item.rank);
    let mut lines = Vec::new();
    for &(tag, v) in def.modifiers {
        let v = v * scale;
        lines.push(match tag {
            0 => format!("+{:.0}% 伤害", v * 100.0),
            1 => format!("-{:.0}% 冷却时间", (1.0 - 1.0 / (1.0 + v)) * 100.0),
            2 => format!("+{:.0}% 最大生命值", v * 100.0),
            3 => format!("+{:.1}% 暴击", v * 100.0),
            4 => format!("+{:.0}% 暴击伤害", v * 100.0),
            5 => format!("+{:.0}% 伤害减免", v * 100.0),
            6 => format!("每秒恢复 {v:.1} 生命值"),
            7 => format!("+{:.0}% 移动速度", v * 100.0),
            11 => format!("+{:.0}% 金币", v * 100.0),
            12 => format!("+{:.0}% 幸运", v * 100.0),
            13 => format!("{:.0}% 几率重复施法", v * 100.0),
            14 => format!("治疗量等于造成伤害的 {:.0}%", v * 100.0),
            15 => format!("击杀敌人恢复 {v:.1} 生命值"),
            22 => format!("近战攻击者受到其造成伤害的 {:.0}%", v * 100.0),
            _ => unreachable!(),
        });
    }
    match def.proc {
        AmuletProc::None | AmuletProc::SpellSpecific => {}
        AmuletProc::CriticalBurn => {
            lines.push(format!("暴击在4秒内额外造成 {:.0}% 灼烧伤害", 80.0 * scale))
        }
        AmuletProc::Chain => lines.push(format!(
            "命中会跳向10码内另一个敌人，造成 {:.0}% 伤害",
            30.0 * scale
        )),
        AmuletProc::ExtraTarget => {
            lines.push(format!("法术 +{} 目标", (scale + 0.0001).floor() as u32))
        }
        AmuletProc::CheatDeath => lines.push("致命一击改为恢复至50%生命值，每60秒一次".into()),
        AmuletProc::CriticalSplash => lines.push(format!(
            "暴击将 {:.0}% 伤害溅射至5码内敌人，每秒最多6次",
            30.0 * scale
        )),
        AmuletProc::DeathExplosion => lines.push(format!(
            "击杀的敌人爆炸，对6码内敌人造成其最大生命值的 {:.0}% 伤害，每秒最多4次",
            15.0 * scale
        )),
    }
    lines
}

// Generated record values are kept readable to audit against amulets-source.json.
include!("amulets_data.rs");
include!("spell_amulets.rs");

#[path = "all_class_amulets.rs"]
pub(crate) mod extra;
pub fn source_spell_amulet_effects(skill: crate::SkillId) -> &'static [crate::SourceEffect] {
    extra::EXTRA_SPELL_AMULET_EFFECTS
        .iter()
        .find(|(id, _)| *id == skill)
        .map_or(&[], |(_, effects)| *effects)
}
