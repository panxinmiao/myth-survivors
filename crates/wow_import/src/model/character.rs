//! Offline character dressing using the pinned, render-independent benilla tables.
//! The playable slice uses one Human female Mage; this is an explicit fixture,
//! not an inferred reconstruction of the original player's private save.

use std::collections::{BTreeSet, HashMap};

use anyhow::{Context, Result};
use benilla_formats::{
    forearm_dressed, load_item_display_catalog, read_texture_mip_chain, BlpMipChain, Chain,
    CharCreateCatalog, CharSections, CharSkinSlot, CharacterGeosets, EquipGeosets, NpcAppearance,
    RenderSubmesh,
};
use serde_json::{json, Value};

#[path = "wardrobe.rs"]
mod wardrobe;
pub(super) use wardrobe::dress_loadout;

pub(super) const RACE: u8 = 1;
pub(super) const SEX: u8 = 1;
pub(super) const CLASS: u8 = 8;
const BODY: &str = "composite://human-female-mage/body";

pub(super) struct Dressed {
    pub textures: HashMap<String, BlpMipChain>,
    pub provenance: Value,
}

/// NPC bodies use their own CreatureDisplayInfoExtra atlas and geosets, never
/// the player's starter outfit. This mirrors benilla entities/attach/char_skin.
pub(super) fn dress_npc(
    chain: &mut Chain,
    npc: &NpcAppearance,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    let sections = CharSections::load(chain)?;
    let geosets = CharacterGeosets::load(chain)?;
    let displays = load_item_display_catalog(chain)?;
    let mut worn = [None; 8];
    for (target, source) in (2..10).enumerate() {
        let id = npc.equipment[source];
        if id != 0 {
            worn[target] = Some(
                displays
                    .get(id)
                    .with_context(|| format!("NPC item display {id} missing"))?,
            );
        }
    }
    let body = "composite://npc/body";
    let mut sources = BTreeSet::new();
    let atlas = if let Some(name) = &npc.bake_name {
        let path = format!("Textures\\BakedNpcTextures\\{name}");
        let atlas = read_texture_mip_chain(chain, &path)?;
        sources.insert(path);
        atlas
    } else {
        let plan = sections
            .composite_plan(
                npc.race,
                npc.sex,
                npc.skin,
                npc.face,
                npc.facial_hair,
                npc.hair_style,
                npc.hair_color,
                worn,
                None,
                false,
            )
            .context("NPC has neither baked atlas nor valid composite plan")?;
        plan.run(|path| {
            sources.insert(path.to_owned());
            read_texture_mip_chain(chain, path)
        })?
    };
    let visible = geosets.visible_geosets(
        npc.race,
        npc.sex,
        npc.hair_style,
        npc.facial_hair,
        &EquipGeosets {
            bodyslots: worn.map(|item| item.map(|item| item.geoset_groups)),
            forearm_dressed: forearm_dressed(&worn),
            ..Default::default()
        },
    );
    meshes.retain(|mesh| {
        visible.contains(&mesh.geoset_id) && mesh.char_slot != Some(CharSkinSlot::Object)
    });
    for mesh in meshes.iter_mut() {
        mesh.texture = match mesh.char_slot {
            Some(CharSkinSlot::Body) => Some(body.into()),
            Some(CharSkinSlot::Hair) => Some(
                sections
                    .hair_mesh_texture(npc.race, npc.sex, npc.hair_style, npc.hair_color)
                    .context("NPC hair texture missing")?
                    .into(),
            ),
            Some(CharSkinSlot::SkinExtra) => Some(
                sections
                    .skin_extra_texture(npc.race, npc.sex, npc.skin)
                    .context("NPC extra skin texture missing")?
                    .into(),
            ),
            Some(CharSkinSlot::Object) => unreachable!("NPC cloak was filtered"),
            None => mesh.texture.clone(),
        };
        mesh.char_slot = None;
    }
    Ok(Dressed {
        textures: HashMap::from([(body.into(), atlas)]),
        provenance: json!({
            "source":"CreatureDisplayInfoExtra + baked NPC atlas + CharSections + ItemDisplayInfo geosets",
            "race":npc.race,"sex":npc.sex,"skin":npc.skin,"face":npc.face,
            "hair_style":npc.hair_style,"hair_color":npc.hair_color,"facial_hair":npc.facial_hair,
            "bake_name":npc.bake_name,"equipment":npc.equipment,"body_texture_sources":sources,
            "visible_geosets":meshes.iter().map(|m|m.geoset_id).collect::<BTreeSet<_>>(),
            "limits":["Separate weapon, shoulder and helmet attachment geometry is not yet exported."]
        }),
    })
}

