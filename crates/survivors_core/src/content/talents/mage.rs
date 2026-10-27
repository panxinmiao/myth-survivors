//! Mage-specific passive formulas retained in source evaluation order.
use super::*;
impl TalentProfile {
    pub(crate) fn mage_bonuses(&self) -> TalentBonuses {
        let rank = |i| f32::from(self.ranks()[i]);
        let mut out = TalentBonuses::default();
        out.stats.damage = rank(9) * 0.02 + rank(28) * 0.02;
        out.stats.crit_chance = rank(9) * 0.01 + rank(20) * 0.015;
        out.stats.luck = rank(1) * 0.08;
        out.stats.max_health = rank(3) * 0.04 + (rank(23) + rank(36)) * 0.03;
        out.stats.regeneration = rank(5) * 0.6;
        out.stats.cooldown_haste = (rank(6) + rank(35)) * 0.025;
        out.stats.movement_speed = rank(7) * 0.03;
        out.stats.damage_reduction = rank(10) * 0.025 + rank(26) * 0.01;
        out.stats.double_cast = rank(11) * 0.025 + rank(12) * 0.2;
        out.stats.crit_damage = rank(19) * 0.08 + rank(29) * 0.06;
        out.controlled_damage = rank(32) * 0.05;
        for id in SkillId::MAGE {
            let i = id.index();
            out.damage[i] = if is_arcane(id) {
                rank(0) * 0.05
            } else if is_fire(id) {
                rank(22) * 0.04
            } else {
                rank(31) * 0.05
            };
            if matches!(id, SkillId::Flamestrike | SkillId::BlastWave) {
                out.damage[i] += rank(16) * 0.06;
            }
            if id == SkillId::FireBlast {
                out.damage[i] += rank(18) * 0.12;
            }
            if id == SkillId::IceBarrier {
                out.damage[i] += rank(37) * 0.2;
            }
            if id == SkillId::Fireball {
                out.cooldown_reduction[i] = rank(13) * 0.04;
            }
            if id == SkillId::Frostbolt {
                out.cooldown_reduction[i] = rank(27) * 0.04;
            }
            if matches!(id, SkillId::BlastWave | SkillId::Pyroblast) {
                out.cooldown_reduction[i] = rank(24) * 0.08;
            }
            if id == SkillId::ArcaneExplosion {
                out.area[i] = rank(2) * 0.12;
            }
            if is_fire(id) {
                out.area[i] += rank(15) * 0.06;
            }
            if matches!(
                id,
                SkillId::FrostNova | SkillId::ConeOfCold | SkillId::Blizzard
            ) {
                out.area[i] += rank(33) * 0.1;
            }
        }
        out.extra_arcane_missiles = if rank(8) > 0.0 { 2 } else { 0 };
        out.arcane_bounce = rank(8) > 0.0;
        out.clearcasting_chance = rank(4) * 0.3;
        out.echo_chain = rank(12) > 0.0;
        out.fire_stun_chance = rank(14) * 0.02;
        out.ignite = rank(17) > 0.0;
        out.hot_streak = rank(21) > 0.0;
        out.pyroclasm = rank(25) > 0.0;
        out.frostbite_chance = rank(30) * 0.4;
        out.splitting_ice = rank(34) > 0.0;
        out.water_elemental = rank(38) > 0.0;
        out
    }
}
