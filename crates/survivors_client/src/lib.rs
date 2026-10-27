//! Myth Survivors client: application composition, presentation and UI adapters.
//! Authoritative gameplay remains in `survivors_core`; localization in `survivors_i18n`.
mod app;
mod assets;
mod input;
mod platform;
mod presentation;
mod profile;
mod settings;
mod ui;
mod validation;

pub use app::run;
