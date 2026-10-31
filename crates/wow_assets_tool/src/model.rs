//! Optional GLB diagnostics over the game's prepared Menilla model payloads.
use anyhow::{ensure, Context, Result};
use benilla_formats::{Chain, GlobalSeqBone, ModelAnimation, ModelBlend, RenderSubmesh, Skeleton};
use glam::{Mat3, Mat4, Quat, Vec3};
use image::ImageEncoder;
use menilla_assets::DecodedModel;
use serde_json::{json, Value};
use std::{collections::HashMap, fs, path::Path};
use survivors_client::assets::content::{model as model_content, wardrobe::MageAppearanceRequest};
const SAMPLE_HZ: f32 = 30.;

pub fn export_models(chain: &mut Chain, out: &Path) -> Result<Value> {
    export_selected_models(chain, out, None)
}
pub fn export_selected_models(
    chain: &mut Chain,
    out: &Path,
    only: Option<&[&str]>,
) -> Result<Value> {
    fs::create_dir_all(out)?;
    let mut values = serde_json::Map::new();
    for (name, model) in model_content::decode_selected_models(chain, only)? {
        let filename = format!("{name}.glb");
        let mut metadata = export_decoded_model(chain, &model, &out.join(&filename))?;
        metadata["glb"] = json!(filename);
        values.insert(name, metadata);
    }
    Ok(Value::Object(values))
}
pub(crate) fn export_mage_loadout(
    chain: &mut Chain,
    out: &Path,
    displays: [u32; 10],
    sheathed: bool,
    show_helmet: bool,
) -> Result<Value> {
    fs::create_dir_all(out)?;
    let model = model_content::decode_mage_appearance(
        chain,
        MageAppearanceRequest {
            display_ids: displays,
            weapon_sheathed: sheathed,
            show_helmet,
        },
    )?;
    let mut metadata = export_decoded_model(chain, &model, &out.join("mage.glb"))?;
    metadata["glb"] = json!("mage.glb");
    Ok(metadata)
}
pub fn export_static_model(chain: &mut Chain, source: &str, destination: &Path) -> Result<Value> {
    let model = model_content::decode_static_model(chain, source)?;
    export_decoded_static_model(chain, &model, destination)
}
pub fn export_pickup_models(chain: &mut Chain, out: &Path) -> Result<Value> {
    fs::create_dir_all(out)?;
    let mut values = serde_json::Map::new();
    for (name, model) in model_content::decode_pickup_models(chain)? {
        let filename = format!("{name}.glb");
        let mut metadata = export_decoded_model(chain, &model, &out.join(&filename))?;
        metadata["glb"] = json!(filename);
        values.insert(name, metadata);
    }
    Ok(Value::Object(values))
}
struct Rig {
    skeleton: Skeleton,
    globals: Vec<GlobalSeqBone>,
    clips: Vec<(String, ModelAnimation)>,
    hierarchical: bool,
}

fn axes(v: [f32; 3]) -> [f32; 3] {
    [-v[1], v[2], -v[0]]
}

#[cfg(test)]
fn model_path(source: &str) -> String {
    let path = source.replace('/', "\\");
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mdx") || lower.ends_with(".mdl") {
        format!("{}.m2", &path[..path.len() - 4])
    } else {
        path
    }
}

fn basis() -> Mat4 {
    Mat4::from_cols_array(&[
        0., 0., -1., 0., -1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 1.,
    ])
}

#[derive(Default)]
struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    samplers: Vec<Value>,
    materials: Vec<Value>,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    skins: Vec<Value>,
    animations: Vec<Value>,
}

