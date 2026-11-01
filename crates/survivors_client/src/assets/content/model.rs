//! Survivors actor selection and source appearance policy over Menilla CPU preparation.
use anyhow::{ensure, Context, Result};
use benilla_formats::{load_creature_catalog, load_m2_mesh_skinned, Chain, RenderSubmesh};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};
#[path = "model/character.rs"]
mod character;
#[path = "model/class_outfits.rs"]
pub mod class_outfits;
#[path = "model/native.rs"]
mod native;
#[path = "model/supplemental.rs"]
mod supplemental;
use crate::assets::content::region_actors::REGION_ACTOR_DISPLAYS;
use menilla_assets::DecodedModel;
pub use supplemental::{SupplementalSource, SUPPLEMENTAL_ASSET_PATHS};

// Recovered from the original executable's 104-byte boss records at file
// offset 0x6cb4a00 (SHA0258b8a4...). These are display IDs, not boss IDs690..694.
pub const BOSS_DISPLAYS: [(&str, u32, u32, f32); 5] = [
    ("hogger", 690, 384, 3.5),
    ("mother_fang", 691, 7536, 0.83),
    ("rhahk_zor", 692, 14403, 2.98),
    ("mr_smite", 693, 2026, 4.46),
    ("edwin_van_cleef", 694, 2029, 8.24),
];
pub const ENEMY_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("enemy_600", 600, 26, 0.9),
    ("enemy_601", 601, 165, 0.7),
    ("enemy_602", 602, 31, 1.0),
    ("enemy_603", 603, 163, 1.0),
    ("enemy_604", 604, 2323, 1.0),
    ("enemy_605", 605, 175, 1.1),
    ("enemy_606", 606, 644, 1.3),
    ("enemy_607", 607, 2315, 1.0),
    ("enemy_608", 608, 2324, 1.25),
    ("enemy_609", 609, 163, 2.03),
    ("enemy_610", 610, 246, 1.62),
    ("enemy_611", 611, 377, 2.97),
];
// Literal Duskwood roster from pinned SHA0258 zone row0x6cbf9f8.
// Actors remain independently selectable; menu loading need not decode both maps.
pub const DUSKWOOD_BOSS_DISPLAYS: [(&str, u32, u32, f32); 5] = [
    ("naraxis", 790, 1091, 2.8),
    ("mor_ladim", 791, 200, 5.0),
    ("stitches", 792, 1061, 2.83),
    ("lupos", 793, 1236, 6.2),
    ("morbent_fel", 794, 16309, 2.86),
];
pub const DUSKWOOD_ENEMY_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("enemy_700", 700, 158, 1.0),
    ("enemy_701", 701, 137, 1.0),
    ("enemy_702", 702, 1091, 0.6),
    ("enemy_703", 703, 203, 1.0),
    ("enemy_704", 704, 1201, 1.1),
    ("enemy_705", 705, 202, 1.0),
    ("enemy_706", 706, 388, 0.35),
    ("enemy_707", 707, 146, 1.0),
    ("enemy_708", 708, 414, 1.5),
    ("enemy_709", 709, 523, 1.2),
    ("enemy_710", 710, 366, 1.7),
    ("enemy_711", 711, 15961, 0.6),
];
pub const AUX_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("sheep", 0, 856, 1.0),
    ("enemy_9600", 9600, 10056, 0.7),
    ("enemy_9601", 9601, 4589, 1.4),
    ("enemy_9602", 9602, 1529, 1.6),
    ("enemy_9603", 9603, 2030, 1.6),
    ("enemy_9604", 9604, 4588, 1.4),
    ("enemy_9605", 9605, 9832, 0.2),
    ("enemy_9606", 9606, 16135, 1.0),
    ("enemy_9608", 9608, 16111, 1.2),
    // Source summon table VA146cc35e8, rows7/9 (SHA0258): Web Cocoon / Restless Spirit.
    ("enemy_9607", 9607, 16213, 1.0),
    ("enemy_9609", 9609, 1825, 1.2),
    ("water_elemental", 0, 110, 0.55),
];

