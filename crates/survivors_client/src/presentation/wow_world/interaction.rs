//! Pinned benilla target/{highlight,ring}.rs adapted to Myth scene materials
//! and the existing terrain-decal effect lane. No rule or selection mutation.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
use super::*;
use benilla_formats::Chain;
use menilla_assets::effects::{FxFrame, FxTexture};
use menilla_world::runtime::source_target_ring::{
    self as target_ring, RingSubject, SelectorInput, SourceTargetRing, RING_TEXTURE,
};

#[derive(Default)]
pub(super) struct InteractionFeedback {
    footprints: BTreeMap<String, f32>,
    footprint_fallbacks: Vec<String>,
    // Only lit instances change their mesh handle. Original shared materials
    // are never edited, so hovering one wolf cannot brighten every wolf.
    lit: Vec<(NodeHandle, MaterialHandle)>,
    animated_highlights: Vec<NodeHandle>,
    materials: Vec<(MaterialHandle, MaterialHandle)>,
    ring: SourceTargetRing,
    hovered: Option<WorldHover>,
    selected: Option<u64>,
}
impl InteractionFeedback {
    pub fn load(
        manifest: &Value,
        receivers: Option<Arc<menilla_assets::source_blob_shadow::SourceDecalReceivers>>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut footprints = BTreeMap::new();
        let mut footprint_fallbacks = Vec::new();
        if let Some(models) = manifest["models"].as_object() {
            for (role, model) in models {
                if model["source_model_bounds"]["ring_footprint"]
                    .as_f64()
                    .is_none()
                {
                    footprint_fallbacks.push(role.clone());
                }
                footprints.insert(role.clone(), target_ring::model_footprint(model));
            }
        }
        let origin = array3(&manifest["region"]["center_wow"])
            .map(menilla_assets::wow_to_myth)
            .unwrap_or(Vec3::ZERO);
        Ok(Self {
            footprints,
            footprint_fallbacks,
            ring: SourceTargetRing::from_shared_receivers(receivers, origin),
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
        let subject = selected.and_then(|id| {
            let actor = self.enemies.get(&id)?;
            let local_radius = self
                .interaction
                .footprints
                .get(&actor.role)
                .copied()
                .unwrap_or(benilla_formats::DEGENERATE_RING_FOOTPRINT);
            let feet = engine
                .scene_manager
                .active_scene()
                .and_then(|scene| {
                    menilla_world::runtime::source_visibility::live_world(scene, actor.root)
                })
                .map_or(actor.position, |world| Vec3::from(world.translation));
            Some(RingSubject {
                feet,
                local_radius,
                scale_x: actor.scale,
                mount: None,
                // Survivors' enemy roster is hostile gameplay content. Source
                // selector policy (including dead/player/party variants) is shared.
                relation: SelectorInput::Npc {
                    rank: 1,
                    dead: snapshot
                        .enemies
                        .iter()
                        .any(|enemy| enemy.id == id && enemy.hp <= 0.),
                },
                combat_flash: None,
            })
        });
        self.interaction.ring.update(
            subject,
            self.camera_eye,
            self.camera_target - self.camera_eye,
        );
    }

    pub fn selection_textures(data: &Path) -> Result<Vec<FxTexture>, Box<dyn Error>> {
        let chain = Chain::open(data)?;
        Ok(vec![target_ring::texture(&chain)?])
    }

    pub fn selection_frame(&self, texture_base: usize) -> FxFrame {
        self.interaction.ring.frame(texture_base)
    }

    pub fn interaction_stats(&self) -> Value {
        json!({"hovered":format!("{:?}", self.interaction.hovered),"selected":self.interaction.selected,
            "lit_meshes":self.interaction.lit.len(),"source_highlight_roots":self.interaction.animated_highlights.len(),"ring_vertices":self.interaction.ring.vertex_count(),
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
        let feedback = InteractionFeedback::load(&manifest, None).unwrap();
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
        let triangles = vec![
            [
                Vec3::new(-4., -1., -4.),
                Vec3::new(4., 1., -4.),
                Vec3::new(4., 1., 4.),
            ],
            [
                Vec3::new(-4., -1., -4.),
                Vec3::new(4., 1., 4.),
                Vec3::new(-4., -1., 4.),
            ],
        ];
        let receivers =
            menilla_assets::source_blob_shadow::SourceDecalReceivers::from_surfaces(vec![
                triangles,
            ]);
        let mut ring = SourceTargetRing::from_receivers(receivers, Vec3::ZERO);
        let subject = RingSubject {
            feet: Vec3::ZERO,
            local_radius: 2.,
            scale_x: 1.,
            mount: None,
            relation: SelectorInput::Npc {
                rank: 1,
                dead: false,
            },
            combat_flash: None,
        };
        ring.update(Some(subject), Vec3::new(0., 4., 10.), Vec3::NEG_Z);
        let geometry = ring.frame(0);
        assert!(!geometry.batches.is_empty());
        for v in &geometry.batches[0].vertices {
            assert!((v.position[1] - v.position[0] * 0.25).abs() < 1e-5);
            assert!(v.position[0].abs() <= 2.001 && v.position[2].abs() <= 2.001);
            assert_eq!(v.color[3], 1.);
        }
        ring.update(Some(subject), Vec3::new(10., 4., 0.), Vec3::NEG_X);
        let turned = ring.frame(0);
        for old in &geometry.batches[0].vertices {
            let vertex = turned.batches[0]
                .vertices
                .iter()
                .find(|v| {
                    (Vec3::from_array(v.position) - Vec3::from_array(old.position)).length_squared()
                        < 1e-8
                })
                .unwrap();
            assert!((vertex.uv[0] - (1. - old.uv[1])).abs() < 1e-5);
            assert!((vertex.uv[1] - old.uv[0]).abs() < 1e-5);
        }
    }
}