impl Glb {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut v = json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()});
        if let Some(target) = target {
            v["target"] = json!(target);
        }
        let id = self.views.len();
        self.views.push(v);
        id
    }

    fn f32<const N: usize>(
        &mut self,
        values: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
        bounds: bool,
    ) -> Result<usize> {
        ensure!(!values.is_empty(), "empty {kind} accessor");
        ensure!(
            values.iter().flatten().all(|v| v.is_finite()),
            "non-finite {kind} accessor"
        );
        let bytes: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = self.view(&bytes, target);
        let mut acc =
            json!({"bufferView":view,"componentType":5126,"count":values.len(),"type":kind});
        if bounds {
            let mut min = vec![f32::INFINITY; N];
            let mut max = vec![f32::NEG_INFINITY; N];
            for value in values {
                for k in 0..N {
                    min[k] = min[k].min(value[k]);
                    max[k] = max[k].max(value[k]);
                }
            }
            acc["min"] = json!(min);
            acc["max"] = json!(max);
        }
        let id = self.accessors.len();
        self.accessors.push(acc);
        Ok(id)
    }

    fn u32(&mut self, values: &[u32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34963));
        let id = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":5125,"count":values.len(),"type":"SCALAR"}),
        );
        id
    }

    fn joints(&mut self, values: &[[u16; 4]]) -> usize {
        let bytes: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = self.view(&bytes, Some(34962));
        let id = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":5123,"count":values.len(),"type":"VEC4"}),
        );
        id
    }

    fn save(&mut self, destination: &Path) -> Result<()> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut document = json!({
            "asset":{"version":"2.0","generator":"Myth local WoW adapter; benilla-formats parsers"},
            "scene":0,"scenes":[{"nodes":[0]}],"nodes":self.nodes,"meshes":self.meshes,
            "materials":self.materials,"images":self.images,"textures":self.textures,"samplers":self.samplers,
            "buffers":[{"byteLength":self.bin.len()}],"bufferViews":self.views,"accessors":self.accessors,
            "extras":{"coordinate_system":"WoW(x,y,z) to Myth(-y,z,-x)","asset_origin":"local client archives; no art redistribution"}
        });
        if !self.skins.is_empty() {
            document["skins"] = json!(self.skins);
        }
        if !self.animations.is_empty() {
            document["animations"] = json!(self.animations);
        }
        if self.materials.iter().any(|m| m["extensions"].is_object()) {
            document["extensionsUsed"] = json!(["KHR_materials_unlit"]);
        }
        let mut json_bytes = serde_json::to_vec(&document)?;
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let length = 12 + 8 + json_bytes.len() + 8 + self.bin.len();
        ensure!(length <= u32::MAX as usize, "GLB too large");
        let mut output = Vec::with_capacity(length);
        output.extend_from_slice(b"glTF");
        output.extend_from_slice(&2u32.to_le_bytes());
        output.extend_from_slice(&(length as u32).to_le_bytes());
        output.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        output.extend_from_slice(b"JSON");
        output.extend_from_slice(&json_bytes);
        output.extend_from_slice(&(self.bin.len() as u32).to_le_bytes());
        output.extend_from_slice(b"BIN\0");
        output.extend_from_slice(&self.bin);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(destination, output)?;
        Ok(())
    }
}

