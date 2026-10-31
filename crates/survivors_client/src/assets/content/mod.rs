//! Game-selected asset catalogs and source-session policies over Menilla.
//! Offline tools consume these same inputs; runtime conversion belongs to Menilla.
mod appearance_key;
pub use appearance_key::CharacterAppearanceCacheKey;
pub mod asset_bundle;
pub mod model;
pub mod native_region;
mod region_actors;
mod source;
pub mod wardrobe;
pub use model::class_outfits::{class_outfit, class_weapon, WeaponPresentation};
pub use model::{
    decode_character_appearance_with_identity, decode_pickup_models, decode_selected_models,
    decode_selected_models_with_supplemental, decode_static_model, SupplementalSource,
    SUPPLEMENTAL_ASSET_PATHS,
};
pub use region_actors::{region_actor_names, REGION_ACTOR_DISPLAYS};
pub use source::WowSource;
pub use wardrobe::{class_attack_animation, MageAppearanceRequest};
