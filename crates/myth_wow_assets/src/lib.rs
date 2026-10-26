//! Native Myth resource publication from a read-only WoW MPQ chain.
//! No intermediate GLB/PNG serialization or Bevy renderer types are involved.
mod builder;
pub mod region;
mod source;
pub use builder::{publish_appearance, publish_model, PublishedModel};
pub use region::{decode_region, NativeRegion};
pub use source::{NativeAppearance, WowSource};
pub use wow_import::SupplementalSource;
pub use wow_import::{
    decode_selected_models, DecodedBone, DecodedBoneTrack, DecodedClip, DecodedModel,
    DecodedTexture, MageAppearanceRequest,
};
