//! Read-only source-asset conversion callable by background application workers.
//! The library has no renderer, window or dependency on the gameplay authority.
mod model;
mod wardrobe;
// The offline CLI/probes and background wardrobe share one compiled converter.
// Keep only supported high-level exports public; GLB construction stays private.
pub use model::{export_models, export_pickup_models, export_selected_models, export_static_model};
pub use wardrobe::{export_mage_appearance, MageAppearanceExport, MageAppearanceRequest};