fn decode_selected_models_inner(
    chain: &mut Chain,
    only: Option<&[&str]>,
    wardrobe: Option<(menilla_assets::CharacterAppearanceRequest, u8)>,
    supplemental: Option<&SupplementalSource>,
    creatures: Option<&benilla_formats::CreatureCatalog>,
) -> Result<BTreeMap<String, DecodedModel>> {
    let automatic;
    let supplemental = if let Some(snapshot) = supplemental {
        snapshot
    } else {
        automatic = if only.is_none_or(|roles| {
            roles
                .iter()
                .any(|r| matches!(*r, "enemy_9600" | "enemy_9605" | "enemy_9607"))
        }) {
            SupplementalSource::from_environment(chain)?
        } else {
            SupplementalSource::default()
        };
        &automatic
    };
    let loaded_catalog;
    let catalog = if let Some(catalog) = creatures {
        catalog
    } else {
        loaded_catalog = load_creature_catalog(chain)?;
        &loaded_catalog
    };
    let create = benilla_formats::CharCreateCatalog::load(chain)?;
    if let Some((request, _)) = wardrobe {
        request.validate(&create)?;
    }
    let (race, sex) = wardrobe.map_or((character::RACE, character::SEX), |(request, _)| {
        (request.race_id, request.sex)
    });
    let mage_display = create
        .body_display(race, sex)
        .context("Character ChrRaces display is missing")?;
    let mut result = BTreeMap::new();
    let mut actors = vec![
        (
            "mage",
            mage_display,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                // Pinned benilla creature_anim/select.rs: two-handed swords,
                // axes and maces use Attack2H 18; loose-grip staves use 19.
                (
                    "melee",
                    wardrobe.map_or(18, |(request, class)| {
                        crate::assets::content::class_attack_animation(
                            class,
                            request.display_ids[8],
                        )
                    }),
                ),
                ("cast", 52),
                ("jump_start", 37),
                ("jump", 38),
                ("jump_end", 39),
                ("jump_land_run", 187),
                ("fall", 40),
                ("death", 1),
            ],
        ),
        (
            "monster",
            165,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                ("death", 1),
            ],
        ),
    ];
    for (name, _, display, _) in REGION_ACTOR_DISPLAYS.iter().copied().chain(AUX_DISPLAYS) {
        actors.push((
            name,
            display,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                ("death", 1),
            ],
        ));
    }
    if let Some(names) = only {
        for &name in names {
            if let Some(display) = name
                .strip_prefix("display_")
                .and_then(|s| s.parse::<u32>().ok())
            {
                let mut clips = vec![
                    ("idle", 0),
                    ("walk", 4),
                    ("run", 5),
                    ("attack", 16),
                    ("death", 1),
                ];
                if matches!(display, 2281 | 892) {
                    clips.extend([
                        ("walk_backwards", 13),
                        ("jump_start", 37),
                        ("jump", 38),
                        ("jump_end", 39),
                        ("jump_land_run", 187),
                        ("fall", 40),
                    ]);
                }
                actors.push((name, display, clips));
            }
        }
    }
    for (name, display, mut required) in actors {
        if only.is_some_and(|names| !names.contains(&name)) {
            continue;
        }
        if name == "mage" {
            // Pinned creature_anim/select.rs: backward dominates; sideways uses
            // the ordinary Walk/Run gait, and only stationary turns use Shuffle.
            required.extend([
                ("walk_backwards", 13),
                ("shuffle_left", 11),
                ("shuffle_right", 12),
                ("sprint", 143),
            ]);
        }
        let creature = catalog
            .model(display)
            .context("required creature display missing")?;
        let source = model_path(&creature.model_path);
        let recovered = if matches!(name, "enemy_9600" | "enemy_9605" | "enemy_9607") {
            supplemental::recover(chain, &source, &creature.textures, supplemental)?
        } else {
            None
        };
        if matches!(name, "enemy_9600" | "enemy_9607")
            && !chain.contains(&source)
            && !chain.contains(&creature.model_path)
            && recovered.is_none()
        {
            let (_, entry, _, scale) = AUX_DISPLAYS
                .iter()
                .find(|(role, _, _, _)| *role == name)
                .unwrap();
            let mut proxy = native::missing_egg(&source, name, *entry, display, *scale)?;
            menilla_assets::set_unit_display_metadata(&mut proxy, &catalog, display);
            result.insert(name.into(), proxy);
            eprintln!(
                "Source resource absent: {source}; explicit egg/cocoon proxy constructed (display{display})"
            );
            continue;
        }
        let bytes = if let Some(recovered) = &recovered {
            recovered.bytes.clone()
        } else {
            chain.read(&source)?
        };
        let prepared = menilla_assets::model_prepare::M2Source::read(&bytes)?;
        let mut selected = required
            .iter()
            .map(|&(name, id)| prepared.alias(name, id))
            .collect::<Result<Vec<_>>>()?;
        for alias in &selected {
            ensure!(
                alias.direction_flags == 0,
                "{source}: {} has unsupported playback direction {}",
                alias.name,
                alias.direction_flags
            );
        }
        let mut meshes = if let Some(recovered) = &recovered {
            recovered.meshes.clone()
        } else {
            load_m2_mesh_skinned(chain, &source, &creature.textures)?
        };
        let dressed = if name == "mage" {
            Some(if let Some((request, class_id)) = wardrobe {
                character::dress_loadout(chain, &bytes, request, class_id, &mut meshes)?
            } else {
                character::dress(chain, &create, &mut meshes)?
            })
        } else if let Some(appearance) = &creature.npc_appearance {
            Some(character::dress_npc(chain, appearance, &mut meshes)?)
        } else {
            None
        };
        if let Some(id) = dressed
            .as_ref()
            .and_then(|d| d.provenance["ranged_weapon_visual"]["cast_animation"].as_u64())
        {
            let id = u16::try_from(id).context("Ranged cast animation outside u16")?;
            let alias = prepared.alias("ranged", id)?;
            ensure!(
                alias.direction_flags == 0,
                "{source}: ranged release has unsupported direction {}",
                alias.direction_flags
            );
            selected.push(alias);
        }
        ensure!(
            meshes.iter().all(|m| m.char_slot.is_none()),
            "{source}: unresolved character appearance"
        );
        let mut textures = dressed
            .as_ref()
            .map(|d| &d.textures)
            .cloned()
            .unwrap_or_default();
        // Phase display ids come from the same Core content that emits their
        // runtime snapshot. Prepare once on this loading thread/Worker.
        let virtual_items = REGION_ACTOR_DISPLAYS
            .iter()
            .find(|(role, _, _, _)| *role == name)
            .and_then(|(_, id, _, _)| {
                survivors_core::BossId::ALL
                    .into_iter()
                    .find(|boss| boss.original_id() == *id)
            })
            .map(|boss| boss.equipment_displays())
            .unwrap_or_default();
        let virtual_items = menilla_assets::appearance::virtual_items::append(
            chain,
            &bytes,
            &virtual_items
                .iter()
                .map(|phase| {
                    phase.map(menilla_assets::appearance::virtual_items::VirtualItem::display)
                })
                .collect::<Vec<_>>(),
            &mut meshes,
        )?;
        if let Some(recovered) = &recovered {
            textures.extend(recovered.textures.clone());
        }
        let mut model = prepared
            .decode(chain, &source, &bytes, &meshes, &textures, &selected)
            .with_context(|| format!("actor {name} source {source}"))?;
        let mut info = model.metadata.clone();
        if let Some(dressed) = dressed {
            info["appearance"] = dressed.provenance;
        }
        if !virtual_items.is_empty() {
            if !info["appearance"].is_object() {
                info["appearance"] = json!({});
            }
            if !info["appearance"]["attachments"].is_array() {
                info["appearance"]["attachments"] = json!([]);
            }
            info["appearance"]["attachments"]
                .as_array_mut()
                .expect("appearance attachments")
                .extend(virtual_items);
            info["appearance"]["virtual_item_facts"] = json!("Core phase display ids only; class/subclass/material/sheath absent, source defaults retained");
        }
        info["source_m2"] = json!(source);
        info["source_archive"] = json!(chain
            .find_file_archive(&source)
            .map(|p| p.display().to_string()));
        if let Some(recovered) = &recovered {
            info["source_missing"] = json!(false);
            info["source_archive"] = recovered.provenance["source_archive"].clone();
            info["supplemental_recovery"] = recovered.provenance.clone();
            // These overrides carry decoded source bytes, not composited art.
            if let Some(textures) = info["textures"].as_array_mut() {
                for texture in textures {
                    if let Some(dep) = recovered.provenance["dependencies"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|d| d["path"] == texture["source_blp"])
                    {
                        texture["source_archive"] = dep["archive"].clone();
                        texture["source_bytes"] = dep["bytes"].clone();
                        texture["composited"] = json!(false);
                    }
                }
            }
        }
        info["display_id"] = json!(display);
        info["display_scale"] = json!(creature.scale);
        info["skin_variations"] = json!(creature.textures);
        info["source_bytes"] = json!(bytes.len());
        info["identity"] = json!(name);
        if let Some((_, boss_id, _, scale)) = REGION_ACTOR_DISPLAYS
            .iter()
            .filter(|(key, _, _, _)| !key.starts_with("enemy_"))
            .find(|(key, _, _, _)| *key == name)
        {
            info["original_boss_id"] = json!(boss_id);
            info["world_scale"] = json!(scale);
            info["identity_source"] =
                json!("Original SHA0258 all12 zone boss tables, stride104, ID+64, display+68");
        }
        if let Some((_, id, _, scale)) = REGION_ACTOR_DISPLAYS
            .iter()
            .filter(|(key, _, _, _)| key.starts_with("enemy_"))
            .find(|(key, _, _, _)| *key == name)
        {
            info["original_enemy_id"] = json!(id);
            info["world_scale"] = json!(scale);
            info["identity_source"] = json!(
                "Original SHA0258 all12 zone enemy tables, stride80; all-regions-source.json"
            );
        }
        if let Some((_, id, _, scale)) = AUX_DISPLAYS.iter().find(|(key, _, _, _)| *key == name) {
            info["world_scale"] = json!(scale);
            info["original_enemy_id"] = json!(id);
            info["identity_source"] = json!(if name == "sheep" {
                "Original polymorph aura: display856; presentation role preserves enemy archetype"
            } else if name == "water_elemental" {
                "Original mage water_elemental talent: display110, scale0.55"
            } else {
                "Original SHA0258 summon table VA146cc35e8; entry/display/scale retained verbatim"
            });
        }
        model.metadata = info;
        menilla_assets::set_unit_display_metadata(&mut model, &catalog, display);
        menilla_assets::appearance::preserve_equipment_palettes(chain, &mut model)?;
        result.insert(name.into(), model);
    }
    Ok(result)
}

