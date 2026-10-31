//! Renderer-free survivors rules, adapted from OutThisLife/azeroth-survivors-re
//! dd5e330d7dbdcd25e0989535d71c49198a31819b, survivors/{mod,data,abilities,enemies,hud}.rs.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! State belongs to `Simulation`; clients submit commands and consume snapshots/events.
//! Positions use planar x/z plus an authoritative vertical jump arc, with no render handles
//! or WoW data dependency. Optional ground triangles are ordinary level geometry.

pub mod content;
pub mod model;
pub mod simulation;
pub use content::*;
pub use model::*;
pub use simulation::boss_horde::{
    BossActionKind, BossCombatSnapshot, EnemyHazardSnapshot, HazardShape, HordeSnapshot,
    BOSS_VISUAL_SPELLS,
};
pub use simulation::equipment_runtime::{LootKind, LootPickupSnapshot, LootSnapshot};
pub use simulation::guardians::{
    GuardianLairSnapshot, GuardianSnapshot, GuardianStatus, GUARDIAN_MODEL_SCALE,
    GUARDIAN_RETURN_SPEED,
};
pub use simulation::Simulation;
// Crate-private vocabulary for common rule implementations, never parallel state.
pub(crate) use content::effects as class_effects;
pub(crate) use simulation::ground;
