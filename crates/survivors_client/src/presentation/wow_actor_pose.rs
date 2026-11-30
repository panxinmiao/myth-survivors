//! Game facts translated to the shared Menilla source animation runtime.
use anyhow::{Context, Result};
use menilla_world::runtime::actor_pose::ActorPoseSource;
pub use menilla_world::runtime::actor_pose::PreparedAppearanceRig;
use serde_json::Value;
use std::sync::Arc;
use survivors_core::ClassId;

/// Presentation namespace for the one authoritative talent pet. This is never
/// a Core target/entity id and consumes no Core serial or gameplay RNG.
pub(crate) const TALENT_PET_OWNER: u64 = u64::MAX - 2;
pub(crate) fn caster_owner(caster: survivors_core::ProjectileCaster) -> Option<u64> {
    match caster {
        survivors_core::ProjectileCaster::Hero => None,
        survivors_core::ProjectileCaster::TalentPet => Some(TALENT_PET_OWNER),
    }
}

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
        ..Default::default()
    }
}

pub(crate) fn prepare_appearance_rig(
    source: &crate::assets::content::WowSource,
    class: survivors_core::ClassId,
    appearance: &menilla_assets::NativeAppearance,
) -> Result<Arc<PreparedAppearanceRig>> {
    let path = appearance.model["source_m2"]
        .as_str()
        .context("appearance body source missing")?;
    let bytes = source.read_actor_source_bytes(path)?;
    let id = appearance.model["display_id"].as_u64().unwrap_or(0) as u32;
    let body = source.with_chain(|chain| {
        Ok(menilla_world::runtime::source_footfall::Display::read(
            id,
            &benilla_formats::load_creature_catalog(chain)?,
            &benilla_formats::load_creature_voice_catalog(chain)?,
        ))
    })?;
    PreparedAppearanceRig::prepare_from_bytes(
        &source.fingerprint,
        appearance,
        &bytes,
        cast_alias(class),
        body,
    )
}
