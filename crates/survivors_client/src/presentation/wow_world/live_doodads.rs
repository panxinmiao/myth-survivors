//! Placed M2 instances consume Menilla's source clocks and pose, independently
//! of the paused creature driver. WMO geometry/collision remains static.
use super::*;
use menilla_world::runtime::{
    source_doodads::{Doodads, Gate, GateSource},
    wow_material_animation::{self, InstanceFadeInput, SceneClock, VisibilityInputs},
};

struct Placement {
    key: String,
    gate: GateSource,
    batches: usize,
    materials: Option<VisibilityInputs>,
    fade: Option<InstanceFadeInput>,
    last_drawn: Option<bool>,
    owns_pose: bool,
}

#[derive(Default)]
pub(super) struct LiveDoodads {
    hosts: Doodads,
    placements: BTreeMap<NodeHandle, Placement>,
    clock: SceneClock,
    rng: AnimRng,
    sound_events: u64,
    pending_sounds: Vec<menilla_world::sound::SourceSoundEvent>,
}
impl LiveDoodads {
    pub fn clock(&self) -> &SceneClock {
        &self.clock
    }
    pub fn advance(&self, dt: f32) {
        self.clock.advance(dt);
    }
    pub fn contains(&self, root: NodeHandle) -> bool {
        self.placements.contains_key(&root)
    }
    pub fn owns_pose(&self, root: NodeHandle) -> bool {
        self.placements
            .get(&root)
            .is_some_and(|placement| placement.owns_pose)
    }

    /// Install before materials so they read this host's actual selected arm.
    pub fn attach(
        &mut self,
        scene: &mut Scene,
        root: NodeHandle,
        model: &menilla_assets::DecodedModel,
        instance: &Value,
        world: Affine3A,
        scale: f32,
    ) -> anyhow::Result<()> {
        let key = format!("placed:{root:?}");
        let gate = GateSource::from_metadata(instance, &model.metadata, world, scale)?;
        self.hosts
            .attach_prepared(scene, root, &key, model, world)?;
        // The source host owns all normal/global/view-facing channels. Retaining
        // an imported mixer here would overwrite its same-frame palette.
        scene.animation_mixers.remove(root);
        self.placements.insert(
            root,
            Placement {
                key,
                gate,
                batches: model.meshes.len(),
                materials: None,
                fade: None,
                last_drawn: None,
                owns_pose: menilla_world::runtime::source_doodads::model_has_rig(model),
            },
        );
        Ok(())
    }
    pub fn bind_materials(&mut self, scene: &Scene, root: NodeHandle) {
        if let Some(placement) = self.placements.get_mut(&root) {
            placement.materials = wow_material_animation::visibility_inputs(scene, root);
            placement.fade = wow_material_animation::instance_fade_input(scene, root);
        }
    }
    pub fn sync(
        &mut self,
        scene: &mut Scene,
        source: &menilla_world::runtime::scene_state::SourceSceneState,
        camera: Affine3A,
        dt: f32,
    ) -> anyhow::Result<()> {
        let gate_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::DoodadGatePrepare,
        );
        self.placements.retain(|root, placement| {
            if scene.node(*root).is_some() {
                true
            } else {
                self.hosts.remove(&placement.key);
                false
            }
        });
        let sample = source.visibility_sample();
        let eye = Vec3::from(camera.translation);
        let forward = camera
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z);
        let mut gates = Vec::with_capacity(self.placements.len());
        for (&root, placement) in &mut self.placements {
            let verdict = sample.map(|(verdict, clip, origin)| {
                placement.gate.sample(
                    verdict,
                    clip,
                    origin,
                    eye + origin,
                    forward,
                    source.view_distance(),
                )
            });
            let drawn = verdict.is_some_and(|v| v.drawn);
            let alpha = verdict.map_or(0., |v| v.alpha);
            if scene.node(root).is_some_and(|node| node.visible != drawn) {
                scene.edit_node(root).set_visible(drawn);
            }
            if let Some(fade) = &placement.fade {
                fade.publish(alpha);
            }
            if placement.last_drawn != Some(drawn) {
                if let Some(materials) = &placement.materials {
                    materials.publish(scene, &(0..placement.batches).map(|i| (i, drawn)).collect());
                }
                placement.last_drawn = Some(drawn);
            }
            gates.push(Gate {
                key: &placement.key,
                drawn,
            });
        }
        drop(gate_timing);
        let pose_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::DoodadPosePublish,
        );
        self.hosts
            .update(scene, self.clock.now(), dt, camera, &mut self.rng, &gates)?;
        let sounds = self.hosts.drain_sounds();
        self.sound_events += sounds.len() as u64;
        self.pending_sounds.extend(sounds.into_iter().map(|event| {
            menilla_world::sound::SourceSoundEvent {
                owner: format!("{}:doodad", event.key),
                ident: event.ident,
                kit: event.kit,
                position: event.position,
            }
        }));
        drop(pose_timing);
        Ok(())
    }
    pub fn sound_owners(&self, scene: &Scene) -> Vec<String> {
        self.placements
            .iter()
            .filter(|(root, _)| scene.node(**root).is_some())
            .map(|(_, placement)| format!("{}:doodad", placement.key))
            .collect()
    }
    pub fn drain_sound_events(
        &mut self,
        scene: &Scene,
    ) -> Vec<menilla_world::sound::SourceSoundEvent> {
        if self.pending_sounds.is_empty() {
            return Vec::new();
        }
        let live = self.sound_owners(scene);
        std::mem::take(&mut self.pending_sounds)
            .into_iter()
            .filter(|event| live.contains(&event.owner))
            .collect()
    }
    pub fn stats(&self) -> Value {
        let mut stats = self.hosts.stats();
        stats["placements"] = json!(self.placements.len());
        stats["free_clock_seconds"] = json!(self.clock.now());
        stats["source_sound_events"] = json!(self.sound_events);
        stats["pending_source_sound_events"] = json!(self.pending_sounds.len());
        stats
    }
}
