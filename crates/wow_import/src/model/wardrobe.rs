//! Actual ItemDisplayInfo wardrobe, independent of core state and Bevy.
//! Body composition/geosets and item paths follow pinned benilla. Item models
//! are sampled at their own idle time zero, then ride the body's live bones.
use super::{Dressed, RACE, SEX};
use anyhow::{ensure, Context, Result};
use benilla_formats::{
    forearm_dressed, load_item_display_catalog, load_m2_mesh_skinned, parse_m2_animations,
    parse_m2_attachments, parse_m2_global_sequence_bones, parse_m2_skeleton,
    read_texture_mip_chain, Chain, CharCreateCatalog, CharSections, CharSkinSlot, CharacterGeosets,
    EquipGeosets, ItemDisplay, ItemDisplayCatalog, RenderSubmesh,
};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

pub(in crate::model) fn dress_loadout(
    chain: &mut Chain,
    body_bytes: &[u8],
    display_ids: [u32; 9],
    sheathed: bool,
    show_helmet: bool,
    class_id: u8,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    ensure!(
        matches!(class_id, 1 | 8),
        "Unsupported character class {class_id}"
    );
    let sections = CharSections::load(chain)?;
    let geosets = CharacterGeosets::load(chain)?;
    let displays = load_item_display_catalog(chain)?;
    let mut worn = [None; 8];
    let mut starter_body = vec![];
    let mut effective_displays = display_ids;
    if class_id == 1 {
        // Preserve Mage's established empty-slot behavior. The new Warrior's
        // starter clothes come from its own Human/Female CharStartOutfit row.
        let create = CharCreateCatalog::load(chain)?;
        for item in create.start_outfit(RACE, class_id, SEX) {
            let slot = match item.inv_type {
                4 => 0,
                5 | 20 => 1,
                6 => 2,
                7 => 3,
                8 => 4,
                9 => 5,
                10 => 6,
                19 => 7,
                _ => continue,
            };
            worn[slot] = Some(
                displays
                    .get(item.display_id)
                    .context("Warrior starter body item missing")?,
            );
            starter_body.push(json!({"body_slot":slot,"display_id":item.display_id,"inventory_type":item.inv_type}));
        }
        // The original Survivors Warrior uses the Worn Claymore (display 563),
        // not vanilla character creation's one-handed sword and offhand shield.
        // It is a cosmetic fallback, never an owned/equipped gameplay item.
        if effective_displays[8] == 0 {
            effective_displays[8] = 563;
        }
    }
    for (slot, body_slot) in [(2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 6)] {
        if display_ids[slot] != 0 {
            worn[body_slot] = Some(displays.get(display_ids[slot]).with_context(|| {
                format!("Missing equipped ItemDisplayInfo {}", display_ids[slot])
            })?);
        }
    }
    // Source HIDE_HELM gates both the attachment and its hair/ear hide masks.
    // The authoritative equipped item and its bonuses remain untouched.
    let helm = if display_ids[0] == 0 || !show_helmet {
        None
    } else {
        Some(
            displays
                .get(display_ids[0])
                .context("Equipped head display is missing")?,
        )
    };
    let source_helmet_vis = helm.and_then(ItemDisplay::worn_helm_vis);
    let (helmet_vis, helmet_visibility_repair) = helm
        .map(|item| resolved_helmet_vis(display_ids[0], item, displays.get(25996)))
        .unwrap_or((None, None));
    let body = if class_id == 1 {
        "composite://warrior-loadout/body"
    } else {
        "composite://mage-loadout/body"
    };
    let plan = sections
        .composite_plan(RACE, SEX, 0, 0, 0, 0, 0, worn, None, false)
        .context("Human female wardrobe composite plan is missing")?;
    let mut sources = BTreeSet::new();
    let atlas = plan.run(|path| {
        sources.insert(path.to_owned());
        read_texture_mip_chain(chain, path)
    })?;
    let visible = geosets.visible_geosets(
        RACE,
        SEX,
        0,
        0,
        &EquipGeosets {
            bodyslots: worn.map(|d| d.map(|d| d.geoset_groups)),
            forearm_dressed: forearm_dressed(&worn),
            helm_vis: helmet_vis,
            ..Default::default()
        },
    );
    meshes.retain(|mesh| {
        visible.contains(&mesh.geoset_id) && mesh.char_slot != Some(CharSkinSlot::Object)
    });
    let hair_visible = meshes
        .iter()
        .any(|m| m.char_slot == Some(CharSkinSlot::Hair));
    for mesh in meshes.iter_mut() {
        mesh.texture = match mesh.char_slot {
            Some(CharSkinSlot::Body) => Some(body.into()),
            Some(CharSkinSlot::Hair) => Some(
                sections
                    .hair_mesh_texture(RACE, SEX, 0, 0)
                    .context("Hair texture missing")?
                    .into(),
            ),
            Some(CharSkinSlot::SkinExtra) => Some(
                sections
                    .skin_extra_texture(RACE, SEX, 0)
                    .context("Skin extra texture missing")?
                    .into(),
            ),
            Some(CharSkinSlot::Object) => unreachable!("Cloak filtered"),
            None => mesh.texture.clone(),
        };
        mesh.char_slot = None;
    }
    let body_geosets = meshes.iter().map(|m| m.geoset_id).collect::<BTreeSet<_>>();
    // Equipment vertices must not shift the hero's foot-to-ground contract.
    // WoW raw z is Myth y; use the actual dressed body before rigid attachments.
    let body_bind_min_y = meshes
        .iter()
        .flat_map(|m| m.positions.iter())
        .map(|p| p[2])
        .fold(f32::INFINITY, f32::min);
    let attachments = parse_m2_attachments(body_bytes)?;
    let skeleton = parse_m2_skeleton(body_bytes)?;
    let mut attached = vec![];
    // Source equipment/mod.rs: head11, shoulder(left/right)6/5;
    // staff placement() sheath2 -> back-lower-main30, drawn -> right-hand1.
    for (slot, col, directory, attach, helmet) in [
        (0, 0, "Head", 11, true),
        (1, 0, "Shoulder", 6, false),
        (1, 1, "Shoulder", 5, false),
        (8, 0, "Weapon", if sheathed { 30 } else { 1 }, false),
    ] {
        let display = effective_displays[slot];
        if display == 0 || (helmet && !show_helmet) {
            continue;
        }
        let record = append_item(
            chain,
            &displays,
            display,
            col,
            directory,
            attach,
            helmet,
            &attachments,
            skeleton.bones.len(),
            meshes,
        )?;
        if let Some(record) = record {
            attached.push(record);
        }
    }
    Ok(Dressed {
        textures: HashMap::from([(body.into(), atlas)]),
        provenance: json!({
            "source":"Equipped core display IDs -> ItemDisplayInfo + CharSections + helmet masks + source M2 attachment lookup",
            "race":RACE,"sex":SEX,"class":class_id,"skin":0,"face":0,"hair_style":0,"hair_color":0,"facial_hair":0,
            "display_ids":display_ids,"weapon_sheathed":sheathed,"body_texture_sources":sources,
            "effective_display_ids":effective_displays,"starter_body":starter_body,
            "starter_weapon_source":if class_id == 1 && display_ids[8] == 0 { Some("Original Survivors Warrior tier0 mainhand display 563 (warrior-source.json)") } else { None },
            "show_helmet":show_helmet,"source_helmet_vis":source_helmet_vis,"helmet_vis":helmet_vis,
            "helmet_visibility_repair":helmet_visibility_repair,"hair_visible":hair_visible,
        "visible_geosets":body_geosets,"body_bind_min_y":body_bind_min_y,"attachments":attached,
            "limits":["Human female customization remains fixed at source option zero.",
                "Attached item internal animation is baked at idle time zero; body bone animation remains live.",
                "Weapon intrinsic ItemVisuals glow and attachment particles are not yet exported."]
        }),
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

#[allow(clippy::too_many_arguments)]
fn append_item(
    chain: &mut Chain,
    catalog: &ItemDisplayCatalog,
    display: u32,
    col: usize,
    dir: &str,
    attach: u16,
    helmet: bool,
    points: &[benilla_formats::M2Attachment],
    bone_count: usize,
    body_meshes: &mut Vec<RenderSubmesh>,
) -> Result<Option<Value>> {
    let item = catalog
        .get(display)
        .with_context(|| format!("Missing attachment display {display}"))?;
    let Some(model) = item.model[col].as_ref() else {
        return Ok(None);
    };
    let model = if helmet {
        format!("{}_HuF.m2", model.strip_suffix(".m2").unwrap_or(model))
    } else {
        model.clone()
    };
    let source = format!("Item\\ObjectComponents\\{dir}\\{model}");
    let point = points
        .iter()
        .find(|point| point.id == attach)
        .with_context(|| format!("Human body lacks source attachment {attach}"))?;
    ensure!(
        usize::from(point.bone) < bone_count,
        "Attachment bone out of range"
    );
    let mut item_meshes = load_m2_mesh_skinned(chain, &source, &[None, None, None])
        .with_context(|| format!("Loading equipped attachment {display}: {source}"))?;
    let object_texture = item.model_texture[col]
        .as_ref()
        .map(|t| format!("Item\\ObjectComponents\\{dir}\\{t}.blp"));
    let bytes = chain.read(&source)?;
    let item_skeleton = parse_m2_skeleton(&bytes)?;
    let animations = parse_m2_animations(&bytes);
    let idle = animations
        .iter()
        .find(|a| a.anim_id == 0)
        .or_else(|| animations.first());
    let pose = idle
        .map(|idle| {
            super::super::sample_pose(
                &item_skeleton,
                &parse_m2_global_sequence_bones(&bytes),
                idle,
                0.0,
            )
        })
        .transpose()?;
    let offset = Vec3::from(point.position);
    let mut vertex_count = 0;
    for mesh in &mut item_meshes {
        if mesh.char_slot == Some(CharSkinSlot::Object) {
            mesh.texture = object_texture.clone();
        }
        ensure!(
            mesh.texture.is_some(),
            "Attachment {display} has unfilled texture slot {:?}",
            mesh.char_slot
        );
        mesh.char_slot = None;
        for i in 0..mesh.positions.len() {
            let mut p = Vec3::from(mesh.positions[i]);
            let mut n = mesh
                .normals
                .get(i)
                .copied()
                .map(Vec3::from)
                .unwrap_or(Vec3::Z);
            if let Some(pose) = &pose {
                if let (Some(joints), Some(weights)) = (mesh.joints.get(i), mesh.weights.get(i)) {
                    let mut vp = Vec3::ZERO;
                    let mut vn = Vec3::ZERO;
                    for k in 0..4 {
                        if weights[k] == 0.0 {
                            continue;
                        }
                        let j = usize::from(joints[k]);
                        let matrix = *pose.get(j).context("Item animation bone out of range")?
                            * Mat4::from_translation(-Vec3::from(item_skeleton.bones[j].pivot));
                        vp += matrix.transform_point3(p) * weights[k];
                        vn += matrix.transform_vector3(n) * weights[k];
                    }
                    p = vp;
                    n = vn.normalize_or_zero();
                }
            }
            // Actor skin matrices already subtract the body bind pivot. Adding
            // the absolute source attachment position yields exactly its local
            // `attachment.position - bone.pivot` offset under the live joint.
            mesh.positions[i] = (p + offset).to_array();
            if let Some(normal) = mesh.normals.get_mut(i) {
                *normal = n.to_array();
            }
        }
        vertex_count += mesh.positions.len();
        mesh.joints = vec![[point.bone, 0, 0, 0]; mesh.positions.len()];
        mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; mesh.positions.len()];
    }
    body_meshes.extend(item_meshes);
    Ok(Some(
        json!({"display_id":display,"side":col,"source_m2":source,
        "object_texture":object_texture,"attachment":attach,"bone":point.bone,
        "source_offset":point.position,"vertices":vertex_count,"item_animation":"idle at0; live body bone"}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let naked = crate::decode_mage_appearance(
            &mut chain,
            crate::MageAppearanceRequest {
                display_ids: [0; 9],
                weapon_sheathed: true,
                show_helmet: true,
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
            let expected_body: BTreeSet<_> = body
                .iter()
                .filter(|m| set.contains(&m.geoset_id) && m.char_slot != Some(CharSkinSlot::Object))
                .map(|m| m.geoset_id)
                .collect();
            let mut display_ids = [0; 9];
            display_ids[0] = head;
            let shown = crate::decode_mage_appearance(
                &mut chain,
                crate::MageAppearanceRequest {
                    display_ids,
                    weapon_sheathed: true,
                    show_helmet: true,
                },
            )
            .unwrap();
            let hidden = crate::decode_mage_appearance(
                &mut chain,
                crate::MageAppearanceRequest {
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
                    m.texture.as_deref() == Some("composite://mage-loadout/body")
                        || m.texture.as_deref() == Some(&hair_texture)
                })
                .map(|m| m.geoset_id)
                .collect();
            assert_eq!(
                actual_body, expected_body,
                "actual source body filtering for {head}"
            );
            assert_eq!(
                shown.metadata["appearance"]["hair_visible"],
                json!(expected_hair)
            );
            let a = shown.metadata["appearance"]["attachments"]
                .as_array()
                .unwrap();
            assert_eq!(a.len(), 1);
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
            for (actual, original) in shown.meshes.iter().rev().zip(original_head.iter().rev()) {
                assert_eq!(actual.positions.len(), original.positions.len());
                assert!(actual.joints.iter().all(|j| j[0] == attachment.bone));
                assert!(actual.weights.iter().all(|w| *w == [1., 0., 0., 0.]));
                for (actual, original) in actual.positions.iter().zip(&original.positions) {
                    let expected = super::super::super::axes(
                        (Vec3::from(*original) + Vec3::from(attachment.position)).to_array(),
                    );
                    max_head_error =
                        max_head_error.max(Vec3::from(*actual).distance(Vec3::from(expected)));
                }
            }
            assert!(max_head_error<1e-6,"head {head} must use original bind geometry on head attachment, not weapon placement");
            println!("head={head} source bind attachment max error={max_head_error}");
            assert_eq!(
                hidden.metadata["appearance"]["display_ids"],
                json!(display_ids),
                "hide is cosmetic, not unequip"
            );
            assert_eq!(hidden.metadata["appearance"]["attachments"], json!([]));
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
            println!("head={head} model={:?} source_masks={source_masks:?} effective_masks={masks:?} hair={shown_hair} body_geosets={actual_body:?}; hidden restores exact naked geometry",item.model);
        }
    }
}
