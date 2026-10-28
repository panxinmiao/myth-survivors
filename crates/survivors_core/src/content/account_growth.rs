//! Account progression catalog and pure transactions; not yet connected to profiles, UI or runs.
//!
//! Extracted by `scripts/extract_original_account_growth.py` from the original EXE, SHA-256
//! 0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c.
//! The 120-byte table at file offset 0x7033300 supplies the thirteen stable keys,
//! incremental costs and prerequisites. Functions VA 0x1458c1e70/2060/2980 and
//! 0x1458d48f0 establish costs, confirmation and derived balance. The reset
//! branch at 0x14588c138 allows two resets and retains purchased tabards.
//!
//! Achievement predicates and counter/award timing are NOT implemented here.
//! The caller supplies an already-confirmed completed-key set and point total;
//! this module never awards points. Tabard purchases, companion-instinct slot
//! rules and gameplay consumers remain separate, unrecovered integrations.
//! Do not expose this module as the complete original reward system yet.

use std::collections::BTreeSet;

pub const MAX_PERK_RESETS: u8 = 2;

/// Persistence must use `key()`, never this enum's numeric discriminant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PerkId {
    Rerolls,
    Banish,
    Skip,
    Opening,
    Veteran,
    Keen,
    Companion,
    Leash,
    Paws,
    InstinctGold,
    InstinctWisps,
    InstinctRunes,
    Second,
}

impl PerkId {
    pub const ALL: [Self; 13] = [
        Self::Rerolls,
        Self::Banish,
        Self::Skip,
        Self::Opening,
        Self::Veteran,
        Self::Keen,
        Self::Companion,
        Self::Leash,
        Self::Paws,
        Self::InstinctGold,
        Self::InstinctWisps,
        Self::InstinctRunes,
        Self::Second,
    ];

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Rerolls => "rerolls",
            Self::Banish => "banish",
            Self::Skip => "skip",
            Self::Opening => "opening",
            Self::Veteran => "veteran",
            Self::Keen => "keen",
            Self::Companion => "companion",
            Self::Leash => "leash",
            Self::Paws => "paws",
            Self::InstinctGold => "instinct_gold",
            Self::InstinctWisps => "instinct_wisps",
            Self::InstinctRunes => "instinct_runes",
            Self::Second => "second",
        }
    }

    pub fn definition(self) -> &'static PerkDefinition {
        &SOURCE_PERKS[self as usize]
    }
}

/// Source identity and rules only. Player-facing names belong in i18n.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerkDefinition {
    pub id: PerkId,
    pub incremental_costs: &'static [u32],
    pub achievement_prerequisite: &'static str,
    pub perk_prerequisite: Option<PerkId>,
}

impl PerkDefinition {
    pub fn max_rank(self) -> u8 {
        self.incremental_costs.len() as u8
    }

    /// Price of the particular rank, where the first purchasable rank is 1.
    pub fn incremental_cost(self, rank: u8) -> Result<u32, GrowthError> {
        if rank == 0 || rank > self.max_rank() {
            return Err(GrowthError::InvalidRank {
                perk: self.id,
                rank,
                maximum: self.max_rank(),
            });
        }
        Ok(self.incremental_costs[usize::from(rank - 1)])
    }

    pub fn cumulative_cost(self, rank: u8) -> Result<u64, GrowthError> {
        validate_rank(self.id, rank)?;
        Ok(self.incremental_costs[..usize::from(rank)]
            .iter()
            .map(|cost| u64::from(*cost))
            .sum())
    }
}