fn write_model_with_textures(
    chain: &mut Chain,
    meshes: &[RenderSubmesh],
    rig: Option<&Rig>,
    destination: &Path,
    overrides: &HashMap<String, benilla_formats::BlpMipChain>,
) -> Result<Value> {
    ensure!(!meshes.is_empty(), "no source geometry");
    let mut glb = Glb::default();
    glb.nodes.push(json!({"name":"model_root","children":[]}));
    let mut children = Vec::new();
    let mut texture_cache = HashMap::<String, usize>::new();
    let mut provenance = Vec::new();
    let mut primitives = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut vertex_count = 0usize;
    let mut triangle_count = 0usize;
    let mut max_weight_error = 0.0f32;
    for (batch, mesh) in meshes.iter().enumerate() {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        ensure!(
            mesh.indices.len() % 3 == 0
                && mesh
                    .indices
                    .iter()
                    .all(|i| (*i as usize) < mesh.positions.len()),
            "batch {batch}: invalid triangle lookup"
        );
        ensure!(
            mesh.uvs.len() == mesh.positions.len(),
            "batch {batch}: mismatched UV count"
        );
        ensure!(
            mesh.texture.is_some(),
            "batch {batch}: unfilled texture slot {:?}",
            mesh.skin_slot
        );
        let positions: Vec<_> = mesh.positions.iter().copied().map(axes).collect();
        for p in &positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let mut attributes = json!({
            "POSITION": glb.f32(&positions, "VEC3", Some(34962), true)?,
            "TEXCOORD_0": glb.f32(&mesh.uvs, "VEC2", Some(34962), false)?
        });
        if mesh.normals.len() == positions.len() {
            let normals: Vec<_> = mesh.normals.iter().copied().map(axes).collect();
            attributes["NORMAL"] = json!(glb.f32(&normals, "VEC3", Some(34962), false)?);
        }
        if mesh.vertex_colors.len() == positions.len() {
            attributes["COLOR_0"] =
                json!(glb.f32(&mesh.vertex_colors, "VEC4", Some(34962), false)?);
        }
        if let Some(rig) = rig {
            ensure!(
                mesh.joints.len() == positions.len() && mesh.weights.len() == positions.len(),
                "batch {batch}: missing skin weights"
            );
            let mut weights = mesh.weights.clone();
            for (joints, weights) in mesh.joints.iter().zip(weights.iter_mut()) {
                for (joint, weight) in joints.iter().zip(weights.iter()) {
                    ensure!(
                        (*joint as usize) < rig.skeleton.bones.len() || *weight == 0.,
                        "invalid joint index {joint}"
                    );
                    ensure!(weight.is_finite() && *weight >= 0., "invalid weight");
                }
                let sum: f32 = weights.iter().sum();
                ensure!(sum > 0., "weightless vertex");
                for w in weights.iter_mut() {
                    *w /= sum;
                }
                max_weight_error = max_weight_error.max((weights.iter().sum::<f32>() - 1.).abs());
            }
            // Unused lanes must also contain valid joint indices for strict loaders.
            let joints: Vec<_> = mesh
                .joints
                .iter()
                .map(|j| {
                    j.map(|x| {
                        if (x as usize) < rig.skeleton.bones.len() {
                            x
                        } else {
                            0
                        }
                    })
                })
                .collect();
            attributes["JOINTS_0"] = json!(glb.joints(&joints));
            attributes["WEIGHTS_0"] = json!(glb.f32(&weights, "VEC4", Some(34962), false)?);
        }
        let source_texture = mesh.texture.as_ref().unwrap();
        let key = format!(
            "{}:additive={}",
            source_texture.to_ascii_lowercase(),
            mesh.additive
        );
        let image_id = if let Some(id) = texture_cache.get(&key) {
            *id
        } else {
            let (width, height, mut rgba, source_bytes, source_archive) =
                if let Some(texture) = overrides.get(source_texture) {
                    let texture = texture.clone().into_rgba8();
                    (
                        texture.width,
                        texture.height,
                        texture
                            .mips
                            .first()
                            .context("composite missing level zero")?
                            .clone(),
                        None,
                        None,
                    )
                } else {
                    let blp = chain
                        .read(source_texture)
                        .with_context(|| format!("decoding {source_texture}"))?;
                    let decoded = benilla_blp::decode(&blp)?;
                    let mip = decoded.mips.first().context("BLP missing level zero")?;
                    (
                        decoded.width,
                        decoded.height,
                        mip.rgba.clone(),
                        Some(blp.len()),
                        chain
                            .find_file_archive(source_texture)
                            .map(|p| p.display().to_string()),
                    )
                };
            if mesh.additive {
                // glTF's ordinary BLEND cannot express WoW Add. Preserve the
                // glow's colour contribution while giving its black background
                // zero opacity; the darkening difference is recorded below.
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    let value = pixel[0].max(pixel[1]).max(pixel[2]) as u32;
                    pixel[3] = ((pixel[3] as u32 * value + 127) / 255) as u8;
                    for c in &mut pixel[..3] {
                        *c = (*c as u32 * 255 + value / 2)
                            .checked_div(value)
                            .unwrap_or(0)
                            .min(255) as u8;
                    }
                }
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png).write_image(
                &rgba,
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )?;
            let view = glb.view(&png, None);
            let id = glb.images.len();
            glb.images
                .push(json!({"name":source_texture,"bufferView":view,"mimeType":"image/png"}));
            provenance.push(json!({"source_blp":source_texture,"source_archive":source_archive,"source_bytes":source_bytes,"width":width,"height":height,"embedded_png_bytes":png.len(),"composited":overrides.contains_key(source_texture)}));
            texture_cache.insert(key, id);
            id
        };
        let sampler_id = glb.samplers.len();
        glb.samplers.push(json!({"magFilter":9729,"minFilter":9987,"wrapS":if mesh.wrap_x {10497}else{33071},"wrapT":if mesh.wrap_y {10497}else{33071}}));
        let texture_id = glb.textures.len();
        glb.textures
            .push(json!({"source":image_id,"sampler":sampler_id}));
        let mut material = json!({"name":format!("batch_{batch}_geoset_{}",mesh.geoset_id),"pbrMetallicRoughness":{"baseColorTexture":{"index":texture_id},"metallicFactor":0.,"roughnessFactor":1.},"doubleSided":mesh.two_sided,
            "alphaMode":match mesh.blend {ModelBlend::Opaque=>"OPAQUE",ModelBlend::AlphaTest=>"MASK",_=>"BLEND"},
            "extras":{"source_blend":format!("{:?}",mesh.blend),"source_additive":mesh.additive,"geoset_id":mesh.geoset_id}});
        if mesh.blend == ModelBlend::AlphaTest {
            material["alphaCutoff"] = json!(0.5);
        }
        if mesh.emissive {
            material["extensions"] = json!({"KHR_materials_unlit":{}});
        }
        let material_id = glb.materials.len();
        glb.materials.push(material);
        primitives.push(json!({"attributes":attributes,"indices":glb.u32(&mesh.indices),"material":material_id,"mode":4}));
        vertex_count += positions.len();
        triangle_count += mesh.indices.len() / 3;
    }
    ensure!(!primitives.is_empty(), "no nonempty primitive");
    glb.meshes
        .push(json!({"name":"imported_geometry","primitives":primitives}));
    let mesh_node = glb.nodes.len();
    let mut node = json!({"name":"skinned_mesh","mesh":0});
    if rig.is_some() {
        node["skin"] = json!(0);
    }
    glb.nodes.push(node);
    children.push(mesh_node);
    let mut clips = serde_json::Map::new();
    let mut animation_checks = Vec::new();
    if let Some(rig) = rig {
        let mut joint_nodes = Vec::new();
        for (i, bone) in rig.skeleton.bones.iter().enumerate() {
            let index = glb.nodes.len();
            joint_nodes.push(index);
            if !rig.hierarchical || bone.parent < 0 {
                children.push(index);
            }
            let pivot = Vec3::from(bone.pivot)
                - if rig.hierarchical && bone.parent >= 0 {
                    Vec3::from(rig.skeleton.bones[bone.parent as usize].pivot)
                } else {
                    Vec3::ZERO
                };
            glb.nodes.push(json!({"name":format!("m2_bone_{i}"),"translation":axes(pivot.to_array()),"extras":{"m2_parent":bone.parent,"m2_key_bone":bone.key_bone,"baked_model_space":!rig.hierarchical}}));
        }
        if rig.hierarchical {
            for (i, bone) in rig.skeleton.bones.iter().enumerate() {
                if bone.parent >= 0 {
                    let parent = joint_nodes[bone.parent as usize];
                    if glb.nodes[parent]["children"].is_null() {
                        glb.nodes[parent]["children"] = json!([]);
                    }
                    glb.nodes[parent]["children"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(joint_nodes[i]));
                }
            }
        }
        let inverse: Vec<_> = rig
            .skeleton
            .bones
            .iter()
            .map(|b| Mat4::from_translation(-Vec3::from(axes(b.pivot))).to_cols_array())
            .collect();
        let inverse_accessor = glb.f32(&inverse, "MAT4", None, false)?;
        glb.skins.push(json!({"name":"M2_flat_baked_rig","joints":joint_nodes,"inverseBindMatrices":inverse_accessor,"skeleton":0}));
        for (name, animation) in &rig.clips {
            animation_checks.push(export_animation(
                &mut glb,
                rig,
                name,
                animation,
                &joint_nodes,
            )?);
            clips.insert(name.clone(), json!(name));
        }
    }
    glb.nodes[0]["children"] = json!(children);
    glb.save(destination)?;
    Ok(
        json!({"glb":destination.file_name().and_then(|s|s.to_str()),"bounds":{"min":min,"max":max},"clips":clips,
        "textures":provenance,"validation":{"vertices":vertex_count,"triangles":triangle_count,"primitives":glb.materials.len(),"bones":rig.map(|r|r.skeleton.bones.len()).unwrap_or(0),"max_normalized_weight_error":max_weight_error,"indices_in_range":true,"finite_geometry":true,"animations":animation_checks},
        "limitations":{"additive_materials_approximated_as_alpha_blend":meshes.iter().filter(|m|m.additive).count(),"animated_uv_or_tint_batches":meshes.iter().filter(|m|m.uv_anim.is_some()||m.rgb_anim.is_some()||m.alpha_anim.is_some()).count()}}),
    )
}

