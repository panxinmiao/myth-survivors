//! Stable race identities and the original client's race/class selection rules.
//!
//! Source: SHA256 0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c.
//! The native armory at VA 0x14031F390 uses the class-indexed race slices at
//! 0x145F247FF; class selection at 0x14582B6E0 uses the same ordered slices.
//! See `scripts/extract_original_races.py`.
//!
//! This catalog does not own appearance memory or racial combat effects. A client
//! restores a valid remembered appearance before using the no-memory fallback.

use super::ClassId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RaceFaction {
    Alliance,
    Horde,
}

/// Original race IDs are persistent content identifiers, not menu positions.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RaceId {
    #[default]
    Human = 1,
    Orc = 2,
    Dwarf = 3,
    NightElf = 4,
    Undead = 5,
    Tauren = 6,
    Gnome = 7,
    Troll = 8,
}

impl RaceId {
    /// Original race-table order; not grouped by faction.
    pub const ALL: [Self; 8] = [
        Self::Human,
        Self::Orc,
        Self::Dwarf,
        Self::NightElf,
        Self::Undead,
        Self::Tauren,
        Self::Gnome,
        Self::Troll,
    ];

    pub const fn raw(self) -> u8 {
        self as u8
    }

    /// Reject unknown IDs instead of silently changing a saved identity.
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Human),
            2 => Some(Self::Orc),
            3 => Some(Self::Dwarf),
            4 => Some(Self::NightElf),
            5 => Some(Self::Undead),
            6 => Some(Self::Tauren),
            7 => Some(Self::Gnome),
            8 => Some(Self::Troll),
            _ => None,
        }
    }

    /// Source catalog/localization key, including `scourge` for the undead.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Orc => "orc",
            Self::Dwarf => "dwarf",
            Self::NightElf => "nightelf",
            Self::Undead => "scourge",
            Self::Tauren => "tauren",
            Self::Gnome => "gnome",
            Self::Troll => "troll",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|race| race.key() == key)
    }

    /// Source model family; asset paths and gender remain client-owned.
    pub const fn model_keyword(self) -> &'static str {
        match self {
            Self::Human => "HUMAN",
            Self::Orc => "ORC",
            Self::Dwarf => "DWARF",
            Self::NightElf => "NIGHTELF",
            Self::Undead => "SCOURGE",
            Self::Tauren => "TAUREN",
            Self::Gnome => "GNOME",
            Self::Troll => "TROLL",
        }
    }

    /// The source's class-switch faction bitset is 0x9A (IDs 1, 3, 4, 7).
    pub const fn faction(self) -> RaceFaction {
        match self {
            Self::Human | Self::Dwarf | Self::NightElf | Self::Gnome => RaceFaction::Alliance,
            Self::Orc | Self::Undead | Self::Tauren | Self::Troll => RaceFaction::Horde,
        }
    }

    pub fn allows_class(self, class: ClassId) -> bool {
        allowed_races_for_class(class).contains(&self)
    }

    /// Classes in the original class catalog's order (IDs 1,2,3,4,5,7,8,9,11).
    /// This does not change the existing `ClassId::ALL` presentation order.
    pub fn allowed_classes(self) -> impl Iterator<Item = ClassId> {
        [
            ClassId::Warrior,
            ClassId::Paladin,
            ClassId::Hunter,
            ClassId::Rogue,
            ClassId::Priest,
            ClassId::Shaman,
            ClassId::Mage,
            ClassId::Warlock,
            ClassId::Druid,
        ]
        .into_iter()
        .filter(move |class| self.allows_class(*class))
    }
}

/// Source order is significant for default and same-faction fallback selection.
/// These are the native Survivors armory's 40 pairs, not the DBC parser guard
/// (which also contains the unused Dwarf Mage row).
pub const fn allowed_races_for_class(class: ClassId) -> &'static [RaceId] {
    use RaceId::*;
    match class {
        ClassId::Warrior => &RaceId::ALL,
        ClassId::Paladin => &[Human, Dwarf],
        ClassId::Hunter => &[Dwarf, NightElf, Orc, Tauren, Troll],
        ClassId::Rogue => &[Human, Dwarf, NightElf, Gnome, Orc, Undead, Troll],
        ClassId::Priest => &[Human, Dwarf, NightElf, Undead, Troll],
        ClassId::Shaman => &[Orc, Tauren, Troll],
        ClassId::Mage => &[Human, Gnome, Undead, Troll],
        ClassId::Warlock => &[Human, Gnome, Orc, Undead],
        ClassId::Druid => &[NightElf, Tauren],
    }
}

/// First source-listed race, for a new selection without an existing identity.
pub const fn default_race_for_class(class: ClassId) -> RaceId {
    allowed_races_for_class(class)[0]
}

