//! Cold standalone closure for the Game's finite creature/weapon combat vocabulary.
//! Joins use the same Menilla catalogs as runtime; no DBC columns are decoded here.
use anyhow::Result;
use benilla_formats as bf;
use menilla_world::{
    runtime::source_footfall::Display,
    sound::{
        combat::{CombatCatalog, CreatureSounds, WeaponFacts},
        footsteps::kits_for_displays,
    },
};
use std::collections::{BTreeMap, BTreeSet};
use survivors_client::assets::content::{REGION_ACTOR_DISPLAYS, class_outfit, class_weapon};

pub const TABLES: &[&str] = &[
    r"DBFilesClient\CreatureDisplayInfo.dbc",
    r"DBFilesClient\CreatureModelData.dbc",
    r"DBFilesClient\CreatureSoundData.dbc",
    r"DBFilesClient\SoundEntries.dbc",
    r"DBFilesClient\WeaponSwingSounds2.dbc",
    r"DBFilesClient\WeaponImpactSounds.dbc",
    r"DBFilesClient\Material.dbc",
    r"DBFilesClient\ItemSubClass.dbc",
    r"DBFilesClient\GroundEffectTexture.dbc",
    r"DBFilesClient\TerrainType.dbc",
    r"DBFilesClient\FootstepTerrainLookup.dbc",
];

#[derive(Default)]
pub struct CombatAudioClosure {
    pub kits: BTreeMap<u32, BTreeSet<String>>,
    pub files: BTreeMap<String, BTreeSet<String>>,
    pub missing_kit_rows: Vec<u32>,
}

/// Audited 2026-10-31: SoundEntries kit 8550 names this exact variation, but
/// neither the original reference nor named stock sound.MPQ/patch.MPQ has it.
/// This is a source member omission, distinct from a missing SoundEntries row.
/// Match both the path and its parsed kit owner; no other file is downgraded.
pub fn known_source_omission(path: &str, owners: &BTreeSet<String>) -> Option<&'static str> {
    (path.replace('/', "\\").eq_ignore_ascii_case(
        r"sound\creature\qurajiprophet\quirajprophetattacka.wav",
    ) && owners.contains("combat-soundkit:8550"))
    .then_some("SoundEntries kit 8550 exact variation is absent from the reference and named stock sound.MPQ/patch.MPQ; no alternate sound is substituted")
}

pub fn collect(chain: &mut bf::Chain) -> Result<CombatAudioClosure> {
    let sounds = bf::load_sound_kit_catalog(chain)?;
    collect_with_sound_kits(chain, &sounds)
}

pub fn collect_with_sound_kits(
    chain: &mut bf::Chain,
    sounds: &bf::SoundKitCatalog,
) -> Result<CombatAudioClosure> {
    let voices = bf::load_creature_voice_catalog(chain)?;
    let create = bf::CharCreateCatalog::load(chain)?;
    let combat = CombatCatalog::load(chain)?;
    let creatures = bf::load_creature_catalog(chain)?;
    let footsteps = bf::load_footstep_catalog(chain)?;
    let materials = bf::load_material_catalog(chain)?;
    let mut out = CombatAudioClosure::default();
    let mut displays = BTreeMap::<u32, BTreeSet<String>>::new();
    for &(role, _, display, _) in REGION_ACTOR_DISPLAYS {
        displays.entry(display).or_default().insert(role.to_owned());
    }
    // The same eight races/two sexes supported by the Game appearance contract.
    for race in 1..=8 {
        for sex in 0..=1 {
            if let Some(display) = create.body_display(race, sex) {
                displays
                    .entry(display)
                    .or_default()
                    .insert(format!("player:{race}:{sex}"));
            }
        }
    }
    for display in [2281, 892] {
        displays
            .entry(display)
            .or_default()
            .insert(format!("form:{display}"));
    }
    for (display, owners) in displays {
        for kit in kits_for_displays(
            &footsteps,
            &materials,
            [Display::read(display, &creatures, &voices)],
        ) {
            for owner in &owners {
                out.kits
                    .entry(kit)
                    .or_default()
                    .insert(format!("footfall:{display}:{owner}"));
            }
        }
        if let Some(voice) = voices.for_display(display) {
            for kit in CreatureSounds::from_voice(voice).kit_ids() {
                for owner in &owners {
                    out.kits
                        .entry(kit)
                        .or_default()
                        .insert(format!("creature:{display}:{owner}"));
                }
            }
        }
    }
    // Public Game loadout lookup supplies the actual class/subclass/material;
    // unsupported raw class slots resolve to the existing unarmed route.
    for class in (0..=11).filter(|&class| class == 0 || class_outfit(class).is_some()) {
        for quality in 0..6 {
            let hand = class_weapon(class, 0, quality).map(|weapon| WeaponFacts {
                class: weapon.item_class,
                subclass: weapon.subclass,
                material: weapon.material,
                disarmed: false,
            });
            let route = combat.weapon(hand);
            for kit in route
                .swing
                .into_iter()
                .chain(route.impact.into_iter().flatten())
                .chain([route.miss])
                .filter(|&id| id != 0)
            {
                out.kits
                    .entry(kit)
                    .or_default()
                    .insert(format!("weapon:{class}:{quality}"));
            }
        }
    }
    for &id in out.kits.keys() {
        match sounds.get(id) {
            Some(kit) => {
                for (file, _) in &kit.files {
                    out.files
                        .entry(file.replace('/', "\\").to_ascii_lowercase())
                        .or_default()
                        .insert(format!("combat-soundkit:{id}"));
                }
            }
            None => out.missing_kit_rows.push(id),
        }
    }
    for &table in TABLES {
        out.files
            .entry(table.to_ascii_lowercase())
            .or_default()
            .insert("combat-soundkit:tables".into());
    }
    Ok(out)
}