pub fn decode_selected_models(
    chain: &mut Chain,
    only: Option<&[&str]>,
) -> Result<BTreeMap<String, DecodedModel>> {
    decode_selected_models_inner(chain, only, None, None, None)
}
pub fn decode_selected_models_with_supplemental(
    chain: &mut Chain,
    only: Option<&[&str]>,
    supplemental: &SupplementalSource,
) -> Result<BTreeMap<String, DecodedModel>> {
    decode_selected_models_inner(chain, only, None, Some(supplemental), None)
}
pub fn decode_selected_models_with_catalog(
    chain: &mut Chain,
    only: Option<&[&str]>,
    supplemental: &SupplementalSource,
    creatures: &benilla_formats::CreatureCatalog,
) -> Result<BTreeMap<String, DecodedModel>> {
    decode_selected_models_inner(chain, only, None, Some(supplemental), Some(creatures))
}
pub fn decode_character_appearance_with_catalog(
    chain: &mut Chain,
    class_id: u8,
    request: menilla_assets::CharacterAppearanceRequest,
    creatures: &benilla_formats::CreatureCatalog,
) -> Result<DecodedModel> {
    ensure!(
        matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
        "Unsupported character class {class_id}"
    );
    decode_selected_models_inner(
        chain,
        Some(&["mage"]),
        Some((request, class_id)),
        None,
        Some(creatures),
    )?
    .remove("mage")
    .context("decoded mage missing")
}
pub fn decode_mage_appearance(
    chain: &mut Chain,
    request: crate::assets::content::MageAppearanceRequest,
) -> Result<DecodedModel> {
    decode_character_appearance(chain, 8, request)
}
pub fn decode_character_appearance(
    chain: &mut Chain,
    class_id: u8,
    request: crate::assets::content::MageAppearanceRequest,
) -> Result<DecodedModel> {
    decode_character_appearance_with_identity(chain, class_id, request.canonical())
}
pub fn decode_character_appearance_with_identity(
    chain: &mut Chain,
    class_id: u8,
    request: menilla_assets::CharacterAppearanceRequest,
) -> Result<DecodedModel> {
    ensure!(
        matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
        "Unsupported character class {class_id}"
    );
    decode_selected_models_inner(
        chain,
        Some(&["mage"]),
        Some((request, class_id)),
        None,
        None,
    )?
    .remove("mage")
    .context("decoded mage missing")
}
pub fn decode_static_model(chain: &mut Chain, source: &str) -> Result<DecodedModel> {
    menilla_assets::model_prepare::decode_static_model(chain, &model_path(source))
}

