//! Read-only source-asset conversion callable by background application workers.
//! The library has no renderer, window or dependency on the gameplay authority.
mod appearance;
pub mod asset_bundle;
pub use appearance::CharacterAppearanceRequest;
mod model;
mod wardrobe;
// The offline CLI/probes and background wardrobe share one compiled converter.
// Keep only supported high-level exports public; GLB construction stays private.
pub use model::class_outfits::{class_outfit, class_weapon, WeaponPresentation};
pub use model::{export_models, export_pickup_models, export_selected_models, export_static_model};
pub use model::{BOSS_DISPLAYS, DUSKWOOD_BOSS_DISPLAYS, DUSKWOOD_ENEMY_DISPLAYS, ENEMY_DISPLAYS};
pub use wardrobe::class_attack_animation;
pub use wardrobe::{export_mage_appearance, MageAppearanceExport, MageAppearanceRequest};

pub use model::{
    decode_character_appearance, decode_character_appearance_with_identity, decode_mage_appearance,
    decode_pickup_models, decode_selected_models, decode_static_model, DecodedBone,
    DecodedBoneTrack, DecodedClip, DecodedModel, DecodedTexture,
};

pub use model::export_decoded_static_model;
pub use model::{
    decode_selected_models_with_supplemental, SupplementalSource, SUPPLEMENTAL_ASSET_PATHS,
};

pub mod native_region;

mod region_actors;
pub use region_actors::{region_actor_names, REGION_ACTOR_DISPLAYS};

/// JSON Value adapter for same-build binary Worker payloads.
pub mod wire_json;