fn export_animation(
    glb: &mut Glb,
    rig: &Rig,
    name: &str,
    animation: &ModelAnimation,
    joints: &[usize],
) -> Result<Value> {
    let steps = (animation.duration * SAMPLE_HZ).ceil().max(1.) as usize;
    let times: Vec<[f32; 1]> = (0..=steps)
        .map(|i| [animation.duration * i as f32 / steps as f32])
        .collect();
    let input = glb.f32(&times, "SCALAR", None, true)?;
    let mut translations = vec![Vec::<[f32; 3]>::new(); joints.len()];
    let mut rotations = vec![Vec::<[f32; 4]>::new(); joints.len()];
    let mut scales = vec![Vec::<[f32; 3]>::new(); joints.len()];
    let mut max_residual = 0.0f32;
    let c = basis();
    let ci = c.inverse();
    for time in &times {
        let pose = sample_pose(&rig.skeleton, &rig.globals, animation, time[0])?;
        for (i, mat) in pose.iter().enumerate() {
            let parent = rig.skeleton.bones[i].parent;
            let local = if rig.hierarchical && parent >= 0 {
                pose[parent as usize].inverse() * *mat
            } else {
                *mat
            };
            let converted = c * local * ci;
            let previous = rotations[i].last().copied().map(Quat::from_array);
            let (scale, mut rotation, translation) = decompose_safe(converted, previous);
            rotation = rotation.normalize();
            ensure!(
                scale.is_finite() && rotation.is_finite() && translation.is_finite(),
                "nonfinite {name} bone {i}"
            );
            if let Some(previous) = rotations[i].last() {
                if rotation.dot(Quat::from_array(*previous)) < 0. {
                    rotation = -rotation;
                }
            }
            let rebuilt = Mat4::from_scale_rotation_translation(scale, rotation, translation);
            let residual = rebuilt
                .to_cols_array()
                .iter()
                .zip(converted.to_cols_array())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            max_residual = max_residual.max(residual);
            translations[i].push(translation.to_array());
            rotations[i].push(rotation.to_array());
            scales[i].push(scale.to_array());
        }
    }
    ensure!(
        max_residual < 0.002,
        "{name}: unsupported affine shear residual {max_residual}"
    );
    let changed = translations
        .iter()
        .zip(&rotations)
        .zip(&scales)
        .filter(|((t, r), s)| {
            let middle = t.len() / 2;
            t[0].iter()
                .zip(t[middle])
                .any(|(a, b)| (a - b).abs() > 1e-4)
                || Quat::from_array(r[0])
                    .dot(Quat::from_array(r[middle]))
                    .abs()
                    < 0.99999
                || s[0]
                    .iter()
                    .zip(s[middle])
                    .any(|(a, b)| (a - b).abs() > 1e-4)
        })
        .count();
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for i in 0..joints.len() {
        for (path, output) in [
            (
                "translation",
                glb.f32(&translations[i], "VEC3", None, false)?,
            ),
            ("rotation", glb.f32(&rotations[i], "VEC4", None, false)?),
            ("scale", glb.f32(&scales[i], "VEC3", None, false)?),
        ] {
            let sampler = samplers.len();
            samplers.push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
            channels.push(json!({"sampler":sampler,"target":{"node":joints[i],"path":path}}));
        }
    }
    glb.animations.push(json!({"name":name,"samplers":samplers,"channels":channels,"extras":{"m2_animation_id":animation.anim_id,"m2_sequence_index":animation.seq_index,"move_speed":animation.move_speed,"blend_time":animation.blend_time,"looping":animation.looping,"sample_hz":SAMPLE_HZ}}));
    Ok(
        json!({"name":name,"animation_id":animation.anim_id,"sequence_index":animation.seq_index,"move_speed":animation.move_speed,"blend_time":animation.blend_time,"looping":animation.looping,"duration":animation.duration,"samples":times.len(),"channels":joints.len()*3,"midpoint_changed_bones":changed,"max_trs_reconstruction_residual":max_residual}),
    )
}

