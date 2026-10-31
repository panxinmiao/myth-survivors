//! Snapshot, scene and source-room facts for Menilla's camera controller.
//! Camera algorithms, options, channels and collision queries live in Menilla.
use super::*;
use menilla_world::runtime::camera::{
    self as source, collision::CollisionWorld, CameraPose, CameraSubject, SubjectState,
};

pub(super) fn prepare_collision(
    package: &WowPackage,
    body_solids: &[[Vec3; 3]],
) -> Result<CollisionWorld, Box<dyn Error>> {
    let origin = array3(&package.manifest["region"]["center_wow"])
        .map(menilla_assets::wow_to_myth)
        .unwrap_or(Vec3::ZERO);
    Ok(CollisionWorld::from_environment(
        package.environment.as_deref(),
        origin,
        &package.camera_solids()?,
        body_solids,
    )?)
}

pub(super) fn subject(
    snapshot: &Snapshot,
    feet: Vec3,
    model: &ModelAsset,
    nearclip: f32,
    surface_y: Option<f32>,
) -> CameraSubject {
    CameraSubject {
        feet,
        pivot_height: source::model_pivot_height(&model.decoded, model.scale, false),
        movement: SubjectState {
            move_flags: locomotion_flags(snapshot.hero.locomotion),
            facing: snapshot.hero.locomotion.facing,
            speed: snapshot.hero.locomotion.speed,
            ..Default::default()
        },
        nearclip,
        surface_y,
    }
}

impl WowWorld {
    /// The existing world clock and followed body's actual facing/flags. No
    /// camera-relative shake axis or reconstructed flight/charge state.
    pub(crate) fn source_camera_shake_frame(&self) -> (Vec3, f32, f32, bool) {
        (
            self.camera_eye - self.camera_shake_offset,
            self.hero_locomotion.output().body_yaw,
            self.clock,
            self.camera_shake_suspended
                || self.inspection.is_some()
                || self.hero_locomotion.output().flags
                    & menilla_assets::source_creature_animation::move_flags::SWIMMING
                    != 0,
        )
    }

    /// Present after animation and before FX submission. Translate the actual
    /// camera without rotating it or feeding shake back into CameraRig state.
    /// Repeated presentation of one source frame replaces its offset.
    pub(crate) fn apply_source_camera_shake(&mut self, engine: &mut Engine, offset: Vec3) {
        if !offset.is_finite() {
            return;
        }
        let delta = offset - self.camera_shake_offset;
        if delta == Vec3::ZERO {
            return;
        }
        let Some(scene) = engine.scene_manager.active_scene_mut() else {
            return;
        };
        self.camera_eye += delta;
        self.camera_target += delta;
        self.camera_shake_offset = offset;
        scene.edit_camera_bundle(self.camera, |transform, camera| {
            transform.position += delta;
            camera.mark_next_view_update_continuous();
        });
        // Existing generic extraction flush: dirty matrices/camera cache only,
        // never a second Engine/animation/behavior update.
        scene.flush_dirty_world_matrices();
        let (minute, density) = self.environment.light_inputs();
        self.source_scene.sync_environment(
            scene.camera(self.camera),
            scene.node(self.camera).map(|n| &n.transform),
            0.,
            self.inspection.is_some(),
            self.package.lighting_catalog.as_deref(),
            minute,
            density,
        );
        let camera = Affine3A::from_mat4(
            Mat4::look_at_rh(self.camera_eye, self.camera_target, Vec3::Y).inverse(),
        );
        if let Err(error) = self
            .live_doodads
            .sync(scene, &self.source_scene, camera, 0.)
        {
            self.load_error = Some(error.to_string());
        }
        for prop in &mut self.statics {
            if let Some(root) = prop.node.filter(|root| self.live_doodads.contains(*root)) {
                prop.visible = scene.node(root).is_some_and(|node| node.visible);
            }
        }
        self.source_renderer.sync(scene, &self.source_scene, 0.);
        self.source_renderer
            .sync_body_visibility(scene, &self.source_scene);
        self.source_scene.publish_terrain(scene);
        self.environment.refresh_camera(
            scene,
            &self.source_scene,
            self.package.lighting_catalog.as_deref(),
        );
        // Atmosphere may move camera-relative nodes; publish their matrices
        // without advancing any clocks or sampling a second animation pose.
        scene.flush_dirty_world_matrices();
    }

    pub(crate) fn camera_cvars(&mut self, get: impl Fn(&str) -> Option<String>) {
        self.camera_rig.sync_cvars(&get);
    }

    pub(super) fn update_camera(
        &mut self,
        scene: &mut Scene,
        snapshot: &Snapshot,
        dt: f32,
    ) -> CameraPose {
        if let Some(near) = self.camera_rig.projection_near() {
            if let Some(camera) = scene.camera_mut(self.camera) {
                if camera.near() != near {
                    camera.set_near(near);
                }
            }
        }
        let actor = self.hero_form.as_ref().or(self.hero.as_ref());
        let model = self
            .hero_form
            .as_ref()
            .and_then(|actor| self.enemy_assets.get(&actor.role))
            .unwrap_or(&self.mage_asset);
        let feet = actor.map_or_else(
            || {
                Vec3::new(
                    snapshot.hero.position.x,
                    snapshot.hero.ground_y + snapshot.hero.jump.height,
                    snapshot.hero.position.z,
                )
            },
            |actor| actor.position,
        );
        let surface = actor.and_then(|actor| {
            self.source_renderer
                .body_liquid(scene, &self.source_scene, actor.root)
        });
        let source_origin_y = self
            .source_scene
            .prepared_environment()
            .map_or(0., |(_, origin)| origin.y);
        let mut subject = subject(
            snapshot,
            feet,
            model,
            scene.camera(self.camera).map_or(0.05, Camera::near),
            surface.map(|liquid| liquid.surface_z - source_origin_y),
        );
        subject.movement.move_flags = self.hero_locomotion.output().flags;
        subject.movement.command = self.camera_rig.command_word();
        subject.pivot_height = source::model_pivot_height(
            &model.decoded,
            actor.map_or(model.scale, |actor| actor.scale),
            subject.movement.move_flags
                & menilla_assets::source_creature_animation::move_flags::SWIMMING
                != 0,
        );
        let pose = self
            .camera_rig
            .update_subject(subject, dt, &self.camera_collision);
        for actor in self.hero.iter().chain(self.hero_form.iter()) {
            menilla_world::runtime::wow_material_animation::set_camera_fade(
                scene,
                actor.root,
                self.camera_rig.self_fade_alpha(),
            );
        }
        pose
    }
}
