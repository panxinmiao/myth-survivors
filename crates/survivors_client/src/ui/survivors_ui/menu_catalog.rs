//! Original-client menu presentation data; extraction evidence lives beside this module.
//! Playability comes only from core identity resolution, never from the visible catalog.
use benilla_formats::Chain;
use myth::egui::egui;
use std::{collections::BTreeMap, error::Error, path::Path};
use survivors_core::{ClassId, RegionId};
use survivors_i18n::{self as i18n, ContentKind, Locale};

#[derive(Clone, Copy, Debug)]
pub struct ClassEntry {
    pub raw: u8,
    pub icon: &'static str,
    pub color: [u8; 3],
}
#[derive(Clone, Copy, Debug)]
pub struct RegionEntry {
    pub raw: u8,
    pub art: &'static str,
}

impl ClassEntry {
    pub fn key(self) -> &'static str {
        ClassId::from_raw(self.raw)
            .expect("menu class identity registered by core")
            .key()
    }
    pub fn name(self) -> &'static str {
        self.name_in(i18n::current_locale())
    }
    pub fn name_in(self, locale: Locale) -> &'static str {
        i18n::content_name_in(locale, ContentKind::Class, self.key())
    }
    pub fn blurb(self) -> &'static str {
        self.blurb_in(i18n::current_locale())
    }
    pub fn blurb_in(self, locale: Locale) -> &'static str {
        i18n::text_in(locale, &format!("class.{}.blurb", self.key()))
    }
}

impl RegionEntry {
    pub fn key(self) -> &'static str {
        RegionId::from_raw(self.raw)
            .expect("menu region identity registered by core")
            .key()
    }
    pub fn name(self) -> &'static str {
        self.name_in(i18n::current_locale())
    }
    pub fn name_in(self, locale: Locale) -> &'static str {
        i18n::content_name_in(locale, ContentKind::Region, self.key())
    }
    pub fn subtitle(self) -> &'static str {
        i18n::text(&format!("zone.{}.subtitle", self.key()))
    }
    pub fn blurb(self) -> &'static str {
        i18n::text(&format!("zone.{}.blurb", self.key()))
    }
}

pub const CLASSES: [ClassEntry; 9] = [
    ClassEntry {
        raw: 1,
        icon: "INV_Sword_27",
        color: [199, 156, 110],
    },
    ClassEntry {
        raw: 2,
        icon: "Spell_Holy_HolyBolt",
        color: [245, 140, 186],
    },
    ClassEntry {
        raw: 3,
        icon: "INV_Weapon_Bow_07",
        color: [171, 212, 115],
    },
    ClassEntry {
        raw: 4,
        icon: "INV_ThrowingKnife_04",
        color: [255, 245, 105],
    },
    ClassEntry {
        raw: 5,
        icon: "INV_Staff_30",
        color: [255, 255, 255],
    },
    ClassEntry {
        raw: 7,
        icon: "Spell_Nature_BloodLust",
        color: [0, 112, 222],
    },
    ClassEntry {
        raw: 8,
        icon: "INV_Staff_13",
        color: [105, 204, 240],
    },
    ClassEntry {
        raw: 9,
        icon: "Spell_Nature_FaerieFire",
        color: [148, 130, 201],
    },
    ClassEntry {
        raw: 11,
        icon: "Ability_Druid_Maul",
        color: [255, 125, 10],
    },
];

pub const REGIONS: [RegionEntry; 12] = [
    RegionEntry {
        raw: 0,
        art: "Interface\\Glues\\LoadingScreens\\loadscreeneasternkingdom.blp",
    },
    RegionEntry {
        raw: 1,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenshadowfangkeep.blp",
    },
    RegionEntry {
        raw: 2,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenwarsonggulch.blp",
    },
    RegionEntry {
        raw: 3,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenkalimdor.blp",
    },
    RegionEntry {
        raw: 4,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenarathibasin.blp",
    },
    RegionEntry {
        raw: 5,
        art: "Interface\\Glues\\LoadingScreens\\loadscreendiremaul.blp",
    },
    RegionEntry {
        raw: 6,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenzulgurub.blp",
    },
    RegionEntry {
        raw: 7,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenmonastery.blp",
    },
    RegionEntry {
        raw: 8,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenpvpbattleground.blp",
    },
    RegionEntry {
        raw: 9,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenblackrockspire.blp",
    },
    RegionEntry {
        raw: 10,
        art: "Interface\\Glues\\LoadingScreens\\loadscreenahnqiraj40man.blp",
    },
    RegionEntry {
        raw: 11,
        art: "Interface\\Glues\\LoadingScreens\\loadscreennaxxramas.blp",
    },
];

/// Source Duskwood loading art, reused as the menu's backdrop. This is a Myth
/// composition choice, not a claim that the original used this full-screen image.
pub const BACKGROUND: &str = REGIONS[1].art;

#[derive(Default)]
pub struct MenuArt {
    textures: BTreeMap<String, egui::TextureHandle>,
}
impl MenuArt {
    #[cfg(test)]
    pub(super) fn test_background(ctx: &egui::Context) -> Self {
        let mut textures = BTreeMap::new();
        textures.insert(
            BACKGROUND.into(),
            ctx.load_texture(
                "menu-background-fixture",
                egui::ColorImage::filled([4, 2], egui::Color32::WHITE),
                egui::TextureOptions::LINEAR,
            ),
        );
        Self { textures }
    }

