//! Complete, renderer-independent player appearance identity.
use anyhow::{ensure, Context, Result};
use benilla_formats::CharCreateCatalog;
use serde::{Deserialize, Serialize};

/// Raw DBC indices, never a UI choice's one-based label. Class remains a separate
/// input because this crate dresses source art; it does not decide playable races.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CharacterAppearanceRequest {
    pub race_id: u8,
    /// WoW sex byte: 0 male, 1 female.
    pub sex: u8,
    pub skin: u8,
    pub face: u8,
    pub hair_style: u8,
    pub hair_color: u8,
    pub facial_hair: u8,
    /// Head, shoulder, chest, waist, legs, feet, wrist, hands, mainhand, offhand.
    pub display_ids: [u32; 10],
    pub weapon_sheathed: bool,
    pub show_helmet: bool,
}

impl From<crate::MageAppearanceRequest> for CharacterAppearanceRequest {
    fn from(legacy: crate::MageAppearanceRequest) -> Self {
        Self {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: legacy.display_ids,
            weapon_sheathed: legacy.weapon_sheathed,
            show_helmet: legacy.show_helmet,
        }
    }
}

impl CharacterAppearanceRequest {
    /// Reject invalid indices instead of silently producing another appearance.
    /// No hardcoded customization limits and no vanilla race/class gate: the
    /// Survivors content contract, not CharBaseInfo, owns class availability.
    pub fn validate(&self, catalog: &CharCreateCatalog) -> Result<()> {
        ensure!(
            (1..=8).contains(&self.race_id),
            "Unsupported character race {}",
            self.race_id
        );
        ensure!(self.sex <= 1, "Unsupported character sex {}", self.sex);
        let ranges = catalog
            .ranges(self.race_id, self.sex)
            .context("Character customization ranges missing from source DBCs")?;
        for (name, value, count) in [
            ("skin", self.skin, ranges.skin),
            ("face", self.face, ranges.face),
            ("hair_style", self.hair_style, ranges.hair_style),
            (
                "hair_color",
                self.hair_color,
                catalog.hair_colors(self.race_id, self.sex, self.hair_style),
            ),
            ("facial_hair", self.facial_hair, ranges.facial_hair),
        ] {
            ensure!(
                value < count,
                "race {} sex {} {name} index {value} outside source range 0..{count}",
                self.race_id,
                self.sex
            );
        }
        ensure!(
            catalog.body_display(self.race_id, self.sex).is_some(),
            "Character body display missing from ChrRaces"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_request_retains_exact_human_female_fixture() {
        let old = crate::MageAppearanceRequest {
            display_ids: [17; 10],
            weapon_sheathed: false,
            show_helmet: true,
        };
        let new = CharacterAppearanceRequest::from(old);
        assert_eq!((new.race_id, new.sex), (1, 1));
        assert_eq!(
            [
                new.skin,
                new.face,
                new.hair_style,
                new.hair_color,
                new.facial_hair
            ],
            [0; 5]
        );
        assert_eq!(new.display_ids, old.display_ids);
        assert_eq!(
            (new.weapon_sheathed, new.show_helmet),
            (old.weapon_sheathed, old.show_helmet)
        );
    }

    #[test]
    #[ignore = "requires independent MPQ bundle (MYTH_WOW_DATA)"]
    fn invalid_dbc_indices_are_rejected_without_clamping_to_another_appearance() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let mut chain = benilla_formats::Chain::open(std::path::Path::new(&data)).unwrap();
        let catalog = CharCreateCatalog::load(&mut chain).unwrap();
        let legacy = crate::MageAppearanceRequest {
            display_ids: [0; 10],
            weapon_sheathed: true,
            show_helmet: true,
        };
        for race in 1..=8 {
            for sex in 0..=1 {
                let mut request = CharacterAppearanceRequest::from(legacy);
                request.race_id = race;
                request.sex = sex;
                request.validate(&catalog).unwrap();
                let ranges = catalog.ranges(race, sex).unwrap();
                for field in 0..5 {
                    let mut bad = request;
                    match field {
                        0 => bad.skin = ranges.skin,
                        1 => bad.face = ranges.face,
                        2 => bad.hair_style = ranges.hair_style,
                        3 => bad.hair_color = catalog.hair_colors(race, sex, 0),
                        _ => bad.facial_hair = ranges.facial_hair,
                    }
                    assert!(bad.validate(&catalog).is_err());
                }
            }
        }
        for (race, sex) in [(0, 0), (9, 0), (1, 2)] {
            let mut bad = CharacterAppearanceRequest::from(legacy);
            bad.race_id = race;
            bad.sex = sex;
            assert!(bad.validate(&catalog).is_err());
        }
    }
}
