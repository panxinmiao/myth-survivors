//! Pinned benilla target/{highlight,ring}.rs adapted to Myth scene materials
//! and the existing terrain-decal effect lane. No rule or selection mutation.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
use super::markers::decal::{Geometry, Projector};
use super::*;
use benilla_formats::Chain;
use menilla_assets::effects::{FxBatch, FxBlend, FxFrame, FxTexture};

const RING_TEXTURE: &str = "Textures\\UnitSelectTexture.blp";

#[derive(Clone, Copy, PartialEq)]
struct RingKey {
    feet: Vec3,
    radius: f32,
    angle: f32,
}

#[derive(Default)]
pub(super) struct InteractionFeedback {
    footprints: BTreeMap<String, f32>,
    footprint_fallbacks: Vec<String>,
    // Only lit instances change their mesh handle. Original shared materials
    // are never edited, so hovering one wolf cannot brighten every wolf.
    lit: Vec<(NodeHandle, MaterialHandle)>,
    animated_highlights: Vec<NodeHandle>,
    materials: Vec<(MaterialHandle, MaterialHandle)>,
    ring_key: Option<RingKey>,
    ring: Geometry,
    hovered: Option<WorldHover>,
    selected: Option<u64>,
}
impl InteractionFeedback {
    pub fn load(
        source: &crate::assets::content::WowSource,
        manifest: &Value,
    ) -> Result<Self, Box<dyn Error>> {
        let mut footprints = BTreeMap::new();
        let mut footprint_fallbacks = Vec::new();
        if let Some(models) = manifest["models"].as_object() {
            for (role, model) in models {
                let Some(path) = model["source_m2"].as_str() else {
                    continue;
                };
                if model["source_missing"].as_bool() == Some(true) {
                    // This import already declares a placeholder (the source
                    // EggCreature M2 is absent). Preserve that explicit import
                    // contract; do not make optional target feedback prevent
                    // the entire otherwise-valid scene from booting.
                    let extent = array3(&model["bounds"]["max"])
                        .zip(array3(&model["bounds"]["min"]))
                        .map(|(a, b)| Vec3::from(a) - Vec3::from(b));
                    let radius = extent
                        .map(|e| (0.5 * e.x.hypot(e.z)).sqrt())
                        .filter(|r| *r > 0. && r.is_finite())
                        .unwrap_or(benilla_formats::DEGENERATE_RING_FOOTPRINT);
                    footprints.insert(role.clone(), radius);
                    footprint_fallbacks.push(role.clone());
                    continue;
                }
                let bytes = source.read_actor_source_bytes(path)?;
                let bounds = benilla_formats::parse_m2_bounds(&bytes)?;
                footprints.insert(role.clone(), bounds.ring_footprint);
            }
        }
        Ok(Self {
            footprints,
            footprint_fallbacks,
            ..Default::default()
        })
    }

    fn restore(&mut self, scene: &mut Scene) {
        for root in self.animated_highlights.drain(..) {
            menilla_world::runtime::wow_material_animation::set_source_highlight(
                scene, root, false,
            );
        }
        for (node, original) in self.lit.drain(..) {
            if let Some(mesh) = scene.mesh_mut(node) {
                mesh.material = original;
            }
        }
    }

