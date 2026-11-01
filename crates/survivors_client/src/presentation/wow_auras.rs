//! Game-owned occupied aura facts. Menilla owns State/StopKit/StopHold behavior.
//! No shield-value identity inference, event replay latch or presentation timer.
use survivors_core::{Phase, SkillId, Snapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AuraFact {
    pub owner: Option<u64>,
    pub spell_id: u32,
}

fn live_enemy(snapshot: &Snapshot, id: u64) -> bool {
    snapshot.phase != Phase::Menu
        && snapshot
            .enemies
            .iter()
            .any(|enemy| enemy.id == id && enemy.hp > 0.)
}

/// Preserve the existing occupied-slot order rather than sorting by spell ID.
/// These facts adapt actual rule state; source nodes and kit ordering stay shared.
pub(crate) fn occupied(snapshot: &Snapshot) -> impl Iterator<Item = AuraFact> + '_ {
    let hero_live = snapshot.phase != Phase::Menu && snapshot.hero.hp > 0.;
    snapshot
        .class_marks
        .iter()
        .filter(move |mark| live_enemy(snapshot, mark.target))
        .map(|mark| AuraFact {
            owner: Some(mark.target),
            spell_id: mark.skill.definition().spell_id,
        })
        .chain(
            snapshot
                .dot_effects
                .iter()
                .filter(move |dot| dot.remaining > 0. && live_enemy(snapshot, dot.target))
                .map(|dot| AuraFact {
                    owner: Some(dot.target),
                    spell_id: dot.skill.definition().spell_id,
                }),
        )
        .chain(
            snapshot
                .enemy_auras
                .iter()
                .filter(move |aura| aura.remaining > 0. && live_enemy(snapshot, aura.owner))
                .map(|aura| AuraFact {
                    owner: Some(aura.owner),
                    spell_id: aura.spell_id,
                }),
        )
        .chain(
            snapshot
                .class_buffs
                .iter()
                .filter(move |buff| hero_live && buff.remaining > 0.)
                .map(|buff| AuraFact {
                    owner: None,
                    spell_id: buff.skill.definition().spell_id,
                }),
        )
        .chain(
            snapshot
                .hero
                .absorb_aura_spell_id
                .filter(move |_| hero_live)
                .map(|spell_id| AuraFact {
                    owner: None,
                    spell_id,
                }),
        )
        .chain(
            snapshot
                .hero
                .form_spell_id
                .filter(move |_| hero_live)
                .map(|spell_id| AuraFact {
                    owner: None,
                    spell_id,
                }),
        )
        .chain(
            snapshot
                .enemies
                .iter()
                .filter(move |enemy| {
                    snapshot.phase != Phase::Menu && enemy.hp > 0. && enemy.polymorph_remaining > 0.
                })
                .map(|enemy| AuraFact {
                    owner: Some(enemy.id),
                    spell_id: SkillId::Polymorph.definition().spell_id,
                }),
        )
}

pub(crate) fn contains(snapshot: &Snapshot, owner: Option<u64>, spell_id: u32) -> bool {
    occupied(snapshot).any(|aura| aura.owner == owner && aura.spell_id == spell_id)
}
