//! Per-instance Myth material bindings for the pinned material-clock adapter.
//!
//! Publication still determines which batches have a complete source shader.
//! This registry never upgrades a compatibility material or guesses its source
//! host. Its caller supplies immutable batch descriptors and explicit clocks.
//! Keep the registry while its root is alive, and drop it after root removal.
//! The test-only detach path also verifies restoration before releasing handles.

use anyhow::{ensure, Result};
use benilla_formats::RenderSubmesh;
use myth::assets::{AssetServer, AssetStorage, MaterialHandle};
use myth::math::{Vec3, Vec4};
use myth::prelude::{NodeHandle, Scene, SceneLogic};
use myth::resources::{AlphaMode, Input, Material};
use myth::scene::{BehaviorMetadata, BehaviorOwner, BehaviorPhase};
use myth_wow_assets::{
    material_animation::{HostFrame, MaterialAnimation, ModelAnimationKind},
    model_material::{AlphaLane, MaterialContext, ModelMaterialContract},
    surface_material::WowSurfaceMaterial,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};

/// Explicit presentation clock, advanced by its owning world or preview. Hidden
/// previews do not advance it; alpha global-sequence attach still uses f64.
#[derive(Clone, Default)]
pub(crate) struct SceneClock(Arc<Mutex<f64>>, bool);
impl SceneClock {
    /// Off-world scenes supply their own f64 SceneClock. World UV/tint instead
    /// retain source Time's f32-derived global clock; alpha stays f64 in both.
    pub fn local() -> Self {
        Self(Arc::default(), true)
    }
    pub fn advance(&self, dt: f32) {
        *self.0.lock().expect("material clock poisoned") += f64::from(dt);
    }
    fn now(&self) -> f64 {
        *self.0.lock().expect("material clock poisoned")
    }
}

struct LiveMaterials {
    root: NodeHandle,
    bound: InstanceMaterials,
    clock: SceneClock,
    sequences: BTreeMap<String, usize>,
    idle: Option<usize>,
    pose: Option<Arc<dyn Fn() -> Option<(usize, f32)> + Send + Sync>>,
    highlight: Arc<Mutex<Vec3>>,
}

/// Install after the source pose behavior, when present. All source model
/// batches are considered, but only already-migrated surfaces can be bound.
pub(crate) fn install(
    scene: &mut Scene,
    assets: &AssetServer,
    root: NodeHandle,
    model: &myth_wow_assets::DecodedModel,
    clock: &SceneClock,
    kind: ModelAnimationKind,
) -> Result<usize> {
    let id = format!("wow-materials-{root:?}");
    if scene.behavior_instances().any(|b| b.metadata().id == id) {
        return Ok(0);
    }
    let sequences: BTreeMap<String, usize> = model.metadata["validation"]["animations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row["name"].as_str()?.to_owned(),
                row["sequence_index"].as_u64()? as usize,
            ))
        })
        .collect();
    let idle_name = model.metadata["clips"]["idle"].as_str().unwrap_or("idle");
    let idle = sequences.get(idle_name).copied();
    let has_host = scene.animation_mixers.get(root).is_some();
    let attachment_ranges: Vec<_> = model.metadata["appearance"]["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let start = row["mesh_start"].as_u64()? as usize;
            Some(start..start + row["mesh_count"].as_u64()? as usize)
        })
        .collect();
    let now = clock.now() as f32;
    let descriptors = model
        .meshes
        .iter()
        .enumerate()
        .filter_map(|(batch, source)| {
            let attached = attachment_ranges.iter().any(|range| range.contains(&batch));
            let animation = MaterialAnimation::for_model(
                source,
                now,
                if attached {
                    ModelAnimationKind::Equipment
                } else {
                    kind
                },
                has_host,
                false,
            );
            animation
                .animated()
                .then(|| BatchDescriptor::new(batch, source, animation))
        });
    let bound = InstanceMaterials::attach(scene, assets, root, descriptors)?;
    for skipped in &bound.skipped {
        // Existing publisher diagnostics cover compatibility material batches.
        // Missing/duplicate nodes are integration errors and cannot be silent.
        if !skipped.reason.contains("not migrated") {
            eprintln!(
                "material animation batch {}: {}",
                skipped.batch, skipped.reason
            );
        }
    }
    let count = bound.len();
    if count == 0 {
        return Ok(0);
    }
    let pose = super::wow_actor_pose::material_sequence_reader(scene, root);
    let mut metadata = BehaviorMetadata::new(id);
    metadata.owner = BehaviorOwner::Node(root);
    metadata.phase = BehaviorPhase::AfterAnimation;
    scene.add_behavior(
        metadata,
        LiveMaterials {
            root,
            bound,
            clock: clock.clone(),
            sequences,
            idle,
            pose,
            highlight: Arc::new(Mutex::new(Vec3::ZERO)),
        },
    )?;
    Ok(count)
}