    fn brighten(&mut self, scene: &mut Scene, assets: &AssetServer, roots: &[NodeHandle]) {
        for &root in roots {
            if menilla_world::runtime::wow_material_animation::set_source_highlight(
                scene, root, true,
            ) && !self.animated_highlights.contains(&root)
            {
                self.animated_highlights.push(root);
            }
        }
        let mut nodes = roots.to_vec();
        while let Some(node) = nodes.pop() {
            let Some(view) = scene.node(node) else {
                continue;
            };
            if !view.visible {
                continue;
            }
            nodes.extend_from_slice(view.children());
            if menilla_world::runtime::wow_material_animation::controls_node(scene, node) {
                continue;
            }
            if self.lit.iter().any(|(n, _)| *n == node) {
                continue;
            }
            let Some(original) = scene.mesh(node).map(|m| m.material) else {
                continue;
            };
            let highlighted = self
                .materials
                .iter()
                .find(|(h, _)| *h == original)
                .map(|(_, h)| *h)
                .or_else(|| {
                    let source = assets.materials.get(original)?;
                    let cloned = if let Some(physical) = source.as_physical() {
                        assets
                            .materials
                            .add(highlighted_physical(physical, scene.environment.ambient))
                    } else if let Some(surface) =
                        source.as_custom::<menilla_assets::surface_material::WowSurfaceMaterial>()
                    {
                        let highlighted = surface.clone();
                        highlighted.set_highlight(scene.environment.ambient.extend(0.));
                        assets.materials.add(Material::new_custom(highlighted))
                    } else {
                        let unlit = source.as_unlit()?;
                        // The imported unlit adapter has no additive-emissive
                        // uniform. Preserve its original image/cutout while
                        // applying the ambient boost to its RGB multiplier.
                        let c = unlit.color();
                        assets.materials.add(
                            unlit.clone().with_color(
                                (c.truncate() + scene.environment.ambient)
                                    .clamp(Vec3::ZERO, Vec3::ONE)
                                    .extend(c.w),
                            ),
                        )
                    };
                    self.materials.push((original, cloned));
                    Some(cloned)
                });
            if let Some(highlighted) = highlighted {
                scene.mesh_mut(node).unwrap().material = highlighted;
                self.lit.push((node, original));
            }
        }
    }
}

impl WowWorld {
    /// Like upstream PostUpdate apply_highlight: source lighting/material writers
    /// replace the complete tag first; interaction owns the final highlight bit.
    pub(super) fn reapply_interaction_highlight(&self, scene: &Scene) {
        for &root in &self.interaction.animated_highlights {
            menilla_world::runtime::wow_material_animation::set_source_highlight(scene, root, true);
        }
    }
    /// Call once after final UI layout: the same hover drives cursor/brighten,
    /// selection retains its own reason when the pointer leaves the target.
    pub(crate) fn update_interaction_feedback(
        &mut self,
        engine: &mut Engine,
        snapshot: &Snapshot,
        hover: Option<WorldHover>,
        selected: Option<u64>,
    ) {
        let active = snapshot.phase != Phase::Menu;
        let hover = hover.filter(|_| snapshot.phase == Phase::Playing);
        let selected = selected.filter(|id| active && self.enemies.contains_key(id));
        let mut roots = Vec::new();
        if let Some(id) = selected {
            roots.push(self.enemies[&id].root);
        }
        match hover {
            Some(WorldHover::Enemy(id)) => {
                if let Some(actor) = self.enemies.get(&id) {
                    roots.push(actor.root);
                }
            }
            Some(WorldHover::Loot(id)) => roots.extend(self.markers.loot_roots(id)),
            None => {}
        }
        let assets = engine.assets.clone();
        if let Some(scene) = engine.scene_manager.active_scene_mut() {
            self.interaction.restore(scene);
            self.interaction.brighten(scene, &assets, &roots);
        }
        self.interaction.hovered = hover;
        self.interaction.selected = selected;
        let key = selected.and_then(|id| {
            let actor = self.enemies.get(&id)?;
            let radius = self
                .interaction
                .footprints
                .get(&actor.role)
                .copied()
                .unwrap_or(benilla_formats::DEGENERATE_RING_FOOTPRINT)
                * actor.scale;
            let feet = Vec3::new(
                actor.position.x,
                self.ground(CoreVec2::new(actor.position.x, actor.position.z)),
                actor.position.z,
            );
            let forward = self.camera_target - self.camera_eye;
            let angle = if forward.x * forward.x + forward.z * forward.z < 1e-6 {
                self.interaction.ring_key.map_or(0., |k| k.angle)
            } else {
                -std::f32::consts::FRAC_PI_2 - forward.z.atan2(forward.x)
            };
            Some(RingKey {
                feet,
                radius,
                angle,
            })
        });
        if key != self.interaction.ring_key {
            self.interaction.ring_key = key;
            self.interaction.ring = Geometry::default();
            if let Some(key) = key {
                let extent = key.radius * std::f32::consts::SQRT_2;
                let center = CoreVec2::new(key.feet.x, key.feet.z);
                let receivers = self.ground_triangles(
                    center - CoreVec2::new(extent, extent),
                    center + CoreVec2::new(extent, extent),
                );
                ring_projector(key).project(&receivers, &mut self.interaction.ring);
            }
        }
    }