pub(super) fn dress(
    chain: &mut Chain,
    create: &CharCreateCatalog,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    let sections = CharSections::load(chain)?;
    let geosets = CharacterGeosets::load(chain)?;
    let displays = load_item_display_catalog(chain)?;
    // A repeatable neutral appearance. Hair colour 0 is the source's dark hair.
    let (skin, face, hair_style, hair_color, facial_hair) = (0, 0, 0, 0, 0);
    let mut worn = [None; 8];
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
            // Weapon/shoulder/helm attachment geometry is a separate system.
            _ => continue,
        };
        worn[slot] = Some(displays.get(item.display_id).with_context(|| {
            format!(
                "CharStartOutfit item display {} is missing",
                item.display_id
            )
        })?);
        equipment.push(
            json!({"body_slot":slot,"display_id":item.display_id,"inventory_type":item.inv_type}),
        );
    }
    let plan = sections
        .composite_plan(
            RACE,
            SEX,
            skin,
            face,
            facial_hair,
            hair_style,
            hair_color,
            worn,
            None,
            false,
        )
        .context("Human female base skin is missing from CharSections")?;
    let mut source_textures = BTreeSet::new();
    let atlas = plan.run(|path| {
        let texture = read_texture_mip_chain(chain, path)?;
        source_textures.insert(path.to_owned());
        Ok(texture)
    })?;
    let visible = geosets.visible_geosets(
        RACE,
        SEX,
        hair_style,
        facial_hair,
        &EquipGeosets {
            bodyslots: worn.map(|item| item.map(|item| item.geoset_groups)),
            forearm_dressed: forearm_dressed(&worn),
            ..Default::default()
        },
    );
    meshes.retain(|mesh| {
        visible.contains(&mesh.geoset_id) && mesh.char_slot != Some(CharSkinSlot::Object)
    });
    for mesh in meshes.iter_mut() {
        mesh.texture = match mesh.char_slot {
            Some(CharSkinSlot::Body) => Some(BODY.into()),
            Some(CharSkinSlot::Hair) => Some(
                sections
                    .hair_mesh_texture(RACE, SEX, hair_style, hair_color)
                    .context("Human female hair texture is missing")?
                    .into(),
            ),
            Some(CharSkinSlot::SkinExtra) => Some(
                sections
                    .skin_extra_texture(RACE, SEX, skin)
                    .context("visible extra-skin batch has no source texture")?
                    .into(),
            ),
            Some(CharSkinSlot::Object) => unreachable!("unequipped cloak was filtered"),
            None => mesh.texture.clone(),
        };
        mesh.char_slot = None;
    }
    Ok(Dressed {
        textures: HashMap::from([(BODY.into(), atlas)]),
        provenance: json!({
            "source":"ChrRaces + CharStartOutfit + ItemDisplayInfo + CharSections + CharHairGeosets",
            "race":RACE,"class":CLASS,"sex":SEX,"skin":skin,"face":face,
            "hair_style":hair_style,"hair_color":hair_color,"facial_hair":facial_hair,
            "equipment":equipment,"body_texture_sources":source_textures,
            "visible_geosets":meshes.iter().map(|m|m.geoset_id).collect::<BTreeSet<_>>(),
            "limits":["One fixed source-defined starter appearance; not the user's saved character.",
                "Weapon, shoulder and helmet attachments are not yet exported."]
        }),
    })
}
