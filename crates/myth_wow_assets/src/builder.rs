//! Native resource construction: this module does not read a file or encode a GLB.
use anyhow::{Context, Result, anyhow, ensure};
use benilla_formats::ModelBlend;
use glam::{Affine3A, Vec3, Vec4};
use myth::resources::material::MaterialSettings;
use myth::{
    animation::{
        AnimationClip, AnimationEvent, InterpolationMode, KeyframeTrack, TargetPath, Track,
        TrackData, TrackMeta,
    },
    assets::{
        AssetServer, AssetStorage, GeometryHandle, ImageHandle, MaterialHandle, Prefab,
        PrefabHandle, PrefabNode, PrefabSkeleton, SharedPrefab, TextureHandle,
    },
    resources::{
        AlphaMode, Attribute, ColorSpace, Geometry, Image, ImageDimension, Material, Mesh,
        PhysicalMaterial, PixelFormat, Side, Texture, TextureSampler, UnlitMaterial,
    },
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use wow_import::DecodedModel;

/// A scene must keep this lease until all nodes using the appearance are removed.
#[derive(Clone)]
pub struct PublishedModel {
    pub handle: PrefabHandle,
    _lease: Arc<PublishedResources>,
}
impl std::fmt::Debug for PublishedModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublishedModel")
            .field("handle", &self.handle)
            .finish()
    }
}
struct PublishedResources {
    prefabs: Weak<AssetStorage<PrefabHandle, SharedPrefab>>,
    geometry_store: Weak<AssetStorage<GeometryHandle, Geometry>>,
    material_store: Weak<AssetStorage<MaterialHandle, Material>>,
    image_store: Weak<AssetStorage<ImageHandle, Image>>,
    texture_store: Weak<AssetStorage<TextureHandle, Texture>>,
    handle: Option<PrefabHandle>,
    geometries: Vec<GeometryHandle>,
    materials: Vec<MaterialHandle>,
    images: Vec<ImageHandle>,
    textures: Vec<TextureHandle>,
    permanent: bool,
}
impl PublishedResources {
    fn new(assets: &AssetServer) -> Self {
        Self {
            prefabs: Arc::downgrade(&assets.prefabs),
            geometry_store: Arc::downgrade(&assets.geometries),
            material_store: Arc::downgrade(&assets.materials),
            image_store: Arc::downgrade(&assets.images),
            texture_store: Arc::downgrade(&assets.textures),
            handle: None,
            geometries: vec![],
            materials: vec![],
            images: vec![],
            textures: vec![],
            permanent: false,
        }
    }
}
impl Drop for PublishedResources {
    fn drop(&mut self) {
        if self.permanent {
            return;
        }
        if let (Some(store), Some(handle)) = (self.prefabs.upgrade(), self.handle) {
            store.remove(handle);
        }
        if let Some(store) = self.geometry_store.upgrade() {
            for &handle in &self.geometries {
                store.remove(handle);
            }
        }
        if let Some(store) = self.material_store.upgrade() {
            for &handle in &self.materials {
                store.remove(handle);
            }
        }
        if let Some(store) = self.texture_store.upgrade() {
            for &handle in &self.textures {
                store.remove(handle);
            }
        }
        if let Some(store) = self.image_store.upgrade() {
            for &handle in &self.images {
                store.remove(handle);
            }
        }
    }
}
struct PublishedAppearance {
    key: String,
    lease: Weak<PublishedResources>,
}
static APPEARANCES: OnceLock<Mutex<Vec<PublishedAppearance>>> = OnceLock::new();

