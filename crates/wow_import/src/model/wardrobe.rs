//! Actual ItemDisplayInfo wardrobe, independent of core state and Bevy.
//! Body composition/geosets and item paths follow pinned benilla. Item models
//! are sampled at their own idle time zero, then ride the body's live bones.
use super::{Dressed, CLASS, RACE, SEX};
use anyhow::{ensure, Context, Result};
use benilla_formats::{
    forearm_dressed, load_item_display_catalog, load_m2_mesh_skinned, parse_m2_animations,
    parse_m2_attachments, parse_m2_global_sequence_bones, parse_m2_skeleton,
    read_texture_mip_chain, Chain, CharSections, CharSkinSlot, CharacterGeosets, EquipGeosets,
    ItemDisplayCatalog, RenderSubmesh,
};
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

pub(in crate::model) fn dress_loadout(
    chain: &mut Chain,
    body_bytes: &[u8],
    display_ids: [u32; 9],
    sheathed: bool,
    meshes: &mut Vec<RenderSubmesh>,
) -> Result<Dressed> {
    let sections = CharSections::load(chain)?;
    let geosets = CharacterGeosets::load(chain)?;
    let displays = load_item_display_catalog(chain)?;
    let mut worn = [None; 8];
    for (slot, body_slot) in [(2, 1), (3, 2), (4, 3), (5, 4), (6, 5), (7, 6)] {
        if display_ids[slot] != 0 {
            worn[body_slot] = Some(displays.get(display_ids[slot]).with_context(|| {
                format!("Missing equipped ItemDisplayInfo {}", display_ids[slot])
            })?);
        }
    }
    let helm = if display_ids[0] == 0 {
        None
    } else {
        Some(
            displays
                .get(display_ids[0])
                .context("Equipped head display is missing")?,
        )
    };
    let body = "composite://mage-loadout/body";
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
            helm_vis: helm.and_then(|d| d.worn_helm_vis()),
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
        let display = display_ids[slot];
        if display == 0 {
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
            "race":RACE,"sex":SEX,"class":CLASS,"skin":0,"face":0,"hair_style":0,"hair_color":0,"facial_hair":0,
            "display_ids":display_ids,"weapon_sheathed":sheathed,"body_texture_sources":sources,
        "visible_geosets":body_geosets,"body_bind_min_y":body_bind_min_y,"attachments":attached,
            "limits":["Human female customization remains fixed at source option zero.",
                "Attached item internal animation is baked at idle time zero; body bone animation remains live.",
                "Weapon intrinsic ItemVisuals glow and attachment particles are not yet exported."]
        }),
    })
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
