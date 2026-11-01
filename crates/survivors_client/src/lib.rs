//! Myth Survivors client: application composition, presentation and UI adapters.
//! Authoritative gameplay remains in `survivors_core`; localization in `survivors_i18n`.

// Main and each isolated Worker own their heap. Resource preparation reuses
// allocation blocks rather than growing linear memory a few pages at a time.
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
#[global_allocator]
static WEB_ALLOCATOR: myth::wasm_allocator::WebAllocator = myth::wasm_allocator::allocator();

mod app;
pub mod assets;
mod input;
mod platform;
mod presentation;
mod profile;
mod settings;
mod ui;
mod validation;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use app::run;