// Eyelid and hidden attachment tracks deliberately author zero scale. glam's
// regular decomposition divides by it; reconstruct the missing frame axis from
// the remaining axes (or the previous orientation when the whole frame vanishes).
fn decompose_safe(mat: Mat4, previous: Option<Quat>) -> (Vec3, Quat, Vec3) {
    let cols = [
        mat.x_axis.truncate(),
        mat.y_axis.truncate(),
        mat.z_axis.truncate(),
    ];
    let mut scales = [cols[0].length(), cols[1].length(), cols[2].length()];
    if scales.iter().all(|s| *s > 1e-8) {
        return mat.to_scale_rotation_translation();
    }
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let present: Vec<_> = (0..3).filter(|i| scales[*i] > 1e-8).collect();
    for &i in &present {
        axes[i] = cols[i] / scales[i];
    }
    let rotation = match present.as_slice() {
        [] => previous.unwrap_or(Quat::IDENTITY),
        [a, b] => {
            let missing = 3 - a - b;
            axes[missing] = match missing {
                0 => axes[1].cross(axes[2]),
                1 => axes[2].cross(axes[0]),
                _ => axes[0].cross(axes[1]),
            }
            .normalize_or_zero();
            Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize()
        }
        [a] => {
            let before = Mat3::from_quat(previous.unwrap_or(Quat::IDENTITY));
            let next = (a + 1) % 3;
            let last = (a + 2) % 3;
            let candidate = before.col(next);
            let projected = candidate - axes[*a] * candidate.dot(axes[*a]);
            axes[next] = if projected.length_squared() > 1e-8 {
                projected.normalize()
            } else {
                axes[*a].any_orthonormal_vector()
            };
            axes[last] = axes[*a].cross(axes[next]).normalize();
            Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize()
        }
        _ => unreachable!(),
    };
    for s in &mut scales {
        if *s < 1e-8 {
            *s = 0.;
        }
    }
    (Vec3::from(scales), rotation, mat.w_axis.truncate())
}