pub static SOURCE_PERKS: [PerkDefinition; 13] = [
    PerkDefinition {
        id: PerkId::Rerolls,
        incremental_costs: &[15, 25, 35],
        achievement_prerequisite: "count:runs10",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Banish,
        incremental_costs: &[20, 30, 40],
        achievement_prerequisite: "zone:elwynn",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Skip,
        incremental_costs: &[15],
        achievement_prerequisite: "zone:duskwood",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Opening,
        incremental_costs: &[30],
        achievement_prerequisite: "feat:kills2500",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Veteran,
        incremental_costs: &[20, 35],
        achievement_prerequisite: "zone:wsg",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Keen,
        incremental_costs: &[20, 35],
        achievement_prerequisite: "pieces:25",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Companion,
        incremental_costs: &[50],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: None,
    },
    PerkDefinition {
        id: PerkId::Leash,
        incremental_costs: &[15, 25, 35],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: Some(PerkId::Companion),
    },
    PerkDefinition {
        id: PerkId::Paws,
        incremental_costs: &[15, 25, 35],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: Some(PerkId::Companion),
    },
    PerkDefinition {
        id: PerkId::InstinctGold,
        incremental_costs: &[30],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: Some(PerkId::Companion),
    },
    PerkDefinition {
        id: PerkId::InstinctWisps,
        incremental_costs: &[30],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: Some(PerkId::Companion),
    },
    PerkDefinition {
        id: PerkId::InstinctRunes,
        incremental_costs: &[30],
        achievement_prerequisite: "count:gold5k",
        perk_prerequisite: Some(PerkId::Companion),
    },
    PerkDefinition {
        id: PerkId::Second,
        incremental_costs: &[150],
        achievement_prerequisite: "count:gold50k",
        perk_prerequisite: Some(PerkId::Companion),
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrowthError {
    UnknownPerk(String),
    DuplicatePerk(PerkId),
    InvalidRank {
        perk: PerkId,
        rank: u8,
        maximum: u8,
    },
    MissingAchievement {
        perk: PerkId,
        key: &'static str,
    },
    MissingPerk {
        perk: PerkId,
        prerequisite: PerkId,
    },
    ConfirmedRankDecrease {
        perk: PerkId,
        confirmed: u8,
        proposed: u8,
    },
    InsufficientPoints {
        required: u64,
        earned: u64,
    },
    StaleRevision {
        expected: u64,
        actual: u64,
    },
    RevisionExhausted,
    PointOverflow,
    InvalidResetCount(u8),
    NoPurchasedPerks,
    ResetLimitReached,
}

/// Already-confirmed inputs, not a request to grant achievements or points.
/// The persistence/achievement owner must provide a consistent current pair.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountGrowthFacts {
    pub completed_achievements: BTreeSet<String>,
    pub earned_achievement_points: u64,
}

/// Storage-neutral DTO. Adapters must retain unknown future fields separately;
/// this rules module refuses unknown keys instead of silently discarding them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountGrowthSnapshot {
    pub revision: u64,
    pub perk_ranks: Vec<(String, u8)>,
    pub resets_used: u8,
    pub tabard_spend: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountGrowthState {
    revision: u64,
    ranks: [u8; 13],
    resets_used: u8,
    // Immutable in this module: a perk draft must not refund/purchase tabards.
    tabard_spend: u64,
}

impl Default for AccountGrowthState {
    fn default() -> Self {
        Self::new(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountGrowthDraft {
    base_revision: u64,
    ranks: [u8; 13],
}

impl AccountGrowthDraft {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn rank(&self, perk: PerkId) -> u8 {
        self.ranks[perk as usize]
    }

    /// Editing has no account effect. Rank 0 removes a proposed purchase.
    /// Dependencies, budget and confirmed-rank reductions are checked together
    /// on confirmation, so a dependent may be edited before its prerequisite.
    pub fn set_rank(&mut self, key: &str, rank: u8) -> Result<(), GrowthError> {
        let id = PerkId::from_key(key).ok_or_else(|| GrowthError::UnknownPerk(key.to_owned()))?;
        validate_rank(id, rank)?;
        self.ranks[id as usize] = rank;
        Ok(())
    }

    pub fn perk_spend(&self) -> u64 {
        perk_spend(&self.ranks)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrowthTransactionKind {
    ConfirmPurchases,
    ResetPerks,
}

/// A committed revision is a notification to an eventual persistence adapter;
/// it is not proof that anything was written to disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrowthReceipt {
    pub kind: GrowthTransactionKind,
    pub previous_revision: u64,
    pub revision: u64,
    pub previous_perk_spend: u64,
    pub perk_spend: u64,
    pub tabard_spend: u64,
    pub available_points: u64,
}

/// Only the fields proven by VA 0x1458c3320 are exposed. They are not applied
/// to Simulation: base rerolls, consumption and opening-hand rules are pending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunModifiers {
    pub rerolls_rank: u32,
    pub banish_rank: u32,
    pub skip_unlocked: bool,
    pub opening_unlocked: bool,
}

impl AccountGrowthState {
    pub fn new(tabard_spend: u64) -> Self {
        Self {
            revision: 0,
            ranks: [0; 13],
            resets_used: 0,
            tabard_spend,
        }
    }

    /// Validates shape and known dependencies without re-awarding anything or
    /// rechecking the achievement prerequisites of historical purchases.
    pub fn from_snapshot(snapshot: AccountGrowthSnapshot) -> Result<Self, GrowthError> {
        if snapshot.resets_used > MAX_PERK_RESETS {
            return Err(GrowthError::InvalidResetCount(snapshot.resets_used));
        }
        let mut ranks = [0; 13];
        let mut seen = BTreeSet::new();
        for (key, rank) in snapshot.perk_ranks {
            let id = PerkId::from_key(&key).ok_or(GrowthError::UnknownPerk(key))?;
            if !seen.insert(id) {
                return Err(GrowthError::DuplicatePerk(id));
            }
            validate_rank(id, rank)?;
            ranks[id as usize] = rank;
        }
        validate_dependencies(&ranks)?;
        total_spend(&ranks, snapshot.tabard_spend)?;
        Ok(Self {
            revision: snapshot.revision,
            ranks,
            resets_used: snapshot.resets_used,
            tabard_spend: snapshot.tabard_spend,
        })
    }

    pub fn snapshot(&self) -> AccountGrowthSnapshot {
        AccountGrowthSnapshot {
            revision: self.revision,
            perk_ranks: PerkId::ALL
                .into_iter()
                .filter_map(|id| {
                    let rank = self.rank(id);
                    (rank > 0).then(|| (id.key().to_owned(), rank))
                })
                .collect(),
            resets_used: self.resets_used,
            tabard_spend: self.tabard_spend,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn resets_used(&self) -> u8 {
        self.resets_used
    }
    pub fn resets_remaining(&self) -> u8 {
        MAX_PERK_RESETS - self.resets_used
    }
    pub fn rank(&self, perk: PerkId) -> u8 {
        self.ranks[perk as usize]
    }
    pub fn perk_spend(&self) -> u64 {
        perk_spend(&self.ranks)
    }
    pub fn tabard_spend(&self) -> u64 {
        self.tabard_spend
    }

    pub fn available_points(&self, facts: &AccountGrowthFacts) -> u64 {
        facts
            .earned_achievement_points
            .saturating_sub(self.perk_spend())
            .saturating_sub(self.tabard_spend)
    }

    pub fn begin_draft(&self) -> AccountGrowthDraft {
        AccountGrowthDraft {
            base_revision: self.revision,
            ranks: self.ranks,
        }
    }

    /// Uses current confirmed facts, not a point total cached in the draft.
    /// No mutations occur on failure. Revision protection is a Myth boundary,
    /// not a claim about the original client's internal event numbering.
    pub fn confirm(
        &mut self,
        draft: &AccountGrowthDraft,
        facts: &AccountGrowthFacts,
    ) -> Result<GrowthReceipt, GrowthError> {
        self.require_revision(draft.base_revision)?;
        for id in PerkId::ALL {
            let proposed = draft.rank(id);
            let confirmed = self.rank(id);
            validate_rank(id, proposed)?;
            if proposed < confirmed {
                return Err(GrowthError::ConfirmedRankDecrease {
                    perk: id,
                    confirmed,
                    proposed,
                });
            }
            let key = id.definition().achievement_prerequisite;
            if proposed > confirmed && !facts.completed_achievements.contains(key) {
                return Err(GrowthError::MissingAchievement { perk: id, key });
            }
        }
        validate_dependencies(&draft.ranks)?;
        let required = total_spend(&draft.ranks, self.tabard_spend)?;
        if required > facts.earned_achievement_points {
            return Err(GrowthError::InsufficientPoints {
                required,
                earned: facts.earned_achievement_points,
            });
        }
        let next_revision = self.next_revision()?;
        let previous_perk_spend = self.perk_spend();
        self.ranks = draft.ranks;
        self.revision = next_revision;
        Ok(self.receipt(
            GrowthTransactionKind::ConfirmPurchases,
            previous_perk_spend,
            facts,
        ))
    }

    /// The confirmed tabard spend survives both resets. Refunded perk points
    /// reappear through the derived balance; no points are minted or credited.
    pub fn reset(
        &mut self,
        expected_revision: u64,
        facts: &AccountGrowthFacts,
    ) -> Result<GrowthReceipt, GrowthError> {
        self.require_revision(expected_revision)?;
        if self.resets_used >= MAX_PERK_RESETS {
            return Err(GrowthError::ResetLimitReached);
        }
        if self.ranks.iter().all(|rank| *rank == 0) {
            return Err(GrowthError::NoPurchasedPerks);
        }
        let next_revision = self.next_revision()?;
        let previous_perk_spend = self.perk_spend();
        self.ranks = [0; 13];
        self.resets_used += 1;
        self.revision = next_revision;
        Ok(self.receipt(
            GrowthTransactionKind::ResetPerks,
            previous_perk_spend,
            facts,
        ))
    }

    pub fn run_modifiers(&self) -> RunModifiers {
        RunModifiers {
            rerolls_rank: u32::from(self.rank(PerkId::Rerolls)),
            banish_rank: u32::from(self.rank(PerkId::Banish)),
            skip_unlocked: self.rank(PerkId::Skip) != 0,
            opening_unlocked: self.rank(PerkId::Opening) != 0,
        }
    }

    fn require_revision(&self, expected: u64) -> Result<(), GrowthError> {
        if expected != self.revision {
            return Err(GrowthError::StaleRevision {
                expected,
                actual: self.revision,
            });
        }
        Ok(())
    }

    fn next_revision(&self) -> Result<u64, GrowthError> {
        self.revision
            .checked_add(1)
            .ok_or(GrowthError::RevisionExhausted)
    }

    fn receipt(
        &self,
        kind: GrowthTransactionKind,
        previous_perk_spend: u64,
        facts: &AccountGrowthFacts,
    ) -> GrowthReceipt {
        GrowthReceipt {
            kind,
            previous_revision: self.revision - 1,
            revision: self.revision,
            previous_perk_spend,
            perk_spend: self.perk_spend(),
            tabard_spend: self.tabard_spend,
            available_points: self.available_points(facts),
        }
    }
}

fn validate_rank(id: PerkId, rank: u8) -> Result<(), GrowthError> {
    let maximum = id.definition().max_rank();
    if rank > maximum {
        return Err(GrowthError::InvalidRank {
            perk: id,
            rank,
            maximum,
        });
    }
    Ok(())
}

fn validate_dependencies(ranks: &[u8; 13]) -> Result<(), GrowthError> {
    for definition in SOURCE_PERKS {
        if ranks[definition.id as usize] > 0 {
            if let Some(prerequisite) = definition.perk_prerequisite {
                if ranks[prerequisite as usize] == 0 {
                    return Err(GrowthError::MissingPerk {
                        perk: definition.id,
                        prerequisite,
                    });
                }
            }
        }
    }
    Ok(())
}

fn perk_spend(ranks: &[u8; 13]) -> u64 {
    SOURCE_PERKS
        .iter()
        .map(|definition| {
            definition.incremental_costs[..usize::from(ranks[definition.id as usize])]
                .iter()
                .map(|cost| u64::from(*cost))
                .sum::<u64>()
        })
        .sum()
}

fn total_spend(ranks: &[u8; 13], tabard_spend: u64) -> Result<u64, GrowthError> {
    perk_spend(ranks)
        .checked_add(tabard_spend)
        .ok_or(GrowthError::PointOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(points: u64) -> AccountGrowthFacts {
        AccountGrowthFacts {
            completed_achievements: SOURCE_PERKS
                .iter()
                .map(|p| p.achievement_prerequisite.to_owned())
                .collect(),
            earned_achievement_points: points,
        }
    }

    fn buy(
        state: &mut AccountGrowthState,
        key: &str,
        rank: u8,
        facts: &AccountGrowthFacts,
    ) -> GrowthReceipt {
        let mut draft = state.begin_draft();
        draft.set_rank(key, rank).unwrap();
        state.confirm(&draft, facts).unwrap()
    }

    #[test]
    fn catalog_keys_prices_and_prerequisites_match_source_fixture() {
        let expected = [
            ("rerolls", &[15, 25, 35][..], "count:runs10", false),
            ("banish", &[20, 30, 40][..], "zone:elwynn", false),
            ("skip", &[15][..], "zone:duskwood", false),
            ("opening", &[30][..], "feat:kills2500", false),
            ("veteran", &[20, 35][..], "zone:wsg", false),
            ("keen", &[20, 35][..], "pieces:25", false),
            ("companion", &[50][..], "count:gold5k", false),
            ("leash", &[15, 25, 35][..], "count:gold5k", true),
            ("paws", &[15, 25, 35][..], "count:gold5k", true),
            ("instinct_gold", &[30][..], "count:gold5k", true),
            ("instinct_wisps", &[30][..], "count:gold5k", true),
            ("instinct_runes", &[30][..], "count:gold5k", true),
            ("second", &[150][..], "count:gold50k", true),
        ];
        for (id, (key, costs, achievement, companion)) in PerkId::ALL.into_iter().zip(expected) {
            assert_eq!(id.key(), key);
            assert_eq!(PerkId::from_key(key), Some(id));
            let definition = id.definition();
            assert_eq!(definition.id, id);
            assert_eq!(definition.incremental_costs, costs);
            assert_eq!(definition.achievement_prerequisite, achievement);
            assert_eq!(
                definition.perk_prerequisite,
                companion.then_some(PerkId::Companion)
            );
        }
    }

    #[test]
    fn rank_costs_are_incremental_and_zero_rank_is_free() {
        let definition = PerkId::Rerolls.definition();
        assert_eq!(definition.cumulative_cost(0), Ok(0));
        assert_eq!(definition.cumulative_cost(1), Ok(15));
        assert_eq!(definition.cumulative_cost(2), Ok(40));
        assert_eq!(definition.cumulative_cost(3), Ok(75));
        assert_eq!(definition.incremental_cost(2), Ok(25));
        assert!(definition.incremental_cost(0).is_err());
        assert!(definition.cumulative_cost(4).is_err());
    }

    #[test]
    fn draft_edits_are_isolated_and_invalid_input_preserves_draft() {
        let state = AccountGrowthState::default();
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 2).unwrap();
        let unchanged = draft.clone();
        assert_eq!(
            draft.set_rank("REROLLS", 1),
            Err(GrowthError::UnknownPerk("REROLLS".into()))
        );
        assert!(matches!(
            draft.set_rank("rerolls", 4),
            Err(GrowthError::InvalidRank { .. })
        ));
        assert_eq!(draft, unchanged);
        assert_eq!(state.rank(PerkId::Rerolls), 0);
        draft.set_rank("rerolls", 0).unwrap();
        assert_eq!(draft.perk_spend(), 0);
    }

    #[test]
    fn confirmation_uses_current_achievements_and_preserves_state_on_rejection() {
        let mut state = AccountGrowthState::default();
        let before = state.snapshot();
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 1).unwrap();
        let missing = AccountGrowthFacts {
            earned_achievement_points: 1000,
            ..Default::default()
        };
        assert_eq!(
            state.confirm(&draft, &missing),
            Err(GrowthError::MissingAchievement {
                perk: PerkId::Rerolls,
                key: "count:runs10"
            })
        );
        assert_eq!(state.snapshot(), before);
        assert!(state.confirm(&draft, &facts(1000)).is_ok());
    }

    #[test]
    fn dependencies_are_checked_in_the_whole_draft() {
        let mut state = AccountGrowthState::default();
        let mut draft = state.begin_draft();
        draft.set_rank("leash", 3).unwrap();
        assert_eq!(
            state.confirm(&draft, &facts(1000)),
            Err(GrowthError::MissingPerk {
                perk: PerkId::Leash,
                prerequisite: PerkId::Companion
            })
        );
        assert_eq!(state.revision(), 0);
        draft.set_rank("companion", 1).unwrap();
        state.confirm(&draft, &facts(1000)).unwrap();
        assert_eq!(state.perk_spend(), 125);
    }

    #[test]
    fn budget_includes_tabards_and_balance_never_mints_points() {
        let mut state = AccountGrowthState::new(20);
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 2).unwrap();
        assert_eq!(
            state.confirm(&draft, &facts(59)),
            Err(GrowthError::InsufficientPoints {
                required: 60,
                earned: 59
            })
        );
        assert_eq!(state.rank(PerkId::Rerolls), 0);
        let receipt = state.confirm(&draft, &facts(60)).unwrap();
        assert_eq!(receipt.available_points, 0);
        assert_eq!(state.available_points(&facts(10)), 0);
        assert_eq!(state.available_points(&facts(100)), 40);
    }

    #[test]
    fn confirmed_rank_cannot_be_removed_even_when_other_ranks_increase() {
        let mut state = AccountGrowthState::default();
        buy(&mut state, "rerolls", 2, &facts(1000));
        let before = state.snapshot();
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 1).unwrap();
        draft.set_rank("banish", 3).unwrap();
        assert_eq!(
            state.confirm(&draft, &facts(1000)),
            Err(GrowthError::ConfirmedRankDecrease {
                perk: PerkId::Rerolls,
                confirmed: 2,
                proposed: 1
            })
        );
        assert_eq!(state.snapshot(), before);
    }

    #[test]
    fn unchanged_historical_rank_does_not_recheck_achievement_but_increase_does() {
        let mut state = AccountGrowthState::default();
        buy(&mut state, "rerolls", 1, &facts(100));
        let absent = AccountGrowthFacts {
            earned_achievement_points: 100,
            ..Default::default()
        };
        state.confirm(&state.begin_draft(), &absent).unwrap();
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 2).unwrap();
        assert!(matches!(
            state.confirm(&draft, &absent),
            Err(GrowthError::MissingAchievement { .. })
        ));
    }

    #[test]
    fn stale_and_duplicate_confirmation_cannot_commit_twice() {
        let mut state = AccountGrowthState::default();
        let stale = state.begin_draft();
        let mut draft = stale.clone();
        draft.set_rank("rerolls", 1).unwrap();
        state.confirm(&draft, &facts(100)).unwrap();
        let after = state.snapshot();
        for old in [&stale, &draft] {
            assert_eq!(
                state.confirm(old, &facts(100)),
                Err(GrowthError::StaleRevision {
                    expected: 0,
                    actual: 1
                })
            );
        }
        assert_eq!(state.snapshot(), after);
    }

    #[test]
    fn reset_refunds_perks_twice_keeps_tabards_and_invalidates_drafts() {
        let mut state = AccountGrowthState::new(25);
        let current = facts(200);
        for used in 1..=2 {
            buy(&mut state, "rerolls", 3, &current);
            let old = state.begin_draft();
            let receipt = state.reset(state.revision(), &current).unwrap();
            assert_eq!(receipt.kind, GrowthTransactionKind::ResetPerks);
            assert_eq!(receipt.previous_perk_spend, 75);
            assert_eq!(receipt.perk_spend, 0);
            assert_eq!(receipt.tabard_spend, 25);
            assert_eq!(receipt.available_points, 175);
            assert_eq!(state.resets_used(), used);
            assert_eq!(state.resets_remaining(), 2 - used);
            assert!(matches!(
                state.confirm(&old, &current),
                Err(GrowthError::StaleRevision { .. })
            ));
            assert!(matches!(
                state.reset(old.base_revision(), &current),
                Err(GrowthError::StaleRevision { .. })
            ));
        }
        buy(&mut state, "rerolls", 1, &current);
        let before = state.snapshot();
        assert_eq!(
            state.reset(state.revision(), &current),
            Err(GrowthError::ResetLimitReached)
        );
        assert_eq!(state.snapshot(), before);
    }

    #[test]
    fn empty_reset_is_rejected_without_spending_a_reset_or_revision() {
        let mut state = AccountGrowthState::new(50);
        let before = state.snapshot();
        assert_eq!(
            state.reset(0, &facts(100)),
            Err(GrowthError::NoPurchasedPerks)
        );
        assert_eq!(state.snapshot(), before);
    }

    #[test]
    fn snapshot_round_trip_uses_stable_keys_and_rejects_unknown_or_invalid_data() {
        let original = AccountGrowthSnapshot {
            revision: 10,
            perk_ranks: vec![("rerolls".into(), 2)],
            resets_used: 1,
            tabard_spend: 50,
        };
        assert_eq!(
            AccountGrowthState::from_snapshot(original.clone())
                .unwrap()
                .snapshot(),
            original
        );
        for ranks in [
            vec![("future_perk".into(), 1)],
            vec![("rerolls".into(), 1), ("rerolls".into(), 2)],
            vec![("rerolls".into(), 4)],
            vec![("leash".into(), 1)],
        ] {
            assert!(AccountGrowthState::from_snapshot(AccountGrowthSnapshot {
                perk_ranks: ranks,
                ..Default::default()
            })
            .is_err());
        }
        assert_eq!(
            AccountGrowthState::from_snapshot(AccountGrowthSnapshot {
                resets_used: 3,
                ..Default::default()
            }),
            Err(GrowthError::InvalidResetCount(3))
        );
    }

    #[test]
    fn revision_and_point_overflow_are_rejected_before_mutation() {
        let mut state = AccountGrowthState::from_snapshot(AccountGrowthSnapshot {
            revision: u64::MAX,
            perk_ranks: vec![("rerolls".into(), 1)],
            ..Default::default()
        })
        .unwrap();
        let before = state.snapshot();
        assert_eq!(
            state.confirm(&state.begin_draft(), &facts(100)),
            Err(GrowthError::RevisionExhausted)
        );
        assert_eq!(
            state.reset(state.revision(), &facts(100)),
            Err(GrowthError::RevisionExhausted)
        );
        assert_eq!(state.snapshot(), before);
        let mut state = AccountGrowthState::new(u64::MAX);
        let mut draft = state.begin_draft();
        draft.set_rank("rerolls", 1).unwrap();
        let before = state.snapshot();
        assert_eq!(
            state.confirm(&draft, &facts(u64::MAX)),
            Err(GrowthError::PointOverflow)
        );
        assert_eq!(state.snapshot(), before);
    }

    #[test]
    fn run_modifier_mapping_only_exposes_the_four_verified_fields() {
        let mut state = AccountGrowthState::default();
        assert_eq!(state.run_modifiers(), RunModifiers::default());
        let mut draft = state.begin_draft();
        for (key, rank) in [
            ("rerolls", 3),
            ("banish", 2),
            ("skip", 1),
            ("opening", 1),
            ("keen", 2),
        ] {
            draft.set_rank(key, rank).unwrap();
        }
        state.confirm(&draft, &facts(1000)).unwrap();
        assert_eq!(
            state.run_modifiers(),
            RunModifiers {
                rerolls_rank: 3,
                banish_rank: 2,
                skip_unlocked: true,
                opening_unlocked: true
            }
        );
        assert_eq!(state.rank(PerkId::Keen), 2);
    }

    #[test]
    fn all_thirteen_catalog_entries_can_be_represented_without_guessing_effects() {
        let mut state = AccountGrowthState::default();
        let mut draft = state.begin_draft();
        for definition in SOURCE_PERKS {
            draft
                .set_rank(definition.id.key(), definition.max_rank())
                .unwrap();
        }
        state.confirm(&draft, &facts(10000)).unwrap();
        assert_eq!(state.snapshot().perk_ranks.len(), 13);
        let restored = AccountGrowthState::from_snapshot(state.snapshot()).unwrap();
        assert_eq!(state, restored);
        assert_eq!(state.run_modifiers(), restored.run_modifiers());
    }
}
