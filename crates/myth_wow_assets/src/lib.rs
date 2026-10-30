//! Native Myth resource publication from a read-only WoW MPQ chain.
//! No intermediate GLB/PNG serialization or Bevy renderer types are involved.
mod appearance_key;
mod builder;
pub mod material_animation;
pub mod model_material;
pub mod surface_material;
mod material_contract;
pub use appearance_key::CharacterAppearanceCacheKey;
pub mod region;
mod source;
pub mod wire;
pub use builder::{publish_appearance, publish_model, publish_model_scoped, PublishedModel};
pub use region::{decode_region, NativeRegion};
pub use source::{NativeAppearance, WowSource};
pub use wow_import::class_attack_animation;
pub use wow_import::SupplementalSource;
pub use wow_import::{class_outfit, class_weapon, region_actor_names, WeaponPresentation};
pub use wow_import::{
    decode_selected_models, CharacterAppearanceRequest, DecodedBone, DecodedBoneTrack, DecodedClip,
    DecodedModel, DecodedTexture, MageAppearanceRequest,
};