    pub fn selection_textures(data: &Path) -> Result<Vec<FxTexture>, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        let decoded = benilla_blp::decode(&chain.read(RING_TEXTURE)?)?;
        let base = decoded.mips.first().ok_or("empty selection texture")?;
        Ok(vec![FxTexture {
            width: base.width,
            height: base.height,
            rgba: base.rgba.clone(),
            mipmaps: decoded
                .mips
                .iter()
                .skip(1)
                .map(|m| m.rgba.clone())
                .collect(),
        }])
    }

    pub fn selection_frame(&self, texture_base: usize) -> FxFrame {
        if self.interaction.ring.vertices.is_empty() {
            return FxFrame::default();
        }
        let mut vertices = self.interaction.ring.vertices.clone();
        for v in &mut vertices {
            v.color = [1., 0., 0., v.color[3]];
        }
        FxFrame {
            batches: vec![FxBatch {
                texture: texture_base,
                blend: FxBlend::Add,
                vertices,
                indices: self.interaction.ring.indices.clone(),
                depth_bias: 32768,
                ..Default::default()
            }],
        }
    }

    pub fn interaction_stats(&self) -> Value {
        json!({"hovered":format!("{:?}", self.interaction.hovered),"selected":self.interaction.selected,
            "lit_meshes":self.interaction.lit.len(),"source_highlight_roots":self.interaction.animated_highlights.len(),"ring_vertices":self.interaction.ring.vertices.len(),
            "ring_texture":RING_TEXTURE,"ring_footprint_source":"original M2 Stand box via benilla parse_m2_bounds", "footprint_import_fallbacks":self.interaction.footprint_fallbacks,
            "picking":"current camera pose; shared Menilla source picking and occlusion",
            "highlight":"source bit31 after final material publication; committed scene ambient; per-instance body and attachments",
            "compatibility_highlight_meshes":self.interaction.lit.len()})
    }
}

fn highlighted_physical(source: &PhysicalMaterial, ambient: Vec3) -> PhysicalMaterial {
    let highlighted = source.clone();
    // benilla wow_model.wgsl: texel * clamp(lighting + highlight). Myth's
    // PhysicalMaterial instead adds emission after lighting. It MUST sample the
    // original color texture here, otherwise ambient paints a solid silhouette.
    // Copy the entire slot, including transformed UVs and its channel.
    let mut color_slot = None;
    let mut emissive_slot = None;
    highlighted.configure_map(|slot| color_slot = Some(slot.clone()));
    highlighted.configure_emissive_map(|slot| emissive_slot = Some(slot.clone()));
    let color_slot = color_slot.unwrap();
    let emissive_slot = emissive_slot.unwrap();
    let emission = source.emissive() * source.emissive_intensity();
    let same_sample = color_slot.texture == emissive_slot.texture
        && (color_slot.texture.is_none()
            || (color_slot.channel == emissive_slot.channel
                && color_slot.transform == emissive_slot.transform));
    if emission == Vec3::ZERO || same_sample {
        highlighted.configure_emissive_map(|slot| *slot = color_slot);
        highlighted.set_emissive(emission + ambient * source.color().truncate());
        highlighted.set_emissive_intensity(1.);
    } else {
        // A single standard-PBR emissive slot cannot express both an unrelated
        // original emission image and an albedo-modulated highlight. Preserve
        // that emission exactly and lift only the original albedo multiplier.
        // This is a bounded Myth adapter, not the source's pre-texture clamp.
        let color = source.color();
        highlighted.set_color((color.truncate() * (Vec3::ONE + ambient)).extend(color.w));
    }
    highlighted
}

