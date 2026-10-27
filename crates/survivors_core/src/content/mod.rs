//! Authored rule catalogs and progression. No presentation or asset ownership.
pub mod classes;
pub mod effects;
pub mod encounter;
pub mod equipment;
pub mod gear;
mod identity;
pub mod pets;
pub mod progression;
pub mod racial;
pub mod runes;
pub mod spells;
pub mod talents;
pub use effects::{SourceEffect, SOURCE_VISUAL_SPELLS};
pub use encounter::{
    elwynn_bosses, elwynn_enemies, BossEncounter, BossId, BossProgress, EnemyArchetype,
    RangedAttack,
};
pub use equipment::*;
pub use gear::*;
pub use identity::*;
pub use pets::{SourcePetDefinition, SOURCE_PETS};
pub use progression::*;
pub use racial::*;
pub use runes::*;
pub use spells::{SpellBehavior, SpellDefinition};
pub use talents::*;
