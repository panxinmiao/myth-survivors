//! Direct Effect36/37 passives from warrior-source.json. Proc execution is in
//! simulation/classes/warrior.rs; no Mage node index is applied to a Warrior profile.
use super::*;
impl TalentProfile {
    pub fn warrior_rank(&self, index: usize) -> u8 {
        if self.profile.class_id == ClassId::Warrior {
            self.ranks().get(index).copied().unwrap_or(0)
        } else {
            0
        }
    }
    pub(crate) fn warrior_bonuses(&self) -> TalentBonuses {
        let r = |i| f32::from(self.ranks()[i]);
        let mut out = TalentBonuses::default();
        out.stats.damage = r(7) * 0.025 + r(19) * 0.02;
        out.stats.damage_reduction = r(1) * 0.01 + r(26) * 0.015;
        out.stats.cooldown_haste = r(3) * 0.02;
        out.stats.regeneration = r(5) * 0.6;
        out.stats.crit_damage = r(6) * 0.1 + r(24) * 0.05;
        out.stats.double_cast = r(10) * 0.015;
        out.stats.crit_chance = r(13) * 0.01;
        out.stats.buff_strength = r(15) * 0.06;
        out.stats.lifesteal = r(23) * 0.002;
        out.stats.max_health = r(27) * 0.03;
        out.damage[SkillId::Rend.index()] = r(2) * 0.15;
        for id in [SkillId::Execute, SkillId::MortalStrike] {
            out.damage[id.index()] = r(9) * 0.12;
        }
        out.area[SkillId::DemoralizingShout.index()] = r(14) * 0.1;
        for id in [SkillId::DemoralizingShout, SkillId::BattleShout] {
            out.duration[id.index()] = r(14) * 0.1;
        }
        out.cooldown_reduction[SkillId::BattleShout.index()] = r(16) * 0.1;
        out.damage[SkillId::Cleave.index()] = r(18) * 0.1;
        out.area[SkillId::Whirlwind.index()] = r(20) * 0.06;
        out.cooldown_reduction[SkillId::Whirlwind.index()] = r(20) * 0.05;
        for id in [SkillId::Bloodthirst, SkillId::Whirlwind] {
            out.damage[id.index()] = r(22) * 0.06;
        }
        out.max_hp_damage[SkillId::ThunderClap.index()] = r(28) * 0.015;
        out.max_hp_damage[SkillId::ShieldSlam.index()] = r(30) * 0.035;
        out.damage[SkillId::ShieldSlam.index()] = r(34) * 0.15;
        out.cooldown_reduction[SkillId::ShieldSlam.index()] = r(34) * 0.08;
        if r(39) > 0. {
            for id in SkillId::WARRIOR {
                out.max_hp_damage[id.index()] += 0.015;
            }
        }
        out
    }
}
