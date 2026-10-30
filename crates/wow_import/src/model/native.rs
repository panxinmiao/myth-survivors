//! Renderer-independent CPU buffers shared by the offline importer and native runtime.
//! Source batches retain every M2/WMO material flag and authored animation loop.
use super::*;
use benilla_formats::BlpMipChain;
#[path = "native/equipment.rs"]
mod equipment;
pub(super) use equipment::preserve_equipment_palettes;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 levels in source order. Never encoded as PNG/glTF.
    pub mips: Vec<Vec<u8>>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DecodedBone {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: Vec3,
    pub inverse_bind: Mat4,
    /// Camera-facing palette arms, applied after source animation sampling.
    pub billboard: Option<benilla_formats::BillboardKind>,
    /// Authored parent-frame replacement, applied by the live affine palette.
    /// This can be present even when the skeleton has no billboard bones.
    pub parent_arm: Option<benilla_formats::ParentArm>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DecodedBoneTrack {
    pub translations: Vec<Vec3>,
    pub rotations: Vec<Quat>,
    pub scales: Vec<Vec3>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DecodedClip {
    pub name: String,
    pub times: Vec<f32>,
    pub bones: Vec<DecodedBoneTrack>,
    /// Original sequence keys, including bone/payload metadata. Event indices
    /// remain stable when publishing the generic Myth animation timeline.
    pub events: Vec<benilla_formats::AnimEvent>,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DecodedModel {
    /// Positions/normals already in Myth coordinates; original render state retained.
    pub meshes: Vec<RenderSubmesh>,
    pub textures: HashMap<String, DecodedTexture>,
    pub bones: Vec<DecodedBone>,
    pub clips: Vec<DecodedClip>,
    #[serde(with = "crate::wire_json")]
    pub metadata: Value,
}
impl DecodedModel {
    /// Construct terrain already expressed in Myth coordinates.
    pub fn static_mesh(
        name: &str,
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        indices: Vec<u32>,
        rgba: Vec<u8>,
        size: [u32; 2],
    ) -> Result<Self> {
        ensure!(
            size[0] > 0 && size[1] > 0 && rgba.len() == (size[0] as usize) * (size[1] as usize) * 4,
            "invalid terrain texture"
        );
        ensure!(
            !positions.is_empty()
                && normals.len() == positions.len()
                && uvs.len() == positions.len(),
            "invalid terrain vertex streams"
        );
        ensure!(
            positions.iter().flatten().all(|x| x.is_finite())
                && indices.iter().all(|&i| (i as usize) < positions.len()),
            "invalid terrain geometry"
        );
        let mut mesh = empty_mesh();
        mesh.positions = positions;
        mesh.normals = normals;
        mesh.uvs = uvs;
        mesh.indices = indices;
        mesh.texture = Some(name.into());
        mesh.wrap_x = false;
        mesh.wrap_y = false;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let metadata = json!({"identity":name,"asset_format":"myth-native-v1","bounds":{"min":min,"max":max},"clips":{},"validation":{"vertices":mesh.positions.len(),"triangles":mesh.indices.len()/3,"primitives":1,"bones":0,"finite_geometry":true,"indices_in_range":true}});
        Ok(Self {
            meshes: vec![mesh],
            textures: HashMap::from([(
                name.into(),
                DecodedTexture {
                    width: size[0],
                    height: size[1],
                    mips: vec![rgba],
                },
            )]),
            bones: vec![],
            clips: vec![],
            metadata,
        })
    }
}
fn empty_mesh() -> RenderSubmesh {
    RenderSubmesh {
        positions: vec![],
        normals: vec![],
        uvs: vec![],
        indices: vec![],
        texture: None,
        skin_slot: None,
        geoset_id: 0,
        char_slot: None,
        blend: ModelBlend::Opaque,
        wrap_x: true,
        wrap_y: true,
        two_sided: false,
        joints: vec![],
        weights: vec![],
        vertex_colors: vec![],
        interior: false,
        emissive: false,
        icon_slot: false,
        sidn: None,
        window: false,
        additive: false,
        no_depth_write: false,
        no_depth_test: false,
        fog_policy: Default::default(),
        billboard: None,
        welded_billboard: false,
        alpha_anim: None,
        uv_anim: None,
        uv_seq: None,
        uv_rot_seq: None,
        uv_scale_seq: None,
        rgb_anim: None,
        rgb_seq: None,
        wmo_batch: None,
        wmo_group: None,
        section: None,
        env_map: false,
        stage1: None,
        combine: 0,
    }
}
pub(super) fn decode(
    chain: &mut Chain,
    source: &[RenderSubmesh],
    rig: Option<&Rig>,
    overrides: &HashMap<String, BlpMipChain>,
) -> Result<DecodedModel> {
    let mut meshes = Vec::new();
    let mut textures = HashMap::new();
    let mut provenance = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut vertices = 0;
    let mut triangles = 0;
    let mut max_weight_error = 0f32;
    for original in source
        .iter()
        .filter(|m| !m.positions.is_empty() && !m.indices.is_empty())
    {
        let mut m = original.clone();
        ensure!(
            m.indices.iter().all(|&i| (i as usize) < m.positions.len())
                && m.uvs.len() == m.positions.len(),
            "invalid native primitive"
        );
        for p in &mut m.positions {
            *p = axes(*p);
            ensure!(p.iter().all(|v| v.is_finite()), "nonfinite vertex");
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        for n in &mut m.normals {
            *n = axes(*n);
        }
        if let Some(rig) = rig {
            ensure!(
                m.weights.len() == m.positions.len() && m.joints.len() == m.positions.len(),
                "missing skin weights"
            );
            for (j, w) in m.joints.iter_mut().zip(&mut m.weights) {
                let sum: f32 = w.iter().sum();
                ensure!(sum > 0. && sum.is_finite(), "invalid skin weight sum");
                for lane in 0..4 {
                    ensure!(
                        w[lane].is_finite()
                            && w[lane] >= 0.
                            && ((j[lane] as usize) < rig.skeleton.bones.len() || w[lane] == 0.),
                        "invalid skin lane"
                    );
                    w[lane] /= sum;
                    if w[lane] == 0. {
                        j[lane] = 0;
                    }
                }
                max_weight_error = max_weight_error.max((w.iter().sum::<f32>() - 1.).abs());
            }
        } else {
            m.joints.clear();
            m.weights.clear();
        }
        // Type-3 bindings may be intentionally unbound (e.g. the AQ rifle
        // and Medivh staff). Pinned benilla preserves these as texture=None;
        // they are not a missing referenced BLP and must not abort the actor.
        ensure!(
            m.texture.is_some() || (m.char_slot.is_none() && m.skin_slot.is_none() && !m.icon_slot),
            "unresolved native texture slot"
        );
        let mut paths = m.texture.iter().cloned().collect::<Vec<_>>();
        if let Some(t) = m.stage1.as_ref().and_then(|s| s.texture.clone()) {
            paths.push(t);
        }
        for path in paths {
            if let std::collections::hash_map::Entry::Vacant(entry) = textures.entry(path) {
                let path = entry.key();
                let (texture, bytes, archive) = if let Some(t) = overrides.get(path) {
                    (t.clone().into_rgba8(), None, None)
                } else {
                    let bytes = chain
                        .read(path)
                        .with_context(|| format!("decoding native texture {path}"))?;
                    let tex = benilla_formats::blp_bytes_to_mip_chain(&bytes)?.into_rgba8();
                    (
                        tex,
                        Some(bytes.len()),
                        chain
                            .find_file_archive(path)
                            .map(|p| p.display().to_string()),
                    )
                };
                ensure!(!texture.mips.is_empty(), "no mip levels in {path}");
                provenance.push(json!({"source_blp":path,"source_archive":archive,"source_bytes":bytes,"width":texture.width,"height":texture.height,"mip_levels":texture.mips.len(),"composited":overrides.contains_key(path)}));
                entry.insert(DecodedTexture {
                    width: texture.width,
                    height: texture.height,
                    mips: texture.mips,
                });
            }
        }
        vertices += m.positions.len();
        triangles += m.indices.len() / 3;
        meshes.push(m);
    }
    ensure!(!meshes.is_empty(), "no native mesh primitives");
    let mut bones = Vec::new();
    let mut clips = Vec::new();
    let mut clip_meta = serde_json::Map::new();
    let mut checks = Vec::new();
    if let Some(rig) = rig {
        let live_palette = requires_live_palette(&rig.skeleton);
        for (i, b) in rig.skeleton.bones.iter().enumerate() {
            let parent =
                ((rig.hierarchical || live_palette) && b.parent >= 0).then_some(b.parent as usize);
            let pivot = Vec3::from(b.pivot)
                - parent
                    .map(|p| Vec3::from(rig.skeleton.bones[p].pivot))
                    .unwrap_or(Vec3::ZERO);
            bones.push(DecodedBone {
                name: format!("m2_bone_{i}"),
                parent,
                translation: Vec3::from(axes(pivot.to_array())),
                inverse_bind: Mat4::from_translation(-Vec3::from(axes(b.pivot))),
                billboard: b.billboard,
                parent_arm: live_palette.then_some(b.parent_arm).flatten(),
            });
        }
        for (name, animation) in &rig.clips {
            let steps = (animation.duration * SAMPLE_HZ).ceil().max(1.) as usize;
            let times: Vec<f32> = (0..=steps)
                .map(|i| animation.duration * i as f32 / steps as f32)
                .collect();
            let mut tracks = vec![
                DecodedBoneTrack {
                    translations: vec![],
                    rotations: vec![],
                    scales: vec![]
                };
                bones.len()
            ];
            let c = basis();
            let ci = c.inverse();
            let mut max_residual = 0f32;
            for &time in &times {
                let pose = sample_pose_with_parent_arms(
                    &rig.skeleton,
                    &rig.globals,
                    animation,
                    time,
                    !live_palette,
                )?;
                for (i, m) in pose.iter().enumerate() {
                    let local = bones[i]
                        .parent
                        .map(|p| pose[p].inverse() * *m)
                        .unwrap_or(*m);
                    let converted = c * local * ci;
                    let track = &mut tracks[i];
                    let (scale, mut rotation, translation) =
                        decompose_safe(converted, track.rotations.last().copied());
                    rotation = rotation.normalize();
                    ensure!(
                        scale.is_finite() && rotation.is_finite() && translation.is_finite(),
                        "nonfinite {name} bone {i}"
                    );
                    if track
                        .rotations
                        .last()
                        .is_some_and(|p| rotation.dot(*p) < 0.)
                    {
                        rotation = -rotation;
                    }
                    let rebuilt =
                        Mat4::from_scale_rotation_translation(scale, rotation, translation);
                    max_residual = max_residual.max(
                        rebuilt
                            .to_cols_array()
                            .iter()
                            .zip(converted.to_cols_array())
                            .map(|(a, b)| (a - b).abs())
                            .fold(0f32, f32::max),
                    );
                    track.translations.push(translation);
                    track.rotations.push(rotation);
                    track.scales.push(scale);
                }
            }
            ensure!(
                max_residual < 0.002,
                "{name}: unsupported affine shear {max_residual}"
            );
            let changed = tracks
                .iter()
                .filter(|t| {
                    let middle = t.translations.len() / 2;
                    !t.translations[0].abs_diff_eq(t.translations[middle], 1e-4)
                        || t.rotations[0].dot(t.rotations[middle]).abs() < 0.99999
                        || !t.scales[0].abs_diff_eq(t.scales[middle], 1e-4)
                })
                .count();
            checks.push(json!({"name":name,"animation_id":animation.anim_id,"sequence_index":animation.seq_index,"move_speed":animation.move_speed,"blend_time":animation.blend_time,"looping":animation.looping,"duration":animation.duration,"samples":times.len(),"channels":bones.len()*3,"midpoint_changed_bones":changed,"max_trs_reconstruction_residual":max_residual,"event_count":animation.events.len()}));
            clip_meta.insert((*name).into(), json!(name));
            clips.push(DecodedClip {
                name: (*name).into(),
                times,
                bones: tracks,
                events: animation.events.clone(),
            });
        }
    }
    let metadata = json!({"asset_format":"myth-native-v1","bounds":{"min":min,"max":max},"clips":clip_meta,"textures":provenance,"validation":{"vertices":vertices,"triangles":triangles,"primitives":meshes.len(),"bones":bones.len(),"max_normalized_weight_error":max_weight_error,"indices_in_range":true,"finite_geometry":true,"animations":checks},"render_state":{"source_batches_preserved":true,"additive_batches":meshes.iter().filter(|m|m.additive).count(),"animated_material_batches":meshes.iter().filter(|m|m.uv_anim.is_some()||m.rgb_anim.is_some()||m.alpha_anim.is_some()).count()}});
    Ok(DecodedModel {
        meshes,
        textures,
        bones,
        clips,
        metadata,
    })
}
pub(super) fn missing_egg(
    requested: &str,
    role: &str,
    entry: u32,
    display: u32,
    scale: f32,
) -> Result<DecodedModel> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for row in 0..=16 {
        let lat = row as f32 / 16. * std::f32::consts::PI;
        for col in 0..=24 {
            let lon = col as f32 / 24. * std::f32::consts::TAU;
            let n = Vec3::new(lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin());
            positions.push([n.x * 0.8, n.y * 1.2 + 1.2, n.z * 0.8]);
            normals.push(
                Vec3::new(n.x / 0.8, n.y / 1.2, n.z / 0.8)
                    .normalize()
                    .to_array(),
            );
            uvs.push([col as f32 / 24., row as f32 / 16.]);
        }
    }
    for row in 0..16 {
        for col in 0..24 {
            let a = row * 25 + col;
            indices.extend([a, a + 1, a + 25, a + 1, a + 26, a + 25]);
        }
    }
    let mut m = DecodedModel::static_mesh(
        role,
        positions,
        normals,
        uvs,
        indices,
        vec![184, 166, 97, 255],
        [1, 1],
    )?;
    m.metadata["source_m2"] = json!(requested);
    m.metadata["source_missing"] = json!(true);
    m.metadata["presentation_fallback"] =
        json!("Untextured egg ellipsoid; original source file absent from user MPQ chain");
    m.metadata["original_enemy_id"] = json!(entry);
    m.metadata["display_id"] = json!(display);
    m.metadata["world_scale"] = json!(scale);
    Ok(m)
}
