use super::*;
pub use crate::content::classes::mage::necklaces::DEFINITIONS as SPELL_AMULETS;
pub use crate::content::classes::warrior::necklaces::DEFINITIONS as WARRIOR_SPELL_AMULETS;
// Original builder VA14583d3e0; generated records retain the source spell filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpellAmuletProc {
    None,
    KillReset {
        interval: f32,
    },
    Splash {
        fraction: f32,
        radius: f32,
    },
    FirstHitShield {
        fraction: f32,
        cap: f32,
    },
    BleedDeathExplosion {
        fraction: f32,
        radius: f32,
        spell_id: u32,
        cap: u32,
    },
    Chain {
        targets: u32,
        fraction: f32,
    },
    Repeat {
        chance: f32,
        count: u32,
        fraction: f32,
    },
    Stun {
        chance: f32,
        seconds: f32,
    },
    Burn {
        fraction: f32,
        seconds: f32,
        spell_id: u32,
    },
    DeathExplosion {
        fraction: f32,
        radius: f32,
        spell_id: u32,
        cap: u32,
    },
    ShieldBurst {
        fraction: f32,
        radius: f32,
        spell_id: u32,
    },
    RepeatExplosion(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpellAmuletDefinition {
    pub skill: crate::SkillId,
    /// Effect37 modifiers (damage, cooldown reduction, targets, area, duration, strength).
    pub modifiers: &'static [(u8, f32)],
    pub proc: SpellAmuletProc,
}

impl SpellAmuletDefinition {
    pub fn procs(&self) -> impl Iterator<Item = SpellAmuletProc> {
        std::iter::once(self.proc).chain(
            crate::content::classes::warrior::necklaces::extra_procs(self.skill)
                .iter()
                .copied(),
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpellAmuletBonuses {
    pub damage: f32,
    pub cooldown_reduction: f32,
    pub extra_targets: u32,
    pub area: f32,
    pub duration: f32,
    pub buff_strength: f32,
    pub repeat_explosion_fraction: f32,
}

pub fn spell_amulet_bonuses(item: EquippedJewelry, skill: crate::SkillId) -> SpellAmuletBonuses {
    let mut out = SpellAmuletBonuses::default();
    let Some(def) = item.id.spell_amulet().filter(|d| d.skill == skill) else {
        return out;
    };
    let scale = amulet_rank_scale(item.id, item.rank);
    for &(tag, value) in def.modifiers {
        let v = value * scale;
        match tag {
            0 => out.damage += v,
            1 => out.cooldown_reduction += v.min(0.5),
            2 => out.extra_targets += (v + 0.0001).floor() as u32,
            3 => out.area += v,
            4 => out.duration += v,
            6 => out.buff_strength += v,
            _ => unreachable!("validated Mage spell modifier"),
        }
    }
    if let SpellAmuletProc::RepeatExplosion(fraction) = def.proc {
        out.repeat_explosion_fraction = fraction * scale;
    }
    for e in source_spell_amulet_effects(skill) {
        if e.tag == 13 {
            out.repeat_explosion_fraction += e.f(1) * scale;
        }
    }
    out
}

pub(super) fn spell_amulet_description(item: EquippedJewelry) -> Vec<String> {
    let def = item.id.spell_amulet().expect("spell amulet");
    let scale = amulet_rank_scale(item.id, item.rank);
    let mut lines = Vec::new();
    for &(tag, value) in def.modifiers {
        let v = value * scale;
        lines.push(match tag {
            0 => format!("+{:.0}% 伤害", v * 100.0),
            1 => format!("-{:.0}% 冷却时间", v.min(0.5) * 100.0),
            2 => format!("+{} 目标", (v + 0.0001).floor() as u32),
            3 => format!("+{:.0}% 范围", v * 100.0),
            4 => format!("+{:.0}% 持续时间", v * 100.0),
            6 => format!("+{:.0}% 效果强度", v * 100.0),
            _ => unreachable!(),
        });
    }
    for proc in def.procs() {
        if proc == SpellAmuletProc::None {
            continue;
        }
        lines.push(match proc {
        SpellAmuletProc::None=>String::new(),
        SpellAmuletProc::KillReset{interval}=>format!("击杀重置冷却，每{interval:.1}秒最多一次"),
        SpellAmuletProc::Splash{fraction,radius}=>format!("命中对{radius:.0}码内其他敌人额外造成{:.0}%伤害",fraction*scale*100.),
        SpellAmuletProc::FirstHitShield{fraction,cap}=>format!("每次施法首次命中获得最大生命值{:.0}%的护盾，上限{:.0}%",fraction*scale*100.,cap*scale*100.),
        SpellAmuletProc::BleedDeathExplosion{fraction,radius,cap,..}=>format!("撕裂中的敌人死亡时爆炸，对{radius:.0}码内敌人造成其最大生命值{:.0}%伤害，每秒最多{cap}次",fraction*scale*100.),
        SpellAmuletProc::Chain { targets, fraction } => format!("命中跳向10码内另外{targets}个敌人，造成{:.0}%伤害", fraction * scale * 100.0),
        SpellAmuletProc::Repeat { chance, count, fraction } => format!("命中有{:.0}%几率再次打击同一目标{count}次，每次造成{:.0}%伤害", chance * scale * 100.0, fraction * 100.0),
        SpellAmuletProc::Stun { chance, seconds } => format!("命中有{:.0}%几率使敌人昏迷{seconds:.1}秒", (chance * scale * 100.0).min(100.0)),
        SpellAmuletProc::Burn { fraction, seconds, spell_id } => format!("命中在{seconds:.0}秒内额外造成{:.0}%{}伤害", fraction * scale * 100.0, if spell_id==12721 {"流血"}else{"灼烧"}),
        SpellAmuletProc::DeathExplosion { fraction, radius, cap, .. } => format!("该法术击杀的敌人爆炸，对{radius:.0}码内敌人造成其最大生命值的{:.0}%伤害，每秒最多{cap}次", fraction * scale * 100.0),
        SpellAmuletProc::ShieldBurst { fraction, radius, .. } => format!("护盾破碎时对{radius:.0}码内敌人爆发，造成护盾吸收量的{:.0}%伤害", fraction * scale * 100.0),
        SpellAmuletProc::RepeatExplosion(fraction) => format!("会再次爆炸，造成其伤害的{:.0}%", fraction * scale * 100.0),
    });
    }
    for e in source_spell_amulet_effects(def.skill) {
        if let Some(line) = crate::class_effects::effect_description(*e, scale) {
            lines.push(line);
        }
    }
    let skill_name = def.skill.definition().name_zh;
    lines
        .into_iter()
        .map(|line| format!("{skill_name}：{line}"))
        .collect()
}

pub fn source_spell_amulet_effects(skill: crate::SkillId) -> &'static [crate::SourceEffect] {
    crate::content::classes::necklace_effects(skill)
}
