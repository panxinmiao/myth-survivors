//! WoW presentation identity. Rule state remains in survivors_core.
use survivors_core::ClassId;

pub fn class_file(class: ClassId) -> &'static str {
    match class.raw() {
        1 => "WARRIOR",
        2 => "PALADIN",
        3 => "HUNTER",
        4 => "ROGUE",
        5 => "PRIEST",
        7 => "SHAMAN",
        8 => "MAGE",
        9 => "WARLOCK",
        11 => "DRUID",
        _ => unreachable!("unsupported core class"),
    }
}

pub fn trees(class: ClassId) -> [(&'static str, &'static str); 3] {
    match class.raw() {
        1 => [
            ("武器", "WarriorArms"),
            ("狂怒", "WarriorFury"),
            ("防护", "WarriorProtection"),
        ],
        2 => [
            ("神圣", "PaladinHoly"),
            ("防护", "PaladinProtection"),
            ("惩戒", "PaladinCombat"),
        ],
        3 => [
            ("野兽控制", "HunterBeastMastery"),
            ("射击", "HunterMarksmanship"),
            ("生存", "HunterSurvival"),
        ],
        4 => [
            ("刺杀", "RogueAssassination"),
            ("战斗", "RogueCombat"),
            ("敏锐", "RogueSubtlety"),
        ],
        5 => [
            ("戒律", "PriestDiscipline"),
            ("神圣", "PriestHoly"),
            ("暗影", "PriestShadow"),
        ],
        7 => [
            ("元素", "ShamanElementalCombat"),
            ("增强", "ShamanEnhancement"),
            ("恢复", "ShamanRestoration"),
        ],
        8 => [
            ("奥术", "MageArcane"),
            ("火焰", "MageFire"),
            ("冰霜", "MageFrost"),
        ],
        9 => [
            ("痛苦", "WarlockCurses"),
            ("恶魔学识", "WarlockSummoning"),
            ("毁灭", "WarlockDestruction"),
        ],
        11 => [
            ("平衡", "DruidBalance"),
            ("野性战斗", "DruidFeralCombat"),
            ("恢复", "DruidRestoration"),
        ],
        _ => unreachable!("unsupported core class"),
    }
}

pub fn melee_class(class: ClassId) -> bool {
    matches!(class.raw(), 1 | 2 | 4 | 7 | 11)
}

pub fn weapon_sheathed(class: ClassId) -> bool {
    matches!(class.raw(), 5 | 8 | 9)
}

/// The original equipment record, including the source's subclass choice;
/// a gun-shaped quality variant does not itself change this record to a gun.
pub fn primary_weapon(
    snapshot: &survivors_core::Snapshot,
) -> Option<crate::assets::content::WeaponPresentation> {
    let quality = snapshot.gear.equipped[8].map_or(0, |gear| gear.quality());
    crate::assets::content::class_weapon(snapshot.class_id.raw(), 0, quality)
}

/// Original 14590aa70 UNIT_FIELD_DISPLAYID assignment, recorded in
/// artifacts/all-content/dispatch/shapeshift.asm.txt. Current body is Human.
pub fn form_display(spell: Option<u32>) -> Option<u32> {
    match spell {
        Some(9634) => Some(2281),
        Some(768) => Some(892),
        _ => None,
    }
}

/// A held player's portrait mirrors the current UNIT_FIELD_DISPLAYID, as in
/// benilla portrait::sync_portraits; the race-face stand-in is only for unseen
/// units. The menu always shows the dressed Human, and Shadowform changes no ID.
pub fn player_portrait_role(snapshot: &survivors_core::Snapshot) -> String {
    if snapshot.phase != survivors_core::Phase::Menu {
        if let Some(display) = form_display(snapshot.hero.form_spell_id) {
            return format!("display_{display}");
        }
    }
    "mage".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Config, Phase, RegionId, Simulation};

    #[test]
    fn player_portrait_follows_display_changes_and_restores_dressed_human() {
        let simulation =
            Simulation::with_config(42, Config::for_content(ClassId::Druid, RegionId::Elwynn));
        let hash = simulation.state_hash();
        let mut snapshot = simulation.snapshot();
        for phase in [Phase::Playing, Phase::Paused] {
            snapshot.phase = phase;
            for (spell, role) in [
                (None, "mage"),
                (Some(9634), "display_2281"),
                (Some(768), "display_892"),
                (Some(15473), "mage"),
                (None, "mage"),
            ] {
                snapshot.hero.form_spell_id = spell;
                assert_eq!(player_portrait_role(&snapshot), role);
            }
        }
        snapshot.phase = Phase::Menu;
        snapshot.hero.form_spell_id = Some(9634);
        assert_eq!(player_portrait_role(&snapshot), "mage");
        assert_eq!(simulation.state_hash(), hash);
    }
}
