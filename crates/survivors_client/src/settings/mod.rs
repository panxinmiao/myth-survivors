//! Myth-owned client preferences. Gameplay and the original client's saves are never touched.
//! Categories follow the source options window; only live Myth-backed controls are exposed.
mod model;
mod panel;

pub use model::{
    Action, AudioSettings, Bindings, CameraSettings, ClientSettings, SettingsStore, VideoSettings,
};
pub use panel::{SettingsIntent, SettingsUi};

pub(crate) mod runtime;