    pub fn new(ctx: &egui::Context, data: &Path) -> Result<Self, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        let mut out = Self::default();
        for entry in CLASSES {
            out.load(
                ctx,
                &chain,
                entry.icon,
                &format!(r"Interface\Icons\{}.blp", entry.icon),
            )?;
        }
        for race in survivors_core::RaceId::ALL {
            let icon = race.racial().icon;
            out.load(ctx, &chain, icon, &format!(r"Interface\Icons\{icon}.blp"))?;
        }
        for entry in REGIONS {
            out.load(ctx, &chain, entry.art, entry.art)?;
        }
        Ok(out)
    }
    fn load(
        &mut self,
        ctx: &egui::Context,
        chain: &Chain,
        key: &str,
        path: &str,
    ) -> Result<(), Box<dyn Error>> {
        if self.textures.contains_key(key) {
            return Ok(());
        }
        let decoded = benilla_blp::decode(&chain.read(path)?)?;
        let mip = decoded.mips.first().ok_or("empty menu texture mip chain")?;
        let texture = ctx.load_texture(
            format!("menu:{key}"),
            egui::ColorImage::from_rgba_unmultiplied(
                [mip.width as usize, mip.height as usize],
                &mip.rgba,
            ),
            egui::TextureOptions::LINEAR,
        );
        self.textures.insert(key.to_owned(), texture);
        Ok(())
    }
    pub fn image(&self, name: &str) -> Option<egui::TextureId> {
        self.textures.get(name).map(egui::TextureHandle::id)
    }
    pub fn size(&self, name: &str) -> egui::Vec2 {
        self.textures
            .get(name)
            .map_or(egui::Vec2::splat(1.), egui::TextureHandle::size_vec2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires independent MPQ bundle; CPU texture decode only, no GPU/player saves"]
    fn installed_menu_has_decoded_art_for_every_selected_race() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set independent bundle path");
        let context = egui::Context::default();
        let art = MenuArt::new(&context, Path::new(&data)).unwrap();
        for race in survivors_core::RaceId::ALL {
            // menu_hero resolves the icon through MenuArt, not ArmoryUi's
            // separate texture map. Exercise that actual lookup with MPQ art.
            let icon = race.racial().icon;
            assert!(art.image(icon).is_some(), "missing menu art for {race:?}");
            let size = art.size(icon);
            assert!(size.x > 1. && size.y > 1., "undecoded icon for {race:?}");
        }
    }

    #[test]
    fn catalog_matches_original_records_and_only_core_content_is_available() {
        let source: serde_json::Value =
            serde_json::from_str(include_str!("original-menu-catalog.json")).unwrap();
        for (entry, original) in CLASSES.iter().zip(source["classes"].as_array().unwrap()) {
            assert_eq!(entry.raw, original["raw"].as_u64().unwrap() as u8);
            assert_eq!(entry.name_in(Locale::ZhCn), original["name"]);
            assert_eq!(entry.icon, original["icon"]);
            assert_eq!(entry.blurb_in(Locale::ZhCn), original["blurb"]);
            assert_eq!(
                format!(
                    "#{:02X}{:02X}{:02X}",
                    entry.color[0], entry.color[1], entry.color[2]
                ),
                original["color"]
            );
        }
        for (entry, original) in REGIONS.iter().zip(source["regions"].as_array().unwrap()) {
            assert_eq!(entry.raw, original["raw"].as_u64().unwrap() as u8);
            assert_eq!(entry.key(), original["key"]);
            assert_eq!(entry.name_in(Locale::ZhCn), original["name"]);
            assert_eq!(entry.art, original["art"]);
        }
        let classes: Vec<_> = CLASSES
            .iter()
            .filter_map(|e| survivors_core::ClassId::from_raw(e.raw))
            .collect();
        let regions: Vec<_> = REGIONS
            .iter()
            .filter_map(|e| survivors_core::RegionId::from_raw(e.raw))
            .collect();
        assert_eq!(classes.len(), survivors_core::ClassId::ALL.len());
        assert_eq!(regions.len(), survivors_core::RegionId::ALL.len());
        for id in survivors_core::ClassId::ALL {
            assert!(classes.contains(&id));
        }
        for id in survivors_core::RegionId::ALL {
            assert!(regions.contains(&id));
        }
    }
    #[test]
    fn menu_identity_resolves_both_languages_without_a_second_text_catalog() {
        for entry in CLASSES {
            assert_eq!(entry.key(), ClassId::from_raw(entry.raw).unwrap().key());
            for locale in Locale::ALL {
                assert_eq!(
                    entry.name_in(locale),
                    i18n::content_name_in(locale, ContentKind::Class, entry.key())
                );
                assert!(!entry.name_in(locale).starts_with('['));
                assert!(!entry.blurb_in(locale).starts_with('['));
            }
            assert_ne!(entry.name_in(Locale::ZhCn), entry.name_in(Locale::EnUs));
            assert_ne!(entry.blurb_in(Locale::ZhCn), entry.blurb_in(Locale::EnUs));
        }
        for entry in REGIONS {
            assert_eq!(entry.key(), RegionId::from_raw(entry.raw).unwrap().key());
            assert_ne!(entry.name_in(Locale::ZhCn), entry.name_in(Locale::EnUs));
        }
    }
}