/// Placed M2s share the viewer's live source rig and material preparation. WMO
/// group geometry remains static; collision continues to use its authored hull.
pub fn decode_placed_model(chain: &mut Chain, source: &str) -> Result<DecodedModel> {
    if !model_path(source).to_ascii_lowercase().ends_with(".m2") {
        return decode_static_model(chain, source);
    }
    let source_m2 = model_path(source);
    let mut model = menilla_assets::decode_model(chain, &source_m2, &[], true)?;
    // The canonical typed source_rig already owns skeleton and curves. Keep only
    // the small lookup directory in metadata, never a second JSON curve payload.
    if let Some(animation) = model
        .metadata
        .as_object_mut()
        .and_then(|metadata| metadata.remove("source_doodad_animation"))
    {
        model.metadata["source_doodad_playable_lookup"] = animation["playable_lookup"].clone();
    }
    model.metadata["source"] = json!(source);
    model.metadata["source_m2"] = json!(source_m2);
    model.metadata["placed_model_live"] = json!(true);
    Ok(model)
}
pub fn decode_pickup_models(chain: &mut Chain) -> Result<BTreeMap<String, DecodedModel>> {
    let catalog = benilla_formats::load_gameobject_catalog(chain)?;
    let source = catalog
        .model_path(259)
        .context("GameObjectDisplayInfo 259 missing")?
        .to_owned();
    ensure!(
        source.to_ascii_lowercase().contains("treasurechest01"),
        "Unexpected chest source {source}"
    );
    let mut model = decode_static_model(chain, &source)?;
    model.metadata["source_m2"] = json!(model_path(&source));
    model.metadata["gameobject_display_id"] = json!(259);
    model.metadata["gameobject_entry"] = json!(9005);
    model.metadata["world_scale"] = json!(1.0);
    model.metadata["identity_source"] =
        json!("AzerothSurvivors SHA0258b8a4 VA1459543a0 + source GameObjectDisplayInfo.dbc row259");
    Ok(BTreeMap::from([("cache".into(), model)]))
}

fn model_path(source: &str) -> String {
    let path = source.replace('/', "\\");
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mdx") || lower.ends_with(".mdl") {
        format!("{}.m2", &path[..path.len() - 4])
    } else {
        path
    }
}
