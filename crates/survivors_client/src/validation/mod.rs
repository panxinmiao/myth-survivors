//! Explicit diagnostics and capture fixtures; no separate game implementation.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) mod azeroth_verify;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod capture_ui;
pub(crate) mod locomotion_verify;
pub(crate) mod motion_verify;
pub(crate) mod verify;
#[cfg(target_arch = "wasm32")]
pub(crate) mod source_input;