/// Source interaction feedback for instances whose material handles are owned
/// by this adapter. Returns false so unmigrated meshes can use their own path.
pub(crate) fn set_highlight(scene: &Scene, root: NodeHandle, highlight: Vec3) -> bool {
    let Some(live) = scene
        .behavior_instances()
        .find(|b| b.metadata().id == format!("wow-materials-{root:?}"))
        .and_then(|b| (b.logic() as &dyn std::any::Any).downcast_ref::<LiveMaterials>())
    else {
        return false;
    };
    *live.highlight.lock().expect("material highlight poisoned") = highlight;
    // Hover feedback is submitted after scene update. Publish immediately for
    // this render, while retaining the value for the next animated sample.
    if let Some(store) = live.bound.store.upgrade() {
        for batch in &live.bound.batches {
            for handle in [batch.steady, batch.fading] {
                if let Some(material) = store.get(handle) {
                    if let Some(surface) = material.as_custom::<WowSurfaceMaterial>() {
                        surface.set_highlight(highlight.extend(0.0));
                    }
                }
            }
        }
    }
    true
}

/// Mixed models still have compatibility batches. Only skip the hover handle
/// swap for these exact bound nodes; the rest of the root keeps its own path.
pub(crate) fn controls_node(scene: &Scene, node: NodeHandle) -> bool {
    scene
        .behavior_instances()
        .filter_map(|behavior| {
            (behavior.logic() as &dyn std::any::Any).downcast_ref::<LiveMaterials>()
        })
        .any(|live| live.bound.batches.iter().any(|batch| batch.node == node))
}

impl SceneLogic for LiveMaterials {
    fn update(&mut self, scene: &mut Scene, _input: &Input, _dt: f32) {
        let playing = self.pose.as_ref().and_then(|read| read()).or_else(|| {
            let mixer = scene.animation_mixers.get(self.root)?;
            myth_wow_assets::material_animation::playing_sequence(
                mixer
                    .actions()
                    .filter(|(_, action)| action.enabled)
                    .filter_map(|(_, action)| {
                        Some(myth_wow_assets::material_animation::PlayingClip {
                            sequence: *self.sequences.get(&action.clip().name)?,
                            elapsed: action.time,
                            weight: action.weight,
                            is_overlay: false,
                        })
                    }),
                self.idle,
            )
        });
        let now = self.clock.now();
        let highlight = *self.highlight.lock().expect("material highlight poisoned");
        let visible = scene.node(self.root).is_some_and(|node| node.visible);
        self.bound.tick(scene, now, |_| BatchFrame {
            host: HostFrame {
                playing,
                scene_seconds: self.clock.1.then_some(now),
            },
            highlight,
            visible,
            ..Default::default()
        });
    }
}

/// Built from the decoded batch by the model owner. Equipment ranges can use
/// `AlphaAnimation::resting`; body meshes use the body's original sequence.
/// Requiring this descriptor prevents silently sampling every mesh on the hero.
pub(crate) struct BatchDescriptor {
    pub batch: usize,
    pub steady: ModelMaterialContract,
    pub fading: ModelMaterialContract,
    pub animation: MaterialAnimation,
}