fn ring_projector(key: RingKey) -> Projector {
    let (sin, cos) = key.angle.sin_cos();
    Projector {
        origin: key.feet,
        x: Vec3::new(cos, 0., -sin),
        z: Vec3::new(sin, 0., cos),
        bounds: [-key.radius, key.radius, -key.radius, key.radius],
        vertical: 2. * key.radius,
        clip: Vec::new(),
        hole: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_highlight_samples_albedo_with_its_original_uvs_and_alpha() {
        let texture = TextureHandle::system_reserved(91);
        let source = PhysicalMaterial::new(Vec4::new(0.7, 0.8, 0.6, 0.75))
            .with_map(texture)
            .with_roughness(0.9)
            .with_alpha_mode(AlphaMode::Mask)
            .with_alpha_test(0.5);
        source.configure_map(|slot| {
            slot.channel = 1;
            slot.transform.offset = Vec2::new(0.2, 0.3);
            slot.transform.scale = Vec2::new(0.5, 0.4);
            slot.transform.rotation = 0.2;
        });
        let lit = highlighted_physical(&source, Vec3::splat(0.6));
        assert_eq!(lit.map(), Some(texture));
        assert_eq!(lit.emissive_map(), Some(texture));
        let mut base = None;
        let mut glow = None;
        lit.configure_map(|slot| base = Some(slot.clone()));
        lit.configure_emissive_map(|slot| glow = Some(slot.clone()));
        let (base, glow) = (base.unwrap(), glow.unwrap());
        assert_eq!(base.channel, glow.channel);
        assert_eq!(base.transform, glow.transform);
        assert_eq!(lit.color(), source.color());
        assert_eq!(lit.alpha_test(), source.alpha_test());
        assert_eq!(lit.settings().alpha_mode, AlphaMode::Mask);
        assert_eq!(lit.roughness(), source.roughness());
        assert_eq!(source.emissive_map(), None);
        assert_eq!(source.emissive(), Vec3::ZERO);
        // The physical shader samples this map into emission: dark texels stay
        // dark, and skin/fur colors remain distinct instead of a flat white fill.
        let sampled_emission = |texel: Vec3| lit.emissive() * lit.emissive_intensity() * texel;
        assert_eq!(sampled_emission(Vec3::ZERO), Vec3::ZERO);
        let texel = Vec3::new(0.3, 0.1, 0.02);
        assert_eq!(
            sampled_emission(texel),
            Vec3::splat(0.6) * source.color().truncate() * texel
        );
    }

    #[test]
    fn physical_highlight_preserves_independent_original_emission() {
        let source = PhysicalMaterial::new(Vec4::new(0.7, 0.8, 0.6, 0.75))
            .with_map(TextureHandle::system_reserved(91))
            .with_emissive_map(TextureHandle::system_reserved(92))
            .with_emissive(Vec3::new(0.2, 0.4, 0.6), 3.);
        source.configure_emissive_map(|slot| {
            slot.channel = 1;
            slot.transform.offset = Vec2::new(0.8, 0.1);
        });
        let lit = highlighted_physical(&source, Vec3::splat(0.3));
        assert_eq!(lit.emissive_map(), source.emissive_map());
        assert_eq!(lit.emissive(), source.emissive());
        assert_eq!(lit.emissive_intensity(), source.emissive_intensity());
        lit.configure_emissive_map(|slot| {
            assert_eq!(slot.channel, 1);
            assert_eq!(slot.transform.offset, Vec2::new(0.8, 0.1));
        });
        assert_eq!(lit.map(), source.map());
        assert_eq!(lit.color().w, source.color().w);
        assert_eq!(lit.color().truncate(), source.color().truncate() * 1.3);
        // An existing uniform emission must not become multiplied by albedo.
        source.set_emissive_map(None);
        let lit = highlighted_physical(&source, Vec3::splat(0.3));
        assert_eq!(lit.emissive_map(), None);
        assert_eq!(lit.emissive(), source.emissive());
        assert_eq!(lit.emissive_intensity(), source.emissive_intensity());
    }

    #[test]
    fn physical_highlight_reuses_same_emission_map_only_with_matching_uvs() {
        let texture = TextureHandle::system_reserved(91);
        let source = PhysicalMaterial::new(Vec4::ONE)
            .with_map(texture)
            .with_emissive_map(texture)
            .with_emissive(Vec3::splat(0.1), 2.);
        let lit = highlighted_physical(&source, Vec3::splat(0.3));
        assert_eq!(lit.emissive_map(), Some(texture));
        assert_eq!(lit.emissive(), Vec3::splat(0.5));
        assert_eq!(lit.emissive_intensity(), 1.);
        source.configure_emissive_map(|slot| slot.channel = 1);
        let lit = highlighted_physical(&source, Vec3::splat(0.3));
        assert_eq!(lit.emissive(), source.emissive());
        assert_eq!(lit.emissive_intensity(), source.emissive_intensity());
        lit.configure_emissive_map(|slot| assert_eq!(slot.channel, 1));
    }

    #[test]
    fn hover_and_selection_do_not_brighten_other_instances_or_accumulate_clones() {
        let assets = AssetServer::new();
        let original = assets
            .materials
            .add(PhysicalMaterial::new(Vec4::ONE).with_emissive(Vec3::splat(0.1), 1.));
        let geometry = assets
            .geometries
            .add(myth::prelude::Geometry::new_box(1., 1., 1.));
        let mut scene = Scene::new();
        scene.environment.set_ambient_light(Vec3::splat(0.2));
        let a = scene.add_mesh(Mesh::new(geometry, original));
        let b = scene.add_mesh(Mesh::new(geometry, original));
        let mut feedback = InteractionFeedback::default();
        feedback.brighten(&mut scene, &assets, &[a, a]);
        let highlighted = scene.mesh(a).unwrap().material;
        assert_ne!(highlighted, original);
        assert_eq!(scene.mesh(b).unwrap().material, original);
        assert_eq!(feedback.lit.len(), 1);
        assert_eq!(
            assets
                .materials
                .get(original)
                .unwrap()
                .as_physical()
                .unwrap()
                .emissive(),
            Vec3::splat(0.1)
        );
        assert!(
            (assets
                .materials
                .get(highlighted)
                .unwrap()
                .as_physical()
                .unwrap()
                .emissive()
                .x
                - 0.3)
                .abs()
                < 1e-6
        );
        // Hover b while a stays selected; both reasons share the same clone.
        feedback.restore(&mut scene);
        feedback.brighten(&mut scene, &assets, &[a, b]);
        assert_eq!(feedback.lit.len(), 2);
        assert_eq!(feedback.materials.len(), 1);
        // Losing hover does not remove the selected target's reason.
        feedback.restore(&mut scene);
        feedback.brighten(&mut scene, &assets, &[a]);
        assert_eq!(scene.mesh(a).unwrap().material, highlighted);
        assert_eq!(scene.mesh(b).unwrap().material, original);
        feedback.restore(&mut scene);
        assert_eq!(scene.mesh(a).unwrap().material, original);
    }

    #[test]
    #[ignore = "reads installed WoW MPQs; set MYTH_WOW_DATA"]
    fn installed_selection_texture_and_model_footprints_load() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("MYTH_WOW_DATA required");
        let source = crate::assets::content::WowSource::open(Path::new(&data)).unwrap();
        let models: serde_json::Map<String, Value> = source
            .actors()
            .unwrap()
            .into_iter()
            .map(|(role, model)| (role, model.metadata.clone()))
            .collect();
        let manifest = serde_json::json!({"models":models});
        let feedback = InteractionFeedback::load(&source, &manifest).unwrap();
        assert!(feedback.footprints.len() >= 15);
        assert!(feedback
            .footprints
            .values()
            .all(|r| r.is_finite() && *r > 0.));
        let textures = WowWorld::selection_textures(Path::new(&data)).unwrap();
        assert_eq!(textures.len(), 1);
        assert!(textures[0].rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        assert!(textures[0]
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] == 0));
    }

    #[test]
    fn selection_ring_projects_on_sloped_ground_and_keeps_camera_relative_uvs() {
        let key = RingKey {
            feet: Vec3::ZERO,
            radius: 2.,
            angle: 0.,
        };
        let triangles = [
            [[-4., -1., -4.], [4., 1., -4.], [4., 1., 4.]],
            [[-4., -1., -4.], [4., 1., 4.], [-4., -1., 4.]],
        ];
        let mut geometry = Geometry::default();
        ring_projector(key).project(&triangles, &mut geometry);
        assert!(!geometry.vertices.is_empty());
        for v in &geometry.vertices {
            assert!((v.position[1] - v.position[0] * 0.25).abs() < 1e-5);
            assert!(v.position[0].abs() <= 2.001 && v.position[2].abs() <= 2.001);
            assert_eq!(v.color[3], 1.);
        }
        let projector = ring_projector(RingKey {
            angle: std::f32::consts::FRAC_PI_2,
            ..key
        });
        assert!((projector.x + Vec3::Z).length() < 1e-5);
    }
}
