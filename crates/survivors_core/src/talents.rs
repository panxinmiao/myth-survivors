//! Original Mage talent definitions, three per-class loadouts and permanent XP.
//! Tables and rule addresses: artifacts/progression-restoration/talents-original.json.
use crate::{ClassId, EquipmentBonuses, SkillId};
#[path = "warrior_talents_data.rs"]
mod warrior_data;
pub use warrior_data::WARRIOR_TALENTS;
#[path = "extra_talents_data.rs"]
mod extra_data;
#[path = "warrior_talents.rs"]
mod warrior_runtime;
pub fn talents_for_class(class: ClassId) -> &'static [TalentDefinition] {
    match class {
        ClassId::Mage => &MAGE_TALENTS,
        ClassId::Warrior => &WARRIOR_TALENTS,
        ClassId::Paladin => &extra_data::PALADIN_TALENTS,
        ClassId::Hunter => &extra_data::HUNTER_TALENTS,
        ClassId::Rogue => &extra_data::ROGUE_TALENTS,
        ClassId::Priest => &extra_data::PRIEST_TALENTS,
        ClassId::Shaman => &extra_data::SHAMAN_TALENTS,
        ClassId::Warlock => &extra_data::WARLOCK_TALENTS,
        ClassId::Druid => &extra_data::DRUID_TALENTS,
    }
}

