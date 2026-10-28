//! Actual ItemDisplayInfo wardrobe, independent of core state and Bevy.
//! Body composition/geosets and item paths follow pinned benilla. Item models
//! are sampled at their own idle time zero, then ride the body's live bones.
use super::Dressed;
#[cfg(test)]
use super::{RACE, SEX};
use anyhow::{ensure, Context, Result};
use benilla_formats::{
    forearm_dressed, load_item_display_catalog, load_m2_mesh_skinned, parse_m2_animations,
    parse_m2_attachments, parse_m2_global_sequence_bones, parse_m2_skeleton,
    read_texture_mip_chain, Chain, CharSections, CharSkinSlot, CharacterGeosets, EquipGeosets,
    ItemDisplay, ItemDisplayCatalog, RenderSubmesh,
};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

pub(in crate::model) fn dress_loadout(
    chain: &mut Chain,
    body_bytes: &[u8],
    request: crate::CharacterAppearanceRequest,
    class_id: u8,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    let crate::CharacterAppearanceRequest {
        race_id: race,
        sex,
        skin,
        face,
        hair_style,
        hair_color,
        facial_hair,
        display_ids,
        weapon_sheathed: sheathed,
        show_helmet,
    } = request;
    ensure!(
        matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
        "Unsupported character class {class_id}"
    );
    let sections = CharSections::load(chain)?;
    let geosets = CharacterGeosets::load(chain)?;
    let displays = load_item_display_catalog(chain)?;
    let mut worn = [None; 8];
    let mut starter_body = vec![];
    let mut effective_displays = display_ids;
    let (starter_armor, starter_weapons) = super::super::class_outfits::class_outfit(class_id)
        .context("Missing original class outfit")?;
    // Source tier-zero art is a cosmetic fallback; it grants no owned item or bonus.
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
    for (slot, body_slot) in [(2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 6)] {
        let display = effective_displays[slot];
        if display != 0 {
            worn[body_slot] = Some(
                displays
                    .get(display)
                    .with_context(|| format!("Missing class ItemDisplayInfo {display}"))?,
            );
            if display_ids[slot] == 0 {
                starter_body.push(json!({"body_slot":body_slot,"display_id":display}));
            }
        }
    }
    // Source HIDE_HELM gates both the attachment and its hair/ear hide masks.
    // The authoritative equipped item and its bonuses remain untouched.
    let helm = if effective_displays[0] == 0 || !show_helmet {
        None
    } else {
        Some(
            displays
                .get(effective_displays[0])
                .context("Equipped head display is missing")?,
        )
    };
    let source_helmet_vis = helm.and_then(ItemDisplay::worn_helm_vis);
    let (helmet_vis, helmet_visibility_repair) = helm
        .map(|item| resolved_helmet_vis(effective_displays[0], item, displays.get(25996)))
        .unwrap_or((None, None));
    let body = format!("composite://class-{class_id}-loadout/body");
    let plan = sections
        .composite_plan(
            race,
            sex,
            skin,
            face,
            facial_hair,
            hair_style,
            hair_color,
            worn,
            None,
            false,
        )
        .context("Character wardrobe composite plan is missing")?;
    let mut sources = BTreeSet::new();
    let mut unavailable_candidates = BTreeSet::new();
    let atlas = plan.run(|path| {
        let result = read_texture_mip_chain(chain, path);
        if result.is_ok() {
            sources.insert(path.to_owned());
        } else {
            unavailable_candidates.insert(path.to_owned());
        }
        result
    })?;
    let visible = geosets.visible_geosets(
        race,
        sex,
        hair_style,
        facial_hair,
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
            Some(CharSkinSlot::Body) => Some(body.clone()),
            Some(CharSkinSlot::Hair) => Some(
                sections
                    .hair_mesh_texture(race, sex, hair_style, hair_color)
                    .context("Hair texture missing")?
                    .into(),
            ),
            Some(CharSkinSlot::SkinExtra) => Some(
                sections
                    .skin_extra_texture(race, sex, skin)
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
    let main = starter_weapons.first().copied();
    let off = starter_weapons.get(1).copied();
    // Auto Shot (75) has visual 0. Its GO release borrows the equipped
    // ItemDisplayInfo column 10 visual, not a class-wide SpellCast animation.
    let ranged_weapon_visual = if class_id == 3 {
        Some(ranged_weapon_visual(
            chain,
            &displays,
            effective_displays[8],
        )?)
    } else {
        None
    };
    let main_attach = if sheathed {
        30
    } else if main.is_some_and(|w| w.inventory_type == 15) {
        2
    } else {
        1
    };
    let off_shield = off.is_some_and(|w| w.inventory_type == 14);
    for (slot, col, directory, attach, helmet) in [
        (0, 0, "Head", 11, true),
        (1, 0, "Shoulder", 6, false),
        (1, 1, "Shoulder", 5, false),
        (8, 0, "Weapon", main_attach, false),
        (
            9,
            0,
            if off_shield { "Shield" } else { "Weapon" },
            if off_shield { 0 } else { 2 },
            false,
        ),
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
            race,
            sex,
            &attachments,
            skeleton.bones.len(),
            meshes,
        )?;
        if let Some(record) = record {
            attached.push(record);
        }
    }
    Ok(Dressed {
        textures: HashMap::from([(body, atlas)]),
        provenance: json!({
            "source":"Equipped core display IDs -> ItemDisplayInfo + CharSections + helmet masks + source M2 attachment lookup",
            "race":race,"sex":sex,"class":class_id,"skin":skin,"face":face,"hair_style":hair_style,"hair_color":hair_color,"facial_hair":facial_hair,
            "display_ids":display_ids,"weapon_sheathed":sheathed,"body_texture_sources":sources,
            "unavailable_body_texture_candidates":unavailable_candidates,
            "effective_display_ids":effective_displays,"starter_body":starter_body,
            "ranged_weapon_visual":ranged_weapon_visual,
            "starter_weapon_source":"SHA-bound source class_outfits.rs; missing owned slots use cosmetic tier-zero art",
            "show_helmet":show_helmet,"source_helmet_vis":source_helmet_vis,"helmet_vis":helmet_vis,
            "helmet_visibility_repair":helmet_visibility_repair,"hair_visible":hair_visible,
        "visible_geosets":body_geosets,"body_bind_min_y":body_bind_min_y,"attachments":attached,
            "limits":["Attached item internal animation is baked at idle time zero; body bone animation remains live.",
                "Weapon intrinsic ItemVisuals glow and attachment particles are not yet exported."]
        }),
    })
}

fn ranged_weapon_visual(
    chain: &mut Chain,
    displays: &ItemDisplayCatalog,
    display_id: u32,
) -> Result<Value> {
    let visual = displays
        .get(display_id)
        .context("Ranged display missing")?
        .spell_visual;
    let catalog = benilla_formats::load_spell_visual_catalog(chain)?;
    let stages = catalog.stages(visual).copied().unwrap_or_default();
    let animation = catalog.kit(stages.cast).and_then(|kit| kit.anim_id);
    Ok(json!({"display_id":display_id,"spell_visual":visual,
        "cast_kit":stages.cast,"cast_animation":animation,"precast_kit":stages.precast,
        "source":"ItemDisplayInfo column 10 -> SpellVisual.cast -> SpellVisualKit.anim_id",
        "auto_shot_timing":"source GO only; no invented START/load hold"}))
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

/// Pinned benilla equipment/mod.rs ensure_item_model, including its authored
/// vanilla race/sex suffixes. Reject unsupported identities rather than clamping
/// them to a different race as a rendering fallback.
fn helmet_model(model: &str, race: u8, sex: u8) -> Result<String> {
    const PREFIX: [&str; 8] = ["Hu", "Or", "Dw", "Ni", "Sc", "Ta", "Gn", "Tr"];
    ensure!(
        (1..=8).contains(&race) && sex <= 1,
        "Invalid helmet race/sex {race}/{sex}"
    );
    let stem = model.strip_suffix(".m2").unwrap_or(model);
    let prefix = PREFIX[usize::from(race - 1)];
    let letter = if sex == 1 { 'F' } else { 'M' };
    Ok(format!("{stem}_{prefix}{letter}.m2"))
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
    race: u8,
    sex: u8,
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
        helmet_model(model, race, sex)?
    } else {
        model.clone()
    };
    let source = format!("Item\\ObjectComponents\\{dir}\\{model}");
    let point = points
        .iter()
        .find(|point| point.id == attach)
        .with_context(|| {
            format!("Character race {race} sex {sex} lacks source attachment {attach}")
        })?;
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
    let mesh_start = body_meshes.len();
    let mesh_count = item_meshes.len();
    for mesh in &mut item_meshes {
        if mesh.char_slot == Some(CharSkinSlot::Object) {
            mesh.texture = object_texture.clone();
        }
        ensure!(
            mesh.texture.is_some()
                || (mesh.char_slot.is_none() && mesh.skin_slot.is_none() && !mesh.icon_slot),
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
        "source_offset":point.position,"vertices":vertex_count,"mesh_start":mesh_start,"mesh_count":mesh_count,
        "requires_live_palette":item_skeleton.bones.iter().any(|b| b.billboard.is_some() || b.parent_arm.is_some()),
        "item_animation":"idle at0; live body bone"}),
    ))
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
        let naked = crate::decode_mage_appearance(
            &mut chain,
            crate::MageAppearanceRequest {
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
                    let expected = super::super::super::axes(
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
            let decoded = crate::decode_character_appearance(
                &mut chain,
                class_id,
                crate::MageAppearanceRequest {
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