impl BatchDescriptor {
    fn new(batch: usize, source: &RenderSubmesh, animation: MaterialAnimation) -> Self {
        let context = MaterialContext {
            batch_order: batch.min(u16::MAX as usize) as u16,
            ..Default::default()
        };
        Self {
            batch,
            steady: ModelMaterialContract::from_mesh(source, context),
            fading: ModelMaterialContract::from_mesh(
                source,
                MaterialContext {
                    fade_variant: true,
                    ..context
                },
            ),
            animation,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BatchFrame {
    pub host: HostFrame,
    /// The visibility authority's alpha before the material-alpha factor.
    pub fade: f32,
    pub instance_tint: Vec3,
    pub highlight: Vec3,
    /// The parent's and other visibility authorities' decision, excluding this
    /// registry's previous material-alpha cull. Hidden alpha must keep sampling.
    pub visible: bool,
    pub capture_frozen: bool,
}

impl Default for BatchFrame {
    fn default() -> Self {
        Self {
            host: HostFrame::default(),
            fade: 1.0,
            instance_tint: Vec3::ONE,
            highlight: Vec3::ZERO,
            visible: true,
            capture_frozen: false,
        }
    }
}

#[derive(Debug)]
pub(crate) struct SkippedBatch {
    pub batch: usize,
    pub reason: &'static str,
}

struct BoundBatch {
    batch: usize,
    node: NodeHandle,
    #[cfg(test)]
    original: MaterialHandle,
    steady: MaterialHandle,
    fading: MaterialHandle,
    #[cfg(test)]
    original_visible: bool,
    animation: MaterialAnimation,
}

/// The only mutated materials are independently cloned handles belonging to
/// this instance. A second actor or portrait never sees these writes.
pub(crate) struct InstanceMaterials {
    root: NodeHandle,
    store: Weak<AssetStorage<MaterialHandle, Material>>,
    batches: Vec<BoundBatch>,
    pub skipped: Vec<SkippedBatch>,
}

impl InstanceMaterials {
    pub fn attach(
        scene: &mut Scene,
        assets: &AssetServer,
        root: NodeHandle,
        descriptors: impl IntoIterator<Item = BatchDescriptor>,
    ) -> Result<Self> {
        ensure!(
            scene.node(root).is_some(),
            "material-animation root missing"
        );
        let mut nodes = Vec::new();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            if let Some(view) = scene.node(node) {
                pending.extend_from_slice(view.children());
                if let Some(mesh) = scene.mesh(node) {
                    if let Some(batch) = mesh
                        .name
                        .strip_prefix("native_batch_")
                        .and_then(|name| name.parse::<usize>().ok())
                    {
                        nodes.push((batch, node));
                    }
                }
            }
        }
        let mut result = Self {
            root,
            store: Arc::downgrade(&assets.materials),
            batches: Vec::new(),
            skipped: Vec::new(),
        };
        for descriptor in descriptors {
            let batch = descriptor.batch;
            let mut skip = |reason| result.skipped.push(SkippedBatch { batch, reason });
            let Some((_, node)) = nodes.iter().find(|(index, _)| *index == batch).copied() else {
                skip("source batch has no instantiated mesh");
                continue;
            };
            if result.batches.iter().any(|bound| bound.node == node) {
                skip("duplicate instance batch descriptor");
                continue;
            }
            let original = scene.mesh(node).expect("resolved mesh").material;
            let Some(material) = assets.materials.get(original) else {
                skip("published material is unavailable");
                continue;
            };
            let Some(surface) = material.as_custom::<WowSurfaceMaterial>() else {
                skip("batch has not migrated to the source surface shader");
                continue;
            };
            let steady = surface.clone();
            let fading = surface.clone();
            apply_contract(&steady, descriptor.steady);
            apply_contract(&fading, descriptor.fading);
            let steady = assets.materials.add(Material::new_custom(steady));
            let fading = assets.materials.add(Material::new_custom(fading));
            #[cfg(test)]
            let original_visible = scene.node(node).expect("resolved mesh node").visible;
            scene.mesh_mut(node).expect("resolved mesh").material = steady;
            result.batches.push(BoundBatch {
                batch,
                node,
                #[cfg(test)]
                original,
                steady,
                fading,
                #[cfg(test)]
                original_visible,
                animation: descriptor.animation,
            });
        }
        Ok(result)
    }

    pub fn len(&self) -> usize {
        self.batches.len()
    }

    /// Run after the base pose has sampled, before scene publication. The frame
    /// resolver reads the body sequence from the same-frame pose readback, uses
    /// own clocks for FX, and no body sequence for equipment. No new clock is made.
    pub fn tick(
        &mut self,
        scene: &mut Scene,
        world_seconds: f64,
        mut frame: impl FnMut(usize) -> BatchFrame,
    ) {
        if scene.node(self.root).is_none() {
            return;
        }
        let Some(store) = self.store.upgrade() else {
            return;
        };
        for batch in &mut self.batches {
            if scene.mesh(batch.node).is_none() {
                continue;
            }
            let frame = frame(batch.batch);
            // Source orders alpha before visibility and UV/tint after it.
            let alpha = batch
                .animation
                .alpha
                .as_mut()
                .map_or(1.0, |a| a.sample(world_seconds, frame.host));
            let fade = frame.fade * alpha;
            let visible = frame.visible && fade > 0.0;
            let sample =
                batch
                    .animation
                    .sample(world_seconds, frame.host, visible, frame.capture_frozen);
            let chosen = if fade < 1.0 {
                batch.fading
            } else {
                batch.steady
            };
            let Some(material) = store.get(chosen) else {
                continue;
            };
            let Some(surface) = material.as_custom::<WowSurfaceMaterial>() else {
                continue;
            };
            surface.set_uv_offset(Vec4::new(
                sample.uv_offset[0],
                sample.uv_offset[1],
                0.0,
                0.0,
            ));
            surface.set_uv_affine(Vec4::from_array(sample.uv_affine));
            let mut tint = surface.tint();
            tint.x = sample.tint[0];
            tint.y = sample.tint[1];
            tint.z = sample.tint[2];
            surface.set_tint(tint);
            surface.set_instance(frame.instance_tint.extend(fade));
            surface.set_highlight(frame.highlight.extend(0.0));
            scene.mesh_mut(batch.node).expect("checked mesh").material = chosen;
            scene.edit_node(batch.node).set_visible(visible);
        }
    }

    /// Use when keeping the nodes but releasing the adapter. Normal destruction
    /// removes the root first, then drops the registry and its two clone handles.
    #[cfg(test)]
    pub fn detach(mut self, scene: &mut Scene) {
        for batch in &self.batches {
            if let Some(mesh) = scene.mesh_mut(batch.node) {
                if mesh.material == batch.steady || mesh.material == batch.fading {
                    mesh.material = batch.original;
                }
            }
            if scene.node(batch.node).is_some() {
                scene
                    .edit_node(batch.node)
                    .set_visible(batch.original_visible);
            }
        }
        self.release();
    }

    fn release(&mut self) {
        if let Some(store) = self.store.upgrade() {
            for batch in self.batches.drain(..) {
                store.remove(batch.steady);
                store.remove(batch.fading);
            }
        }
    }
}

impl Drop for InstanceMaterials {
    fn drop(&mut self) {
        self.release();
    }
}

fn apply_contract(material: &WowSurfaceMaterial, contract: ModelMaterialContract) {
    let source = contract.uniforms;
    material.set_modes(Vec4::new(
        source.clutter_fade[2],
        source.stage1[0],
        source.stage1[1],
        source.stage1[2],
    ));
    material.set_alpha_test(contract.alpha_reference.unwrap_or(0.0));
    let mut settings = material.settings_mut();
    settings.alpha_mode = match contract.alpha_lane {
        AlphaLane::Opaque => AlphaMode::Opaque,
        AlphaLane::Mask => AlphaMode::Mask,
        AlphaLane::Blend => AlphaMode::Blend,
    };
    settings.blend_state = contract.blend.gpu_state();
    settings.depth_test = contract.depth_test;
    settings.depth_write = contract.depth_write;
}

#[cfg(test)]
mod tests {
    use super::*;
    use benilla_formats::{AlphaAnim, AlphaSeq, KeyAnim};
    use myth::resources::{Geometry, Mesh};

    fn animated_source() -> Arc<RenderSubmesh> {
        Arc::new(RenderSubmesh {
            emissive: true,
            alpha_anim: AlphaAnim::new(vec![AlphaSeq {
                color: None,
                weight: Some(KeyAnim {
                    period: 1.0,
                    step: false,
                    wrap: false,
                    gseq: false,
                    keys: vec![(0.0, 0.0), (1.0, 1.0)],
                }),
            }]),
            ..Default::default()
        })
    }

    fn descriptor(source: &Arc<RenderSubmesh>) -> BatchDescriptor {
        BatchDescriptor::new(
            0,
            source,
            MaterialAnimation::entity(source, 0.0, false, false),
        )
    }

    fn node(scene: &mut Scene, assets: &AssetServer, material: MaterialHandle) -> NodeHandle {
        let mut mesh = Mesh::new(assets.geometries.add(Geometry::new()), material);
        mesh.name = "native_batch_0".into();
        scene.add_mesh(mesh)
    }

    #[test]
    fn live_behavior_uses_owner_clock_publishes_hover_immediately_and_drops_owned_handles() {
        let assets = AssetServer::new();
        let mut scene = Scene::new();
        let source = animated_source();
        let decoded = myth_wow_assets::DecodedModel {
            meshes: vec![source.as_ref().clone()],
            textures: Default::default(),
            bones: Vec::new(),
            clips: Vec::new(),
            metadata: serde_json::json!({}),
        };
        let original =
            assets
                .materials
                .add(Material::new_custom(WowSurfaceMaterial::from_contract(
                    &ModelMaterialContract::from_mesh(&source, Default::default()),
                )));
        let root = scene.add_node(myth::scene::Node::new());
        let mesh = node(&mut scene, &assets, original);
        scene.attach(mesh, root);
        let clock = SceneClock::default();
        assert_eq!(
            install(
                &mut scene,
                &assets,
                root,
                &decoded,
                &clock,
                ModelAnimationKind::PlacedDoodad
            )
            .unwrap(),
            1
        );
        assert!(controls_node(&scene, mesh));
        assert!(!controls_node(&scene, root));
        // A second install cannot create another material owner for the mesh.
        assert_eq!(
            install(
                &mut scene,
                &assets,
                root,
                &decoded,
                &clock,
                ModelAnimationKind::PlacedDoodad
            )
            .unwrap(),
            0
        );
        clock.advance(0.5);
        scene.update(&Input::default(), 0.0);
        let current = scene.mesh(mesh).unwrap().material;
        let material = assets.materials.get(current).unwrap();
        let surface = material.as_custom::<WowSurfaceMaterial>().unwrap();
        assert_eq!(surface.instance().w, 0.5);
        assert!(set_highlight(&scene, root, Vec3::splat(0.2)));
        assert_eq!(surface.highlight(), Vec3::splat(0.2).extend(0.0));
        // UI passes no dt; the shared owner's explicit clock is authoritative.
        scene.edit_node(root).set_visible(false);
        clock.advance(0.25);
        scene.update(&Input::default(), 0.0);
        assert!(!scene.node(mesh).unwrap().visible);
        assert_eq!(surface.instance().w, 0.75);
        scene.edit_node(root).set_visible(true);
        scene.update(&Input::default(), 0.0);
        assert!(scene.node(mesh).unwrap().visible);
        scene.remove_node(root);
        assert_eq!(scene.behavior_instances().len(), 0);
        assert!(assets.materials.get(current).is_none());
        assert!(assets.materials.get(original).is_some());
    }

    #[test]
    fn instance_alpha_never_mutates_shared_prefab_or_other_actor_and_hidden_batches_reappear() {
        let assets = AssetServer::new();
        let mut scene = Scene::new();
        let source = animated_source();
        let original =
            assets
                .materials
                .add(Material::new_custom(WowSurfaceMaterial::from_contract(
                    &ModelMaterialContract::from_mesh(&source, Default::default()),
                )));
        let first = node(&mut scene, &assets, original);
        let second = node(&mut scene, &assets, original);
        let mut a =
            InstanceMaterials::attach(&mut scene, &assets, first, [descriptor(&source)]).unwrap();
        let b =
            InstanceMaterials::attach(&mut scene, &assets, second, [descriptor(&source)]).unwrap();
        assert_eq!(a.len(), 1);
        assert!(a.skipped.is_empty());
        a.tick(&mut scene, 0.5, |_| BatchFrame::default());
        let current = scene.mesh(first).unwrap().material;
        let read_alpha = |handle| {
            assets
                .materials
                .get(handle)
                .unwrap()
                .as_custom::<WowSurfaceMaterial>()
                .unwrap()
                .instance()
                .w
        };
        assert_eq!(read_alpha(current), 0.5);
        assert_eq!(
            assets.materials.get(current).unwrap().settings().alpha_mode,
            AlphaMode::Blend
        );
        assert_eq!(read_alpha(original), 1.0);
        assert_eq!(read_alpha(scene.mesh(second).unwrap().material), 1.0);
        a.tick(&mut scene, 0.0, |_| BatchFrame::default());
        assert!(!scene.node(first).unwrap().visible);
        a.tick(&mut scene, 1.0, |_| BatchFrame::default());
        assert!(scene.node(first).unwrap().visible);
        assert_eq!(
            assets
                .materials
                .get(scene.mesh(first).unwrap().material)
                .unwrap()
                .settings()
                .alpha_mode,
            AlphaMode::Opaque
        );
        let a_handles = [a.batches[0].steady, a.batches[0].fading];
        scene.remove_node(first);
        drop(a);
        assert!(a_handles
            .iter()
            .all(|&handle| assets.materials.get(handle).is_none()));
        assert!(assets.materials.get(original).is_some());
        b.detach(&mut scene);
        assert_eq!(scene.mesh(second).unwrap().material, original);
    }

    #[test]
    fn legacy_surface_is_diagnosed_without_changing_its_handle() {
        let assets = AssetServer::new();
        let mut scene = Scene::new();
        let original = assets.materials.add(Material::new_unlit(Vec4::ONE));
        let root = node(&mut scene, &assets, original);
        let bound =
            InstanceMaterials::attach(&mut scene, &assets, root, [descriptor(&animated_source())])
                .unwrap();
        assert_eq!(bound.len(), 0);
        assert_eq!(bound.skipped.len(), 1);
        assert_eq!(bound.skipped[0].batch, 0);
        assert!(bound.skipped[0].reason.contains("not migrated"));
        assert_eq!(scene.mesh(root).unwrap().material, original);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "wow_material_animation_real.rs"]
mod real_assets;
