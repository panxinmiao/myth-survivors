//! Source-recovered encounter decals and WoW pickups. Every lifetime and
//! collision shape remains core-owned; projected terrain is presentation only.
#[path = "markers_decal.rs"]
pub(super) mod decal;
#[path = "markers_fx.rs"]
mod fx;
#[path = "markers_masks.rs"]
mod masks;
use menilla_assets::effects::{FxFrame, FxTexture};
use myth::prelude::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use survivors_core::{EnemyHazardSnapshot, HazardShape, LootKind, Snapshot, Vec2 as CoreVec2};

/// Capture-only evidence fixture. It clones a render snapshot and never sends
/// commands, changes the simulation, or claims to exercise boss/loot rules.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn presentation_fixture(base: &Snapshot) -> (Snapshot, Vec<survivors_core::Event>) {
    use survivors_core::{BossId, LootPickupSnapshot, Phase};
    let mut state = base.clone();
    state.phase = Phase::Playing;
    state.waiting_for_movement = false;
    state.elapsed = 12.;
    state.enemies.clear();
    state.gems.clear();
    state.projectiles.clear();
    state.areas.clear();
    let center = state.hero.position;
    let shapes = [
        (CoreVec2::new(-6., -7.), HazardShape::Circle { radius: 3. }),
        (
            CoreVec2::new(6., -7.),
            HazardShape::Ring {
                inner: 1.6,
                outer: 3.2,
            },
        ),
        (
            CoreVec2::new(-6., 3.),
            HazardShape::Cone {
                radius: 4.,
                angle: std::f32::consts::FRAC_PI_2,
            },
        ),
        (
            CoreVec2::new(4., 3.),
            HazardShape::Line {
                length: 6.,
                width: 2.,
            },
        ),
    ];
    state.enemy_hazards = shapes
        .into_iter()
        .enumerate()
        .map(|(i, (offset, shape))| EnemyHazardSnapshot {
            id: 90_000 + i as u64,
            owner: 0,
            boss_id: Some(BossId::Hogger),
            spell_id: 0,
            position: center + offset,
            direction: CoreVec2::new(0., -1.),
            shape,
            remaining: 1.,
            active_remaining: if i % 2 == 1 { 1. } else { 0. },
            cast_time: 2.,
            active: i % 2 == 1,
            safe: false,
            damage: 0.,
        })
        .collect();
    state.loot.pickups = [LootKind::Gold, LootKind::Cache, LootKind::Guardian]
        .into_iter()
        .enumerate()
        .map(|(i, kind)| LootPickupSnapshot {
            id: 91_000 + i as u64,
            position: center + CoreVec2::new(i as f32 * 2. - 2., 3.),
            kind,
            value: 0,
        })
        .collect();
    (state, Vec::new())
}

struct LootView {
    nodes: Vec<NodeHandle>,
    kind: LootKind,
    source_chest: bool,
}

pub struct WorldMarkers {
    hazards: BTreeMap<u64, fx::HazardDecal>,
    run_id: Option<u64>,
    core_elapsed: f32,
    loot: BTreeMap<u64, LootView>,
    gold: MaterialHandle,
    chest: MaterialHandle,
    chest_prefab: Option<PrefabHandle>,
    chest_model: Option<Arc<menilla_assets::DecodedModel>>,
    material_clock: menilla_world::runtime::wow_material_animation::SceneClock,
    chest_min_y: f32,
    guardian: MaterialHandle,
    coin: GeometryHandle,
    box_body: GeometryHandle,
    box_lid: GeometryHandle,
    beacon: GeometryHandle,
}