/// Static package resources live for the AssetServer's lifetime. Reuse the
/// returned handle through the package cache instead of publishing per instance.
pub fn publish_model(assets: &AssetServer, model: &DecodedModel) -> Result<PrefabHandle> {
    let mut resources = publish_uncached(assets, model)?;
    resources.permanent = true;
    Ok(resources.handle.expect("published prefab"))
}
/// Region-owned resources. Retain the lease while any scene uses the prefab;
/// evicting a decoded map can then reclaim its geometry/materials/textures too.
pub fn publish_model_scoped(assets: &AssetServer, model: &DecodedModel) -> Result<PublishedModel> {
    let resources = Arc::new(publish_uncached(assets, model)?);
    Ok(PublishedModel {
        handle: resources.handle.expect("published prefab"),
        _lease: resources,
    })
}
/// Appearance resources are shared across world/preview/portrait and reclaimed
/// after their final scene lease is dropped. The cache itself holds no strong references.
pub fn publish_appearance(
    assets: &AssetServer,
    appearance: &crate::NativeAppearance,
) -> Result<PublishedModel> {
    let mut cache = APPEARANCES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map_err(|_| anyhow!("native publication cache poisoned"))?;
    cache.retain(|entry| entry.lease.strong_count() > 0);
    if let Some(lease) = cache
        .iter()
        .filter(|entry| entry.key == appearance.key)
        .filter_map(|entry| entry.lease.upgrade())
        .find(|lease| lease.prefabs.ptr_eq(&Arc::downgrade(&assets.prefabs)))
    {
        return Ok(PublishedModel {
            handle: lease.handle.expect("published prefab"),
            _lease: lease,
        });
    }
    let resources = Arc::new(publish_uncached(assets, &appearance.decoded)?);
    let handle = resources.handle.expect("published prefab");
    cache.push(PublishedAppearance {
        key: appearance.key.clone(),
        lease: Arc::downgrade(&resources),
    });
    Ok(PublishedModel {
        handle,
        _lease: resources,
    })
}
fn publish_uncached(assets: &AssetServer, model: &DecodedModel) -> Result<PublishedResources> {
    let mut resources = PublishedResources::new(assets);
    ensure!(!model.meshes.is_empty(), "empty native model");
    let mut prefab = Prefab::new();
    let mut root = PrefabNode::new();
    root.name = Some("model_root".into());
    prefab.nodes.push(root);
    prefab.root_indices.push(0);
    let mut images = HashMap::new();
    let mut textures = HashMap::new();
    for (batch, m) in model.meshes.iter().enumerate() {
        let billboard = m.billboard.as_ref().filter(|_| !model.bones.is_empty());
        ensure!(
            !m.welded_billboard || model.bones.iter().any(|bone| bone.billboard.is_some()),
            "welded billboard skin has no source billboard bone"
        );
        ensure!(
            !m.positions.is_empty() && m.indices.iter().all(|&i| (i as usize) < m.positions.len()),
            "invalid native mesh indices"
        );
        let source_surface = crate::surface_material::uses_source_surface(m);
        let compatibility_additive = m.additive && !source_surface;
        let texture = if let Some(name) = m.texture.as_deref() {
            // Identical authored bytes can be shared, but the source shader
            // reads raw gamma values while the remaining PBR route decodes
            // sRGB. Cache the view policy as well as its sampler.
            let texture_key = (
                name.to_owned(),
                m.wrap_x,
                m.wrap_y,
                compatibility_additive,
                source_surface,
            );
            let texture = if let Some(h) = textures.get(&texture_key) {
                *h
            } else {
                let image_key = (name.to_owned(), compatibility_additive);
                let image = if let Some(h) = images.get(&image_key) {
                    *h
                } else {
                    let source = model
                        .textures
                        .get(name)
                        .with_context(|| format!("missing native image {name}"))?;
                    ensure!(!source.mips.is_empty(), "empty native image {name}");
                    let mut bytes = Vec::new();
                    for (level, mip) in source.mips.iter().enumerate() {
                        let width = (source.width >> level).max(1);
                        let height = (source.height >> level).max(1);
                        ensure!(
                            mip.len() == width as usize * height as usize * 4,
                            "bad RGBA mip {name}/{level}"
                        );
                        let start = bytes.len();
                        bytes.extend_from_slice(mip);
                        if compatibility_additive {
                            // Explicit compatibility mapping until native additive pipeline exists.
                            for p in bytes[start..].as_chunks_mut::<4>().0 {
                                let v = u32::from(p[0].max(p[1]).max(p[2]));
                                p[3] = ((u32::from(p[3]) * v + 127) / 255) as u8;
                                for c in &mut p[..3] {
                                    *c = (u32::from(*c) * 255 + v / 2)
                                        .checked_div(v)
                                        .unwrap_or(0)
                                        .min(255) as u8;
                                }
                            }
                        }
                    }
                    let mut image = Image::new(
                        source.width,
                        source.height,
                        1,
                        ImageDimension::D2,
                        PixelFormat::Rgba8Unorm,
                        Some(bytes),
                    );
                    image.mip_level_count = source.mips.len() as u32;
                    let h = assets.images.add(image);
                    resources.images.push(h);
                    images.insert(image_key, h);
                    h
                };
                let mut texture = Texture::new_2d(Some(name), image);
                if source_surface {
                    texture.color_space = ColorSpace::Linear;
                }
                texture.sampler = TextureSampler::default();
                texture.sampler.address_mode_u = if m.wrap_x {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                };
                texture.sampler.address_mode_v = if m.wrap_y {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                };
                // Authored mips are uploaded directly. Single-level composites request engine generation.
                texture.generate_mipmaps = model.textures[name].mips.len() == 1;
                let h = assets.textures.add(texture);
                resources.textures.push(h);
                textures.insert(texture_key, h);
                h
            };
            Some(texture)
        } else {
            ensure!(
                m.char_slot.is_none() && m.skin_slot.is_none() && !m.icon_slot,
                "native mesh texture unresolved"
            );
            // Preserve the source's unbound replaceable stage. An absent
            // image uses the material's default sampler, as in benilla.
            None
        };
        let settings = MaterialSettings {
            // Source AlphaKey is a hard cutoff, not an MSAA smoothstep.
            alpha_to_coverage: false,
            alpha_mode: if m.additive {
                AlphaMode::Blend
            } else {
                match m.blend {
                    ModelBlend::Opaque => AlphaMode::Opaque,
                    ModelBlend::AlphaTest => AlphaMode::Mask,
                    _ => AlphaMode::Blend,
                }
            },
            side: if m.two_sided {
                Side::Double
            } else {
                Side::Front
            },
            depth_write: !m.no_depth_write,
            depth_test: !m.no_depth_test,
            ..Default::default()
        };
        let mut material: Material = if source_surface {
            let contract =
                crate::model_material::ModelMaterialContract::from_mesh(m, Default::default());
            let mat = crate::surface_material::WowSurfaceMaterial::from_contract(&contract);
            mat.set_map(texture);
            if let Some(stage) = crate::model_material::accepted_stage1(m) {
                let name = stage.texture.as_deref().expect("accepted named stage");
                let source = model
                    .textures
                    .get(name)
                    .with_context(|| format!("missing stage1 image {name}"))?;
                ensure!(!source.mips.is_empty(), "empty stage1 image {name}");
                for (level, mip) in source.mips.iter().enumerate() {
                    ensure!(
                        mip.len()
                            == (source.width >> level).max(1) as usize
                                * (source.height >> level).max(1) as usize
                                * 4,
                        "bad stage1 RGBA mip {name}/{level}"
                    );
                }
                let mut image = Image::new(
                    source.width,
                    source.height,
                    1,
                    ImageDimension::D2,
                    PixelFormat::Rgba8Unorm,
                    Some(source.mips.concat()),
                );
                image.mip_level_count = source.mips.len() as u32;
                let image = assets.images.add(image);
                resources.images.push(image);
                let mut tex = Texture::new_2d(Some(name), image);
                tex.color_space = ColorSpace::Linear;
                tex.sampler.address_mode_u = if stage.wrap_x {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                };
                tex.sampler.address_mode_v = if stage.wrap_y {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                };
                tex.generate_mipmaps = source.mips.len() == 1;
                let tex = assets.textures.add(tex);
                resources.textures.push(tex);
                mat.set_stage1_map(Some(tex));
            }
            Material::new_custom(mat)
        } else if m.emissive || m.interior {
            let mat = UnlitMaterial::new(Vec4::ONE);
            mat.set_map(texture);
            mat.set_alpha_test(crate::material_contract::alpha_test(m));
            *mat.settings_mut() = settings;
            mat.into()
        } else {
            let mat = PhysicalMaterial::new(Vec4::ONE);
            mat.set_map(texture);
            mat.set_roughness(1.);
            mat.set_metalness(0.);
            mat.set_alpha_test(crate::material_contract::alpha_test(m));
            *mat.settings_mut() = settings;
            mat.into()
        };
        material.name = Some(format!("native_batch_{batch}_geoset_{}", m.geoset_id).into());
        let material = assets.materials.add(material);
        resources.materials.push(material);
        let mut geometry = Geometry::new();
        let centered: Vec<[f32; 3]>;
        let positions = if let Some(card) = billboard {
            let pivot = Vec3::new(-card.pivot[1], card.pivot[2], -card.pivot[0]);
            centered = m
                .positions
                .iter()
                .map(|position| (Vec3::from(*position) - pivot).to_array())
                .collect();
            &centered
        } else {
            &m.positions
        };
        geometry.set_attribute(
            "position",
            Attribute::new_planar(positions, wgpu::VertexFormat::Float32x3),
        );
        geometry.set_attribute(
            "uv",
            Attribute::new_planar(&m.uvs, wgpu::VertexFormat::Float32x2),
        );
        geometry.set_indices_u32(&m.indices);
        if m.normals.len() == m.positions.len() {
            geometry.set_attribute(
                "normal",
                Attribute::new_planar(&m.normals, wgpu::VertexFormat::Float32x3),
            );
        } else {
            geometry.compute_vertex_normals();
        }
        if m.vertex_colors.len() == m.positions.len() {
            let colors = crate::material_contract::vertex_colors_for_publication(m);
            geometry.set_attribute(
                "color",
                Attribute::new_planar(colors.as_ref(), wgpu::VertexFormat::Float32x4),
            );
        }
        if !model.bones.is_empty() && billboard.is_none() {
            ensure!(
                m.joints.len() == m.positions.len() && m.weights.len() == m.positions.len(),
                "incomplete native skin streams"
            );
            geometry.set_attribute(
                "joints",
                Attribute::new_planar(&m.joints, wgpu::VertexFormat::Uint16x4),
            );
            geometry.set_attribute(
                "weights",
                Attribute::new_planar(&m.weights, wgpu::VertexFormat::Float32x4),
            );
        }
        let geometry = assets.geometries.add(geometry);
        resources.geometries.push(geometry);
        let mut mesh = Mesh::new(geometry, material);
        mesh.name = format!("native_batch_{batch}");
        let mut node = PrefabNode::new();
        node.name = Some(if let Some(card) = billboard {
            format!("wow_billboard_{:?}_{}_{batch}", card.kind, card.bone)
        } else {
            format!("skinned_mesh_{batch}")
        });
        node.mesh = Some(mesh);
        node.skin_index = (!model.bones.is_empty() && billboard.is_none()).then_some(0);
        if let Some(card) = billboard {
            // The converter's vertices are already Myth-space model coordinates;
            // a rigid card's geometry is centered on its authored source pivot.
            node.transform.position = Vec3::new(-card.pivot[1], card.pivot[2], -card.pivot[0]);
        }
        node.is_split_primitive = true;
        let index = prefab.nodes.len();
        prefab.nodes[0].children_indices.push(index);
        prefab.nodes.push(node);
    }
    if !model.bones.is_empty() {
        let bone_start = prefab.nodes.len();
        for b in &model.bones {
            let mut node = PrefabNode::new();
            node.name = Some(b.name.clone());
            node.transform.position = b.translation;
            prefab.nodes.push(node);
        }
        for (i, b) in model.bones.iter().enumerate() {
            if let Some(parent) = b.parent {
                ensure!(parent < model.bones.len(), "bad native bone parent");
                prefab.nodes[bone_start + parent]
                    .children_indices
                    .push(bone_start + i);
            } else {
                prefab.nodes[0].children_indices.push(bone_start + i);
            }
        }
        // Non-rendering descriptors keep source animation target names intact.
        // The client installs an exact-affine palette behavior from these flags.
        for (i, bone) in model.bones.iter().enumerate() {
            if bone.billboard.is_none() && bone.parent_arm.is_none() {
                continue;
            }
            let kind = bone
                .billboard
                .map_or("None".to_owned(), |kind| format!("{kind:?}"));
            let arm = bone.parent_arm.map_or(0, |arm| {
                use benilla_formats::ParentBasis;
                u8::from(arm.ignore_translate)
                    | match arm.basis {
                        ParentBasis::Keep => 0,
                        ParentBasis::UnitNormalize => 2,
                        ParentBasis::RootDirection => 4,
                        ParentBasis::RootBasis => 6,
                    }
            });
            let mut descriptor = PrefabNode::new();
            descriptor.name = Some(format!("wow_palette_{i}_{kind}_{arm}"));
            descriptor.transform.position = bone.translation;
            let node = prefab.nodes.len();
            prefab.nodes[bone_start + i].children_indices.push(node);
            prefab.nodes.push(descriptor);
        }
        prefab.skeletons.push(PrefabSkeleton {
            name: "M2_native_rig".into(),
            root_bone_index: model
                .bones
                .iter()
                .position(|b| b.parent.is_none())
                .unwrap_or(0),
            bone_indices: (bone_start..bone_start + model.bones.len()).collect(),
            inverse_bind_matrices: model
                .bones
                .iter()
                .map(|b| Affine3A::from_mat4(b.inverse_bind))
                .collect(),
        });
        for clip in &model.clips {
            ensure!(
                clip.bones.len() == model.bones.len() && !clip.times.is_empty(),
                "invalid native animation"
            );
            let mut tracks = Vec::new();
            let mut targets = Vec::new();
            for (i, b) in clip.bones.iter().enumerate() {
                ensure!(
                    b.translations.len() == clip.times.len()
                        && b.rotations.len() == clip.times.len()
                        && b.scales.len() == clip.times.len(),
                    "incomplete native animation channel"
                );
                let mut path = vec![model.bones[i].name.clone()];
                let mut parent = model.bones[i].parent;
                while let Some(p) = parent {
                    path.push(model.bones[p].name.clone());
                    parent = model.bones[p].parent;
                }
                path.reverse();
                path.insert(0, "model_root".into());
                for (target, data) in [
                    (
                        TargetPath::Translation,
                        TrackData::Vector3(KeyframeTrack::new(
                            clip.times.clone(),
                            b.translations.clone(),
                            InterpolationMode::Linear,
                        )),
                    ),
                    (
                        TargetPath::Rotation,
                        TrackData::Quaternion(KeyframeTrack::new(
                            clip.times.clone(),
                            b.rotations.clone(),
                            InterpolationMode::Linear,
                        )),
                    ),
                    (
                        TargetPath::Scale,
                        TrackData::Vector3(KeyframeTrack::new(
                            clip.times.clone(),
                            b.scales.clone(),
                            InterpolationMode::Linear,
                        )),
                    ),
                ] {
                    tracks.push(Track {
                        meta: TrackMeta {
                            path: path.clone(),
                            target,
                        },
                        data,
                    });
                    targets.push(bone_start + i);
                }
            }
            let mut animation = AnimationClip::new(clip.name.clone(), tracks);
            animation.events = clip
                .events
                .iter()
                .map(|event| AnimationEvent::new(event.time, String::from_utf8_lossy(&event.ident)))
                .collect();
            prefab.animations.push(animation);
            prefab.animation_target_nodes.push(targets);
        }
    }
    resources.handle = Some(assets.prefabs.add(Arc::new(prefab)));
    Ok(resources)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DecodedBone, DecodedBoneTrack, DecodedClip, DecodedModel, NativeAppearance, WowSource,
    };
    use glam::{Mat4, Quat, Vec3};
    use myth::{assets::SceneExt, scene::Scene};

    #[test]
    fn fullbright_additive_publication_keeps_authored_texels_and_exact_blend() {
        let mut model = animated_triangle(false);
        model.meshes[0].emissive = true;
        model.meshes[0].additive = true;
        let original = vec![40, 90, 120, 128];
        model.textures.values_mut().next().unwrap().mips = vec![original.clone()];
        let assets = AssetServer::new();
        let prefab = publish_model(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(prefab).unwrap();
        let mesh = prefab.nodes[1].mesh.as_ref().unwrap();
        let material = assets.materials.get(mesh.material).unwrap();
        let surface = material
            .as_custom::<crate::surface_material::WowSurfaceMaterial>()
            .unwrap();
        assert_eq!(
            material.settings().resolved_blend_state(),
            crate::model_material::ModelBlendState::Add.gpu_state()
        );
        assert_eq!(surface.alpha_test(), 0.);
        let texture = assets.textures.get(surface.map().unwrap()).unwrap();
        assert_eq!(texture.color_space, ColorSpace::Linear);
        let image = assets.images.get(texture.image).unwrap();
        assert_eq!(image.data().as_ref().unwrap().as_ref(), original.as_slice());
    }

    #[test]
    fn source_and_pbr_views_share_bytes_without_aliasing_color_space_in_either_order() {
        for source_first in [false, true] {
            let mut model = animated_triangle(false);
            let mut source = model.meshes[0].clone();
            source.emissive = true;
            source.stage1 = Some(benilla_formats::TextureStage {
                texture: source.texture.clone(),
                wrap_x: true,
                wrap_y: false,
                env_map: true,
                combine: 1,
            });
            if source_first {
                model.meshes.insert(0, source);
            } else {
                model.meshes.push(source);
            }
            let assets = AssetServer::new();
            let handle = publish_model(&assets, &model).unwrap();
            let prefab = assets.prefabs.get(handle).unwrap();
            let mut images = Vec::new();
            let mut handles = Vec::new();
            for node in prefab.nodes.iter().filter_map(|n| n.mesh.as_ref()) {
                let mat = assets.materials.get(node.material).unwrap();
                let (handle, expected) = if let Some(surface) =
                    mat.as_custom::<crate::surface_material::WowSurfaceMaterial>()
                {
                    let stage = assets.textures.get(surface.stage1_map().unwrap()).unwrap();
                    assert_eq!(stage.color_space, ColorSpace::Linear);
                    (surface.map().unwrap(), ColorSpace::Linear)
                } else {
                    (mat.as_physical().unwrap().map().unwrap(), ColorSpace::Srgb)
                };
                let texture = assets.textures.get(handle).unwrap();
                assert_eq!(texture.color_space, expected);
                handles.push(handle);
                images.push(texture.image);
            }
            assert_eq!(images.len(), 2);
            assert_eq!(images[0], images[1]);
            assert_ne!(handles[0], handles[1]);
        }
    }

    #[test]
    fn alpha_key_publication_preserves_source_mocv_and_all_pass_coverage_inputs() {
        use crate::material_contract::VANILLA_ALPHA_KEY_REF;
        use benilla_formats::WmoBatchClass;
        for wmo in [
            None,
            Some(WmoBatchClass::Int),
            Some(WmoBatchClass::Trans),
            Some(WmoBatchClass::Ext),
        ] {
            for unlit in [false, true] {
                let mut model = animated_triangle(false);
                let source_color = [0.2, 0.4, 0.6, 0.0];
                model.meshes[0].blend = ModelBlend::AlphaTest;
                model.meshes[0].vertex_colors = vec![source_color; 3];
                model.meshes[0].wmo_batch = wmo;
                model.meshes[0].emissive = unlit;
                model.meshes[0].two_sided = true;
                model.meshes[0].no_depth_write = true;
                let assets = AssetServer::new();
                let handle = publish_model(&assets, &model).unwrap();
                let prefab = assets.prefabs.get(handle).unwrap();
                let mesh = prefab.nodes[1].mesh.as_ref().unwrap();
                let material = assets.materials.get(mesh.material).unwrap();
                let settings = material.settings();
                assert_eq!(settings.alpha_mode, AlphaMode::Mask);
                assert!(!settings.alpha_to_coverage);
                assert!(!settings.depth_write);
                assert_eq!(settings.side, Side::Double);
                let threshold = if let Some(surface) =
                    material.as_custom::<crate::surface_material::WowSurfaceMaterial>()
                {
                    surface.alpha_test()
                } else if unlit {
                    material.as_unlit().unwrap().alpha_test()
                } else {
                    material.as_physical().unwrap().alpha_test()
                };
                assert_eq!(threshold, VANILLA_ALPHA_KEY_REF);
                let geometry = assets.geometries.get(mesh.geometry).unwrap();
                let bytes = geometry
                    .get_attribute("color")
                    .unwrap()
                    .data
                    .as_ref()
                    .unwrap();
                let uploaded = bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_ne_bytes(b.try_into().unwrap()))
                    .collect::<Vec<_>>();
                let expected = [0.2, 0.4, 0.6, if wmo.is_some() { 1.0 } else { 0.0 }];
                assert_eq!(uploaded, expected.repeat(3));
                assert_eq!(model.meshes[0].vertex_colors, vec![source_color; 3]);
            }
        }
    }

    #[test]
    fn non_mask_materials_keep_original_vertex_alpha_and_zero_cutoff() {
        for blend in [
            ModelBlend::Opaque,
            ModelBlend::Blend,
            ModelBlend::Mod,
            ModelBlend::Mod2x,
        ] {
            let mut model = animated_triangle(false);
            let mesh = &mut model.meshes[0];
            mesh.blend = blend;
            mesh.wmo_batch = Some(benilla_formats::WmoBatchClass::Int);
            mesh.vertex_colors = vec![[0.2, 0.4, 0.6, 0.25]; 3];
            assert_eq!(crate::material_contract::alpha_test(mesh), 0.0);
            assert!(matches!(
                crate::material_contract::vertex_colors_for_publication(mesh),
                std::borrow::Cow::Borrowed(_)
            ));
        }
    }
    fn animated_triangle(hierarchical: bool) -> DecodedModel {
        let mut model = DecodedModel::static_mesh(
            "test",
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0., 0., 1.]; 3],
            vec![[0., 0.]; 3],
            vec![0, 1, 2],
            vec![255; 4],
            [1, 1],
        )
        .unwrap();
        model.meshes[0].joints = vec![[1, 0, 0, 0]; 3];
        model.meshes[0].weights = vec![[1., 0., 0., 0.]; 3];
        model.bones = (0..2)
            .map(|i| DecodedBone {
                name: format!("m2_bone_{i}"),
                parent: if hierarchical && i == 1 {
                    Some(0)
                } else {
                    None
                },
                translation: Vec3::ZERO,
                inverse_bind: Mat4::IDENTITY,
                billboard: None,
                parent_arm: None,
            })
            .collect();
        model.clips = vec![DecodedClip {
            name: "run".into(),
            times: vec![0., 1.],
            events: vec![benilla_formats::AnimEvent {
                time: 0.25,
                ident: *b"$FSD",
                data: 0,
                bone: 1,
                position: [0.; 3],
            }],
            bones: vec![
                DecodedBoneTrack {
                    translations: vec![Vec3::ZERO, Vec3::Y],
                    rotations: vec![Quat::IDENTITY; 2],
                    scales: vec![Vec3::ONE; 2]
                };
                2
            ],
        }];
        model
    }
    #[test]
    fn native_flat_and_hierarchical_rigs_bind_every_channel_and_move() {
        for hierarchical in [false, true] {
            let assets = AssetServer::new();
            let model = animated_triangle(hierarchical);
            let handle = publish_model(&assets, &model).unwrap();
            let prefab = assets.prefabs.get(handle).unwrap();
            let mut scene = Scene::new();
            let root = scene.instantiate(&prefab);
            let mut mixer = scene.animation_mixers.remove(root).unwrap();
            let action = mixer.get_action("run").unwrap();
            assert_eq!(action.clip_binding.bindings.len(), 6);
            mixer.play("run");
            mixer.update(0.5, &mut scene);
            let events = mixer.drain_events();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].name, "$FSD");
            assert_eq!(events[0].clip_name, "run");
            let joint = scene.find_node_by_name("m2_bone_1").unwrap();
            assert!(
                scene
                    .node(joint)
                    .unwrap()
                    .transform
                    .position
                    .abs_diff_eq(Vec3::Y * 0.5, 1e-6)
            );
        }
    }
    #[test]
    fn appearance_publication_shares_and_releases_only_after_final_scene_lease() {
        let assets = AssetServer::new();
        let appearance = NativeAppearance {
            key: "lease-test".into(),
            model: serde_json::Value::Null,
            decoded: Arc::new(animated_triangle(false)),
        };
        let a = publish_appearance(&assets, &appearance).unwrap();
        let b = publish_appearance(&assets, &appearance).unwrap();
        assert_eq!(a.handle, b.handle);
        let handle = a.handle;
        let geometry = assets.prefabs.get(handle).unwrap().nodes[1]
            .mesh
            .as_ref()
            .unwrap()
            .geometry;
        drop(a);
        assert!(assets.prefabs.get(handle).is_some());
        drop(b);
        assert!(assets.prefabs.get(handle).is_none());
        assert!(assets.geometries.get(geometry).is_none());
        let other = AssetServer::new();
        let c = publish_appearance(&other, &appearance).unwrap();
        assert!(other.prefabs.get(c.handle).is_some());
        assert!(assets.prefabs.get(handle).is_none());
    }
    #[test]
    #[ignore = "requires installed read-only AzerothSurvivors MPQ Data"]
    fn installed_actor_roster_native_publication_and_animation_binding() {
        let data = std::env::var_os("WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let source = WowSource::open(&data).unwrap();
        let assets = AssetServer::new();
        let start = web_time::Instant::now();
        let actors = source.actors().unwrap();
        assert_eq!(actors.len(), 22);
        for (name, model) in &actors {
            assert!(model.metadata.get("glb").is_none());
            let handle = publish_model(&assets, model).unwrap();
            let prefab = assets.prefabs.get(handle).unwrap();
            let mut scene = Scene::new();
            let root = scene.instantiate(&prefab);
            if !model.clips.is_empty() {
                let mixer = scene.animation_mixers.get(root).unwrap();
                for (_, action) in mixer.actions() {
                    assert_eq!(
                        action.clip_binding.bindings.len(),
                        action.clip().tracks.len(),
                        "{name}: unresolved native channel"
                    );
                }
            }
            eprintln!(
                "native actor {name}: {} batches, {} bones, {} clips",
                model.meshes.len(),
                model.bones.len(),
                model.clips.len()
            );
        }
        let pickups = source.pickups().unwrap();
        assert_eq!(pickups["cache"].metadata["gameobject_display_id"], 259);
        publish_model(&assets, &pickups["cache"]).unwrap();
        eprintln!(
            "native actors+pickup CPU decode/publication {:?}",
            start.elapsed()
        );
    }
    #[test]
    fn region_publication_survives_a_live_scene_and_releases_after_cache_eviction() {
        let assets = AssetServer::new();
        let cached = publish_model_scoped(&assets, &animated_triangle(false)).unwrap();
        let scene_lease = cached.clone();
        let prefab = cached.handle;
        let geometry = assets.prefabs.get(prefab).unwrap().nodes[1]
            .mesh
            .as_ref()
            .unwrap()
            .geometry;
        drop(cached);
        assert!(assets.prefabs.get(prefab).is_some());
        assert!(assets.geometries.get(geometry).is_some());
        drop(scene_lease);
        assert!(assets.prefabs.get(prefab).is_none());
        assert!(assets.geometries.get(geometry).is_none());
    }
}