fn sample_pose(
    skeleton: &Skeleton,
    globals: &[GlobalSeqBone],
    animation: &ModelAnimation,
    time: f32,
) -> Result<Vec<Mat4>> {
    let mut locals = menilla_assets::source_pose::sample_locals(skeleton, animation, time);
    menilla_assets::source_pose::apply_globals(&mut locals, globals, time);
    menilla_assets::source_pose::compose(skeleton, &locals)
}

/// Diagnostic export of the canonical payload, including its typed source rig.
fn export_decoded_model(
    chain: &mut Chain,
    model: &DecodedModel,
    destination: &Path,
) -> Result<Value> {
    let mut meshes = model.meshes.clone();
    for mesh in &mut meshes {
        for p in &mut mesh.positions {
            *p = [-p[2], -p[0], p[1]];
        }
        for n in &mut mesh.normals {
            *n = [-n[2], -n[0], n[1]];
        }
    }
    let overrides = model
        .textures
        .iter()
        .map(|(name, texture)| {
            (
                name.clone(),
                benilla_formats::BlpMipChain {
                    width: texture.width,
                    height: texture.height,
                    texels: benilla_formats::BlpTexels::Rgba8Unorm,
                    mips: texture.mips.clone(),
                },
            )
        })
        .collect();
    let rig = model.source_rig.as_ref().map(|source| {
        let mut clips = Vec::new();
        if let Some(bindings) = model.metadata["animation_bindings"].as_object() {
            for (name, binding) in bindings {
                if let Some(slot) = binding["sequence_index"].as_u64() {
                    if let Some(animation) = source
                        .animations
                        .iter()
                        .find(|a| a.seq_index == slot as usize)
                    {
                        clips.push((name.clone(), animation.as_ref().clone()));
                    }
                }
            }
        }
        if clips.is_empty() {
            for animation in source.animations.iter() {
                let name = source
                    .names
                    .get(&animation.seq_index)
                    .cloned()
                    .unwrap_or_else(|| format!("source_seq_{}", animation.seq_index));
                clips.push((name, animation.as_ref().clone()));
            }
        }
        Rig {
            skeleton: source.skeleton.clone(),
            globals: source.globals.clone(),
            clips,
            hierarchical: true,
        }
    });
    let diagnostic =
        write_model_with_textures(chain, &meshes, rig.as_ref(), destination, &overrides)?;
    let mut metadata = model.metadata.clone();
    metadata["diagnostic_export"] = diagnostic;
    Ok(metadata)
}
pub fn export_decoded_static_model(
    chain: &mut Chain,
    model: &DecodedModel,
    destination: &Path,
) -> Result<Value> {
    ensure!(
        model.bones.is_empty(),
        "static diagnostic exporter does not accept animated models"
    );
    export_decoded_model(chain, model, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use benilla_formats::ParentArm;
    use benilla_formats::{
        load_creature_catalog, parse_m2_animations, parse_m2_global_sequence_bones,
        parse_m2_playable_animation_lookup, parse_m2_skeleton,
    };
    use menilla_assets::model_prepare::{
        requires_live_palette, skeleton_metadata as skeleton_provenance,
    };
    #[test]
    fn parent_frame_flags_require_live_affine_even_without_billboards() {
        let mut skeleton = Skeleton {
            bones: vec![benilla_formats::SkeletonBone {
                parent: -1,
                pivot: [0.; 3],
                key_bone: -1,
                billboard: None,
                parent_arm: None,
            }],
        };
        assert!(!requires_live_palette(&skeleton));
        for flags in 1..8 {
            skeleton.bones[0].parent_arm = ParentArm::from_bone_flags(flags);
            assert!(requires_live_palette(&skeleton), "source flags {flags}");
        }
        skeleton.bones[0].parent_arm = None;
        skeleton.bones[0].billboard = Some(benilla_formats::BillboardKind::Spherical);
        assert!(requires_live_palette(&skeleton));
    }

    #[test]
    fn axes_preserve_handedness_and_animation_pivots() {
        let c = basis();
        assert!((c.determinant() - 1.).abs() < 1e-6);
        assert_eq!(axes([1., 2., 3.]), [-2., 3., -1.]);
        let pivot = Vec3::new(2., 3., 4.);
        let local = Mat4::from_translation(pivot) * Mat4::from_quat(Quat::from_rotation_z(0.7));
        let skin = local * Mat4::from_translation(-pivot);
        assert!(skin.transform_point3(pivot).abs_diff_eq(pivot, 1e-5));
        let imported =
            c * local * c.inverse() * Mat4::from_translation(-Vec3::from(axes(pivot.to_array())));
        let p = Vec3::new(3., 2., 1.);
        assert!(imported
            .transform_point3(c.transform_point3(p))
            .abs_diff_eq(c.transform_point3(skin.transform_point3(p)), 1e-5));
    }

    #[test]
    fn authored_zero_scale_keeps_finite_skin_frames() {
        let rotation = Quat::from_euler(glam::EulerRot::XYZ, 0.31, -0.72, 1.2);
        for scale in [
            Vec3::new(0., 1., 1.),
            Vec3::new(1., 0., 1.),
            Vec3::new(1., 1., 0.),
            Vec3::new(0., 0., 1.),
            Vec3::ZERO,
        ] {
            let source = Mat4::from_scale_rotation_translation(scale, rotation, Vec3::ONE);
            let (s, q, t) = decompose_safe(source, Some(rotation));
            assert!(s.is_finite() && q.is_finite() && t.is_finite());
            let rebuilt = Mat4::from_scale_rotation_translation(s, q, t);
            assert!(source.abs_diff_eq(rebuilt, 1e-5));
        }
    }

    #[test]
    #[ignore = "requires the local read-only Azeroth Survivors Data install"]
    fn real_human_mage_has_authored_running_landing_and_complete_locomotion() {
        let data = std::env::var_os("WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let mut chain = Chain::open(&data).unwrap();
        let catalog = load_creature_catalog(&mut chain).unwrap();
        let create = benilla_formats::CharCreateCatalog::load(&mut chain).unwrap();
        let display = create.body_display(1, 1).unwrap();
        assert_eq!(display, 50);
        let source = model_path(&catalog.model(display).unwrap().model_path);
        assert_eq!(source, r"Character\Human\Female\HumanFemale.m2");
        let bytes = chain.read(&source).unwrap();
        let playable = parse_m2_playable_animation_lookup(&bytes).unwrap();
        let clips = parse_m2_animations(&bytes);
        let skeleton = parse_m2_skeleton(&bytes).unwrap();
        let globals = parse_m2_global_sequence_bones(&bytes);
        // This playable body authors its own running-landing sequence and sprint;
        // retaining the removed NPC's Run fallback would lose their actual poses.
        for (requested, resolved) in [
            (37, 37),
            (38, 38),
            (39, 39),
            (187, 187),
            (40, 40),
            (13, 13),
            (11, 11),
            (12, 12),
            (143, 143),
        ] {
            assert_eq!(playable[requested].resolved_id, resolved);
            assert_eq!(playable[requested].dir_flags, 0);
            let clip = clips.iter().find(|a| a.anim_id == resolved).unwrap();
            assert!(clip.duration > 0. && clip.blend_time >= 0.);
            let pose = sample_pose(&skeleton, &globals, clip, clip.duration * 0.5).unwrap();
            assert_eq!(pose.len(), skeleton.bones.len());
            assert!(pose.iter().all(|m| m.is_finite()));
        }
        assert_eq!(
            clips.iter().find(|a| a.anim_id == 13).unwrap().move_speed,
            2.5
        );
        for id in [11, 12] {
            let clip = clips.iter().find(|a| a.anim_id == id).unwrap();
            assert!((clip.duration - 0.5).abs() < 1e-6);
        }
        let land = clips.iter().find(|a| a.anim_id == 187).unwrap();
        let run = clips.iter().find(|a| a.anim_id == 5).unwrap();
        assert_ne!(land.seq_index, run.seq_index);
        assert!(!land.looping && run.looping);
        assert!((land.duration - 0.833).abs() < 1e-5);
        assert_eq!(skeleton_provenance(&skeleton)["upper_body_root"], 21);
    }
}
