//! Game asset catalogs and read-only WoW source caches.
//! Shared decoding and Myth publication are provided directly by menilla-assets.
mod appearance_key;
pub use appearance_key::CharacterAppearanceCacheKey;
pub mod region;
mod source;
pub use region::{decode_region, NativeRegion};
pub use source::{NativeAppearance, WowSource};
pub use wow_import::class_attack_animation;
pub use wow_import::SupplementalSource;
pub use wow_import::{class_outfit, class_weapon, region_actor_names, WeaponPresentation};
pub use wow_import::{
    decode_selected_models, CharacterAppearanceRequest, DecodedBone, DecodedBoneTrack, DecodedClip,
    DecodedModel, DecodedTexture, MageAppearanceRequest,
};
