//! Survivors outfit policy over Menilla's source appearance assembler.
//! Cosmetic fallback and the verified hood repair remain game-owned.
use super::Dressed;
#[cfg(test)]
use super::{RACE, SEX};
use anyhow::{ensure, Context, Result};
use benilla_formats::{load_item_display_catalog, Chain, ItemDisplay, RenderSubmesh};
#[cfg(test)]
use benilla_formats::{
    load_m2_mesh_skinned, parse_m2_attachments, CharSections, CharSkinSlot, CharacterGeosets,
    EquipGeosets,
};
#[cfg(test)]
use glam::Vec3;
#[cfg(test)]
use menilla_assets::appearance::equipment::helmet_model;
use menilla_assets::appearance::virtual_items::VirtualItem;
use menilla_assets::appearance::{dress_loadout as dress_source_loadout, EquipmentPolicy};
use serde_json::json;
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use std::collections::BTreeSet;

pub(in crate::assets::content::model) fn dress_loadout(
    chain: &mut Chain,
    body_bytes: &[u8],
    request: menilla_assets::CharacterAppearanceRequest,
    class_id: u8,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    ensure!(
        matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
        "Unsupported character class {class_id}"
    );
    let (starter_armor, starter_weapons) = super::super::class_outfits::class_outfit(class_id)
        .context("Missing original class outfit")?;
    let mut effective_displays = request.display_ids;
    for (slot, source) in starter_armor.into_iter().enumerate() {
        if effective_displays[slot] == 0 {
            effective_displays[slot] = source;
        }
    }
    for (hand, weapon) in starter_weapons.iter().enumerate() {
        if effective_displays[8 + hand] == 0 {
            effective_displays[8 + hand] = weapon.display_id;
        }
    }
    let starter_body = [(2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 6)].into_iter()
        .filter(|&(slot, _)| request.display_ids[slot] == 0 && effective_displays[slot] != 0)
        .map(|(slot, body_slot)| json!({"body_slot":body_slot,"display_id":effective_displays[slot]})).collect();
    let displays = load_item_display_catalog(chain)?;
    let (helmet_visibility_override, helmet_visibility_repair) =
        if request.show_helmet && effective_displays[0] != 0 {
            let helm = displays
                .get(effective_displays[0])
                .context("Equipped head display is missing")?;
            resolved_helmet_vis(effective_displays[0], helm, displays.get(25996))
        } else {
            (None, None)
        };
    let held_items: [VirtualItem; 2] = std::array::from_fn(|hand| {
        let display = effective_displays[8 + hand];
        starter_weapons.get(hand).map_or_else(
            || VirtualItem::display(display),
            |weapon| VirtualItem {
                display,
                class: weapon.item_class.try_into().ok(),
                subclass: weapon.subclass.try_into().ok(),
                inventory_type: weapon.inventory_type.try_into().ok(),
                material: weapon.material.try_into().ok(),
                sheath: None,
            },
        )
    });
    // Keep the Survivors wardrobe mounting, including the visible stowed bow.
    let main_attachment = if request.weapon_sheathed {
        30
    } else if held_items[0].inventory_type == Some(15) {
        2
    } else {
        1
    };
    let off_attachment = if held_items[1].inventory_type == Some(14) {
        0
    } else {
        2
    };
    let policy = EquipmentPolicy {
        effective_display_ids: effective_displays,
        held_items,
        held_attachment_overrides: [Some(main_attachment), Some(off_attachment)],
        ranged_weapon_visual: class_id == 3,
        helmet_visibility_override,
        helmet_visibility_repair,
        chest_material: None,
        chest_material_source: "Outfit conversion does not supply authoritative chest material"
            .into(),
        starter_weapon_source:
            "SHA-bound source class_outfits.rs; missing owned slots use cosmetic tier-zero art"
                .into(),
        starter_body,
    };
    let dressed = dress_source_loadout(chain, body_bytes, request, class_id, meshes, &policy)?;
    Ok(Dressed {
        textures: dressed.textures,
        provenance: dressed.provenance,
    })
}

