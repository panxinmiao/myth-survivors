//! Snapshot, scene and source-room facts for Menilla's camera controller.
//! Camera algorithms, options, channels and collision queries live in Menilla.
use super::*;
use menilla_world::runtime::camera::{
    self as source, collision::CollisionWorld, CameraPose, CameraSubject, SubjectState,
};

pub(super) fn prepare_collision(package: &WowPackage) -> Result<CollisionWorld, Box<dyn Error>> {
    let origin = array3(&package.manifest["region"]["center_wow"])
        .map(menilla_assets::wow_to_myth)
        .unwrap_or(Vec3::ZERO);
    Ok(CollisionWorld::from_environment(
        package.environment.as_deref(),
        origin,
        &package.camera_solids()?,
        &[],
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
