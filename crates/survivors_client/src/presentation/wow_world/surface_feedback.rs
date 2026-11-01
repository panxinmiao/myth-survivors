//! Actual installed bodies and independent visual-foot crossings for source water/print pools.
use super::*;
use menilla_world::runtime::source_surface_feedback::{
    FootPlant, PreparedSurfaceFeedback, SurfaceTextures, SurfaceUnit,
};
impl WowWorld {
    pub(crate) fn source_surface_clock(&self) -> (f32, f32) {
        self.environment.surface_clock()
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn source_surface_frames(
        &mut self,
        engine: &Engine,
        now: f32,
        dt: f32,
        water_ripples: i32,
        prepared: &PreparedSurfaceFeedback,
        textures: &SurfaceTextures,
        surfaces: Option<&menilla_world::sound::footsteps::FootstepData>,
    ) -> (
        menilla_assets::effects::FxFrame,
        menilla_assets::effects::FxFrame,
    ) {
        let selected = self
            .hero_form
            .as_ref()
            .or(self.hero.as_ref())
            .map(|a| a.root);
        let human = self.hero.as_ref().map(|a| a.root);
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Default::default();
        };
        let origin = array3(&self.package.manifest["region"]["center_wow"])
            .map(menilla_assets::wow_to_myth)
            .unwrap_or(Vec3::ZERO);
        let native_display = self.mage_asset.decoded.metadata["display_id"]
            .as_u64()
            .unwrap_or(0) as u32;
        let mut units = Vec::new();
        let mut plants = Vec::new();
        for actor in self
            .hero
            .iter()
            .chain(self.enemies.values())
            .chain(self.summons.values())
            .chain(self.talent_pet.iter())
            .chain(self.hero_form.iter())
            .chain(self.corpses.values().map(|c| &c.actor))
        {
            let pose = if Some(actor.root) == human {
                self.hero_pose.as_ref()
            } else {
                actor.source_animation.as_ref().map(|(p, _)| p)
            };
            // Drain even an inspection/replaced body, so old plants never replay on return.
            let events = pose.map_or_else(Vec::new, ActorPoseHandle::drain_footplant_events);
            if (Some(actor.root) == human && human != selected) || self.inspection.is_some() {
                continue;
            }
            let Some(world) =
                menilla_world::runtime::source_visibility::live_world(scene, actor.root)
            else {
                continue;
            };
            let position = Vec3::from(world.translation);
            let (_, rotation, _) = world.to_scale_rotation_translation();
            let yaw = rotation.to_euler(EulerRot::YXZ).0;
            let model = if Some(actor.root) == human {
                &self.mage_asset
            } else {
                self.enemy_assets
                    .get(&actor.role)
                    .unwrap_or(&self.monster_asset)
            };
            let display = model.decoded.metadata["display_id"].as_u64().unwrap_or(0) as u32;
            let local = Some(actor.root) == selected;
            let facts = prepared.body(display);
            let height = prepared
                .body(if local { native_display } else { display })
                .height(actor.scale);
            units.push(SurfaceUnit {
                root: actor.root,
                local,
                position: position + origin,
                yaw,
                scale: actor.scale,
                height,
                movement_flags: local.then_some(self.hero_locomotion.output().flags),
            });
            let Some(spec) = facts.footprint else {
                continue;
            };
            if events.is_empty() {
                continue;
            }
            let visible = self.source_renderer.body_visible(scene, actor.root);
            let environment =
                self.source_renderer
                    .audio_environment(scene, &self.source_scene, actor.root);
            let admitted = visible
                && environment.is_some_and(|e| surfaces.is_some_and(|s| s.leaves_footprints(e)));
            for event in events {
                let Some(side) =
                    menilla_world::runtime::source_model_shakes::footfall_side(&event.ident)
                else {
                    continue;
                };
                let point = menilla_assets::source_attachments::event_point(
                    scene,
                    actor.root,
                    event.bone,
                    event.offset,
                    event.source_point,
                )
                .unwrap_or(position);
                plants.push(FootPlant {
                    local,
                    point,
                    yaw,
                    scale: actor.scale,
                    spec,
                    side,
                    admitted,
                    hover: local && self.hero_locomotion.output().flags
                        & menilla_assets::source_creature_animation::move_flags::HOVER != 0,
                    // Core does not expose stealth/ghost unit flags in this host.
                    stealth: false,
                    ghost: false,
                });
            }
        }
        self.surface_feedback.sync(
            self.source_scene.liquid_surfaces().unwrap_or(&[]),
            units,
            plants,
            self.camera_eye,
            now,
            dt,
            water_ripples,
        );
        self.surface_feedback.frames(
            textures,
            self.camera_eye,
            self.camera_target - self.camera_eye,
            now,
        )
    }
}