/// Display 8415 is an old brown cloth hood row whose authored visibility rows
/// are both zero. Display 25996 has the exact same model and texture, with the
/// hood's authored hair/ear masks. Use those masks only for this verified pair;
/// crowns and all other helmets continue to follow their own source data.
/// This is a Myth compatibility repair, not an alteration of the equipped item.
fn resolved_helmet_vis(
    display_id: u32,
    item: &ItemDisplay,
    same_art_hood: Option<&ItemDisplay>,
) -> (Option<[u32; 2]>, Option<u32>) {
    let authored = item.worn_helm_vis();
    if display_id == 8415
        && authored == Some([0, 0])
        && item.model[0].as_deref() == Some("helm_cloth_a_01.m2")
        && item.model_texture[0].as_deref() == Some("Helm_Cloth_A_01Brown")
    {
        if let Some(donor) = same_art_hood {
            if donor.model == item.model
                && donor.model_texture == item.model_texture
                && donor.worn_helm_vis() == Some([246, 307])
            {
                return (donor.worn_helm_vis(), Some(25996));
            }
        }
    }
    (authored, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helmet_geometry_identity_uses_all_pinned_race_and_sex_suffixes() {
        for (race, prefix) in (1..=8).zip(["Hu", "Or", "Dw", "Ni", "Sc", "Ta", "Gn", "Tr"]) {
            for (sex, letter) in [(0, 'M'), (1, 'F')] {
                assert_eq!(
                    helmet_model("helm_cloth_a_01.m2", race, sex).unwrap(),
                    format!("helm_cloth_a_01_{prefix}{letter}.m2")
                );
            }
        }
        assert!(helmet_model("helm_cloth_a_01.m2", 0, 1).is_err());
        assert!(helmet_model("helm_cloth_a_01.m2", 9, 1).is_err());
        assert!(helmet_model("helm_cloth_a_01.m2", 1, 2).is_err());
    }

    #[test]
    fn hood_visibility_repair_requires_verified_missing_mask_and_identical_art() {
        let hood = ItemDisplay {
            model: [Some("helm_cloth_a_01.m2".into()), None],
            model_texture: [Some("Helm_Cloth_A_01Brown".into()), None],
            ..Default::default()
        };
        let donor = ItemDisplay {
            helmet_vis: [246, 307],
            ..hood.clone()
        };
        assert_eq!(
            resolved_helmet_vis(8415, &hood, Some(&donor)),
            (Some([246, 307]), Some(25996))
        );
        assert_eq!(resolved_helmet_vis(8415, &hood, None), (Some([0, 0]), None));
        assert_eq!(
            resolved_helmet_vis(13230, &hood, Some(&donor)),
            (Some([0, 0]), None),
            "do not infer a blanket model-family replacement"
        );
        let crown = ItemDisplay {
            helmet_vis: [245, 245],
            ..hood.clone()
        };
        assert_eq!(
            resolved_helmet_vis(31087, &crown, Some(&donor)),
            (Some([245, 245]), None)
        );
        assert_eq!(
            resolved_helmet_vis(8415, &crown, Some(&donor)),
            (Some([245, 245]), None),
            "a future authored mask wins"
        );
        let other_skin = ItemDisplay {
            model_texture: [Some("Helm_Cloth_A_01Black".into()), None],
            ..donor.clone()
        };
        assert_eq!(
            resolved_helmet_vis(8415, &hood, Some(&other_skin)),
            (Some([0, 0]), None)
        );
        let other_model = ItemDisplay {
            model: [Some("other.m2".into()), None],
            ..donor.clone()
        };
        assert_eq!(
            resolved_helmet_vis(8415, &hood, Some(&other_model)),
            (Some([0, 0]), None)
        );
        let modified_hood = ItemDisplay {
            model_texture: other_skin.model_texture.clone(),
            ..hood.clone()
        };
        assert_eq!(
            resolved_helmet_vis(8415, &modified_hood, Some(&other_skin)),
            (Some([0, 0]), None),
            "even a matching pair must retain the verified source art identity"
        );
        let different_mask = ItemDisplay {
            helmet_vis: [245, 245],
            ..donor
        };
        assert_eq!(
            resolved_helmet_vis(8415, &hood, Some(&different_mask)),
            (Some([0, 0]), None)
        );
    }

    #[test]
    #[ignore = "requires installed MPQ files (MYTH_WOW_DATA)"]
    fn installed_mage_helm_source_visibility() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let mut chain = Chain::open(std::path::Path::new(&data)).unwrap();
        let items = load_item_display_catalog(&mut chain).unwrap();
        let geosets = CharacterGeosets::load(&mut chain).unwrap();
        let body = benilla_formats::load_m2_mesh_skinned(
            &mut chain,
            r"Character\Human\Female\HumanFemale.m2",
            &[None, None, None],
        )
        .unwrap();
        let hair_texture = CharSections::load(&mut chain)
            .unwrap()
            .hair_mesh_texture(RACE, SEX, 0, 0)
            .unwrap()
            .to_owned();
        let naked = crate::assets::content::model::decode_character_appearance_with_identity(
            &mut chain,
            8,
            menilla_assets::CharacterAppearanceRequest {
                race_id: 1,
                sex: 1,
                skin: 0,
                face: 0,
                hair_style: 0,
                hair_color: 0,
                facial_hair: 0,
                display_ids: [0; 10],
                weapon_sheathed: true,
                show_helmet: false,
            },
        )
        .unwrap();
        assert!(naked
            .meshes
            .iter()
            .any(|m| m.texture.as_deref() == Some(&hair_texture)));
        let source_bytes = chain
            .read(r"Character\Human\Female\HumanFemale.m2")
            .unwrap();
        let attachment = parse_m2_attachments(&source_bytes)
            .unwrap()
            .into_iter()
            .find(|a| a.id == 11)
            .unwrap();
        for head in [8415, 31087, 31517, 34218, 36440, 32978] {
            let item = items.get(head).unwrap();
            let source_masks = item.worn_helm_vis();
            let masks = if head == 8415 {
                // Independent source identity checks, rather than calling the
                // production compatibility resolver to generate expectations.
                let donor = items.get(25996).unwrap();
                assert_eq!(source_masks, Some([0, 0]));
                assert_eq!(item.model, donor.model);
                assert_eq!(item.model_texture, donor.model_texture);
                assert_eq!(donor.worn_helm_vis(), Some([246, 307]));
                donor.worn_helm_vis()
            } else {
                source_masks
            };
            let set = geosets.visible_geosets(
                RACE,
                SEX,
                0,
                0,
                &EquipGeosets {
                    helm_vis: masks,
                    ..Default::default()
                },
            );
            let expected_hair = body
                .iter()
                .any(|m| set.contains(&m.geoset_id) && m.char_slot == Some(CharSkinSlot::Hair));
            let mut display_ids = [0; 10];
            display_ids[0] = head;
            let shown = crate::assets::content::model::decode_character_appearance_with_identity(
                &mut chain,
                8,
                menilla_assets::CharacterAppearanceRequest {
                    race_id: 1,
                    sex: 1,
                    skin: 0,
                    face: 0,
                    hair_style: 0,
                    hair_color: 0,
                    facial_hair: 0,
                    display_ids,
                    weapon_sheathed: true,
                    show_helmet: true,
                },
            )
            .unwrap();
            let hidden = crate::assets::content::model::decode_character_appearance_with_identity(
                &mut chain,
                8,
                menilla_assets::CharacterAppearanceRequest {
                    race_id: 1,
                    sex: 1,
                    skin: 0,
                    face: 0,
                    hair_style: 0,
                    hair_color: 0,
                    facial_hair: 0,
                    display_ids,
                    weapon_sheathed: true,
                    show_helmet: false,
                },
            )
            .unwrap();
            let shown_hair = shown
                .meshes
                .iter()
                .any(|m| m.texture.as_deref() == Some(&hair_texture));
            assert_eq!(
                shown_hair, expected_hair,
                "source hair filtering for {head}"
            );
            // Body geosets and actual meshes must agree, including scalp/ears.
            let actual_body: BTreeSet<_> = shown
                .meshes
                .iter()
                .filter(|m| {
                    m.texture.as_deref() == Some("composite://class-8-loadout/body")
                        || m.texture.as_deref() == Some(&hair_texture)
                })
                .map(|m| m.geoset_id)
                .collect();
            assert!(!actual_body.is_empty(), "body is retained for {head}");
            assert_eq!(
                shown.metadata["appearance"]["hair_visible"],
                json!(expected_hair)
            );
            let a = shown.metadata["appearance"]["attachments"]
                .as_array()
                .unwrap();
            assert!(!a.is_empty());
            assert_eq!(a[0]["attachment"], json!(11));
            assert_eq!(a[0]["bone"], json!(attachment.bone));
            assert_eq!(a[0]["source_offset"], json!(attachment.position));
            assert!(a[0]["source_m2"].as_str().unwrap().ends_with("_HuF.m2"));
            let original_head = load_m2_mesh_skinned(
                &mut chain,
                a[0]["source_m2"].as_str().unwrap(),
                &[None, None, None],
            )
            .unwrap();
            let mut max_head_error = 0.0f32;
            let start = a[0]["mesh_start"].as_u64().unwrap() as usize;
            let count = a[0]["mesh_count"].as_u64().unwrap() as usize;
            assert_eq!(count, original_head.len());
            for (actual, original) in shown.meshes[start..start + count]
                .iter()
                .zip(&original_head)
            {
                assert_eq!(actual.positions.len(), original.positions.len());
                let palette_start = a[0]["palette_bone_start"].as_u64();
                if let Some(start) = palette_start {
                    for ((actual_joints, actual_weights), (source_joints, source_weights)) in actual
                        .joints
                        .iter()
                        .zip(&actual.weights)
                        .zip(original.joints.iter().zip(&original.weights))
                    {
                        let sum: f32 = source_weights.iter().sum();
                        for lane in 0..4 {
                            assert!(
                                (actual_weights[lane] - source_weights[lane] / sum).abs() < 1e-6
                            );
                            if source_weights[lane] != 0. {
                                assert_eq!(
                                    actual_joints[lane] as u64,
                                    source_joints[lane] as u64 + start
                                );
                            }
                        }
                    }
                } else {
                    assert!(actual.joints.iter().all(|j| j[0] == attachment.bone));
                    assert!(actual.weights.iter().all(|w| *w == [1., 0., 0., 0.]));
                }
                for (actual, original) in actual.positions.iter().zip(&original.positions) {
                    let expected = menilla_assets::wow_to_myth(
                        (Vec3::from(*original)
                            + if palette_start.is_some() {
                                Vec3::ZERO
                            } else {
                                Vec3::from(attachment.position)
                            })
                        .to_array(),
                    );
                    max_head_error =
                        max_head_error.max(Vec3::from(*actual).distance(Vec3::from(expected)));
                }
            }
            assert!(
                max_head_error < 1e-6,
                "head {head} must use original bind geometry on head attachment, not weapon placement"
            );
            println!("head={head} source bind attachment max error={max_head_error}");
            assert_eq!(
                hidden.metadata["appearance"]["display_ids"],
                json!(display_ids),
                "hide is cosmetic, not unequip"
            );
            assert!(hidden.metadata["appearance"]["attachments"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["attachment"] != 11));
            assert_eq!(hidden.meshes.len(), naked.meshes.len());
            for (h, n) in hidden.meshes.iter().zip(&naked.meshes) {
                assert_eq!(h.geoset_id, n.geoset_id);
                assert_eq!(h.texture, n.texture);
                assert_eq!(h.positions, n.positions);
                assert_eq!(h.indices, n.indices);
                assert_eq!(h.joints, n.joints);
                assert_eq!(h.weights, n.weights);
            }
            if head == 8415 {
                assert!(!shown_hair, "the brown hood must hide protruding hair");
                assert_eq!(
                    shown.metadata["appearance"]["source_helmet_vis"],
                    json!([0, 0])
                );
                assert_eq!(
                    shown.metadata["appearance"]["helmet_vis"],
                    json!([246, 307])
                );
                assert_eq!(
                    shown.metadata["appearance"]["helmet_visibility_repair"],
                    json!(25996)
                );
                assert_eq!(
                    hidden.metadata["appearance"]["helmet_visibility_repair"],
                    Value::Null
                );
                assert_eq!(a[0]["display_id"], json!(8415));
            }
            if head == 31087 {
                assert!(shown_hair, "the source crown must preserve hair");
                assert_eq!(
                    shown.metadata["appearance"]["helmet_visibility_repair"],
                    Value::Null
                );
            }
            if head == 8415 || head == 36440 {
                assert!(!shown_hair);
                assert!(actual_body.contains(&1));
                assert!(actual_body.contains(&701));
                assert!(!actual_body.contains(&702));
            }
            println!(
                "head={head} model={:?} source_masks={source_masks:?} effective_masks={masks:?} hair={shown_hair} body_geosets={actual_body:?}; hidden restores exact naked geometry",
                item.model
            );
        }
    }
}
#[test]
#[ignore = "requires installed MPQ files (MYTH_WOW_DATA)"]
fn all_class_outfits_decode_original_equipment_and_hands() {
    let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
    let mut chain = Chain::open(std::path::Path::new(&data)).unwrap();
    let source: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../survivors_core/src/classes-source.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut evidence = Vec::new();
    for class in source["classes"].as_array().unwrap() {
        let class_id = class["class_id"].as_u64().unwrap() as u8;
        for quality in 0..6 {
            let mut display_ids = [0; 10];
            for row in class["gear"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["quality"].as_u64() == Some(quality))
            {
                display_ids[row["slot_index"].as_u64().unwrap() as usize] =
                    row["display_id"].as_u64().unwrap() as u32;
            }
            let decoded = crate::assets::content::model::decode_character_appearance_with_identity(
                &mut chain,
                class_id,
                menilla_assets::CharacterAppearanceRequest {
                    race_id: 1,
                    sex: 1,
                    skin: 0,
                    face: 0,
                    hair_style: 0,
                    hair_color: 0,
                    facial_hair: 0,
                    display_ids,
                    weapon_sheathed: false,
                    show_helmet: true,
                },
            )
            .unwrap_or_else(|e| panic!("class {class_id}, quality {quality}: {e:#}"));
            assert!(!decoded.meshes.is_empty());
            assert_eq!(decoded.metadata["appearance"]["class"], json!(class_id));
            if class["weapon_count"] == 2 {
                let attached = decoded.metadata["appearance"]["attachments"]
                    .as_array()
                    .unwrap();
                assert!(
                    attached
                        .iter()
                        .any(|a| a["display_id"] == json!(display_ids[9])),
                    "class {class_id} quality {quality} offhand absent"
                );
            }
            evidence.push(json!({"class":class_id,"quality":quality,"display_ids":display_ids,"appearance":decoded.metadata["appearance"],"mesh_count":decoded.meshes.len()}));
        }
    }
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/all-content");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("outfit-decode.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    assert_eq!(evidence.len(), 54);
}
