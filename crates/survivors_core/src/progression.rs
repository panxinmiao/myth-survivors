//! Per-class region progression, separate from gear ownership and run state.
//!
//! Original evidence: artifacts/all-content/region-progression-source.json.
//! `open|class|zone` stores the highest unlocked zone; `beat|class|zones`
//! independently stores actual completions. Unlock helper VA1458901a0 never
//! lowers progress and opens index + 1 after completing index (zero based).
use crate::{ClassId, GearId, RegionId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassProgressSnapshot {
    pub class_id: ClassId,
    pub unlocked_count: u8,
    pub completed: Vec<RegionId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressError {
    InvalidUnlockedCount,
    DuplicateCompletion,
    CompletionBeyondUnlocked,
    RegionLocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassProgress {
    class_id: ClassId,
    unlocked_count: u8,
    completed: u16,
}
impl ClassProgress {
    pub fn new(class_id: ClassId) -> Self {
        Self {
            class_id,
            unlocked_count: 1,
            completed: 0,
        }
    }

    pub fn from_snapshot(snapshot: ClassProgressSnapshot) -> Result<Self, ProgressError> {
        if !(1..=RegionId::ALL.len() as u8).contains(&snapshot.unlocked_count) {
            return Err(ProgressError::InvalidUnlockedCount);
        }
        let mut result = Self {
            class_id: snapshot.class_id,
            unlocked_count: snapshot.unlocked_count,
            completed: 0,
        };
        for region in snapshot.completed {
            if !result.is_unlocked(region) {
                return Err(ProgressError::CompletionBeyondUnlocked);
            }
            let bit = 1 << region.raw();
            if result.completed & bit != 0 {
                return Err(ProgressError::DuplicateCompletion);
            }
            result.completed |= bit;
        }
        // A valid completion always also unlocks the following region. This is
        // normalization of source semantics, not a claim that earlier zones
        // were completed (source open and beat are independent).
        for region in RegionId::ALL {
            if result.is_completed(region) {
                result.unlocked_count = result
                    .unlocked_count
                    .max((region.raw() + 2).min(RegionId::ALL.len() as u8));
            }
        }
        Ok(result)
    }

    pub fn snapshot(&self) -> ClassProgressSnapshot {
        ClassProgressSnapshot {
            class_id: self.class_id,
            unlocked_count: self.unlocked_count,
            completed: RegionId::ALL
                .into_iter()
                .filter(|&region| self.is_completed(region))
                .collect(),
        }
    }
    pub fn class_id(&self) -> ClassId {
        self.class_id
    }
    pub fn unlocked_count(&self) -> u8 {
        self.unlocked_count
    }
    pub fn is_unlocked(&self, region: RegionId) -> bool {
        region.raw() < self.unlocked_count
    }
    pub fn is_completed(&self, region: RegionId) -> bool {
        self.completed & (1 << region.raw()) != 0
    }

    /// Called for the authoritative successful run outcome, not a boss visual
    /// or elapsed-time estimate. Returns whether persistence needs updating.
    pub fn record_victory(&mut self, region: RegionId) -> Result<bool, ProgressError> {
        if !self.is_unlocked(region) {
            return Err(ProgressError::RegionLocked);
        }
        let before = (self.unlocked_count, self.completed);
        self.completed |= 1 << region.raw();
        self.unlocked_count = self
            .unlocked_count
            .max((region.raw() + 2).min(RegionId::ALL.len() as u8));
        Ok(before != (self.unlocked_count, self.completed))
    }

    /// Adapter for old Myth saves which had no progression fields. A permanent
    /// weapon can only drop from the final boss of either region in its tier.
    /// Infer the lower bound, never which of the pair was actually completed.
    /// This is a migration rule, not an original-client save field.
    pub fn from_legacy_gear(class_id: ClassId, owned: &[GearId]) -> Self {
        let mut result = Self::new(class_id);
        for item in owned
            .iter()
            .filter(|id| id.class_id() == class_id && id.slot_index() >= 8)
        {
            if let Some(first_region) = RegionId::ALL
                .into_iter()
                .find(|region| region.gear_quality() == item.quality())
            {
                result.unlocked_count = result.unlocked_count.max(first_region.raw() + 2);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_linear_unlock_is_class_local_idempotent_and_roundtrips() {
        for class in ClassId::ALL {
            let mut progress = ClassProgress::new(class);
            assert_eq!(progress.unlocked_count(), 1);
            assert_eq!(
                progress.record_victory(RegionId::Duskwood),
                Err(ProgressError::RegionLocked)
            );
            for region in RegionId::ALL {
                assert!(progress.is_unlocked(region));
                assert_eq!(progress.record_victory(region), Ok(true));
                assert_eq!(progress.record_victory(region), Ok(false));
                assert!(progress.is_completed(region));
                assert_eq!(progress.unlocked_count(), (region.raw() + 2).min(12));
                assert_eq!(
                    ClassProgress::from_snapshot(progress.snapshot()).unwrap(),
                    progress
                );
            }
            assert_eq!(progress.snapshot().completed.len(), 12);
        }
        let fresh = ClassProgress::new(ClassId::Priest);
        assert_eq!(fresh.unlocked_count(), 1);
        assert!(fresh.snapshot().completed.is_empty());
    }
    #[test]
    fn legacy_weapon_evidence_is_a_lower_bound_not_fabricated_completion() {
        for class in ClassId::ALL {
            for (quality, count) in [(0, 2), (1, 4), (2, 6), (3, 8), (5, 10), (4, 12)] {
                let weapon = GearId::from_parts_for_class(class, 8, quality).unwrap();
                let armor = GearId::from_parts_for_class(class, 0, quality).unwrap();
                let progress = ClassProgress::from_legacy_gear(class, &[weapon, armor]);
                assert_eq!(progress.unlocked_count(), count);
                assert!(progress.snapshot().completed.is_empty());
                assert_eq!(
                    ClassProgress::from_legacy_gear(class, &[armor]).unlocked_count(),
                    1
                );
            }
        }
        let mage_weapon = GearId::from_parts_for_class(ClassId::Mage, 8, 4).unwrap();
        assert_eq!(
            ClassProgress::from_legacy_gear(ClassId::Warrior, &[mage_weapon]).unlocked_count(),
            1
        );
    }
    #[test]
    fn malformed_progress_is_rejected_and_open_does_not_imply_beat() {
        let mut snapshot = ClassProgress::new(ClassId::Mage).snapshot();
        snapshot.unlocked_count = 0;
        assert_eq!(
            ClassProgress::from_snapshot(snapshot.clone()),
            Err(ProgressError::InvalidUnlockedCount)
        );
        snapshot.unlocked_count = 12;
        let open = ClassProgress::from_snapshot(snapshot.clone()).unwrap();
        assert!(open.snapshot().completed.is_empty());
        snapshot.completed = vec![RegionId::Elwynn, RegionId::Elwynn];
        assert_eq!(
            ClassProgress::from_snapshot(snapshot.clone()),
            Err(ProgressError::DuplicateCompletion)
        );
        snapshot.unlocked_count = 1;
        snapshot.completed = vec![RegionId::Duskwood];
        assert_eq!(
            ClassProgress::from_snapshot(snapshot),
            Err(ProgressError::CompletionBeyondUnlocked)
        );
    }
}