/// Source class-switch policy when the target class has no remembered appearance.
///
/// Keep a legal current race; otherwise prefer the first legal race of the same
/// faction, then the first legal race overall. The client owns remembering and
/// restoring appearances, keeping gender, and resetting customization fields.
pub fn race_after_class_change(current: RaceId, new_class: ClassId) -> RaceId {
    let allowed = allowed_races_for_class(new_class);
    if allowed.contains(&current) {
        return current;
    }
    allowed
        .iter()
        .copied()
        .find(|race| race.faction() == current.faction())
        .unwrap_or(allowed[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_ids_keys_model_families_and_factions_match_source() {
        use RaceFaction::{Alliance, Horde};
        let expected = [
            (1, "human", "HUMAN", Alliance),
            (2, "orc", "ORC", Horde),
            (3, "dwarf", "DWARF", Alliance),
            (4, "nightelf", "NIGHTELF", Alliance),
            (5, "scourge", "SCOURGE", Horde),
            (6, "tauren", "TAUREN", Horde),
            (7, "gnome", "GNOME", Alliance),
            (8, "troll", "TROLL", Horde),
        ];
        for (race, (raw, key, model, faction)) in RaceId::ALL.into_iter().zip(expected) {
            assert_eq!(
                (race.raw(), race.key(), race.model_keyword(), race.faction()),
                (raw, key, model, faction)
            );
            assert_eq!(RaceId::from_raw(raw), Some(race));
            assert_eq!(RaceId::from_key(key), Some(race));
        }
        for raw in 0..=u8::MAX {
            assert_eq!(RaceId::from_raw(raw).is_some(), (1..=8).contains(&raw));
        }
        for invalid in ["", "Human", "undead", "night_elf", "bloodelf"] {
            assert_eq!(RaceId::from_key(invalid), None);
        }
    }

    #[test]
    fn all_72_pairs_match_original_armory_including_32_rejections() {
        // Independent, race-oriented expected set, transposed from the source
        // armory table; this deliberately excludes the DBC-only Dwarf Mage row.
        let expected: [&[u8]; 8] = [
            &[1, 2, 4, 5, 8, 9],
            &[1, 3, 4, 7, 9],
            &[1, 2, 3, 4, 5],
            &[1, 3, 4, 5, 11],
            &[1, 4, 5, 8, 9],
            &[1, 3, 7, 11],
            &[1, 4, 8, 9],
            &[1, 3, 4, 5, 7, 8],
        ];
        let mut legal_count = 0;
        for (race, classes) in RaceId::ALL.into_iter().zip(expected) {
            for class in ClassId::ALL {
                let allowed = race.allows_class(class);
                assert_eq!(
                    allowed,
                    classes.contains(&class.raw()),
                    "{race:?}/{class:?}"
                );
                legal_count += usize::from(allowed);
            }
            assert_eq!(
                race.allowed_classes().map(ClassId::raw).collect::<Vec<_>>(),
                classes
            );
        }
        assert_eq!(legal_count, 40);
    }

    #[test]
    fn allowed_race_order_and_defaults_preserve_original_slices() {
        let expected: [(ClassId, &[u8]); 9] = [
            (ClassId::Warrior, &[1, 2, 3, 4, 5, 6, 7, 8]),
            (ClassId::Paladin, &[1, 3]),
            (ClassId::Hunter, &[3, 4, 2, 6, 8]),
            (ClassId::Rogue, &[1, 3, 4, 7, 2, 5, 8]),
            (ClassId::Priest, &[1, 3, 4, 5, 8]),
            (ClassId::Shaman, &[2, 6, 8]),
            (ClassId::Mage, &[1, 7, 5, 8]),
            (ClassId::Warlock, &[1, 7, 2, 5]),
            (ClassId::Druid, &[4, 6]),
        ];
        for (class, races) in expected {
            assert_eq!(
                allowed_races_for_class(class)
                    .iter()
                    .map(|r| r.raw())
                    .collect::<Vec<_>>(),
                races
            );
            assert_eq!(default_race_for_class(class).raw(), races[0]);
        }
    }

    #[test]
    fn all_class_switches_preserve_legal_races_and_fallback_by_faction_then_order() {
        // Columns are current race IDs 1..8. Both same- and cross-faction
        // fallbacks are explicit, rather than recalculating the implementation.
        let expected = [
            (ClassId::Warrior, [1, 2, 3, 4, 5, 6, 7, 8]),
            (ClassId::Paladin, [1, 1, 3, 1, 1, 1, 1, 1]),
            (ClassId::Hunter, [3, 2, 3, 4, 2, 6, 3, 8]),
            (ClassId::Rogue, [1, 2, 3, 4, 5, 2, 7, 8]),
            (ClassId::Priest, [1, 5, 3, 4, 5, 5, 1, 8]),
            (ClassId::Shaman, [2, 2, 2, 2, 2, 6, 2, 8]),
            (ClassId::Mage, [1, 5, 1, 1, 5, 5, 7, 8]),
            (ClassId::Warlock, [1, 2, 1, 1, 5, 2, 7, 2]),
            (ClassId::Druid, [4, 6, 4, 4, 6, 6, 4, 6]),
        ];
        for (class, outcomes) in expected {
            for (current, expected_raw) in RaceId::ALL.into_iter().zip(outcomes) {
                let chosen = race_after_class_change(current, class);
                assert_eq!(chosen.raw(), expected_raw, "{current:?} -> {class:?}");
                assert!(chosen.allows_class(class));
            }
        }
    }
}