#[path = "talents_data.rs"]
mod data;
pub use data::MAGE_TALENTS;
pub const TALENT_COUNT: usize = 40;
pub const MAX_TALENT_POINTS: u32 = 51;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TalentDefinition {
    pub index: usize,
    pub tree: usize,
    pub row: u8,
    pub column: u8,
    pub max_rank: u8,
    pub key: &'static str,
    pub name_zh: &'static str,
    pub icon: &'static str,
    pub description_zh: &'static str,
    pub prerequisite: Option<usize>,
    pub primary_value: f32,
}
impl TalentDefinition {
    pub fn description(self, rank: u8) -> String {
        let rank = rank.max(1);
        // Dedicated source pet/special-effect projections are not all linear:
        // e.g. the Infernal constructor stores 1 + .2 * (rank - 1).
        let value = match self.key {
            "summon_infernal" => 1. + 0.2 * f32::from(rank.saturating_sub(1)),
            "summon_doomguard" => 0.2 * f32::from(rank.min(3) + 2),
            "soul_devourer" => [0.005, 0.01, 0.02][usize::from(rank.min(3) - 1)],
            "soul_link" | "dark_pact" => 0.05 * f32::from(rank),
            "flurry_shaman" => 0.1 * f32::from(rank),
            "pact_of_the_annihilan" | "butcher" => 20.,
            _ => self.primary_value * f32::from(rank),
        };
        let value = if self.description_zh.contains("{v}%") {
            value * 100.0
        } else {
            value
        };
        let text = if (value - value.round()).abs() < 0.001 {
            format!("{value:.0}")
        } else {
            format!("{value:.1}")
        };
        self.description_zh.replace("{v}", &text).replace(
            "{v2}",
            &if self.key == "aftermath" {
                format!("{:.0}", 3. * f32::from(rank))
            } else {
                String::from("?")
            },
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalentProfileSnapshot {
    pub class_id: ClassId,
    pub total_xp: u32,
    pub active_loadout: u8,
    pub loadouts: [[u8; TALENT_COUNT]; 3],
}
impl Default for TalentProfileSnapshot {
    fn default() -> Self {
        Self {
            class_id: ClassId::Mage,
            total_xp: 0,
            active_loadout: 0,
            loadouts: [[0; TALENT_COUNT]; 3],
        }
    }
}
impl TalentProfileSnapshot {
    pub fn for_class(class_id: ClassId) -> Self {
        Self {
            class_id,
            ..Self::default()
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalentError {
    InvalidIndex,
    InvalidRank,
    InsufficientPoints,
    Prerequisite,
    DependentTalent,
}

#[derive(Clone, Debug, Default)]
pub struct TalentProfile {
    profile: TalentProfileSnapshot,
    bonus_cache: std::sync::OnceLock<TalentBonuses>,
}
impl PartialEq for TalentProfile {
    fn eq(&self, other: &Self) -> bool {
        self.profile == other.profile
    }
}
impl Eq for TalentProfile {}
impl TalentProfile {
    pub fn from_snapshot(profile: TalentProfileSnapshot) -> Result<Self, TalentError> {
        if profile.active_loadout >= 3 {
            return Err(TalentError::InvalidIndex);
        }
        let earned = talent_progress(profile.total_xp).0;
        for ranks in &profile.loadouts {
            validate(ranks, earned, profile.class_id)?;
        }
        Ok(Self {
            profile,
            bonus_cache: Default::default(),
        })
    }
    pub fn snapshot(&self) -> TalentProfileSnapshot {
        self.profile.clone()
    }
    pub fn class_id(&self) -> ClassId {
        self.profile.class_id
    }
    pub fn ranks(&self) -> &[u8; TALENT_COUNT] {
        &self.profile.loadouts[self.profile.active_loadout as usize]
    }
    pub fn earned_points(&self) -> u32 {
        talent_progress(self.profile.total_xp).0
    }
    pub fn spent_points(&self) -> u32 {
        self.ranks().iter().map(|&v| u32::from(v)).sum()
    }
    pub fn tree_points(&self, tree: usize) -> u32 {
        talents_for_class(self.profile.class_id)
            .iter()
            .filter(|n| n.tree == tree)
            .map(|n| u32::from(self.ranks()[n.index]))
            .sum()
    }
    pub fn available_points(&self) -> u32 {
        self.earned_points().saturating_sub(self.spent_points())
    }
    pub fn can_learn(&self, index: usize) -> Result<(), TalentError> {
        let node = talents_for_class(self.profile.class_id)
            .get(index)
            .ok_or(TalentError::InvalidIndex)?;
        if self.available_points() == 0 {
            return Err(TalentError::InsufficientPoints);
        }
        if self.ranks()[index] >= node.max_rank {
            return Err(TalentError::InvalidRank);
        }
        if !requirements_met(self.ranks(), node, self.profile.class_id) {
            return Err(TalentError::Prerequisite);
        }
        Ok(())
    }
    pub fn learn(&mut self, index: usize) -> Result<(), TalentError> {
        self.can_learn(index)?;
        self.profile.loadouts[self.profile.active_loadout as usize][index] += 1;
        self.bonus_cache.take();
        Ok(())
    }
    /// Preview the same whole-loadout validation used when removing one rank.
    /// Both explicit prerequisite arrows and lower-row point requirements must
    /// remain valid for every learned talent, not only direct dependents.
    pub fn can_unlearn(&self, index: usize) -> Result<(), TalentError> {
        let rank = *self.ranks().get(index).ok_or(TalentError::InvalidIndex)?;
        if rank == 0 {
            return Err(TalentError::InvalidRank);
        }
        let mut next = *self.ranks();
        next[index] -= 1;
        validate(&next, self.earned_points(), self.profile.class_id)
            .map_err(|_| TalentError::DependentTalent)
    }
    pub fn unlearn(&mut self, index: usize) -> Result<(), TalentError> {
        self.can_unlearn(index)?;
        self.profile.loadouts[self.profile.active_loadout as usize][index] -= 1;
        self.bonus_cache.take();
        Ok(())
    }
    pub fn reset(&mut self) {
        self.profile.loadouts[self.profile.active_loadout as usize] = [0; TALENT_COUNT];
        self.bonus_cache.take();
    }
    pub fn select_loadout(&mut self, index: u8) -> Result<(), TalentError> {
        if index >= 3 {
            return Err(TalentError::InvalidIndex);
        }
        self.profile.active_loadout = index;
        self.bonus_cache.take();
        Ok(())
    }
    pub fn award(&mut self, mut settlement: TalentSettlement) -> TalentSettlement {
        settlement.points_before = self.earned_points();
        self.profile.total_xp = self.profile.total_xp.saturating_add(settlement.total);
        settlement.points_after = self.earned_points();
        settlement.points_gained = settlement.points_after - settlement.points_before;
        settlement
    }
    pub fn bonuses(&self) -> TalentBonuses {
        self.bonus_cache
            .get_or_init(|| self.compute_bonuses())
            .clone()
    }
    fn compute_bonuses(&self) -> TalentBonuses {
        if self.profile.class_id == ClassId::Warrior {
            return self.warrior_bonuses();
        }
        if self.profile.class_id != ClassId::Mage {
            return crate::class_effects::passive_bonuses(self);
        }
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

fn requirements_met(ranks: &[u8; TALENT_COUNT], node: &TalentDefinition, class: ClassId) -> bool {
    let definitions = talents_for_class(class);
    let lower: u32 = definitions
        .iter()
        .filter(|n| n.tree == node.tree && n.row < node.row)
        .map(|n| u32::from(ranks[n.index]))
        .sum();
    let exclusions: &[(&str, &str)] = match class {
        ClassId::Warlock => &[
            ("soul_devourer", "soul_link"),
            ("pact_of_the_annihilan", "butcher"),
        ],
        ClassId::Druid => &[("leader_of_pack", "cat_form")],
        _ => &[],
    };
    let incompatible = exclusions.iter().any(|&(a, b)| {
        let other = if node.key == a {
            b
        } else if node.key == b {
            a
        } else {
            return false;
        };
        definitions
            .iter()
            .any(|n| n.key == other && ranks[n.index] > 0)
    });
    !incompatible
        && lower >= u32::from(node.row) * 5
        && node
            .prerequisite
            .is_none_or(|i| ranks[i] == definitions[i].max_rank)
}
fn validate(ranks: &[u8; TALENT_COUNT], earned: u32, class: ClassId) -> Result<(), TalentError> {
    if ranks.iter().map(|&v| u32::from(v)).sum::<u32>() > earned {
        return Err(TalentError::InsufficientPoints);
    }
    let definitions = talents_for_class(class);
    if ranks[definitions.len()..].iter().any(|rank| *rank != 0) {
        return Err(TalentError::InvalidIndex);
    }
    for node in definitions {
        if ranks[node.index] > node.max_rank {
            return Err(TalentError::InvalidRank);
        }
        if ranks[node.index] > 0 && !requirements_met(ranks, node, class) {
            return Err(TalentError::Prerequisite);
        }
    }
    Ok(())
}
/// Returns earned points, XP into the next point, and its cost; maxed returns (51,0,0).
pub fn talent_progress(mut total_xp: u32) -> (u32, u32, u32) {
    for earned in 0..MAX_TALENT_POINTS {
        let next = 80 + earned * 15;
        if total_xp < next {
            return (earned, total_xp, next);
        }
        total_xp -= next;
    }
    (MAX_TALENT_POINTS, 0, 0)
}
pub fn is_fire(id: SkillId) -> bool {
    matches!(
        id,
        SkillId::Fireball
            | SkillId::FireBlast
            | SkillId::Flamestrike
            | SkillId::BlastWave
            | SkillId::Pyroblast
    )
}
pub fn is_arcane(id: SkillId) -> bool {
    matches!(
        id,
        SkillId::ArcaneMissiles | SkillId::ArcaneExplosion | SkillId::Polymorph
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct TalentBonuses {
    pub stats: EquipmentBonuses,
    pub damage: [f32; crate::SKILL_STORAGE_COUNT],
    pub cooldown_reduction: [f32; crate::SKILL_STORAGE_COUNT],
    pub area: [f32; crate::SKILL_STORAGE_COUNT],
    pub duration: [f32; crate::SKILL_STORAGE_COUNT],
    pub max_hp_damage: [f32; crate::SKILL_STORAGE_COUNT],
    pub extra_targets: [u32; crate::SKILL_STORAGE_COUNT],
    pub buff_strength: [f32; crate::SKILL_STORAGE_COUNT],
    pub source_stats: [f32; 33],
    pub controlled_damage: f32,
    pub extra_arcane_missiles: u32,
    pub arcane_bounce: bool,
    pub clearcasting_chance: f32,
    pub echo_chain: bool,
    pub fire_stun_chance: f32,
    pub ignite: bool,
    pub hot_streak: bool,
    pub pyroclasm: bool,
    pub frostbite_chance: f32,
    pub splitting_ice: bool,
    pub water_elemental: bool,
}

impl Default for TalentBonuses {
    fn default() -> Self {
        Self {
            stats: EquipmentBonuses::default(),
            damage: [0.; crate::SKILL_STORAGE_COUNT],
            cooldown_reduction: [0.; crate::SKILL_STORAGE_COUNT],
            area: [0.; crate::SKILL_STORAGE_COUNT],
            duration: [0.; crate::SKILL_STORAGE_COUNT],
            max_hp_damage: [0.; crate::SKILL_STORAGE_COUNT],
            controlled_damage: 0.,
            extra_arcane_missiles: 0,
            arcane_bounce: false,
            clearcasting_chance: 0.,
            echo_chain: false,
            fire_stun_chance: 0.,
            ignite: false,
            hot_streak: false,
            pyroclasm: false,
            frostbite_chance: 0.,
            splitting_ice: false,
            water_elemental: false,
            extra_targets: [0; crate::SKILL_STORAGE_COUNT],
            buff_strength: [0.; crate::SKILL_STORAGE_COUNT],
            source_stats: [0.; 33],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalentSettlement {
    pub survival: u32,
    pub kills: u32,
    pub bosses: u32,
    pub victory: u32,
    pub zone_bonus: u32,
    pub total: u32,
    pub points_before: u32,
    pub points_after: u32,
    pub points_gained: u32,
}
impl TalentSettlement {
    pub fn from_run(
        elapsed: f32,
        kills: u32,
        bosses: u32,
        won: bool,
        density_factor: f32,
        zone_index: u8,
    ) -> Self {
        let elapsed = if elapsed.is_finite() {
            elapsed.max(0.0)
        } else {
            0.0
        };
        let density = if density_factor.is_finite() {
            density_factor.max(0.01)
        } else {
            1.0
        };
        let survival = elapsed / 60.0 * 12.0;
        let kills = (kills as f32 / density).floor() * 0.1;
        let boss = bosses.saturating_mul(40);
        let victory = if won { 200 } else { 0 };
        let base = survival + kills + boss as f32 + victory as f32;
        let total = (base * (1.0 + f32::from(zone_index) * 1.6 / 11.0)).round() as u32;
        Self {
            survival: survival.round() as u32,
            kills: kills.round() as u32,
            bosses: boss,
            victory,
            zone_bonus: total.saturating_sub(
                (survival.round() as u32)
                    .saturating_add(kills.round() as u32)
                    .saturating_add(boss)
                    .saturating_add(victory),
            ),
            total,
            ..Self::default()
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct TalentSnapshot {
    pub profile: TalentProfileSnapshot,
    pub earned_points: u32,
    pub spent_points: u32,
    pub available_points: u32,
    pub tree_points: [u32; 3],
    pub xp_into_point: u32,
    pub xp_for_next_point: u32,
    pub settlement: Option<TalentSettlement>,
    pub pet: Option<TalentPetSnapshot>,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn earned(n: u32) -> TalentProfile {
        let xp = (0..n).map(|i| 80 + i * 15).sum();
        TalentProfile::from_snapshot(TalentProfileSnapshot {
            total_xp: xp,
            ..Default::default()
        })
        .unwrap()
    }
    #[test]
    fn original_screenshot_settlement_and_curve() {
        let s = TalentSettlement::from_run(964.0, 5770, 5, true, 1.0, 0);
        assert_eq!(
            (s.survival, s.kills, s.bosses, s.victory, s.total),
            (193, 577, 200, 200, 1170)
        );
        let p = earned(34);
        assert_eq!(talent_progress(p.snapshot().total_xp + 339), (34, 339, 590));
        assert_eq!(talent_progress(u32::MAX), (51, 0, 0));
    }
    #[test]
    fn rows_and_dependency_cannot_self_unlock_or_be_broken() {
        let mut p = earned(51);
        assert_eq!(p.learn(8), Err(TalentError::Prerequisite));
        for _ in 0..5 {
            p.learn(0).unwrap();
        }
        p.learn(2).unwrap();
        assert_eq!(p.unlearn(0), Err(TalentError::DependentTalent));
        p.unlearn(2).unwrap();
        p.unlearn(0).unwrap();
        let mut bad = p.snapshot();
        bad.loadouts[0][4] = 1;
        assert!(TalentProfile::from_snapshot(bad).is_err());
    }
    #[test]
    fn unlearn_preview_rejects_explicit_dependency_without_spending_or_changing_loadouts() {
        let mut p = earned(51);
        for (index, rank) in [(0, 5), (1, 5), (2, 3), (3, 5), (4, 1), (5, 3), (8, 1)] {
            for _ in 0..rank {
                p.learn(index).unwrap();
            }
        }
        // Removing Arcane Concentration still leaves enough lower-row points
        // for Presence of Mind, but breaks its explicit prerequisite arrow.
        let before = p.snapshot();
        assert_eq!(p.can_unlearn(4), Err(TalentError::DependentTalent));
        assert_eq!(p.snapshot(), before);
        assert_eq!(p.unlearn(4), Err(TalentError::DependentTalent));
        assert_eq!(p.snapshot(), before);
        p.unlearn(8).unwrap();
        assert_eq!(p.can_unlearn(4), Ok(()));
        p.unlearn(4).unwrap();
        assert_eq!(p.available_points(), 30);
    }
    #[test]
    fn unlearn_rejects_tier_orphan_even_when_same_row_has_many_points() {
        let mut p = earned(51);
        for (index, rank) in [(0, 5), (2, 3), (3, 5)] {
            for _ in 0..rank {
                p.learn(index).unwrap();
            }
        }
        let before = p.snapshot();
        assert_eq!(p.can_unlearn(0), Err(TalentError::DependentTalent));
        assert_eq!(p.unlearn(0), Err(TalentError::DependentTalent));
        assert_eq!(p.snapshot(), before);
        assert_eq!(p.can_unlearn(TALENT_COUNT), Err(TalentError::InvalidIndex));
        assert_eq!(p.can_unlearn(1), Err(TalentError::InvalidRank));
        assert_eq!(p.snapshot(), before);
        // Extra lower-row points make a rank removable without deleting the
        // higher-row talents. Other loadouts retain their independent ranks.
        p.select_loadout(1).unwrap();
        p.learn(13).unwrap();
        p.select_loadout(0).unwrap();
        p.learn(1).unwrap();
        p.unlearn(0).unwrap();
        assert_eq!(p.ranks()[0], 4);
        assert_eq!(p.ranks()[2], 3);
        assert_eq!(p.snapshot().loadouts[1][13], 1);
    }
    #[test]
    fn loadouts_are_independent_and_reset_is_free() {
        let mut p = earned(3);
        p.learn(0).unwrap();
        p.select_loadout(1).unwrap();
        assert_eq!(p.spent_points(), 0);
        p.learn(13).unwrap();
        p.select_loadout(0).unwrap();
        assert_eq!(p.ranks()[0], 1);
        let xp = p.snapshot().total_xp;
        p.reset();
        assert_eq!(p.snapshot().total_xp, xp);
        assert_eq!(p.available_points(), 3);
    }
    #[test]
    fn exact_source_modifiers_and_points_limit() {
        let mut p = earned(5);
        for _ in 0..5 {
            p.learn(13).unwrap();
        }
        assert_eq!(p.learn(14), Err(TalentError::InsufficientPoints));
        assert!((p.bonuses().cooldown_reduction[SkillId::Fireball.index()] - 0.2).abs() < 0.00001);
        assert!(TalentProfile::from_snapshot(TalentProfileSnapshot {
            active_loadout: 3,
            ..Default::default()
        })
        .is_err());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TalentPetSnapshot {
    pub position: crate::Vec2,
    pub facing: f32,
    pub display_id: u32,
    pub scale: f32,
}