impl WorldMarkers {
    pub fn new(
        assets: &AssetServer,
        chest_prefab: Option<PrefabHandle>,
        chest_model: Option<Arc<menilla_assets::DecodedModel>>,
        material_clock: menilla_world::runtime::wow_material_animation::SceneClock,
        chest_min_y: f32,
    ) -> Self {
        let translucent = |color: Vec4| {
            let material = UnlitMaterial::new(color)
                .with_alpha_mode(AlphaMode::Blend)
                .with_side(Side::Double);
            material.settings_mut().depth_write = false;
            assets.materials.add(material)
        };
        Self {
            chest_prefab,
            chest_model,
            material_clock,
            chest_min_y,
            hazards: BTreeMap::new(),
            run_id: None,
            core_elapsed: 0.,
            loot: BTreeMap::new(),
            gold: assets
                .materials
                .add(UnlitMaterial::new(Vec4::new(1., 0.67, 0.04, 1.))),
            chest: assets
                .materials
                .add(PhysicalMaterial::new(Vec4::new(0.25, 0.10, 0.035, 1.)).with_roughness(0.7)),
            guardian: translucent(Vec4::new(0.3, 0.85, 1., 0.65)),
            coin: assets.geometries.add(Geometry::new_cylinder(0.3, 0.1)),
            box_body: assets.geometries.add(Geometry::new_box(1.6, 0.85, 1.0)),
            box_lid: assets.geometries.add(Geometry::new_box(1.72, 0.23, 1.12)),
            beacon: assets.geometries.add(Geometry::new_cylinder(0.055, 2.6)),
        }
    }
    pub fn ready(&self, assets: &AssetServer) -> bool {
        self.chest_prefab
            .is_none_or(|handle| assets.prefabs.get(handle).is_some())
    }
    pub fn error(&self, assets: &AssetServer) -> Option<String> {
        self.chest_prefab
            .and_then(|handle| assets.prefabs.get_error(handle))
            .map(|error| format!("source chest glTF: {error}"))
    }
    pub fn sync(
        &mut self,
        scene: &mut Scene,
        assets: &AssetServer,
        snapshot: &Snapshot,
        source_renderer: &mut menilla_world::runtime::source_render::SourceRenderer,
        ground: impl Fn(CoreVec2) -> f32,
        receivers: impl Fn(CoreVec2, CoreVec2) -> Vec<[[f32; 3]; 3]>,
    ) {
        self.core_elapsed = snapshot.elapsed;
        // Core run identity prevents an ID reused after restart from retaining
        // stale geometry. Removing an entry drops all CPU decal buffers; no
        // hazard nodes/materials remain in the Myth scene or GPU asset store.
        if self.run_id != Some(snapshot.run_id) {
            self.hazards.clear();
            self.run_id = Some(snapshot.run_id);
        }
        let live: BTreeSet<_> = snapshot.enemy_hazards.iter().map(|h| h.id).collect();
        self.hazards.retain(|id, _| live.contains(id));
        for hazard in &snapshot.enemy_hazards {
            match self.hazards.entry(hazard.id) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(fx::HazardDecal::new(hazard, &ground, &receivers));
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().sync(hazard, &ground, &receivers);
                }
            }
        }
        let live: BTreeSet<_> = snapshot.loot.pickups.iter().map(|p| p.id).collect();
        self.loot.retain(|id, view| {
            if live.contains(id) {
                true
            } else {
                for node in &view.nodes {
                    scene.remove_node(*node);
                }
                false
            }
        });
        for pickup in &snapshot.loot.pickups {
            if pickup.kind != LootKind::Gold
                && self
                    .chest_prefab
                    .is_some_and(|h| assets.prefabs.get(h).is_none())
            {
                continue;
            }

            let view = self.loot.entry(pickup.id).or_insert_with(|| {
                let nodes = if pickup.kind == LootKind::Gold {
                    vec![scene.add_mesh(Mesh::new(self.coin, self.gold))]
                } else if let Some(prefab) = self.chest_prefab.and_then(|h| assets.prefabs.get(h)) {
                    let root = scene.instantiate(prefab.as_ref());
                    if let Some(model) = &self.chest_model {
                        if let Err(error) =
                            menilla_world::runtime::wow_material_animation::install_with_lighting(
                                scene,
                                assets,
                                root,
                                model,
                                &self.material_clock,
                                menilla_assets::material_animation::ModelAnimationKind::GameObject,
                                Some(source_renderer.bindings()),
                            )
                        {
                            eprintln!("chest material animation: {error:#}");
                        }
                        source_renderer.register_entity(scene, root, model, false);
                    }
                    vec![root]
                } else {
                    vec![
                        scene.add_mesh(Mesh::new(self.box_body, self.chest)),
                        scene.add_mesh(Mesh::new(self.box_lid, self.gold)),
                        scene.add_mesh(Mesh::new(
                            self.beacon,
                            if pickup.kind == LootKind::Guardian {
                                self.guardian
                            } else {
                                self.gold
                            },
                        )),
                    ]
                };
                for node in &nodes {
                    scene.edit_node(*node).set_shadows(false, false);
                }
                LootView {
                    nodes,
                    kind: pickup.kind,
                    source_chest: pickup.kind != LootKind::Gold && self.chest_prefab.is_some(),
                }
            });
            let p = Vec3::new(
                pickup.position.x,
                ground(pickup.position),
                pickup.position.z,
            );
            if pickup.kind == LootKind::Gold {
                scene
                    .edit_node(view.nodes[0])
                    .set_position_vec(p + Vec3::Y * 0.38)
                    .set_rotation(
                        Quat::from_rotation_y(snapshot.elapsed * 1.4)
                            * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    );
            } else if view.source_chest {
                scene
                    .edit_node(view.nodes[0])
                    .set_position_vec(p - Vec3::Y * self.chest_min_y)
                    .set_scale(1.);
            } else {
                scene
                    .edit_node(view.nodes[0])
                    .set_position_vec(p + Vec3::Y * 0.425);
                scene
                    .edit_node(view.nodes[1])
                    .set_position_vec(p + Vec3::Y * 0.94);
                scene
                    .edit_node(view.nodes[2])
                    .set_position_vec(p + Vec3::Y * 2.1);
            }
        }
    }
    pub(super) fn loot_roots(&self, id: u64) -> Vec<NodeHandle> {
        self.loot
            .get(&id)
            .map_or_else(Vec::new, |v| v.nodes.clone())
    }
    /// Pick the same resident source chest and live root that are drawn. Gold
    /// and the explicitly model-less fallback have no source pick geometry.
    pub(super) fn loot_pick_model(
        &self,
        id: u64,
    ) -> Option<(NodeHandle, &Arc<menilla_assets::DecodedModel>)> {
        let view = self.loot.get(&id)?;
        if !view.source_chest {
            return None;
        }
        Some((*view.nodes.first()?, self.chest_model.as_ref()?))
    }
    pub fn textures() -> Vec<FxTexture> {
        masks::textures()
    }
    pub fn frame(&self, texture_base: usize) -> FxFrame {
        FxFrame {
            batches: self
                .hazards
                .values()
                .flat_map(|hazard| hazard.batches(texture_base, self.core_elapsed))
                .collect(),
        }
    }
    pub fn stats(&self) -> Value {
        json!({
            "qualification": "Original EXE alpha masks, four shapes, clipped ADT receivers, Alpha/Add layers. Myth coordinate/pass adapter; no claim of original framebuffer equality or WMO receivers.",
            "source_chest_requested": self.chest_prefab.is_some(),
            "source_chest_instances": self.loot.values().filter(|p|p.source_chest).count(),
            "hazards":self.hazards.len(),
            "telegraph_renderer":"original procedural masks + terrain decal projection",
            "telegraph_layers":["source footprint", "source progress coverage", "source progress edge", "source fixed edge"],
            "telegraph_clock":"authoritative snapshot progress; no wall-time extrapolation; paused with simulation",
            "telegraph_masks":8,
            "telegraph_receiver_queries":self.hazards.values().map(|h|h.receiver_queries).sum::<u64>(),
            "telegraph_static_rebuilds":self.hazards.values().map(|h|h.static_rebuilds).sum::<u64>(),
            "telegraph_dynamic_rebuilds":self.hazards.values().map(|h|h.dynamic_rebuilds).sum::<u64>(),
            "casts":self.hazards.values().map(|h|h.stats()).collect::<Vec<_>>(),
            "gold_pickups":self.loot.values().filter(|p|p.kind==LootKind::Gold).count(),
            "cache_pickups":self.loot.values().filter(|p|p.kind!=LootKind::Gold).count()
        })
    }
}
