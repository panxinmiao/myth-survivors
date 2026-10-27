//! Uniform class catalogs and dispatch metadata. Stable IDs and array order are unchanged.
use crate::{
    ClassId, JewelryDefinition, SkillId, SourceEffect, SpellAmuletDefinition, SpellDefinition,
    TalentBonuses, TalentDefinition, TalentProfile,
};
pub(crate) mod druid;
pub(crate) mod hunter;
pub(crate) mod mage;
pub(crate) mod paladin;
pub(crate) mod priest;
pub(crate) mod rogue;
pub(crate) mod shaman;
pub(crate) mod warlock;
pub(crate) mod warrior;

#[derive(Clone, Copy, Debug)]
pub struct ClassDefinition {
    pub id: ClassId,
    pub spell_ids: &'static [SkillId],
    pub spells: &'static [SpellDefinition],
    pub talents: &'static [TalentDefinition],
    pub(crate) passive_bonuses: fn(&TalentProfile) -> TalentBonuses,
}
impl ClassDefinition {
    pub(crate) fn bonuses(self, profile: &TalentProfile) -> TalentBonuses {
        (self.passive_bonuses)(profile)
    }
}
pub fn definition(id: ClassId) -> ClassDefinition {
    match id {
        ClassId::Mage => ClassDefinition {
            id,
            spell_ids: &SkillId::MAGE,
            spells: &mage::spells::SPELLS,
            talents: &mage::talents::TALENTS,
            passive_bonuses: TalentProfile::mage_bonuses,
        },
        ClassId::Warrior => ClassDefinition {
            id,
            spell_ids: &SkillId::WARRIOR,
            spells: &warrior::spells::SPELLS,
            talents: &warrior::talents::TALENTS,
            passive_bonuses: TalentProfile::warrior_bonuses,
        },
        ClassId::Paladin => ClassDefinition {
            id,
            spell_ids: &SkillId::PALADIN,
            spells: &paladin::spells::SPELLS,
            talents: &paladin::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Hunter => ClassDefinition {
            id,
            spell_ids: &SkillId::HUNTER,
            spells: &hunter::spells::SPELLS,
            talents: &hunter::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Rogue => ClassDefinition {
            id,
            spell_ids: &SkillId::ROGUE,
            spells: &rogue::spells::SPELLS,
            talents: &rogue::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Priest => ClassDefinition {
            id,
            spell_ids: &SkillId::PRIEST,
            spells: &priest::spells::SPELLS,
            talents: &priest::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Shaman => ClassDefinition {
            id,
            spell_ids: &SkillId::SHAMAN,
            spells: &shaman::spells::SPELLS,
            talents: &shaman::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Warlock => ClassDefinition {
            id,
            spell_ids: &SkillId::WARLOCK,
            spells: &warlock::spells::SPELLS,
            talents: &warlock::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
        ClassId::Druid => ClassDefinition {
            id,
            spell_ids: &SkillId::DRUID,
            spells: &druid::spells::SPELLS,
            talents: &druid::talents::TALENTS,
            passive_bonuses: crate::content::effects::passive_bonuses,
        },
    }
}
pub(crate) fn spell(id: SkillId) -> &'static SpellDefinition {
    if id == SkillId::Penance {
        return &priest::spells::PENANCE;
    }
    let catalog = definition(id.class_id());
    &catalog.spells[id.index() - catalog.spell_ids[0].index()]
}
pub(crate) fn necklace(
    index: usize,
) -> Option<(&'static JewelryDefinition, &'static SpellAmuletDefinition)> {
    match index {
        39..=51 => Some((
            &mage::necklaces::JEWELRY[index - 39],
            &mage::necklaces::DEFINITIONS[index - 39],
        )),
        52..=62 => Some((
            &warrior::necklaces::JEWELRY[index - 52],
            &warrior::necklaces::DEFINITIONS[index - 52],
        )),
        63..=73 => Some((
            &paladin::necklaces::JEWELRY[index - 63],
            &paladin::necklaces::DEFINITIONS[index - 63],
        )),
        74..=84 => Some((
            &hunter::necklaces::JEWELRY[index - 74],
            &hunter::necklaces::DEFINITIONS[index - 74],
        )),
        85..=95 => Some((
            &rogue::necklaces::JEWELRY[index - 85],
            &rogue::necklaces::DEFINITIONS[index - 85],
        )),
        96..=106 => Some((
            &priest::necklaces::JEWELRY[index - 96],
            &priest::necklaces::DEFINITIONS[index - 96],
        )),
        107..=117 => Some((
            &shaman::necklaces::JEWELRY[index - 107],
            &shaman::necklaces::DEFINITIONS[index - 107],
        )),
        118..=129 => Some((
            &warlock::necklaces::JEWELRY[index - 118],
            &warlock::necklaces::DEFINITIONS[index - 118],
        )),
        130..=141 => Some((
            &druid::necklaces::JEWELRY[index - 130],
            &druid::necklaces::DEFINITIONS[index - 130],
        )),
        _ => None,
    }
}
pub(crate) fn necklace_effects(skill: SkillId) -> &'static [SourceEffect] {
    let values = match skill.class_id() {
        ClassId::Mage => mage::necklaces::EFFECTS,
        ClassId::Warrior => warrior::necklaces::EFFECTS,
        ClassId::Paladin => paladin::necklaces::EFFECTS,
        ClassId::Hunter => hunter::necklaces::EFFECTS,
        ClassId::Rogue => rogue::necklaces::EFFECTS,
        ClassId::Priest => priest::necklaces::EFFECTS,
        ClassId::Shaman => shaman::necklaces::EFFECTS,
        ClassId::Warlock => warlock::necklaces::EFFECTS,
        ClassId::Druid => druid::necklaces::EFFECTS,
    };
    values
        .iter()
        .find(|(id, _)| *id == skill)
        .map_or(&[], |(_, effects)| *effects)
}
