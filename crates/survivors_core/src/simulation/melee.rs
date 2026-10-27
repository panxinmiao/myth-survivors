//! Confirmed direct-melee feedback shared by every class.
//! These IDs and contacts associate rule results with presentation events; they
//! do not allocate entity IDs, consume RNG, or participate in the rule fingerprint.
use std::collections::BTreeMap;

use crate::{MeleeHitOutcome, SkillId};

#[derive(Clone, Debug, Default)]
pub(super) struct MeleeRuntime {
    pub(super) next_attack: u64,
    pub(super) attack_outcomes: BTreeMap<u64, (SkillId, Vec<MeleeHitOutcome>)>,
}
