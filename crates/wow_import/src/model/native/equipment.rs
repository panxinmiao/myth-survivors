//! Equipment with source palette arms cannot be collapsed onto one body joint.
//! Preserve its own bind geometry/skin under the authored body attachment. Item
//! internal animation retains the existing idle-zero contract; camera facing is live.
use super::*;
use benilla_formats::CharSkinSlot;

pub(in crate::model) fn preserve_equipment_palettes(
    chain: &mut Chain,
    body: &mut DecodedModel,
) -> Result<()> {
    let Some(attachments) = body.metadata["appearance"]["attachments"]
        .as_array()
        .cloned()
    else {
        return Ok(());
    };
    for (attachment_index, attachment) in attachments.iter().enumerate() {
        if attachment["requires_live_palette"] != true {
            continue;
        }
        let path = attachment["source_m2"]
            .as_str()
            .context("equipment M2 missing")?;
        let bytes = chain.read(path)?;
        let skeleton = parse_m2_skeleton(&bytes)?;
        let all = parse_m2_animations(&bytes);
        let idle = all
            .iter()
            .find(|a| a.anim_id == 0)
            .or_else(|| all.first())
            .with_context(|| format!("equipment {path} has no source idle sequence"))?;
        let mut meshes = load_m2_mesh_skinned(chain, path, &[None, None, None])?;
        for mesh in &mut meshes {
            if mesh.char_slot == Some(CharSkinSlot::Object) {
                mesh.texture = attachment["object_texture"].as_str().map(str::to_owned);
            }
            mesh.char_slot = None;
        }
        let rig = Rig {
            skeleton,
            globals: parse_m2_global_sequence_bones(&bytes),
            clips: vec![("idle", idle.clone())],
            hierarchical: true,
        };
        let item = decode(chain, &meshes, Some(&rig), &HashMap::new())
            .with_context(|| format!("preserving equipment palette {path}"))?;
        let mesh_start = attachment["mesh_start"]
            .as_u64()
            .context("mesh start missing")? as usize;
        let mesh_count = attachment["mesh_count"]
            .as_u64()
            .context("mesh count missing")? as usize;
        ensure!(
            item.meshes.len() == mesh_count && mesh_start + mesh_count <= body.meshes.len(),
            "equipment {path} native mesh range changed"
        );
        let parent = attachment["bone"]
            .as_u64()
            .context("attachment bone missing")? as usize;
        let position: [f32; 3] = serde_json::from_value(attachment["source_offset"].clone())?;
        ensure!(parent < body.bones.len(), "equipment parent missing");
        let body_pivot = body.bones[parent]
            .inverse_bind
            .inverse()
            .transform_point3(Vec3::ZERO);
        let local = Vec3::from(axes(position)) - body_pivot;
        let anchor = body.bones.len();
        let start = anchor + 1;
        ensure!(
            start + item.bones.len() <= u16::MAX as usize,
            "equipment palette exceeds u16"
        );
        body.bones.push(DecodedBone {
            name: format!("wow_attachment_root_{attachment_index}"),
            parent: Some(parent),
            translation: local,
            inverse_bind: Mat4::IDENTITY,
            billboard: None,
            parent_arm: None,
        });
        for (i, bone) in item.bones.iter().enumerate() {
            body.bones.push(DecodedBone {
                name: format!("m2_bone_{}", start + i),
                parent: Some(bone.parent.map_or(anchor, |p| start + p)),
                ..bone.clone()
            });
        }
        // The attachment's vertices remain item-local. Its joint matrices now
        // include the animated body attachment, so its own inverse bind is kept.
        for (i, original) in item.meshes.iter().enumerate() {
            let mut mesh = original.clone();
            for (joints, weights) in mesh.joints.iter_mut().zip(&mesh.weights) {
                for lane in 0..4 {
                    if weights[lane] != 0. {
                        joints[lane] += start as u16;
                    }
                }
            }
            if let Some(card) = mesh.billboard.as_mut() {
                card.bone += start as u16;
            }
            body.meshes[mesh_start + i] = mesh;
        }
        let idle_pose = &item.clips[0];
        for clip in &mut body.clips {
            let count = clip.times.len();
            clip.bones.push(DecodedBoneTrack {
                translations: vec![local; count],
                rotations: vec![Quat::IDENTITY; count],
                scales: vec![Vec3::ONE; count],
            });
            clip.bones
                .extend(idle_pose.bones.iter().map(|track| DecodedBoneTrack {
                    translations: vec![track.translations[0]; count],
                    rotations: vec![track.rotations[0]; count],
                    scales: vec![track.scales[0]; count],
                }));
        }
        body.textures.extend(item.textures);
        let meta = &mut body.metadata["appearance"]["attachments"][attachment_index];
        meta["palette_bone_start"] = json!(start);
        meta["palette_bone_count"] = json!(item.bones.len());
        meta["palette_anchor"] = json!(anchor);
        meta["item_animation"] = json!(
            "source idle at0; original item skin and camera-facing palette under live body attachment"
        );
    }
    body.metadata["validation"]["bones"] = json!(body.bones.len());
    Ok(())
}
