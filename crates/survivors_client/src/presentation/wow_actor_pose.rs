//! Game facts translated to the shared Menilla source animation runtime.
use anyhow::{ensure, Context, Result};
use menilla_world::runtime::actor_pose::{ActorPoseSource, PreparedPortraitCamera};
use myth::prelude::*;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};
use survivors_core::ClassId;
#[path = "wow_actor_pose/appearance_rig.rs"]
mod appearance_rig;
pub use appearance_rig::PreparedAppearanceRig;
pub(crate) use appearance_rig::{PreparedFootstepClip, PreparedFootstepKey, PreparedFootsteps};

pub(crate) fn cast_alias(class: ClassId) -> Option<&'static str> {
    (class == ClassId::Warrior).then_some("melee")
}

pub(crate) fn source_from_model(
    model: &menilla_assets::DecodedModel,
    class: ClassId,
) -> Result<Arc<ActorPoseSource>> {
    source_from_metadata(&model.metadata, model, class)
}

pub(crate) fn source_from_metadata(
    metadata: &Value,
    decoded: &menilla_assets::DecodedModel,
    class: ClassId,
) -> Result<Arc<ActorPoseSource>> {
    let source = metadata["source_m2"]
        .as_str()
        .context("actor source M2 missing")?;
    let rig = decoded
        .source_rig
        .as_deref()
        .context("canonical actor source rig missing")?;
    ActorPoseSource::from_prepared_rig(source, metadata, cast_alias(class), rig)
}

/// Equipped source class/subclass facts. Appearance controls whether those
/// hands are visibly sheathed; cosmetic model overrides do not change the item.
pub(crate) fn wielded(
    snapshot: &survivors_core::Snapshot,
    model: &Value,
) -> menilla_assets::source_creature_animation::Wielded {
    let weapon = |hand: usize| {
        let quality = snapshot.gear.equipped[8 + hand].map_or(0, |gear| gear.quality());
        crate::assets::content::class_weapon(snapshot.class_id.raw(), hand, quality)
    };
    let main = weapon(0);
    let off = weapon(1);
    let facts = |weapon: crate::assets::content::WeaponPresentation| {
        Some((
            weapon.item_class.try_into().ok()?,
            weapon.subclass.try_into().ok()?,
        ))
    };
    let sheathed = model["appearance"]["weapon_sheathed"]
        .as_bool()
        .unwrap_or_else(|| super::class_presentation::weapon_sheathed(snapshot.class_id));
    menilla_assets::source_creature_animation::Wielded {
        main: (!sheathed).then_some(main).flatten().and_then(facts),
        off: (!sheathed).then_some(off).flatten().and_then(facts),
        ranged: main
            .filter(|weapon| weapon.item_class == 2 && matches!(weapon.subclass, 2 | 3 | 16 | 18))
            .and_then(facts),
        disarmed: false,
    }
}
