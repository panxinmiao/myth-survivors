//! Game-owned neutral Human female Mage fixture and DBC starter-outfit selection.
//! Source body composition, geosets and texture resolution come directly from Menilla.
use anyhow::{Context, Result};
use benilla_formats::{Chain, CharCreateCatalog, NpcAppearance, RenderSubmesh};
use serde_json::json;

#[path = "wardrobe.rs"]
mod wardrobe;
pub(super) use wardrobe::dress_loadout;

pub(super) const RACE: u8 = 1;
pub(super) const SEX: u8 = 1;
pub(super) const CLASS: u8 = 8;
const BODY: &str = "composite://human-female-mage/body";

pub(super) use menilla_assets::appearance::npc::dress_npc;
pub(super) use menilla_assets::appearance::Dressed;

pub(super) fn dress(
    chain: &mut Chain,
    create: &CharCreateCatalog,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    let mut appearance = NpcAppearance {
        race: RACE,
        sex: SEX,
        skin: 0,
        face: 0,
        hair_style: 0,
        hair_color: 0,
        facial_hair: 0,
        equipment: [0; 10],
        bake_name: None,
    };
    let mut equipment = Vec::new();
    for item in create.start_outfit(RACE, CLASS, SEX) {
        let slot = match item.inv_type {
            4 => 0,
            5 | 20 => 1,
            6 => 2,
            7 => 3,
            8 => 4,
            9 => 5,
            10 => 6,
            19 => 7,
            // This fixture selects body layers only; no attachment geometry.
            _ => continue,
        };
        // NpcAppearance stores head/shoulder before the same eight body slots.
        appearance.equipment[slot + 2] = item.display_id;
        equipment.push(
            json!({"body_slot":slot,"display_id":item.display_id,"inventory_type":item.inv_type}),
        );
    }
    let mut dressed = dress_npc(chain, &appearance, meshes)?;
    // Retain this fixture's published texture identity while sharing the source assembler.
    let atlas = dressed
        .textures
        .remove("composite://npc/body")
        .context("source body assembler omitted its composite texture")?;
    dressed.textures.insert(BODY.into(), atlas);
    for mesh in meshes {
        if mesh.texture.as_deref() == Some("composite://npc/body") {
            mesh.texture = Some(BODY.into());
        }
    }
    let source_textures = dressed.provenance["body_texture_sources"].take();
    let visible_geosets = dressed.provenance["visible_geosets"].take();
    dressed.provenance = json!({
        "source":"ChrRaces + CharStartOutfit + ItemDisplayInfo + CharSections + CharHairGeosets",
        "race":RACE,"class":CLASS,"sex":SEX,"skin":appearance.skin,"face":appearance.face,
        "hair_style":appearance.hair_style,"hair_color":appearance.hair_color,"facial_hair":appearance.facial_hair,
        "equipment":equipment,"body_texture_sources":source_textures,
        "visible_geosets":visible_geosets,
        "limits":["One fixed source-defined starter appearance; not the user's saved character.",
            "Weapon, shoulder and helmet attachments are not yet exported."]
    });
    Ok(dressed)
}
