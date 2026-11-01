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
    animated_highlights: Vec<NodeHandle>,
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
    }

    fn brighten(&mut self, scene: &Scene, roots: &[NodeHandle]) {
        for &root in roots {
            if menilla_world::runtime::wow_material_animation::set_source_highlight(
                scene, root, true,
            ) && !self.animated_highlights.contains(&root)
            {
                self.animated_highlights.push(root);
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
        if let Some(scene) = engine.scene_manager.active_scene_mut() {
            self.interaction.restore(scene);
            self.interaction.brighten(scene, &roots);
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
            "source_highlight_roots":self.interaction.animated_highlights.len(),"ring_vertices":self.interaction.ring.vertex_count(),
            "ring_texture":RING_TEXTURE,"ring_footprint_source":"original M2 Stand box via benilla parse_m2_bounds", "footprint_import_fallbacks":self.interaction.footprint_fallbacks,
            "picking":"current camera pose; shared Menilla source picking and occlusion",
            "highlight":"source bit31 after final material publication; committed scene ambient; per-instance body and attachments"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
