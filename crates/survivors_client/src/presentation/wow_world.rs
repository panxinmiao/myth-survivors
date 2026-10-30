//! Myth view of the authoritative survivors snapshot using local WoW imports.
//! Scene handles, animation choices and corpse lifetimes are presentation only.
mod haze;
mod interaction;
mod lighting;
mod markers;
mod picking;
pub(crate) use picking::WorldHover;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::Path,
    sync::Arc,
};

use myth::prelude::*;
use serde_json::{json, Value};
use survivors_core::{
    BossId, Event, HeroSnapshot, JumpSnapshot, LocomotionSnapshot, Phase, Snapshot,
    Vec2 as CoreVec2,
};

use crate::{
    assets::wow_assets::WowPackage,
    presentation::camera::{CameraInput, CameraRig},
    presentation::wow_actor_pose::{ActorPoseHandle, ActorPoseSource, PreparedAppearanceRig},
};

const CORPSE_SECONDS: f32 = 5.0;
const MAX_CORPSES: usize = 48;
const CANOPY_OPACITY: f32 = 0.12;
const CAMERA_FOCUS_HEIGHT: f32 = 1.9;

fn enemy_role(boss: Option<BossId>, archetype_id: u32) -> String {
    boss.map_or_else(|| format!("enemy_{archetype_id}"), |id| id.key().to_owned())
}

// Pinned benilla creature_anim/select.rs MOVEMENTFLAGS and player/gait.rs.
const FORWARD: u32 = 1;
const BACKWARD: u32 = 2;
const STRAFE_LEFT: u32 = 4;
const STRAFE_RIGHT: u32 = 8;
const TURN_LEFT: u32 = 16;
const TURN_RIGHT: u32 = 32;
const WALK_MODE: u32 = 256;
const FALLING: u32 = 0x2000;
const FALLING_FAR: u32 = 0x4000;
const ANY_MOVE: u32 = FORWARD | BACKWARD | STRAFE_LEFT | STRAFE_RIGHT;

#[derive(Default)]
struct LocomotionPresentation {
    initialized: bool,
    aim: f32,
    body_yaw: f32,
    yaw_gap: f32,
    flags: u32,
    speed: f32,
    sequence: u64,
    airborne_dirs: u32,
    airborne_cast_sequence: Option<u64>,
    was_far: bool,
}

impl LocomotionPresentation {
    fn accepted_cast(&mut self, jump: JumpSnapshot, layered: bool) {
        if jump.airborne && !layered {
            self.airborne_cast_sequence = Some(jump.sequence);
        }
    }

    fn update(&mut self, input: LocomotionSnapshot, jump: JumpSnapshot, dt: f32) {
        if !jump.airborne
            || (jump.falling_far && !self.was_far)
            || self
                .airborne_cast_sequence
                .is_some_and(|seq| seq != jump.sequence)
        {
            self.airborne_cast_sequence = None;
        }
        self.was_far = jump.falling_far;
        if !self.initialized {
            self.initialized = true;
            self.body_yaw = input.facing;
        }
        self.aim = input.facing;
        self.speed = input.speed;
        let mut flags = locomotion_flags(input);
        if jump.airborne {
            // Source player/flags.rs freezes only direction bits in flight;
            // walking/turn flags stay live. A standing air nudge seeds them once.
            if jump.sequence != self.sequence {
                self.sequence = jump.sequence;
                self.airborne_dirs = flags & ANY_MOVE;
            } else if self.airborne_dirs == 0 && jump.horizontal_velocity.length_squared() > 1e-8 {
                self.airborne_dirs = flags & ANY_MOVE;
            }
            flags = (flags & !ANY_MOVE) | self.airborne_dirs;
            flags |= FALLING;
            if jump.falling_far {
                flags |= FALLING_FAR;
            }
        } else {
            self.airborne_dirs = 0;
        }
        let moving = flags & ANY_MOVE != 0;
        let offset = strafe_body_offset(flags);
        let mut body_step = 0.;
        if dt > 0. {
            if offset != 0. {
                let current = wrap_angle(self.body_yaw - self.aim);
                self.body_yaw = wrap_angle(
                    self.aim + current + (offset - current) * (1. - (-17.26 * dt).exp()),
                );
            } else if moving || jump.airborne {
                self.body_yaw = self.aim;
            } else {
                let delta = wrap_angle(self.aim - self.body_yaw);
                let mut step = (delta.abs() - std::f32::consts::FRAC_PI_2).max(0.);
                if !input.turning {
                    step += dt * std::f32::consts::PI * 8.;
                }
                body_step = step.min(delta.abs()).copysign(delta);
                self.body_yaw = wrap_angle(self.body_yaw + body_step);
            }
        }
        if !moving && !jump.airborne {
            flags &= !(TURN_LEFT | TURN_RIGHT);
            if body_step > 1e-5 {
                flags |= TURN_LEFT;
            } else if body_step < -1e-5 {
                flags |= TURN_RIGHT;
            }
        }
        self.flags = flags;
        self.yaw_gap = wrap_angle(self.aim - self.body_yaw);
    }
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn locomotion_flags(input: LocomotionSnapshot) -> u32 {
    let mut flags = 0;
    if input.forward > 0. {
        flags |= FORWARD;
    }
    if input.forward < 0. {
        flags |= BACKWARD;
    }
    if input.strafe < 0. {
        flags |= STRAFE_LEFT;
    }
    if input.strafe > 0. {
        flags |= STRAFE_RIGHT;
    }
    if input.turn > 0. {
        flags |= TURN_LEFT;
    }
    if input.turn < 0. {
        flags |= TURN_RIGHT;
    }
    if input.walking {
        flags |= WALK_MODE;
    }
    flags
}

fn strafe_body_offset(flags: u32) -> f32 {
    let left = flags & STRAFE_LEFT != 0;
    let right = flags & STRAFE_RIGHT != 0;
    if left == right {
        return 0.;
    }
    let magnitude = if flags & (FORWARD | BACKWARD) != 0 {
        std::f32::consts::FRAC_PI_4
    } else {
        std::f32::consts::FRAC_PI_2
    };
    if left != (flags & BACKWARD != 0) {
        magnitude
    } else {
        -magnitude
    }
}

fn locomotion_gait(flags: u32, speed: f32, walk_speed: f32) -> &'static str {
    if flags & BACKWARD != 0 {
        "walk_backwards"
    } else if flags & ANY_MOVE != 0 {
        if speed >= 11. {
            "sprint"
        } else if speed > 2. * walk_speed {
            "run"
        } else {
            "walk"
        }
    } else if flags & TURN_LEFT != 0 {
        "shuffle_left"
    } else if flags & TURN_RIGHT != 0 {
        "shuffle_right"
    } else {
        "idle"
    }
}

/// This slice's class-A spell pose (52) is not in the source COMBAT set.
/// `route_oneshot` therefore does not treat FALLING alone as committed lower body.
fn source_cast_layered(flags: u32) -> bool {
    flags & (ANY_MOVE | TURN_LEFT | TURN_RIGHT) != 0
}

struct ModelAsset {
    prefab: PrefabHandle,
    decoded: Arc<myth_wow_assets::DecodedModel>,
    scale: f32,
    min_y: f32,
    clips: BTreeMap<String, String>,
    move_speeds: BTreeMap<String, f32>,
    durations: BTreeMap<String, f32>,
}

struct PendingMageAppearance {
    key: String,
    model: ModelAsset,
    lease: myth_wow_assets::PublishedModel,
    motion: Arc<ActorPoseSource>,
    rig: Option<Arc<PreparedAppearanceRig>>,
}

#[derive(Default)]
struct JumpPresentation {
    sequence: u64,
    was_airborne: bool,
    landing: Option<Landing>,
    takeoffs: u64,
    landings: u64,
    last: JumpSnapshot,
    landed_report: Option<(u64, bool)>,
    last_landed_sequence: Option<u64>,
}

struct Landing {
    moving: bool,
    until: f32,
    flags: Option<u32>,
    clip: &'static str,
}

impl JumpPresentation {
    fn observe_landing(&mut self, sequence: u64, falling_far: bool) {
        if self.last_landed_sequence != Some(sequence) {
            self.landed_report = Some((sequence, falling_far));
        }
    }

    /// Source 37 -> 38, then 39 stopped or 187 moving (0x602c60).
    /// This is only an animation bracket; core owns takeoff and contact.
    #[cfg(test)]
    fn update(
        &mut self,
        jump: JumpSnapshot,
        clock: f32,
        moving: bool,
        durations: &BTreeMap<String, f32>,
    ) -> Option<&'static str> {
        self.update_flags(
            jump,
            clock,
            moving,
            durations,
            Some(if moving { FORWARD } else { 0 }),
        )
    }

    fn update_flags(
        &mut self,
        jump: JumpSnapshot,
        clock: f32,
        moving: bool,
        durations: &BTreeMap<String, f32>,
        flags: Option<u32>,
    ) -> Option<&'static str> {
        // Core can cross FALLINGFAR and contact inside one render interval. Its
        // Landed edge preserves the source arc latch that the final snapshot
        // has already cleared; a previous render snapshot cannot prove it.
        let landed_report = self
            .landed_report
            .take()
            .filter(|&(sequence, _)| sequence == jump.sequence && !jump.airborne);
        if jump.sequence != self.sequence {
            self.sequence = jump.sequence;
            self.takeoffs += 1;
            self.landing = None;
        }
        let previous = self.last;
        self.last = jump;
        if jump.airborne {
            self.was_airborne = true;
            self.landing = None;
            if jump.falling_far {
                return Some("fall");
            }
            // A step-off has no 37/38 bracket. The caller retains the armed
            // base until Fall's latch or contact, exactly as driver/mode.rs.
            if jump.launch_speed == 0. {
                return None;
            }
            return Some(
                if jump.elapsed < durations.get("jump_start").copied().unwrap_or(0.) {
                    "jump_start"
                } else {
                    "jump"
                },
            );
        }
        if self.was_airborne || landed_report.is_some() {
            self.was_airborne = false;
            self.landings += 1;
            self.last_landed_sequence = Some(jump.sequence);
            let was_far = landed_report.map_or(previous.falling_far, |(_, far)| far);
            let name = match flags {
                _ if jump.launch_speed == 0. && !was_far => None,
                Some(flags) if flags & ANY_MOVE == 0 => Some("jump_end"),
                Some(flags) if flags & (BACKWARD | WALK_MODE) != 0 => None,
                _ if moving => Some("jump_land_run"),
                _ => Some("jump_end"),
            };
            self.landing = name.map(|clip| Landing {
                moving,
                until: clock + durations.get(clip).copied().unwrap_or(0.),
                flags,
                clip,
            });
        }
        if self
            .landing
            .as_ref()
            .is_some_and(|land| land.moving != moving || land.flags != flags || clock >= land.until)
        {
            // The reference re-picks gait on a movement-flag change; a landing
            // pose never delays the player's next movement or takeoff.
            self.landing = None;
        }
        self.landing.as_ref().map(|land| land.clip)
    }
}

#[derive(Default)]
struct CastClock {
    until: f32,
    clip: &'static str,
}

struct StaticView {
    prefab: PrefabHandle,
    asset_key: String,
    source: String,
    position: Vec3,
    rotation: Quat,
    scale: f32,
    node: Option<NodeHandle>,
    radius: f32,
    visible: bool,
}

struct Actor {
    role: String,
    root: NodeHandle,
    previous: CoreVec2,
    position: Vec3,
    facing: f32,
    clip: String,
    scale: f32,
    moving_until: f32,
    next_attack_at: f32,
}

struct Corpse {
    actor: Actor,
    age: f32,
}

struct CutawayLeaf {
    node: NodeHandle,
    original_material: MaterialHandle,
    original_cast_shadows: bool,
    faded_material: MaterialHandle,
    faded: bool,
}

/// The package owns the render/collision coordinate contract. This view never
/// advances rules or writes through the simulation.
pub struct WowWorld {
    pub class_id: survivors_core::ClassId,
    package: Arc<WowPackage>,
    camera: NodeHandle,
    haze: myth::renderer::graph::core::TemplateFullscreenPass,
    markers: markers::WorldMarkers,
    interaction: interaction::InteractionFeedback,
    aspect: f32,
    camera_target: Vec3,
    camera_eye: Vec3,
    camera_fov_y: f32,
    camera_rig: CameraRig,
    camera_solids: Arc<Vec<[Vec3; 3]>>,
    camera_collision_limited: bool,
    mage_asset: ModelAsset,
    pending_mage_appearance: Option<PendingMageAppearance>,
    mage_appearance_key: Option<String>,
    mage_appearance_lease: Option<myth_wow_assets::PublishedModel>,
    mage_appearance_rig: Option<Arc<PreparedAppearanceRig>>,
    mage_appearance_error: Option<String>,
    monster_asset: ModelAsset,
    enemy_assets: BTreeMap<String, ModelAsset>,
    statics: Vec<StaticView>,
    cutaway_leaves: Vec<CutawayLeaf>,
    hero: Option<Actor>,
    talent_pet: Option<Actor>,
    summons: BTreeMap<u64, Actor>,
    hero_form: Option<Actor>,
    form_events: Option<crate::presentation::wow_actor_pose::NativeAttackEvents>,
    motion_source: Arc<ActorPoseSource>,
    hero_pose: Option<ActorPoseHandle>,
    hero_jump: JumpPresentation,
    hero_locomotion: LocomotionPresentation,
    enemies: BTreeMap<u64, Actor>,
    corpses: BTreeMap<u64, Corpse>,
    gems: BTreeMap<u64, NodeHandle>,
    gem_geometry: GeometryHandle,
    gem_material: MaterialHandle,
    run_id: u64,
    clock: f32,
    material_clock: super::wow_material_animation::SceneClock,
    cast_clock: CastClock,
    transitions: BTreeMap<String, u64>,
    corpses_created: u64,
    position_samples: u64,
    max_ground_error: f32,
    load_error: Option<String>,
    inspection: Option<NodeHandle>,
    inspection_role: Option<String>,
    pose_readback: Value,
}

impl WowWorld {
    /// Menu and world use the same source body. Keep its immutable decoded
    /// animation bank when all identities match; otherwise load normally.
    pub(crate) fn reusable_pose(
        &self,
        package: &WowPackage,
        class_id: survivors_core::ClassId,
    ) -> Option<Arc<ActorPoseSource>> {
        (self.class_id == class_id
            && self.package.source.fingerprint == package.source.fingerprint
            && self.package.manifest["models"]["mage"]["source_m2"]
                == package.manifest["models"]["mage"]["source_m2"])
            // Menu imports a smaller clip selection than combat. Rebind the
            // destination names against the same complete source sequences;
            // each sequence is validated by for_appearance before reuse.
            .then(|| {
                self.motion_source
                    .for_appearance(&package.manifest["models"]["mage"], class_id)
                    .ok()
            })
            .flatten()
    }

    pub(crate) fn new_with_pose(
        engine: &mut Engine,
        snapshot: &Snapshot,
        package: Arc<WowPackage>,
        data: &Path,
        prepared_pose: Option<Arc<ActorPoseSource>>,
    ) -> Result<Self, Box<dyn Error>> {
        let _models_timing =
            crate::presentation::loading_metrics::Stage::new("scene_actor_handles", "");
        let mut mage_asset = load_model(engine, &package, "mage", 1.0)?;
        configure_class_pose(&mut mage_asset, snapshot.class_id);
        let monster_asset = load_model(engine, &package, "monster", 0.58)?;
        let mut enemy_assets = BTreeMap::new();
        for role in package.manifest["models"]
            .as_object()
            .ok_or_else(|| invalid("models missing"))?
            .keys()
            .filter(|key| key.as_str() != "mage" && key.as_str() != "monster")
        {
            let scale = package.manifest["models"][role]["world_scale"]
                .as_f64()
                .unwrap_or(1.) as f32;
            enemy_assets.insert(role.clone(), load_model(engine, &package, role, scale)?);
        }
        for name in [
            "jump_start",
            "jump",
            "jump_end",
            "jump_land_run",
            "walk_backwards",
            "shuffle_left",
            "shuffle_right",
            "sprint",
            "fall",
        ] {
            if !mage_asset.clips.contains_key(name) {
                return Err(invalid(&format!("current asset cache missing {name}")).into());
            }
        }
        drop(_models_timing);
        let _motion_timing = crate::presentation::loading_metrics::Stage::new(
            "scene_actor_pose",
            if prepared_pose.is_some() {
                "reused"
            } else if package.region_ready() {
                "map_decode"
            } else {
                "menu_decode"
            },
        );
        let motion_source = match prepared_pose {
            Some(source) => source,
            None => ActorPoseSource::load_for_class(data, &package.manifest, snapshot.class_id)?,
        };
        drop(_motion_timing);
        let _static_timing =
            crate::presentation::loading_metrics::Stage::new("scene_static_handles", "");
        let region = &package.manifest["region"];
        let mut statics = Vec::new();
        if package.region_ready() {
            let terrain = region["asset_key"]
                .as_str()
                .ok_or_else(|| invalid("native terrain key missing"))?;
            statics.push(StaticView {
                prefab: load_prefab(engine, &package, terrain)?,
                asset_key: terrain.to_owned(),
                source: terrain.to_owned(),
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: 1.,
                node: None,
                radius: f32::INFINITY,
                visible: true,
            });
        }
        if let Some(layers) = region["terrain_surroundings"].as_array() {
            for layer in layers {
                let path = layer["asset_key"]
                    .as_str()
                    .ok_or_else(|| invalid("surrounding terrain key missing"))?;
                statics.push(StaticView {
                    prefab: load_prefab(engine, &package, path)?,
                    asset_key: path.to_owned(),
                    source: path.to_owned(),
                    position: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: 1.,
                    node: None,
                    radius: f32::INFINITY,
                    visible: true,
                });
            }
        }
        if let Some(instances) = region["instances"].as_array() {
            for instance in instances {
                if instance["rendered_by_base"].as_bool() == Some(true) {
                    continue;
                }
                let path = instance["asset_key"]
                    .as_str()
                    .ok_or_else(|| invalid("region instance native key missing"))?;
                let handle = load_prefab(engine, &package, path)?;
                let rotation = array4(&instance["rotation"])
                    .map(Quat::from_array)
                    .unwrap_or(Quat::IDENTITY)
                    .normalize();
                statics.push(StaticView {
                    prefab: handle,
                    asset_key: path.to_owned(),
                    source: instance["source"].as_str().unwrap_or(path).into(),
                    position: array3(&instance["position"])
                        .map(Vec3::from)
                        .ok_or_else(|| invalid("invalid prop position"))?,
                    rotation,
                    scale: instance["scale"].as_f64().unwrap_or(1.) as f32,
                    node: None,
                    radius: ["min", "max"]
                        .into_iter()
                        .filter_map(|key| array3(&instance["validation"]["bounds"][key]))
                        .map(|v| Vec3::from(v).length())
                        .fold(0.0_f32, f32::max)
                        .max(1.)
                        * instance["scale"].as_f64().unwrap_or(1.) as f32,
                    visible: true,
                });
            }
        }
        drop(_static_timing);
        let _collision_timing =
            crate::presentation::loading_metrics::Stage::new("scene_camera_collision", "");
        let camera_solids = load_camera_solids(&package)?;
        drop(_collision_timing);
        let _gpu_timing = crate::presentation::loading_metrics::Stage::new("scene_views", "");
        let region_lighting = lighting::RegionLighting::from_region(&package.manifest["region"]);
        let haze = haze::create(engine, region_lighting);
        let chest = &package.manifest["pickups"]["cache"];
        let chest_prefab = chest["asset_key"]
            .as_str()
            .map(|path| load_prefab(engine, &package, path))
            .transpose()?;
        let material_clock = super::wow_material_animation::SceneClock::default();
        let markers = markers::WorldMarkers::new(
            &engine.assets,
            chest_prefab,
            chest["asset_key"]
                .as_str()
                .and_then(|key| package.models.get(key))
                .cloned(),
            material_clock.clone(),
            chest["bounds"]["min"][1].as_f64().unwrap_or(0.) as f32,
        );
        let scene = engine.scene_manager.create_active();
        scene.background.set_mode(BackgroundMode::gradient(
            region_lighting.sky_top.extend(1.),
            region_lighting.sky_bottom.extend(1.),
        ));
        scene.environment.set_ambient_light(region_lighting.ambient);
        scene.tone_mapping.set_exposure(1.0);
        scene.bloom.set_enabled(true);
        scene.bloom.set_strength(0.025);
        scene.bloom.set_radius(0.003);
        let mut sun = Light::new_directional(region_lighting.sun, region_lighting.sun_intensity);
        sun.cast_shadows = true;
        if let Some(shadow) = sun.shadow.as_mut() {
            shadow.map_size = 2048;
            shadow.cascade_count = 2;
            shadow.max_shadow_distance = 95.;
            shadow.normal_bias = 0.015;
        }
        let light = scene.add_light(sun);
        scene
            .edit_node(light)
            .set_position(-23., 38., -16.)
            .look_at(Vec3::ZERO);
        let aspect = 16. / 9.;
        let mut camera_rig = CameraRig::default();
        let camera = scene.add_camera(Camera::new_perspective(55., aspect, 0.05));
        scene.active_camera = Some(camera);
        // Menu staging has no terrain and is never allowed to start simulation.
        let ground = if package.region_ready() {
            package
                .ground
                .sample(snapshot.hero.position)
                .expect("validated playable terrain at hero start")
        } else {
            0.
        };
        let target = Vec3::new(
            snapshot.hero.position.x,
            ground + CAMERA_FOCUS_HEIGHT,
            snapshot.hero.position.z,
        );
        let pose = camera_rig.update(target, 0.);
        scene
            .edit_node(camera)
            .set_position_vec(pose.eye)
            .look_at(pose.target);
        let gem_geometry = engine.assets.geometries.add(Geometry::new_sphere(0.18));
        let gem_material = engine
            .assets
            .materials
            .add(UnlitMaterial::new(Vec4::new(0.12, 0.92, 0.68, 1.)));
        drop(_gpu_timing);
        let _interaction_timing =
            crate::presentation::loading_metrics::Stage::new("scene_interaction", "");
        let interaction =
            interaction::InteractionFeedback::load(&package.source, &package.manifest)?;
        drop(_interaction_timing);
        let mut world = Self {
            package,
            camera,
            haze,
            markers,
            interaction,
            aspect,
            camera_target: target,
            camera_eye: pose.eye,
            camera_fov_y: pose.fov_y_degrees,
            camera_rig,
            camera_solids,
            camera_collision_limited: false,
            mage_asset,
            pending_mage_appearance: None,
            mage_appearance_key: None,
            mage_appearance_lease: None,
            mage_appearance_rig: None,
            mage_appearance_error: None,
            monster_asset,
            enemy_assets,
            statics,
            cutaway_leaves: Vec::new(),
            hero: None,
            talent_pet: None,
            summons: BTreeMap::new(),
            hero_form: None,
            form_events: None,
            motion_source,
            class_id: snapshot.class_id,
            hero_pose: None,
            hero_jump: JumpPresentation::default(),
            hero_locomotion: LocomotionPresentation::default(),
            enemies: BTreeMap::new(),
            corpses: BTreeMap::new(),
            gems: BTreeMap::new(),
            gem_geometry,
            gem_material,
            run_id: snapshot.run_id,
            clock: 0.,
            material_clock,
            cast_clock: CastClock::default(),
            transitions: BTreeMap::new(),
            corpses_created: 0,
            position_samples: 0,
            max_ground_error: 0.,
            load_error: None,
            inspection: None,
            inspection_role: None,
            pose_readback: Value::Null,
        };
        let _sync_timing =
            crate::presentation::loading_metrics::Stage::new("scene_initial_sync", "");
        world.sync(engine, snapshot, &[], 0.);
        Ok(world)
    }

    pub fn camera_input(&mut self, input: CameraInput) {
        self.camera_rig.apply_input(input);
    }

    /// Queue a source-dressed actor. The current hero stays visible until its
    /// replacement prefab, clips and source pose are all ready and validated.
    pub fn queue_appearance_with_rig(
        &mut self,
        engine: &Engine,
        appearance: &myth_wow_assets::NativeAppearance,
        rig: &Arc<PreparedAppearanceRig>,
    ) -> Result<(), Box<dyn Error>> {
        rig.validate(appearance)?;
        self.queue_appearance_inner(engine, appearance, Some(rig.clone()))
    }

    fn queue_appearance_inner(
        &mut self,
        engine: &Engine,
        appearance: &myth_wow_assets::NativeAppearance,
        rig: Option<Arc<PreparedAppearanceRig>>,
    ) -> Result<(), Box<dyn Error>> {
        if self.mage_appearance_key.as_deref() == Some(appearance.key.as_str()) {
            self.pending_mage_appearance = None;
            return Ok(());
        }
        if self
            .pending_mage_appearance
            .as_ref()
            .is_some_and(|p| p.key == appearance.key)
        {
            return Ok(());
        }
        let motion = match &rig {
            Some(rig) => rig.pose(),
            None => self
                .motion_source
                .for_appearance(&appearance.model, self.class_id)?,
        };
        let lease = myth_wow_assets::publish_appearance(&engine.assets, appearance)?;
        let mut model = model_asset_from_value(
            lease.handle,
            &appearance.model,
            1.0,
            appearance.decoded.clone(),
        )?;
        configure_class_pose(&mut model, self.class_id);
        self.pending_mage_appearance = Some(PendingMageAppearance {
            key: appearance.key.clone(),
            model,
            lease,
            motion,
            rig,
        });
        self.mage_appearance_error = None;
        Ok(())
    }
    pub fn mage_appearance_error(&self) -> Option<&str> {
        self.mage_appearance_error.as_deref()
    }
    pub fn mage_appearance_key(&self) -> Option<&str> {
        self.mage_appearance_key.as_deref()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn markers_presentation_fixture(base: &Snapshot) -> (Snapshot, Vec<Event>) {
        markers::presentation_fixture(base)
    }
    /// Wire before tone mapping; UI and near combat effects remain unaffected.
    pub fn wire_haze<'a>(
        &'a self,
        graph: &mut myth::renderer::graph::core::RenderGraph<'a>,
        bb: myth::renderer::graph::core::GraphBlackboard,
    ) -> myth::renderer::graph::core::GraphBlackboard {
        if self.inspection.is_some() {
            bb
        } else {
            haze::wire(&self.haze, graph, bb)
        }
    }

    pub fn camera_follow(&mut self, input: crate::presentation::camera::CameraFollowInput) {
        self.camera_rig.set_follow_input(input);
    }

    pub fn camera_facing_yaw(&self) -> f32 {
        self.camera_rig.facing_yaw()
    }

    pub fn turn_camera(&mut self, delta: f32) {
        self.camera_rig.turn_yaw(delta);
    }

    pub fn set_camera_orbit(&mut self, yaw: f32, pitch: f32, distance: f32) {
        self.camera_rig.set_orbit_degrees(yaw, pitch, distance);
    }

    pub fn resize(&mut self, engine: &mut Engine, aspect: f32) {
        if !aspect.is_finite() || aspect <= 0. {
            return;
        }
        self.aspect = aspect;
        if let Some(scene) = engine.scene_manager.active_scene_mut() {
            if let Some(camera) = scene.camera_mut(self.camera) {
                camera.set_aspect(aspect);
            }
        }
    }

    pub fn ready(&self, engine: &Engine) -> bool {
        self.load_error.is_none()
            && self.markers.ready(&engine.assets)
            && self.hero.is_some()
            && self.hero_pose.is_some()
            && self.statics.iter().all(|s| s.node.is_some())
            && engine.assets.prefabs.get(self.mage_asset.prefab).is_some()
            && engine
                .assets
                .prefabs
                .get(self.monster_asset.prefab)
                .is_some()
            && self
                .enemy_assets
                .values()
                .all(|model| engine.assets.prefabs.get(model.prefab).is_some())
    }

    pub fn error(&self, engine: &Engine) -> Option<String> {
        if let Some(error) = self.markers.error(&engine.assets) {
            return Some(error);
        }
        if let Some(error) = &self.load_error {
            return Some(error.clone());
        }
        if let Some(error) = self
            .hero_pose
            .as_ref()
            .and_then(|pose| pose.stats()["error"].as_str().map(str::to_owned))
        {
            return Some(format!("source actor pose: {error}"));
        }
        for (role, handle) in [
            ("mage", self.mage_asset.prefab),
            ("monster", self.monster_asset.prefab),
        ] {
            if let Some(error) = engine.assets.prefabs.get_error(handle) {
                return Some(format!("{role} native prefab: {error}"));
            }
        }
        for prop in &self.statics {
            if let Some(error) = engine.assets.prefabs.get_error(prop.prefab) {
                return Some(format!("{}: {error}", prop.source));
            }
        }
        for (role, model) in &self.enemy_assets {
            if let Some(error) = engine.assets.prefabs.get_error(model.prefab) {
                return Some(format!("{role} native prefab: {error}"));
            }
        }
        None
    }

    pub fn sync(&mut self, engine: &mut Engine, snapshot: &Snapshot, events: &[Event], dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0., 0.25)
        } else {
            0.
        };
        let animate = matches!(snapshot.phase, Phase::Playing | Phase::Won | Phase::Lost);
        let visual_dt = if animate { dt } else { 0. };
        self.clock += visual_dt;
        self.material_clock.advance(visual_dt);
        let assets = engine.assets.clone();
        let Some(scene) = engine.scene_manager.active_scene_mut() else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let static_started = web_time::Instant::now();
        #[cfg(target_arch = "wasm32")]
        let mut static_installed = 0;
        for prop in &mut self.statics {
            if prop.node.is_none() {
                if let Some(prefab) = assets.prefabs.get(prop.prefab) {
                    let _timing = crate::presentation::loading_metrics::Stage::new(
                        "static_instance",
                        &prop.source,
                    );
                    let root = scene.instantiate(prefab.as_ref());
                    if let Some(decoded) = self.package.models.get(&prop.asset_key) {
                        if let Err(error) = super::wow_material_animation::install(
                            scene,
                            &assets,
                            root,
                            decoded,
                            &self.material_clock,
                            myth_wow_assets::material_animation::ModelAnimationKind::PlacedDoodad,
                        ) {
                            self.load_error = Some(error.to_string());
                        }
                    }
                    if let Err(error) =
                        crate::presentation::wow_billboards::attach(scene, root, self.camera)
                    {
                        self.load_error = Some(error.to_string());
                    }
                    scene
                        .edit_node(root)
                        .set_position_vec(prop.position)
                        .set_rotation(prop.rotation)
                        .set_scale(prop.scale);
                    // Preserve complete source trees. A local faded alternative
                    // is used only if a leaf mesh occludes the hero-camera ray.
                    if is_canopy_source(&prop.source) {
                        self.cutaway_leaves
                            .extend(cutaway_canopy(scene, &assets, root));
                    }
                    prop.node = Some(root);
                    // A map can contain hundreds of tree/building instances.
                    // Keep their initial graph/GPU discovery out of one frame;
                    // ready() still requires every requested instance.
                    #[cfg(target_arch = "wasm32")]
                    {
                        static_installed += 1;
                        if static_installed >= 16 || static_started.elapsed().as_secs_f64() >= 0.004
                        {
                            break;
                        }
                    }
                }
            }
        }
        if self.run_id != snapshot.run_id {
            self.camera_rig.reset_source_follow();
            if let Some(actor) = self.talent_pet.take() {
                scene.remove_node(actor.root);
            }
            for (_, actor) in std::mem::take(&mut self.summons) {
                scene.remove_node(actor.root);
            }
            if let Some(actor) = self.hero_form.take() {
                scene.remove_node(actor.root);
            }
            self.form_events = None;
            if let Some(actor) = self.hero.take() {
                scene.remove_node(actor.root);
            }
            for (_, actor) in std::mem::take(&mut self.enemies) {
                scene.remove_node(actor.root);
            }
            for (_, corpse) in std::mem::take(&mut self.corpses) {
                scene.remove_node(corpse.actor.root);
            }
            for (_, gem) in std::mem::take(&mut self.gems) {
                scene.remove_node(gem);
            }
            self.run_id = snapshot.run_id;
            self.hero_pose = None;
            self.hero_jump = JumpPresentation::default();
            self.hero_locomotion = LocomotionPresentation::default();
            self.cast_clock = CastClock::default();
            self.clock = 0.;
        }
        if let Some(pending) = self.pending_mage_appearance.as_ref() {
            if let Some(error) = assets.prefabs.get_error(pending.model.prefab) {
                let message = format!("Equipped hero native prefab: {error}");
                eprintln!("{message}");
                self.mage_appearance_error = Some(message);
                self.pending_mage_appearance = None;
            }
        }
        if self
            .pending_mage_appearance
            .as_ref()
            .is_some_and(|p| assets.prefabs.get(p.model.prefab).is_some())
        {
            let pending = self.pending_mage_appearance.take().unwrap();
            let prefab = assets
                .prefabs
                .get(pending.model.prefab)
                .expect("checked pending mage asset");
            let root = scene.instantiate(prefab.as_ref());
            if let Err(error) =
                crate::presentation::wow_billboards::attach(scene, root, self.camera)
            {
                self.load_error = Some(error.to_string());
            }
            let installed = check_clips(scene, root, &pending.model.clips).and_then(|_| {
                pending
                    .motion
                    .install(scene, root)
                    .map_err(|e| e.to_string())
            });
            match installed {
                Ok(pose) => {
                    if let Err(error) = super::wow_material_animation::install(
                        scene,
                        &assets,
                        root,
                        &pending.model.decoded,
                        &self.material_clock,
                        myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                    ) {
                        self.load_error = Some(error.to_string());
                    }
                    let position =
                        hero_position(&snapshot.hero, pending.model.min_y, pending.model.scale);
                    scene
                        .edit_node(root)
                        .set_position_vec(position)
                        .set_scale(pending.model.scale)
                        .set_rotation(Quat::from_rotation_y(self.hero_locomotion.body_yaw));
                    if let Some(old) = self.hero.take() {
                        scene.remove_node(old.root);
                    }
                    self.hero = Some(Actor {
                        role: "mage".into(),
                        root,
                        previous: snapshot.hero.position,
                        position,
                        facing: self.hero_locomotion.body_yaw,
                        clip: String::new(),
                        scale: pending.model.scale,
                        moving_until: 0.0,
                        next_attack_at: 0.0,
                    });
                    self.hero_pose = Some(pose);
                    self.motion_source = pending.motion;
                    self.mage_asset = pending.model;
                    self.mage_appearance_key = Some(pending.key);
                    // Old scene nodes are gone; release their resources only now.
                    self.mage_appearance_lease = Some(pending.lease);
                    // Source event bones and attachment indices change with the
                    // rig, atomically with replacement of the visible actor.
                    if pending.rig.is_some() {
                        self.mage_appearance_rig = pending.rig;
                    }
                    self.mage_appearance_error = None;
                }
                Err(error) => {
                    scene.remove_node(root);
                    let message = format!("Equipped hero pose: {error}");
                    eprintln!("{message}");
                    self.mage_appearance_error = Some(message);
                }
            }
        }
        if self.hero.is_none() {
            if let Some(prefab) = assets.prefabs.get(self.mage_asset.prefab) {
                let root = scene.instantiate(prefab.as_ref());
                if let Err(error) =
                    crate::presentation::wow_billboards::attach(scene, root, self.camera)
                {
                    self.load_error = Some(error.to_string());
                }
                if let Err(error) = check_clips(scene, root, &self.mage_asset.clips) {
                    self.load_error = Some(error);
                }
                let position = grounded(
                    &self.package,
                    snapshot.hero.position,
                    self.mage_asset.min_y,
                    self.mage_asset.scale,
                );
                scene
                    .edit_node(root)
                    .set_position_vec(position)
                    .set_scale(self.mage_asset.scale);
                self.hero = Some(Actor {
                    role: "mage".into(),
                    root,
                    previous: snapshot.hero.position,
                    position,
                    facing: 0.,
                    clip: String::new(),
                    scale: self.mage_asset.scale,
                    moving_until: 0.,
                    next_attack_at: 0.,
                });
            }
        }
        if self.hero_pose.is_none() {
            if let Some(hero) = &self.hero {
                match self.motion_source.install(scene, hero.root) {
                    Ok(handle) => {
                        self.hero_pose = Some(handle);
                        if let Err(error) = super::wow_material_animation::install(
                            scene,
                            &assets,
                            hero.root,
                            &self.mage_asset.decoded,
                            &self.material_clock,
                            myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                        ) {
                            self.load_error = Some(error.to_string());
                        }
                    }
                    Err(error) => {
                        self.load_error = Some(format!("source actor pose install: {error}"))
                    }
                }
            }
        }
        let cast_request = events
            .iter()
            .enumerate()
            .find_map(|(index, event)| match event {
                Event::Cast {
                    origin,
                    target,
                    skill,
                    ..
                } => {
                    let attack_id =
                        index
                            .checked_sub(1)
                            .and_then(|previous| match events[previous] {
                                Event::MeleeAttackStarted {
                                    attack_id,
                                    skill: attack_skill,
                                } if attack_skill == *skill => Some(attack_id),
                                _ => None,
                            });
                    Some((*target - *origin, attack_id, *skill))
                }
                _ => None,
            });
        let release_clip = cast_request.and_then(|request| {
            self.motion_source
                .release_clip(request.2, request.1.is_some())
        });
        for event in events {
            match *event {
                Event::Landed {
                    sequence,
                    falling_far,
                    ..
                } => {
                    self.hero_jump.observe_landing(sequence, falling_far);
                }
                Event::EnemyDied {
                    id,
                    position,
                    boss_id,
                    archetype_id,
                    ..
                } => {
                    let role = enemy_role(boss_id, archetype_id);
                    let model = self.enemy_assets.get(&role).unwrap_or(&self.monster_asset);
                    let actor = self
                        .enemies
                        .remove(&id)
                        .and_then(|actor| {
                            if actor.role == role {
                                Some(actor)
                            } else {
                                scene.remove_node(actor.root);
                                None
                            }
                        })
                        .or_else(|| {
                            let prefab = assets.prefabs.get(model.prefab)?;
                            let root = scene.instantiate(prefab.as_ref());
                            if let Err(error) = super::wow_material_animation::install(
                                scene,
                                &assets,
                                root,
                                &model.decoded,
                                &self.material_clock,
                                myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                            ) {
                                self.load_error = Some(error.to_string());
                            }
                            if let Err(error) = crate::presentation::wow_billboards::attach(
                                scene,
                                root,
                                self.camera,
                            ) {
                                self.load_error = Some(error.to_string());
                            }
                            let p = grounded(&self.package, position, model.min_y, model.scale);
                            scene
                                .edit_node(root)
                                .set_position_vec(p)
                                .set_scale(model.scale);
                            Some(Actor {
                                role: role.clone(),
                                root,
                                previous: position,
                                position: p,
                                facing: 0.,
                                clip: String::new(),
                                scale: model.scale,
                                moving_until: 0.,
                                next_attack_at: 0.,
                            })
                        });
                    if let Some(mut actor) = actor {
                        actor.position =
                            grounded(&self.package, position, model.min_y, actor.scale);
                        scene.edit_node(actor.root).set_position_vec(actor.position);
                        play(
                            scene,
                            &mut actor,
                            "death",
                            &model.clips,
                            &mut self.transitions,
                        );
                        self.corpses.insert(id, Corpse { actor, age: 0. });
                        self.corpses_created += 1;
                    }
                }
                _ => {}
            }
        }
        if let Some(hero) = &mut self.hero {
            let far_edge = snapshot.hero.jump.falling_far && !self.hero_locomotion.was_far;
            self.hero_locomotion
                .update(snapshot.hero.locomotion, snapshot.hero.jump, visual_dt);
            if far_edge {
                // Retire the old Jump-under cast before this frame's one-shots;
                // a fresh full-body cast can then own Swing-under-Fall.
                self.cast_clock.until = self.clock;
                if let Some(pose) = &self.hero_pose {
                    pose.hold_airborne_base(false);
                }
            }
            let moving = self.hero_locomotion.flags & ANY_MOVE != 0;
            let turning = self.hero_locomotion.flags & (TURN_LEFT | TURN_RIGHT) != 0;
            let layered = source_cast_layered(self.hero_locomotion.flags);
            let accepted_cast = self.hero_pose.as_ref().is_some_and(|pose| {
                pose.hold_airborne_base(self.hero_locomotion.airborne_cast_sequence.is_some());
                let accepted =
                    pose.sync_with_clip(visual_dt, release_clip, layered, snapshot.hero.hp > 0.);
                if accepted {
                    if let Some(attack_id) = cast_request.and_then(|request| request.1) {
                        pose.bind_attack(attack_id);
                    }
                }
                accepted
            });
            if accepted_cast && !layered {
                let clip = release_clip.expect("accepted cast has a source clip");
                self.cast_clock.clip = clip;
                self.hero_locomotion
                    .accepted_cast(snapshot.hero.jump, layered);
                self.cast_clock.until =
                    self.clock + self.mage_asset.durations.get(clip).copied().unwrap_or(1.);
                if let Err(error) = play_locomotion(
                    scene,
                    hero,
                    clip,
                    &self.mage_asset,
                    self.hero_pose.as_ref(),
                    &mut self.transitions,
                    true,
                ) {
                    self.load_error = Some(format!("locomotion cast: {error}"));
                }
            }
            if moving || turning {
                // Instant auto-casts cannot replace the leg cycle or defer a
                // stationary cast until movement stops.
                self.cast_clock.until = self.clock;
            }
            hero.facing = self.hero_locomotion.body_yaw;
            if let Some(pose) = &self.hero_pose {
                pose.set_body_twist(self.hero_locomotion.yaw_gap);
            }
            let position = hero_position(&snapshot.hero, self.mage_asset.min_y, hero.scale);
            hero.position = position;
            scene
                .edit_node(hero.root)
                .set_position_vec(position)
                .set_rotation(Quat::from_rotation_y(hero.facing));
            if animate || hero.clip.is_empty() {
                if self.hero_jump.landing.is_some()
                    && landing_action_finished(scene, hero, &self.mage_asset.clips)
                {
                    self.hero_jump.landing = None;
                }
                let new_jump = snapshot.hero.jump.airborne
                    && snapshot.hero.jump.sequence != self.hero_jump.sequence;
                let mut jump_clip = self.hero_jump.update_flags(
                    snapshot.hero.jump,
                    self.clock,
                    moving,
                    &self.mage_asset.durations,
                    Some(self.hero_locomotion.flags),
                );
                if accepted_cast && !layered {
                    self.hero_jump.landing = None;
                    jump_clip = None;
                }
                let held_clip = hero.clip.clone();
                let mut clip = if snapshot.hero.hp <= 0. {
                    "death"
                } else if self.hero_locomotion.airborne_cast_sequence.is_some() {
                    // Swing over Jump/Fall holds bone 0 until contact.
                    self.cast_clock.clip
                } else if let Some(clip) = jump_clip {
                    clip
                } else if snapshot.hero.jump.airborne
                    && snapshot.hero.jump.launch_speed == 0.
                    && !snapshot.hero.jump.falling_far
                    && !hero.clip.is_empty()
                {
                    // Short step-offs retain the armed gait and its cursor.
                    held_clip.as_str()
                } else if moving || turning {
                    locomotion_gait(
                        self.hero_locomotion.flags,
                        self.hero_locomotion.speed,
                        snapshot.hero.speed * (2.5 / 7.),
                    )
                } else if self.clock < self.cast_clock.until {
                    self.cast_clock.clip
                } else {
                    "idle"
                };
                let finished = actor_action_finished(scene, hero, &self.mage_asset.clips);
                if clip == "idle" && is_shuffle(&hero.clip) && !finished {
                    clip = if hero.clip == "shuffle_left" {
                        "shuffle_left"
                    } else {
                        "shuffle_right"
                    };
                }
                let restart = (far_edge && clip == "fall")
                    || (new_jump && matches!(clip, "jump_start" | "jump" | "fall"))
                    || (is_shuffle(clip) && hero.clip == clip && finished);
                if let Err(error) = play_locomotion(
                    scene,
                    hero,
                    clip,
                    &self.mage_asset,
                    self.hero_pose.as_ref(),
                    &mut self.transitions,
                    restart,
                ) {
                    self.load_error = Some(format!("locomotion base: {error}"));
                }
                if source_rate_scaled(clip) {
                    set_locomotion_rate(scene, hero, &self.mage_asset, self.hero_locomotion.speed);
                }
            }
            freeze(scene, hero.root, !animate);
            hero.previous = snapshot.hero.position;
            self.position_samples += 1;
            self.max_ground_error = self.max_ground_error.max(
                (hero.position.y + self.mage_asset.min_y * hero.scale
                    - (snapshot.hero.ground_y + snapshot.hero.jump.height))
                    .abs(),
            );
        }
        let live: BTreeSet<_> = snapshot.enemies.iter().map(|e| e.id).collect();
        self.enemies.retain(|id, actor| {
            if live.contains(id) {
                true
            } else {
                scene.remove_node(actor.root);
                false
            }
        });
        for enemy in &snapshot.enemies {
            let role = if enemy.polymorph_remaining > 0. {
                "sheep".to_owned()
            } else {
                enemy_role(enemy.boss_id, enemy.archetype_id)
            };
            let model = self.enemy_assets.get(&role).unwrap_or(&self.monster_asset);
            if self
                .enemies
                .get(&enemy.id)
                .is_some_and(|actor| actor.role != role)
            {
                if let Some(actor) = self.enemies.remove(&enemy.id) {
                    scene.remove_node(actor.root);
                }
            }
            if !self.enemies.contains_key(&enemy.id) {
                if let Some(prefab) = assets.prefabs.get(model.prefab) {
                    let root = scene.instantiate(prefab.as_ref());
                    if let Err(error) = super::wow_material_animation::install(
                        scene,
                        &assets,
                        root,
                        &model.decoded,
                        &self.material_clock,
                        myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                    ) {
                        self.load_error = Some(error.to_string());
                    }
                    if let Err(error) =
                        crate::presentation::wow_billboards::attach(scene, root, self.camera)
                    {
                        self.load_error = Some(error.to_string());
                    }
                    if let Err(error) = check_clips(scene, root, &model.clips) {
                        self.load_error = Some(error);
                    }
                    let scale = if self.enemy_assets.contains_key(&role) {
                        model.scale
                            * if snapshot
                                .guardians
                                .lairs
                                .iter()
                                .any(|l| l.entity_id == Some(enemy.id))
                            {
                                survivors_core::GUARDIAN_MODEL_SCALE
                            } else {
                                1.
                            }
                    } else {
                        model.scale * (enemy.radius / 0.45).clamp(0.75, 2.2)
                    };
                    let position = grounded(&self.package, enemy.position, model.min_y, scale);
                    scene
                        .edit_node(root)
                        .set_position_vec(position)
                        .set_scale(scale);
                    self.enemies.insert(
                        enemy.id,
                        Actor {
                            role: role.clone(),
                            root,
                            previous: enemy.position,
                            position,
                            facing: facing(snapshot.hero.position - enemy.position, 0.),
                            clip: String::new(),
                            scale,
                            moving_until: 0.,
                            next_attack_at: 0.,
                        },
                    );
                }
            }
            if let Some(actor) = self.enemies.get_mut(&enemy.id) {
                let delta = enemy.position - actor.previous;
                let actual_movement = delta.length_squared() > 1e-7;
                if actual_movement {
                    actor.moving_until = self.clock + 0.13;
                }
                let moving = self.clock < actor.moving_until;
                let close = enemy.position.distance(snapshot.hero.position) <= enemy.attack_range;
                let boss_action_remaining = snapshot
                    .boss_combat
                    .iter()
                    .any(|boss| boss.id == enemy.id && boss.casting_remaining > 0.)
                    || snapshot
                        .guardians
                        .lairs
                        .iter()
                        .any(|l| l.entity_id == Some(enemy.id) && l.casting_remaining > 0.);
                let cast_started = events.iter().any(|event| {
                    matches!(event,
                    Event::BossAction { id, kind: survivors_core::BossActionKind::Cast, .. }
                    if *id == enemy.id)
                        || matches!(event,Event::EnemyCastStarted{id,..}if *id==enemy.id)
                });
                // The source boss field also spans charge travel. Actual core
                // displacement must own the gait during that travel, otherwise
                // a held cast pose makes the charging boss visibly slide.
                let charging = boss_action_remaining && actual_movement;
                let casting = enemy.casting.is_some()
                    || (boss_action_remaining && !actual_movement)
                    || cast_started;
                let attacked = events.iter().any(|event| {
                    matches!(event,
                        Event::EnemyAttack { id, .. } if *id == enemy.id)
                        || matches!(event,
                        Event::EnemyHazardTriggered { owner, .. } if *owner == enemy.id)
                });
                if moving {
                    actor.facing = facing(delta, actor.facing);
                } else if close || casting || attacked {
                    actor.facing = facing(snapshot.hero.position - enemy.position, actor.facing);
                }
                actor.position = grounded(&self.package, enemy.position, model.min_y, actor.scale);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_rotation(Quat::from_rotation_y(actor.facing));
                if animate || actor.clip.is_empty() {
                    let clip = if charging {
                        if model.clips.contains_key("run") {
                            "run"
                        } else {
                            "walk"
                        }
                    } else if attacked {
                        "attack"
                    } else if casting {
                        // Existing creature packages may only author an attack
                        // semantic; keep that explicit pose fallback until their
                        // source spell-cast clips are imported.
                        if model.clips.contains_key("cast") {
                            "cast"
                        } else {
                            "attack"
                        }
                    } else if actor.clip == "attack" && self.clock < actor.next_attack_at {
                        "attack"
                    } else if enemy.root_remaining > 0. {
                        "idle"
                    } else if moving && !close {
                        "walk"
                    } else {
                        "idle"
                    };
                    if matches!(clip, "attack" | "cast")
                        && (attacked
                            || cast_started
                            || actor.clip != clip
                            || (casting && self.clock >= actor.next_attack_at))
                    {
                        // Replay only an accepted core hit or an active cast.
                        // Distance alone cannot invent repeated melee attacks.
                        let duration = model
                            .clips
                            .get(clip)
                            .and_then(|name| {
                                scene.animation_mixers.get(actor.root)?.get_action(name)
                            })
                            .map(|a| a.clip().duration)
                            .unwrap_or(1.)
                            .max(1.);
                        actor.next_attack_at = self.clock + duration;
                        replay(scene, actor, clip, &model.clips, &mut self.transitions);
                    } else {
                        play(scene, actor, clip, &model.clips, &mut self.transitions);
                    }
                }
                freeze(
                    scene,
                    actor.root,
                    !animate || (enemy.root_remaining > 0. && actor.clip == "idle"),
                );
                actor.previous = enemy.position;
                self.position_samples += 1;
                self.max_ground_error = self.max_ground_error.max(
                    (actor.position.y + model.min_y * actor.scale
                        - self
                            .package
                            .ground
                            .sample(enemy.position)
                            .expect("validated playable ground for monster"))
                    .abs(),
                );
            }
        }
        let alive_summons: BTreeSet<_> = snapshot.summons.iter().map(|summon| summon.id).collect();
        self.summons.retain(|id, actor| {
            if alive_summons.contains(id) {
                true
            } else {
                scene.remove_node(actor.root);
                false
            }
        });
        for summon in snapshot
            .summons
            .iter()
            .filter(|summon| summon.kind != survivors_core::SummonKind::GameObject)
        {
            let role = format!("display_{}", summon.display_id);
            let Some(model) = self.enemy_assets.get(&role) else {
                continue;
            };
            if !self.summons.contains_key(&summon.id) {
                if let Some(prefab) = assets.prefabs.get(model.prefab) {
                    let root = scene.instantiate(prefab.as_ref());
                    if let Err(error) = super::wow_material_animation::install(
                        scene,
                        &assets,
                        root,
                        &model.decoded,
                        &self.material_clock,
                        myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                    ) {
                        self.load_error = Some(error.to_string());
                    }
                    if let Err(error) =
                        crate::presentation::wow_billboards::attach(scene, root, self.camera)
                    {
                        self.load_error = Some(error.to_string());
                    }
                    self.summons.insert(
                        summon.id,
                        Actor {
                            role: role.clone(),
                            root,
                            previous: summon.position,
                            position: grounded(
                                &self.package,
                                summon.position,
                                model.min_y,
                                summon.scale,
                            ),
                            facing: summon.facing,
                            clip: String::new(),
                            scale: summon.scale,
                            moving_until: 0.,
                            next_attack_at: 0.,
                        },
                    );
                }
            }
            if let Some(actor) = self.summons.get_mut(&summon.id) {
                let attack = events.iter().any(
                    |event| matches!(event,Event::SummonAttack{summon:id,..} if *id==summon.id),
                );
                if attack {
                    actor.next_attack_at =
                        self.clock + model.durations.get("attack").copied().unwrap_or(0.7);
                }
                actor.position =
                    grounded(&self.package, summon.position, model.min_y, summon.scale);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_scale(summon.scale)
                    .set_rotation(Quat::from_rotation_y(summon.facing));
                let clip = if self.clock < actor.next_attack_at {
                    "attack"
                } else if summon.position.distance(actor.previous) > 0.001 {
                    "run"
                } else {
                    "idle"
                };
                if attack {
                    replay(scene, actor, clip, &model.clips, &mut self.transitions);
                } else {
                    play(scene, actor, clip, &model.clips, &mut self.transitions);
                }
                freeze(scene, actor.root, !animate);
                actor.previous = summon.position;
            }
        }
        let form =
            crate::presentation::class_presentation::form_display(snapshot.hero.form_spell_id);
        if let Some(hero) = &self.hero {
            set_subtree_visible(scene, hero.root, form.is_none());
        }
        if self.hero_form.as_ref().is_some_and(|actor| {
            Some(actor.role.as_str()) != form.map(|display| format!("display_{display}")).as_deref()
        }) {
            if let Some(actor) = self.hero_form.take() {
                scene.remove_node(actor.root);
            }
            self.form_events = None;
        }
        if let Some(display) = form {
            let role = format!("display_{display}");
            if let Some(model) = self.enemy_assets.get(&role) {
                if self.hero_form.is_none() {
                    if let Some(prefab) = assets.prefabs.get(model.prefab) {
                        let root = scene.instantiate(prefab.as_ref());
                        if let Err(error) = super::wow_material_animation::install(
                            scene,
                            &assets,
                            root,
                            &model.decoded,
                            &self.material_clock,
                            myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                        ) {
                            self.load_error = Some(error.to_string());
                        }
                        self.hero_form = Some(Actor {
                            role,
                            root,
                            previous: snapshot.hero.position,
                            position: Vec3::ZERO,
                            facing: self.hero_locomotion.body_yaw,
                            clip: String::new(),
                            scale: 1.,
                            moving_until: 0.,
                            next_attack_at: 0.,
                        });
                        self.form_events = self
                            .package
                            .models
                            .get(&format!("actors/display_{display}"))
                            .map(|model| {
                                crate::presentation::wow_actor_pose::NativeAttackEvents::new(model)
                            });
                    }
                }
                if let Some(actor) = &mut self.hero_form {
                    let attack = events
                        .iter()
                        .any(|event| matches!(event, Event::MeleeAttackStarted { .. }));
                    if let Some(attack_id) = events.iter().rev().find_map(|event| {
                        if let Event::MeleeAttackStarted { attack_id, .. } = event {
                            Some(*attack_id)
                        } else {
                            None
                        }
                    }) {
                        if let Some(cursor) = &mut self.form_events {
                            cursor.bind(attack_id);
                        }
                    }
                    if attack {
                        actor.next_attack_at =
                            self.clock + model.durations.get("attack").copied().unwrap_or(0.7);
                    }
                    actor.position = hero_position(&snapshot.hero, model.min_y, actor.scale);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_rotation(Quat::from_rotation_y(self.hero_locomotion.body_yaw))
                        .set_scale(actor.scale);
                    let motion_clip =
                        self.hero
                            .as_ref()
                            .map(|human| human.clip.as_str())
                            .filter(|clip| {
                                matches!(
                                    *clip,
                                    "jump_start"
                                        | "jump"
                                        | "jump_end"
                                        | "jump_land_run"
                                        | "fall"
                                        | "walk_backwards"
                                ) && model.clips.contains_key(*clip)
                            });
                    let clip = if snapshot.hero.hp <= 0. {
                        "death"
                    } else if self.clock < actor.next_attack_at {
                        "attack"
                    } else if let Some(clip) = motion_clip {
                        clip
                    } else if snapshot.hero.position.distance(actor.previous) > 0.001 {
                        "run"
                    } else {
                        "idle"
                    };
                    if attack {
                        replay(scene, actor, clip, &model.clips, &mut self.transitions);
                    } else {
                        play(scene, actor, clip, &model.clips, &mut self.transitions);
                    }
                    freeze(scene, actor.root, !animate);
                    actor.previous = snapshot.hero.position;
                }
            }
        }
        if let Some(pet) = snapshot.talents.pet {
            if let Some(model) = self.enemy_assets.get("water_elemental") {
                if self.talent_pet.is_none() {
                    if let Some(prefab) = assets.prefabs.get(model.prefab) {
                        let root = scene.instantiate(prefab.as_ref());
                        if let Err(error) = super::wow_material_animation::install(
                            scene,
                            &assets,
                            root,
                            &model.decoded,
                            &self.material_clock,
                            myth_wow_assets::material_animation::ModelAnimationKind::Unit,
                        ) {
                            self.load_error = Some(error.to_string());
                        }
                        if let Err(error) =
                            crate::presentation::wow_billboards::attach(scene, root, self.camera)
                        {
                            self.load_error = Some(error.to_string());
                        }
                        self.talent_pet = Some(Actor {
                            role: "water_elemental".into(),
                            root,
                            previous: pet.position,
                            position: grounded(&self.package, pet.position, model.min_y, pet.scale),
                            facing: pet.facing,
                            clip: String::new(),
                            scale: pet.scale,
                            moving_until: 0.,
                            next_attack_at: 0.,
                        });
                    }
                }
                if let Some(actor) = &mut self.talent_pet {
                    let moved = pet.position.distance(actor.previous) > 0.001;
                    let cast = events
                        .iter()
                        .any(|e| matches!(e, Event::TalentPetCast { .. }));
                    if cast {
                        actor.next_attack_at = self.clock + 0.7;
                    }
                    actor.position = grounded(&self.package, pet.position, model.min_y, pet.scale);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_scale(pet.scale)
                        .set_rotation(Quat::from_rotation_y(pet.facing));
                    let clip = if self.clock < actor.next_attack_at {
                        "attack"
                    } else if moved {
                        "run"
                    } else {
                        "idle"
                    };
                    if cast {
                        replay(scene, actor, clip, &model.clips, &mut self.transitions);
                    } else {
                        play(scene, actor, clip, &model.clips, &mut self.transitions);
                    }
                    freeze(scene, actor.root, !animate);
                    actor.previous = pet.position;
                }
            }
        } else if let Some(actor) = self.talent_pet.take() {
            scene.remove_node(actor.root);
        }
        for corpse in self.corpses.values_mut() {
            corpse.age += visual_dt;
            freeze(scene, corpse.actor.root, !animate);
        }
        self.corpses.retain(|_, corpse| {
            if corpse.age < CORPSE_SECONDS {
                true
            } else {
                scene.remove_node(corpse.actor.root);
                false
            }
        });
        while self.corpses.len() > MAX_CORPSES {
            if let Some(id) = self
                .corpses
                .iter()
                .max_by(|a, b| a.1.age.total_cmp(&b.1.age))
                .map(|(id, _)| *id)
            {
                if let Some(old) = self.corpses.remove(&id) {
                    scene.remove_node(old.actor.root);
                }
            }
        }
        let gem_ids: BTreeSet<_> = snapshot.gems.iter().map(|g| g.id).collect();
        self.gems.retain(|id, node| {
            if gem_ids.contains(id) {
                true
            } else {
                scene.remove_node(*node);
                false
            }
        });
        for gem in &snapshot.gems {
            let node = *self
                .gems
                .entry(gem.id)
                .or_insert_with(|| scene.add_mesh(Mesh::new(self.gem_geometry, self.gem_material)));
            let ground = self.package.ground.sample_visual(gem.position);
            scene
                .edit_node(node)
                .set_position(
                    gem.position.x,
                    ground + 0.23 + (self.clock * 2.8 + gem.id as f32).sin() * 0.06,
                    gem.position.z,
                )
                .set_scale(if gem.pulled { 0.8 } else { 1. });
        }
        self.markers.sync(
            scene,
            &assets,
            snapshot,
            |p| self.package.ground.sample_visual(p),
            |min, max| self.package.ground.triangles_in_rect(min, max),
        );
        if self.inspection.is_none() {
            let target = self
                .hero
                .as_ref()
                .map(|hero| hero.position + Vec3::Y * CAMERA_FOCUS_HEIGHT)
                .unwrap_or(self.camera_target);
            // Camera input and orbit smoothing remain usable during pause and
            // menus; they never advance rules or alter the authoritative hero.
            let pose = self.camera_rig.update(target, dt);
            let eye = safe_camera_eye(
                pose.target,
                pose.eye,
                |p| self.package.ground.sample(p),
                &self.camera_solids,
            );
            self.camera_collision_limited = eye.distance(pose.eye) > 0.02;
            self.camera_target = pose.target;
            self.camera_eye = eye;
            self.camera_fov_y = pose.fov_y_degrees;
            for prop in &mut self.statics {
                let visible = prop.position.distance(eye) <= haze::OPAQUE + prop.radius;
                if visible != prop.visible {
                    if let Some(root) = prop.node {
                        set_subtree_visible(scene, root, visible);
                    }
                    prop.visible = visible;
                }
            }
            if let Some(camera) = scene.camera_mut(self.camera) {
                camera.set_fov_degrees_continuous(pose.fov_y_degrees);
            }
            scene
                .edit_node(self.camera)
                .set_position_vec(eye)
                .look_at(pose.target);
            update_canopy_occlusion(scene, &assets, &mut self.cutaway_leaves, pose.target, eye);
        }
        self.pose_readback = json!({"mage":self.hero.as_ref().map(|a|read_pose(scene,a.root,&a.clip,&self.mage_asset.clips)),"monster":self.enemies.values().next().map(|a|read_pose(scene,a.root,&a.clip,&self.enemy_assets.get(&a.role).unwrap_or(&self.monster_asset).clips)),"inspection":self.inspection.map(|root|read_pose(scene,root,"",&BTreeMap::new()))});
    }

    /// Resource acceptance only: independent actor and sampled real clip, with
    /// ordinary gameplay actors hidden. No snapshot or simulation is modified.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn inspect(
        &mut self,
        engine: &mut Engine,
        role: &str,
        clip: &str,
        time: f32,
    ) -> Result<(), Box<dyn Error>> {
        let model = match role {
            "mage" | "portrait" => &self.mage_asset,
            "monster" | "wolf" => &self.monster_asset,
            _ => self
                .enemy_assets
                .get(role)
                .ok_or_else(|| invalid("unknown actor inspection role"))?,
        };
        let actual = model
            .clips
            .get(clip)
            .ok_or_else(|| invalid("requested imported clip absent"))?
            .clone();
        let prefab = engine
            .assets
            .prefabs
            .get(model.prefab)
            .ok_or_else(|| invalid("inspect model still loading"))?;
        let scene = engine
            .scene_manager
            .active_scene_mut()
            .ok_or_else(|| invalid("scene unavailable"))?;
        for leaf in &mut self.cutaway_leaves {
            if let Some(mesh) = scene.mesh_mut(leaf.node) {
                mesh.material = leaf.original_material;
                mesh.cast_shadows = leaf.original_cast_shadows;
            }
            leaf.faded = false;
        }
        if let Some(old) = self.inspection.take() {
            scene.remove_node(old);
        }
        if let Some(actor) = &self.hero {
            set_subtree_visible(scene, actor.root, false);
        }
        if let Some(actor) = &self.hero_form {
            set_subtree_visible(scene, actor.root, false);
        }
        if let Some(actor) = &self.talent_pet {
            set_subtree_visible(scene, actor.root, false);
        }
        for actor in self.summons.values() {
            set_subtree_visible(scene, actor.root, false);
        }
        for actor in self.enemies.values() {
            set_subtree_visible(scene, actor.root, false);
        }
        for corpse in self.corpses.values() {
            set_subtree_visible(scene, corpse.actor.root, false);
        }
        for node in self.gems.values() {
            set_subtree_visible(scene, *node, false);
        }
        let root = scene.instantiate(prefab.as_ref());
        super::wow_material_animation::install(
            scene,
            &engine.assets,
            root,
            &model.decoded,
            &self.material_clock,
            myth_wow_assets::material_animation::ModelAnimationKind::Unit,
        )?;
        if let Err(error) = crate::presentation::wow_billboards::attach(scene, root, self.camera) {
            self.load_error = Some(error.to_string());
        }
        let p = self
            .hero
            .as_ref()
            .map(|a| a.previous)
            .unwrap_or(CoreVec2::ZERO);
        let scale = if role == "mage" || role == "portrait" {
            1.0
        } else {
            0.75
        };
        let position = grounded(&self.package, p, model.min_y, scale);
        scene
            .edit_node(root)
            .set_position_vec(position)
            .set_scale(scale);
        let mixer = scene
            .animation_mixers
            .get_mut(root)
            .ok_or_else(|| invalid("imported model has no animation mixer"))?;
        mixer.stop_all();
        mixer.time_scale = 0.;
        let duration = mixer
            .get_action(&actual)
            .map(|a| a.clip().duration)
            .ok_or_else(|| invalid("clip missing after Myth import"))?;
        mixer
            .action(&actual)
            .ok_or_else(|| invalid("animation control missing"))?
            .play()
            .set_loop_mode(LoopMode::Once)
            .set_time(time.clamp(0., duration))
            .pause();
        if role == "portrait" {
            for prop in &self.statics {
                if let Some(node) = prop.node {
                    set_subtree_visible(scene, node, false);
                }
            }
        } else if self.enemy_assets.contains_key(role) {
            // Large source bosses need a distant inspection camera. Keep the
            // actual terrain but hide foreground props for this resource-only
            // view; normal gameplay visibility is untouched.
            for prop in self.statics.iter().skip(1) {
                if let Some(node) = prop.node {
                    set_subtree_visible(scene, node, false);
                }
            }
        }
        let inspection_bounds = &self.package.manifest["models"][role]["idle_bounds"];
        let inspection_span = array3(&inspection_bounds["min"])
            .zip(array3(&inspection_bounds["max"]))
            .map(|(min, max)| (Vec3::from(max) - Vec3::from(min)).max_element() * scale)
            .unwrap_or(2.0);
        let inspection_height = inspection_bounds["max"][1].as_f64().unwrap_or(2.) as f32 * scale;
        let target = position
            + Vec3::Y
                * if role == "portrait" {
                    1.55
                } else if role == "mage" {
                    1.1
                } else {
                    inspection_height * 0.5
                };
        if let Some(camera) = scene.camera_mut(self.camera) {
            *camera = Camera::new_perspective(38., self.aspect, 0.05);
        }
        let offset = if role == "portrait" {
            Vec3::new(0.10, 0.0, -0.95)
        } else if role == "mage" {
            Vec3::new(3.3, 1.2, -4.8)
        } else {
            Vec3::new(3.8, 1.7, -4.0) * (inspection_span / 3.0).max(1.)
        };
        scene
            .edit_node(self.camera)
            .set_position_vec(target + offset)
            .look_at(target);
        self.camera_eye = target + offset;
        self.camera_target = target;
        self.camera_fov_y = 38.;
        self.camera_collision_limited = false;
        self.inspection = Some(root);
        self.inspection_role = Some(format!("{role}:{clip}:{time:.3}"));
        Ok(())
    }

    pub fn stats(&self) -> Value {
        let lighting = lighting::RegionLighting::from_region(&self.package.manifest["region"]);
        let tree_sources: BTreeSet<_> = self
            .statics
            .iter()
            .filter(|prop| is_canopy_source(&prop.source))
            .map(|prop| prop.source.as_str())
            .collect();
        json!({
            "terrain_loaded":self.statics.first().is_some_and(|s|s.node.is_some()),
            "static_instances_loaded":self.statics.iter().filter(|s|s.node.is_some()).count(),
            "static_instances_requested":self.statics.len(),
            "encounter_markers":self.markers.stats(),
            "interaction_feedback":self.interaction_stats(),
            "equipped_appearance":{"key":self.mage_appearance_key,"pending":self.pending_mage_appearance.as_ref().map(|p|&p.key),"error":self.mage_appearance_error,"body_anchor_y":self.mage_asset.min_y,"policy":"keep old actor until new prefab/clip/pose validation passes"},
            "static_instances_within_view_distance":self.statics.iter().filter(|prop|prop.visible).count(),
            "outdoor_visibility":{"render_half_size":self.package.manifest["region"]["render_half_size"],"playable_half_size":self.package.config.arena_half_size,"haze_start":lighting.fog_start,"haze_opaque":lighting.fog_end,"haze_linear_rgb":lighting.fog.to_array(),"source_lighting":self.package.manifest["region"]["source_lighting"],"active":self.inspection.is_none(),"qualification":"Myth distance visibility adapter; source ADT terrain beyond original battlefield"},
            "foliage_cutaway":{"mode":"camera-to-hero occlusion only","enabled":self.inspection.is_none(),"leaf_meshes":self.cutaway_leaves.len(),"faded_leaf_meshes":self.cutaway_leaves.iter().filter(|leaf|leaf.faded).count(),"occluded_opacity":CANOPY_OPACITY,"unoccluded_opacity":1.0,"source_models":tree_sources,"opaque_trunks_preserved":true},
            "camera":{"projection":"perspective","focus_height":CAMERA_FOCUS_HEIGHT,"inspection_override":self.inspection.is_some(),"fov_y_degrees":self.camera_fov_y,"rig":self.camera_rig.stats(),"target":self.camera_target.to_array(),"eye":self.camera_eye.to_array(),"collision_limited":self.camera_collision_limited,"source_collision_triangles":self.camera_solids.len()},
            "hero_loaded":self.hero.is_some(),"talent_pet":self.talent_pet.as_ref().map(|actor|json!({"role":actor.role,"scale":actor.scale,"clip":actor.clip,"position":actor.position.to_array()})),"live_monsters":self.enemies.len(),"visible_corpses":self.corpses.len(),"corpses_created":self.corpses_created,"gems":self.gems.len(),"animation_transitions":self.transitions,
            "encounter_models":self.enemy_assets.iter().map(|(role,model)| json!({"role":role,"display_id":self.package.manifest["models"][role]["display_id"],"scale":model.scale,"source_missing":self.package.manifest["models"][role]["source_missing"],"presentation_fallback":self.package.manifest["models"][role]["presentation_fallback"]})).collect::<Vec<_>>(),
            "live_actor_models":self.enemies.iter().map(|(id,actor)| json!({"entity_id":id,"role":actor.role,"scale":actor.scale,"clip":actor.clip})).collect::<Vec<_>>(),
            "boss_animation_policy":{"windup":"core boss_combat.casting_remaining and BossAction::Cast","release":"core EnemyHazardTriggered.owner and EnemyAttack.id","charge":"actual core displacement during action uses source Run","missing_cast_clip":"explicit Attack pose fallback","smite_phase_weapon_meshes":false,"qualification":"presentation only; current NPC packages do not contain changing held-weapon attachments"},
            "hero_animation_policy":{"moving":"source directional flags: backwards13, Walk/Run/Sprint; signed source moveSpeed rate","measured_speed":self.hero_locomotion.speed,"stationary":"full-body source cast only on accepted new stationary Cast","upper_body_overlay":true},
            "actor_pose":self.hero_pose.as_ref().map(|pose|pose.stats()),
            "locomotion":{"enabled":true,"aim_yaw":self.hero_locomotion.aim,"body_yaw":self.hero_locomotion.body_yaw,"yaw_gap":self.hero_locomotion.yaw_gap,"animation_flags":self.hero_locomotion.flags,"achieved_speed":self.hero_locomotion.speed,"airborne_direction_flags":self.hero_locomotion.airborne_dirs,"full_body_airborne_cast_sequence":self.hero_locomotion.airborne_cast_sequence,"base_clip":self.hero.as_ref().map(|hero|hero.clip.as_str()),"source_bindings":&self.package.manifest["models"]["mage"]["animation_bindings"]},
            "jump":{"enabled":true,"airborne":self.hero_jump.last.airborne,"falling_far":self.hero_jump.last.falling_far,"launch_speed":self.hero_jump.last.launch_speed,"launch_y":self.hero_jump.last.launch_y,"height":self.hero_jump.last.height,"vertical_speed":self.hero_jump.last.vertical_speed,"elapsed":self.hero_jump.last.elapsed,"sequence":self.hero_jump.sequence,"takeoffs":self.hero_jump.takeoffs,"landings":self.hero_jump.landings,"landing_active":self.hero_jump.landing.is_some(),"landing_moving":self.hero_jump.landing.as_ref().map(|land|land.moving),"landing_flags":self.hero_jump.landing.as_ref().and_then(|land|land.flags),"source_chain":"jump37 -> 38; step-off keeps gait; falling_far40 edge; stationary39 / forward187; short step-off no land bracket","authority":"survivors_core ground_y + jump.height; no visual vertical simulation"},
            "last_sampled_animation_readback":self.pose_readback,"ground_position_samples":self.position_samples,"max_ground_position_error":self.max_ground_error,
            "models":{"mage":{"display_id":self.package.manifest["models"]["mage"]["display_id"],"scale":self.mage_asset.scale},"monster":{"display_id":self.package.manifest["models"]["monster"]["display_id"],"base_scale":self.monster_asset.scale,"radius_scale":"core radius / 0.45 clamped 0.75..2.2"}},"inspection":self.inspection_role,"load_error":self.load_error
        })
    }

    /// Read already-sampled Myth node transforms after the engine's update. This
    /// does not advance any mixer; capture calls it after its zero-dt warm frames.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn refresh_animation_readback(&mut self, engine: &Engine) {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return;
        };
        self.pose_readback = json!({"mage":self.hero.as_ref().map(|a|read_pose(scene,a.root,&a.clip,&self.mage_asset.clips)),"monster":self.enemies.values().next().map(|a|read_pose(scene,a.root,&a.clip,&self.enemy_assets.get(&a.role).unwrap_or(&self.monster_asset).clips)),"inspection":self.inspection.map(|root|read_pose(scene,root,"",&BTreeMap::new()))});
    }

    /// Drain the actual live upper-body/full-body attack markers once per frame.
    pub(crate) fn hero_missile_release_frame(
        &self,
        engine: &Engine,
    ) -> crate::presentation::wow_actor_pose::MissileReleaseFrame {
        let Some(pose) = &self.hero_pose else {
            return Default::default();
        };
        let (mut frame, events) = pose.missile_release_sample();
        frame.markers = events
            .iter()
            .filter(|event| [*b"$BWR", *b"$CSL", *b"$CSR", *b"$CST"].contains(&event.ident))
            .filter_map(|event| {
                self.hero_sound_event_point(engine, event.bone, event.offset)
                    .map(Vec3::from_array)
            })
            .collect();
        frame.fallback = pose
            .missile_fallback_marker()
            .and_then(|(bone, offset)| self.hero_sound_event_point(engine, bone, offset))
            .map(Vec3::from_array)
            .or_else(|| self.hero.as_ref().map(|hero| hero.position));
        frame
    }

    /// Audio owns this drain; missile presentation has an independent readback.
    pub fn drain_hero_cast_events(
        &mut self,
        engine: &Engine,
    ) -> Vec<crate::presentation::wow_actor_pose::CastAnimationEvent> {
        let human = self
            .hero_pose
            .as_ref()
            .map(|pose| pose.drain_cast_events())
            .unwrap_or_default();
        if let Some(actor) = &self.hero_form {
            let time = engine
                .scene_manager
                .active_scene()
                .and_then(|scene| scene.animation_mixers.get(actor.root))
                .and_then(|mixer| {
                    self.enemy_assets
                        .get(&actor.role)
                        .and_then(|model| model.clips.get(&actor.clip))
                        .and_then(|clip| mixer.get_action(clip))
                })
                .map_or(0., |action| action.time);
            return self.form_events.as_mut().map_or_else(Vec::new, |events| {
                events.sample(time, actor.clip == "attack")
            });
        }
        human
    }

    /// Read the base action after Myth has sampled its clock and pose this frame.
    pub fn hero_animation_sample(&self, engine: &Engine) -> Option<(&str, f32)> {
        let hero = self.hero_form.as_ref().or(self.hero.as_ref())?;
        let mixer = engine
            .scene_manager
            .active_scene()?
            .animation_mixers
            .get(hero.root)?;
        let model = if self.hero_form.is_some() {
            self.enemy_assets.get(&hero.role)?
        } else {
            &self.mage_asset
        };
        let action = mixer.get_action(model.clips.get(&hero.clip)?)?;
        Some((&hero.clip, action.time))
    }

    /// Offset is already converted from M2 model space relative to this bone's
    /// pivot, exactly like the spell attachment adapter. Never resample a pose.
    pub fn hero_sound_event_point(
        &self,
        engine: &Engine,
        bone: u16,
        offset: [f32; 3],
    ) -> Option<[f32; 3]> {
        let scene = engine.scene_manager.active_scene()?;
        let root = self.hero_form.as_ref().or(self.hero.as_ref())?.root;
        let mixer = scene.animation_mixers.get(root)?;
        let name = format!("m2_bone_{bone}");
        let node = mixer
            .rig()
            .bones
            .iter()
            .copied()
            .find(|h| scene.name(*h) == Some(name.as_str()))?;
        Some(
            Mat4::from(*scene.node(node)?.world_matrix())
                .transform_point3(Vec3::from_array(offset))
                .to_array(),
        )
    }

    pub fn attachment_frame(
        &self,
        engine: &Engine,
        library: &crate::presentation::wow_attachments::AttachmentLibrary,
        actor: Option<u64>,
        tag: u16,
    ) -> Option<Mat4> {
        let scene = engine.scene_manager.active_scene()?;
        let actor = match actor {
            None => self.hero_form.as_ref().or(self.hero.as_ref()),
            Some(id) => self
                .enemies
                .get(&id)
                .or_else(|| self.summons.get(&id))
                .or_else(|| self.corpses.get(&id).map(|c| &c.actor)),
        }?;
        if actor.role == "mage" {
            if let Some(rig) = &self.mage_appearance_rig {
                return rig.attachment_frame(scene, actor.root, tag);
            }
        }
        library.sample(scene, actor.root, &actor.role, tag)
    }

    pub fn view_frame(&self, engine: &Engine) -> (Vec3, Vec3, Mat4) {
        let vp = engine
            .scene_manager
            .active_scene()
            .and_then(|s| s.camera(self.camera))
            .and_then(|c| {
                // sync() has already moved the camera and actors, but Myth's
                // transform flush runs later. Never combine last frame's VP
                // with this frame's eye: near-plane unprojection magnifies
                // even one movement step into a large ray-direction error.
                let pose = Affine3A::from_mat4(
                    Mat4::look_at_rh(self.camera_eye, self.camera_target, Vec3::Y).inverse(),
                );
                c.unjittered_view_projection_for_world(&pose)
            })
            .unwrap_or(Mat4::IDENTITY);
        (self.camera_eye, self.camera_target, vp)
    }

    pub fn ground(&self, p: CoreVec2) -> f32 {
        self.package.ground.sample_visual(p)
    }

    /// World-space click against the same imported model bounds/scale as rendering.
    /// Terrain occlusion prevents selecting a creature through a hill.
    pub fn pick_enemy(&self, engine: &Engine, pixel: [f32; 2], size: (u32, u32)) -> Option<u64> {
        self.pick_enemy_hit(engine, pixel, size).map(|(id, _)| id)
    }

    pub fn enemy_portrait_role(&self, id: u64) -> Option<String> {
        self.enemies.get(&id).map(|a| a.role.clone())
    }

    /// Shared source mask atlas, appended after the spell effect textures.
    pub fn telegraph_textures() -> Vec<crate::presentation::wow_effect_pass::FxTexture> {
        markers::WorldMarkers::textures()
    }
    /// No simulation or projection work occurs during render submission.
    pub fn telegraph_frame(
        &self,
        texture_base: usize,
    ) -> crate::presentation::wow_effect_pass::FxFrame {
        self.markers.frame(texture_base)
    }

    pub fn ground_triangles(&self, min: CoreVec2, max: CoreVec2) -> Vec<[[f32; 3]; 3]> {
        self.package.ground.triangles_in_rect(min, max)
    }
    pub fn hero_facing(&self) -> f32 {
        self.hero.as_ref().map_or(0., |h| h.facing)
    }
}

// Myth visibility is stored per node: hiding an imported wrapper alone leaves
// its child mesh nodes visible. Inspection hides the complete gameplay actor.
fn set_subtree_visible(scene: &mut Scene, root: NodeHandle, visible: bool) {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if let Some(view) = scene.node(node) {
            pending.extend_from_slice(view.children());
        }
        scene.edit_node(node).set_visible(visible);
    }
}

fn is_canopy_source(source: &str) -> bool {
    // The expanded local package contains canopy01..04, mid01 and the dead
    // canopyless tree's alpha-cut branch cards. Restrict the rule to those
    // actual Elwynn tree families; MASK banners/windows/lamps are not foliage.
    let source = source.to_ascii_lowercase().replace('/', "\\");
    let tree_directory = "world\\azeroth\\elwynn\\passivedoodads\\trees\\";
    let file = source.rsplit('\\').next().unwrap_or("");
    source.starts_with(tree_directory)
        && (file.starts_with("elwynntreecanopy")
            || file.starts_with("elwynntreemid")
            || file.starts_with("canopylesstree"))
}

fn faded_canopy_material(source: &PhysicalMaterial) -> PhysicalMaterial {
    let material = source
        .clone()
        .with_alpha_mode(AlphaMode::Blend)
        .with_opacity(CANOPY_OPACITY)
        .with_alpha_test(0.02);
    material.settings_mut().depth_write = false;
    material
}

fn cutaway_canopy(scene: &mut Scene, assets: &AssetServer, root: NodeHandle) -> Vec<CutawayLeaf> {
    let mut pending = vec![root];
    let mut leaves = Vec::new();
    while let Some(node) = pending.pop() {
        if let Some(view) = scene.node(node) {
            pending.extend_from_slice(view.children());
        }
        let Some(mesh) = scene.mesh(node) else {
            continue;
        };
        let original_material = mesh.material;
        let original_cast_shadows = mesh.cast_shadows;
        let Some(material) = assets.materials.get(original_material) else {
            continue;
        };
        // The imported source uses MASK for leaves and OPAQUE for trunk/branches.
        // Never replace every mesh of a tree or edit its shared prefab material.
        if material.settings().alpha_mode != AlphaMode::Mask {
            continue;
        }
        let Some(physical) = material.as_physical() else {
            continue;
        };
        let faded = assets.materials.add(faded_canopy_material(physical));
        leaves.push(CutawayLeaf {
            node,
            original_material,
            original_cast_shadows,
            faded_material: faded,
            faded: false,
        });
    }
    leaves
}

fn update_canopy_occlusion(
    scene: &mut Scene,
    assets: &AssetServer,
    leaves: &mut [CutawayLeaf],
    target: Vec3,
    eye: Vec3,
) {
    for leaf in leaves {
        if scene.node(leaf.node).is_none_or(|node| !node.visible) {
            continue;
        }
        // Source leaf geometry has its real world-space height and extent. A
        // low camera beneath the canopy keeps it fully opaque, unlike the old
        // unconditional top-down cutaway. Bounding boxes are conservative at
        // alpha-cut holes; only that individual leaf mesh receives a local clone.
        let faded = scene
            .subtree_world_bounds(leaf.node, assets)
            .is_some_and(|bounds| segment_intersects_box(target, eye, bounds.min, bounds.max));
        if faded != leaf.faded {
            if let Some(mesh) = scene.mesh_mut(leaf.node) {
                mesh.material = if faded {
                    leaf.faded_material
                } else {
                    leaf.original_material
                };
                mesh.cast_shadows = !faded && leaf.original_cast_shadows;
            }
            leaf.faded = faded;
        }
    }
}

fn segment_intersects_box(start: Vec3, end: Vec3, min: Vec3, max: Vec3) -> bool {
    let direction = end - start;
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for axis in 0..3 {
        if direction[axis].abs() < 1e-6 {
            if start[axis] < min[axis] || start[axis] > max[axis] {
                return false;
            }
        } else {
            let a = (min[axis] - start[axis]) / direction[axis];
            let b = (max[axis] - start[axis]) / direction[axis];
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
            if lo > hi {
                return false;
            }
        }
    }
    hi >= 0.0 && lo <= 1.0
}

fn load_camera_solids(package: &WowPackage) -> Result<Arc<Vec<[Vec3; 3]>>, Box<dyn Error>> {
    package.camera_solids().map_err(Into::into)
}

/// Two-sided Moller-Trumbore intersection, returning segment fraction.
fn segment_triangle(start: Vec3, end: Vec3, tri: &[Vec3; 3]) -> Option<f32> {
    let delta = end - start;
    let edge1 = tri[1] - tri[0];
    let edge2 = tri[2] - tri[0];
    let h = delta.cross(edge2);
    let determinant = edge1.dot(h);
    if determinant.abs() < 1e-7 {
        return None;
    }
    let inverse = determinant.recip();
    let s = start - tri[0];
    let u = inverse * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(edge1);
    let v = inverse * delta.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inverse * edge2.dot(q);
    (t > 0.001 && t <= 1.0).then_some(t)
}

fn safe_camera_eye(
    target: Vec3,
    desired: Vec3,
    ground: impl Fn(CoreVec2) -> Option<f32>,
    solids: &[[Vec3; 3]],
) -> Vec3 {
    let length = desired.distance(target);
    if length < 1e-5 {
        return desired;
    }
    // Use the original full collision triangles, not the planar gameplay AABBs.
    // Retreat before a wall/tree instead of changing the player's requested pitch.
    let solid_t = solids
        .iter()
        .filter_map(|tri| segment_triangle(target, desired, tri))
        .fold(1.0_f32, f32::min);
    let max_t = if solid_t < 1.0 {
        (solid_t - 0.25 / length).max(0.005)
    } else {
        1.0
    };
    let clear = |t| {
        let p = target.lerp(desired, t);
        ground(CoreVec2::new(p.x, p.z)).is_some_and(|height| p.y >= height + 0.30)
    };
    let steps = ((length * max_t / 0.20).ceil() as usize).clamp(1, 512);
    let mut previous = 0.0;
    for step in 1..=steps {
        let t = max_t * step as f32 / steps as f32;
        if !clear(t) {
            let (mut lo, mut hi) = (previous, t);
            for _ in 0..8 {
                let mid = (lo + hi) * 0.5;
                if clear(mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return target.lerp(desired, (lo - 0.10 / length).max(0.005));
        }
        previous = t;
    }
    target.lerp(desired, max_t)
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::other(message)
}
fn array3(value: &Value) -> Option<[f32; 3]> {
    Some([
        value.get(0)?.as_f64()? as f32,
        value.get(1)?.as_f64()? as f32,
        value.get(2)?.as_f64()? as f32,
    ])
}
fn array4(value: &Value) -> Option<[f32; 4]> {
    Some([
        value.get(0)?.as_f64()? as f32,
        value.get(1)?.as_f64()? as f32,
        value.get(2)?.as_f64()? as f32,
        value.get(3)?.as_f64()? as f32,
    ])
}
fn load_prefab(
    engine: &Engine,
    package: &WowPackage,
    key: &str,
) -> Result<PrefabHandle, Box<dyn Error>> {
    Ok(package.prefab(&engine.assets, key)?)
}
fn configure_class_pose(model: &mut ModelAsset, class: survivors_core::ClassId) {
    if class == survivors_core::ClassId::Warrior {
        if let Some(clip) = model.clips.get("melee").cloned() {
            model.clips.insert("cast".into(), clip);
        }
        if let Some(duration) = model.durations.get("melee").copied() {
            model.durations.insert("cast".into(), duration);
        }
    }
}

fn load_model(
    engine: &Engine,
    package: &WowPackage,
    role: &str,
    scale: f32,
) -> Result<ModelAsset, Box<dyn Error>> {
    let value = &package.manifest["models"][role];
    let path = value["asset_key"]
        .as_str()
        .ok_or_else(|| invalid("native model key missing"))?;
    let decoded = package
        .models
        .get(path)
        .cloned()
        .ok_or_else(|| invalid("model decoded source missing"))?;
    model_asset_from_value(load_prefab(engine, package, path)?, value, scale, decoded)
}
fn model_asset_from_value(
    prefab: PrefabHandle,
    value: &Value,
    scale: f32,
    decoded: Arc<myth_wow_assets::DecodedModel>,
) -> Result<ModelAsset, Box<dyn Error>> {
    let clips = value["clips"]
        .as_object()
        .ok_or_else(|| invalid("model clips missing"))?
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.into())))
        .collect();
    let min_y = value["appearance"]["body_bind_min_y"]
        .as_f64()
        .or_else(|| value["bounds"]["min"][1].as_f64())
        .unwrap_or(0.) as f32;
    let move_speeds = value["validation"]["animations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((
                a["name"].as_str()?.to_owned(),
                a["move_speed"].as_f64()? as f32,
            ))
        })
        .collect();
    let durations = value["validation"]["animations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((
                a["name"].as_str()?.to_owned(),
                a["duration"].as_f64()? as f32,
            ))
        })
        .collect();
    Ok(ModelAsset {
        prefab,
        decoded,
        scale,
        min_y,
        clips,
        move_speeds,
        durations,
    })
}
fn hero_position(hero: &HeroSnapshot, min_y: f32, scale: f32) -> Vec3 {
    Vec3::new(
        hero.position.x,
        hero.ground_y + hero.jump.height - min_y * scale,
        hero.position.z,
    )
}
fn grounded(package: &WowPackage, p: CoreVec2, min_y: f32, scale: f32) -> Vec3 {
    if !package.region_ready() {
        return Vec3::new(p.x, -min_y * scale, p.z);
    }
    Vec3::new(
        p.x,
        package
            .ground
            .sample(p)
            .expect("validated playable terrain at authoritative actor position")
            - min_y * scale,
        p.z,
    )
}
fn facing(delta: CoreVec2, previous: f32) -> f32 {
    if delta.length_squared() > 1e-8 {
        (-delta.x).atan2(-delta.z)
    } else {
        previous
    }
}

fn landing_action_finished(scene: &Scene, actor: &Actor, clips: &BTreeMap<String, String>) -> bool {
    matches!(actor.clip.as_str(), "jump_end" | "jump_land_run")
        && actor_action_finished(scene, actor, clips)
}

fn actor_action_finished(scene: &Scene, actor: &Actor, clips: &BTreeMap<String, String>) -> bool {
    clips
        .get(&actor.clip)
        .and_then(|name| scene.animation_mixers.get(actor.root)?.get_action(name))
        .is_some_and(|action| action.is_finished())
}

fn is_shuffle(clip: &str) -> bool {
    matches!(clip, "shuffle_left" | "shuffle_right")
}

fn source_rate_scaled(clip: &str) -> bool {
    matches!(
        clip,
        "walk"
            | "run"
            | "sprint"
            | "walk_backwards"
            | "shuffle_left"
            | "shuffle_right"
            | "jump_start"
            | "jump"
            | "jump_end"
            | "jump_land_run"
    )
}

fn play_locomotion(
    scene: &mut Scene,
    hero: &mut Actor,
    semantic: &str,
    asset: &ModelAsset,
    pose: Option<&ActorPoseHandle>,
    counts: &mut BTreeMap<String, u64>,
    restart: bool,
) -> anyhow::Result<()> {
    if hero.clip == semantic && !restart {
        return Ok(());
    }
    if let (Some(pose), Some(actual)) = (pose, asset.clips.get(semantic)) {
        let freeze_outgoing = matches!(hero.clip.as_str(), "jump_start" | "jump" | "fall");
        pose.prepare_base(scene, actual, restart, freeze_outgoing)?;
    }
    if restart {
        replay(scene, hero, semantic, &asset.clips, counts);
    } else {
        play(scene, hero, semantic, &asset.clips, counts);
    }
    Ok(())
}

fn set_locomotion_rate(scene: &mut Scene, actor: &Actor, asset: &ModelAsset, speed: f32) {
    let Some(source_speed) = asset
        .move_speeds
        .get(&actor.clip)
        .copied()
        .filter(|speed| speed.is_finite() && *speed > 0.)
    else {
        return;
    };
    let Some(name) = asset.clips.get(&actor.clip) else {
        return;
    };
    if let Some(action) = scene
        .animation_mixers
        .get_mut(actor.root)
        .and_then(|m| m.action(name))
    {
        action.set_time_scale((speed / (source_speed * actor.scale.max(0.001))).max(0.));
    }
}
fn check_clips(
    scene: &Scene,
    root: NodeHandle,
    clips: &BTreeMap<String, String>,
) -> Result<(), String> {
    if clips.is_empty() {
        // A declared static presentation proxy (the source-missing egg sac)
        // has no rig. All actual actor packages require their imported clips.
        return Ok(());
    }
    let mixer = scene
        .animation_mixers
        .get(root)
        .ok_or_else(|| "imported actor has no animation mixer".to_string())?;
    for clip in clips.values() {
        if mixer.get_action(clip).is_none() {
            return Err(format!("Myth import missing animation {clip}"));
        }
    }
    Ok(())
}
fn play(
    scene: &mut Scene,
    actor: &mut Actor,
    semantic: &str,
    clips: &BTreeMap<String, String>,
    counts: &mut BTreeMap<String, u64>,
) {
    if actor.clip == semantic {
        return;
    }
    let Some(actual) = clips.get(semantic) else {
        return;
    };
    if let Some(mixer) = scene.animation_mixers.get_mut(actor.root) {
        mixer.stop_all();
        if let Some(action) = mixer.action(actual) {
            action.play().set_loop_mode(
                if matches!(
                    semantic,
                    "death"
                        | "cast"
                        | "attack"
                        | "jump_start"
                        | "jump_end"
                        | "jump_land_run"
                        | "shuffle_left"
                        | "shuffle_right"
                ) {
                    LoopMode::Once
                } else {
                    LoopMode::Loop
                },
            );
        }
        actor.clip = semantic.into();
        *counts
            .entry(format!("{}:{semantic}", actor.role))
            .or_default() += 1;
    }
}
fn replay(
    scene: &mut Scene,
    actor: &mut Actor,
    semantic: &str,
    clips: &BTreeMap<String, String>,
    counts: &mut BTreeMap<String, u64>,
) {
    actor.clip.clear();
    play(scene, actor, semantic, clips, counts);
}

fn freeze(scene: &mut Scene, root: NodeHandle, frozen: bool) {
    if let Some(mixer) = scene.animation_mixers.get_mut(root) {
        mixer.time_scale = if frozen { 0. } else { 1. };
    }
}

fn read_pose(
    scene: &Scene,
    root: NodeHandle,
    semantic: &str,
    clips: &BTreeMap<String, String>,
) -> Value {
    let Some(mixer) = scene.animation_mixers.get(root) else {
        return Value::Null;
    };
    let action = clips
        .get(semantic)
        .and_then(|actual| mixer.get_action(actual))
        .or_else(|| {
            mixer
                .actions()
                .map(|(_, a)| a)
                .find(|a| a.enabled && a.paused)
        });
    let mut translation = Vec3::ZERO;
    let mut rotation = Vec4::ZERO;
    let mut sampled = 0usize;
    for (i, bone) in mixer.rig().bones.iter().enumerate() {
        if let Some(node) = scene.node(*bone) {
            let weight = (i + 1) as f32;
            translation += node.transform.position * weight;
            rotation += Vec4::from_array(node.transform.rotation.to_array()) * weight;
            sampled += 1;
        }
    }
    json!({"semantic":semantic,"clip":action.map(|a|a.clip().name.clone()),"time":action.map(|a|a.time),"paused":action.map(|a|a.paused),"mixer_time_scale":mixer.time_scale,"sampled_rig_nodes":sampled,"node_translation_checksum":translation.to_array(),"node_rotation_checksum":rotation.to_array()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_tree_families_are_recognized_without_fading_other_mask_props() {
        for tree in [
            "elwynntreecanopy01",
            "elwynntreecanopy03",
            "elwynntreecanopy04",
            "elwynntreemid01",
            "canopylesstree01",
        ] {
            assert!(is_canopy_source(&format!(
                "world/azeroth/elwynn/passivedoodads/trees/{tree}.mdx"
            )));
        }
        assert!(is_canopy_source(
            r"WORLD\AZEROTH\ELWYNN\PASSIVEDOODADS\TREES\ELWYNNTREECANOPY02.MDX"
        ));
        for prop in [
            r"world\azeroth\elwynn\passivedoodads\lamppost\lamppost.mdx",
            r"world\wmo\azeroth\buildings\goldshireinn\goldshireinn.wmo",
            r"Creature\HighElf\HighElfMale_Mage.m2",
        ] {
            assert!(!is_canopy_source(prop));
        }
    }

    #[test]
    fn camera_terrain_collision_retracts_without_changing_the_requested_ray() {
        let target = Vec3::new(0., 1.15, 0.);
        let desired = Vec3::new(0., -1., 12.);
        let eye = safe_camera_eye(target, desired, |_| Some(0.), &[]);
        assert!(eye.y >= 0.30 && eye.z > 1.0 && eye.z < desired.z);
        assert!((eye - target).cross(desired - target).length() < 1e-5);
        let high = Vec3::new(0., 8., 12.);
        assert_eq!(safe_camera_eye(target, high, |_| Some(0.), &[]), high);
    }

    #[test]
    fn camera_respects_real_triangle_walls_and_missing_ground() {
        let target = Vec3::new(0., 1.15, 0.);
        let desired = Vec3::new(0., 2., 12.);
        let wall = [[
            Vec3::new(-3., -1., 5.),
            Vec3::new(3., -1., 5.),
            Vec3::new(0., 5., 5.),
        ]];
        let stopped = safe_camera_eye(target, desired, |_| Some(0.), &wall);
        assert!(stopped.z > 4.5 && stopped.z < 5.0);
        let edge = safe_camera_eye(target, desired, |p| (p.z < 7.).then_some(0.), &[]);
        assert!(edge.z > 6.5 && edge.z < 7.0);
    }

    #[test]
    fn canopy_cutaway_only_hits_between_camera_and_hero() {
        let min = Vec3::new(-2., 5., 4.);
        let max = Vec3::new(2., 11., 8.);
        assert!(!segment_intersects_box(
            Vec3::Y,
            Vec3::new(0., 3., 12.),
            min,
            max
        ));
        assert!(segment_intersects_box(
            Vec3::Y,
            Vec3::new(0., 12., 12.),
            min,
            max
        ));
        assert!(!segment_intersects_box(
            Vec3::Y,
            Vec3::new(10., 12., 12.),
            min,
            max
        ));
        // A canopy behind the camera cannot trigger fade.
        assert!(!segment_intersects_box(
            Vec3::Y,
            Vec3::new(0., 4., 3.),
            min,
            max
        ));
    }

    #[test]
    fn inspection_hides_child_mesh_nodes_without_hiding_other_actors() {
        let mut scene = Scene::new();
        let root = scene.create_node();
        let child = scene.create_node();
        let nested = scene.create_node();
        let target_actor = scene.create_node();
        scene.attach(child, root);
        scene.attach(nested, child);
        set_subtree_visible(&mut scene, root, false);
        for node in [root, child, nested] {
            assert!(!scene.node(node).unwrap().visible);
        }
        assert!(scene.node(target_actor).unwrap().visible);
    }

    #[test]
    fn canopy_cutaway_is_a_local_material_clone_with_source_maps() {
        let texture = TextureHandle::system_reserved(19);
        let original = PhysicalMaterial::new(Vec4::new(0.7, 0.8, 0.6, 1.))
            .with_map(texture)
            .with_roughness(0.87)
            .with_alpha_mode(AlphaMode::Mask)
            .with_alpha_test(0.5);
        let faded = faded_canopy_material(&original);
        assert_eq!(original.settings().alpha_mode, AlphaMode::Mask);
        assert!(original.settings().depth_write);
        assert_eq!(original.uniforms().opacity, 1.);
        assert_eq!(original.uniforms().alpha_test, 0.5);
        assert_eq!(faded.settings().alpha_mode, AlphaMode::Blend);
        assert!(!faded.settings().depth_write);
        assert_eq!(faded.uniforms().opacity, CANOPY_OPACITY);
        assert_eq!(faded.uniforms().alpha_test, 0.02);
        assert_eq!(faded.map(), original.map());
        assert_eq!(faded.uniforms().color, original.uniforms().color);
        assert_eq!(faded.uniforms().roughness, original.uniforms().roughness);
    }

    #[test]
    fn repeated_once_semantic_restarts_real_myth_action() {
        for semantic in [
            "cast",
            "attack",
            "jump_start",
            "jump_end",
            "jump_land_run",
            "shuffle_left",
            "shuffle_right",
        ] {
            let mut scene = Scene::new();
            let root = scene.create_node();
            let mut mixer = AnimationMixer::new();
            mixer.add_action(AnimationAction::new(Arc::new(AnimationClip {
                name: semantic.into(),
                duration: 1.5,
                tracks: Vec::new(),
                events: Vec::new(),
            })));
            scene.animation_mixers.insert(root, mixer);
            let mut actor = Actor {
                role: "test".into(),
                root,
                previous: CoreVec2::ZERO,
                position: Vec3::ZERO,
                facing: 0.,
                clip: String::new(),
                scale: 1.,
                moving_until: 0.,
                next_attack_at: 0.,
            };
            let clips = BTreeMap::from([(semantic.into(), semantic.into())]);
            let mut counts = BTreeMap::new();
            play(&mut scene, &mut actor, semantic, &clips, &mut counts);
            let mixer = scene.animation_mixers.get_mut(root).unwrap();
            assert_eq!(
                mixer.get_action(semantic).unwrap().loop_mode,
                LoopMode::Once
            );
            mixer.action(semantic).unwrap().set_time(1.5).pause();
            // Ordinary sync preserves a pose. A new event explicitly replays it.
            play(&mut scene, &mut actor, semantic, &clips, &mut counts);
            assert!(scene
                .animation_mixers
                .get(root)
                .unwrap()
                .get_action(semantic)
                .unwrap()
                .is_finished());
            replay(&mut scene, &mut actor, semantic, &clips, &mut counts);
            let action = scene
                .animation_mixers
                .get(root)
                .unwrap()
                .get_action(semantic)
                .unwrap();
            assert_eq!(action.time, 0.);
            assert!(!action.paused);
            assert_eq!(counts[&format!("test:{semantic}")], 2);
        }
    }

    #[test]
    fn jump_bracket_keeps_takeoff_then_releases_landing_on_movement() {
        let durations = BTreeMap::from([
            ("jump_start".into(), 0.8),
            ("jump_end".into(), 0.866),
            ("jump_land_run".into(), 0.666),
        ]);
        let mut view = JumpPresentation::default();
        let mut jump = JumpSnapshot {
            airborne: true,
            elapsed: 0.1,
            sequence: 1,
            launch_speed: survivors_core::JUMP_SPEED,
            ..Default::default()
        };
        assert_eq!(
            view.update(jump, 0.1, false, &durations),
            Some("jump_start")
        );
        jump.elapsed = 0.81;
        assert_eq!(view.update(jump, 0.81, false, &durations), Some("jump"));
        jump.airborne = false;
        jump.elapsed = 0.;
        assert_eq!(view.update(jump, 0.83, false, &durations), Some("jump_end"));
        // A paused presentation has the same time and cannot finish its landing.
        assert_eq!(view.update(jump, 0.83, false, &durations), Some("jump_end"));
        assert_eq!(view.update(jump, 0.84, true, &durations), None);
        assert_eq!((view.takeoffs, view.landings), (1, 1));
        // A second jump immediately interrupts recovery; moving land picks 187.
        jump.airborne = true;
        jump.sequence = 2;
        jump.elapsed = 0.02;
        assert_eq!(
            view.update(jump, 0.85, true, &durations),
            Some("jump_start")
        );
        jump.airborne = false;
        assert_eq!(
            view.update(jump, 1.68, true, &durations),
            Some("jump_land_run")
        );
        assert_eq!(view.update(jump, 2.35, true, &durations), None);
        assert_eq!((view.takeoffs, view.landings), (2, 2));
    }

    #[test]
    fn jump_feet_use_authoritative_support_and_height_once() {
        let mut hero = survivors_core::Simulation::new(42).snapshot().hero;
        hero.position = CoreVec2::new(12., -9.);
        hero.ground_y = 4.5;
        hero.jump.height = 1.65;
        let root = hero_position(&hero, -0.2, 1.25);
        assert!((root.y + -0.2 * 1.25 - 6.15).abs() < 1e-6);
        assert_eq!((root.x, root.z), (12., -9.));
        hero.jump.height = 0.;
        assert!((hero_position(&hero, -0.2, 1.25).y + -0.2 * 1.25 - 4.5).abs() < 1e-6);
    }

    #[test]
    fn running_land_releases_when_scaled_myth_action_finishes() {
        let mut scene = Scene::new();
        let root = scene.create_node();
        let mut mixer = AnimationMixer::new();
        mixer.add_action(AnimationAction::new(Arc::new(AnimationClip {
            name: "jump_land_run".into(),
            duration: 0.666,
            tracks: Vec::new(),
            events: Vec::new(),
        })));
        scene.animation_mixers.insert(root, mixer);
        let mut actor = Actor {
            role: "mage".into(),
            root,
            previous: CoreVec2::ZERO,
            position: Vec3::ZERO,
            facing: 0.,
            clip: String::new(),
            scale: 1.,
            moving_until: 0.,
            next_attack_at: 0.,
        };
        let clips = BTreeMap::from([("jump_land_run".into(), "jump_land_run".into())]);
        play(
            &mut scene,
            &mut actor,
            "jump_land_run",
            &clips,
            &mut BTreeMap::new(),
        );
        scene
            .animation_mixers
            .get_mut(root)
            .unwrap()
            .action("jump_land_run")
            .unwrap()
            .set_time_scale(1.08);
        scene.update(&Default::default(), 0.62);
        // The source Run substitution has ended even though 0.666 wall seconds
        // have not elapsed; returning to live Run must not hold its last stride.
        assert!(landing_action_finished(&scene, &actor, &clips));
    }

    #[test]
    fn source_backpedal_strafe_and_stationary_turn_picks_are_distinct() {
        assert_eq!(
            locomotion_gait(BACKWARD | STRAFE_LEFT, 4.5, 2.5),
            "walk_backwards"
        );
        assert_eq!(locomotion_gait(STRAFE_LEFT, 7., 2.5), "run");
        assert_eq!(locomotion_gait(STRAFE_RIGHT | WALK_MODE, 2.5, 2.5), "walk");
        assert_eq!(locomotion_gait(FORWARD, 11., 2.5), "sprint");
        assert_eq!(locomotion_gait(TURN_LEFT, 0., 2.5), "shuffle_left");
        assert_eq!(locomotion_gait(TURN_RIGHT, 0., 2.5), "shuffle_right");
        assert_eq!(locomotion_gait(FORWARD | TURN_LEFT, 7., 2.5), "run");
        assert_eq!(strafe_body_offset(STRAFE_LEFT), std::f32::consts::FRAC_PI_2);
        assert_eq!(
            strafe_body_offset(STRAFE_RIGHT | FORWARD),
            -std::f32::consts::FRAC_PI_4
        );
        assert_eq!(
            strafe_body_offset(STRAFE_LEFT | BACKWARD),
            -std::f32::consts::FRAC_PI_4
        );
        assert_eq!(
            strafe_body_offset(STRAFE_RIGHT | BACKWARD),
            std::f32::consts::FRAC_PI_4
        );
    }

    #[test]
    fn source_body_chase_holds_while_steering_then_shuffles_and_settles() {
        let mut body = LocomotionPresentation::default();
        let mut input = LocomotionSnapshot {
            active: true,
            ..Default::default()
        };
        body.update(input, JumpSnapshot::default(), 1. / 60.);
        input.facing = 1.;
        input.turning = true;
        input.turn = 1.;
        body.update(input, JumpSnapshot::default(), 1. / 60.);
        assert_eq!(body.body_yaw, 0.);
        assert_eq!(
            body.flags & (TURN_LEFT | TURN_RIGHT),
            0,
            "raw turn does not trigger frozen feet"
        );
        assert!((body.yaw_gap - 1.).abs() < 1e-6);
        input.facing = 2.;
        body.update(input, JumpSnapshot::default(), 1. / 60.);
        assert!((body.yaw_gap - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(body.flags & TURN_LEFT, TURN_LEFT);
        input.turn = 0.;
        input.turning = false;
        for _ in 0..8 {
            body.update(input, JumpSnapshot::default(), 1. / 60.);
        }
        assert!(body.yaw_gap.abs() < 1e-6);
        assert!((body.body_yaw - 2.).abs() < 1e-6);
        assert_eq!(body.flags & (TURN_LEFT | TURN_RIGHT), 0);
    }

    #[test]
    fn source_airborne_direction_latch_preserves_strafe_pose_until_contact() {
        let mut body = LocomotionPresentation::default();
        let mut input = LocomotionSnapshot {
            active: true,
            strafe: -1.,
            ..Default::default()
        };
        let mut jump = JumpSnapshot {
            airborne: true,
            sequence: 1,
            horizontal_velocity: CoreVec2::new(-7., 0.),
            ..Default::default()
        };
        for _ in 0..30 {
            body.update(input, jump, 1. / 60.);
        }
        assert!((body.body_yaw - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        input.strafe = 1.;
        body.update(input, jump, 1. / 60.);
        assert_eq!(
            body.flags & ANY_MOVE,
            STRAFE_LEFT,
            "reverse input cannot replace airborne directions"
        );
        jump.airborne = false;
        body.update(input, jump, 1. / 60.);
        assert_eq!(
            body.flags & ANY_MOVE,
            STRAFE_RIGHT,
            "touchdown uses live directions"
        );
        assert!(body.body_yaw < std::f32::consts::FRAC_PI_2);
        // A standing launch can acquire the direction of its single air nudge.
        input.strafe = 0.;
        jump = JumpSnapshot {
            airborne: true,
            sequence: 2,
            ..Default::default()
        };
        body.update(input, jump, 1. / 60.);
        assert_eq!(body.airborne_dirs, 0);
        input.forward = 1.;
        jump.horizontal_velocity = CoreVec2::new(0., -2.5);
        body.update(input, jump, 1. / 60.);
        assert_eq!(body.airborne_dirs, FORWARD);
    }

    #[test]
    fn source_landing_uses_live_flags_and_yields_on_any_flag_edge() {
        let durations = BTreeMap::from([
            ("jump_start".into(), 0.8),
            ("jump_end".into(), 0.866),
            ("jump_land_run".into(), 0.666),
        ]);
        for (flags, expected) in [
            (0, Some("jump_end")),
            (FORWARD, Some("jump_land_run")),
            (STRAFE_LEFT, Some("jump_land_run")),
            (BACKWARD, None),
            (FORWARD | WALK_MODE, None),
        ] {
            let mut view = JumpPresentation::default();
            let mut jump = JumpSnapshot {
                airborne: true,
                sequence: 1,
                launch_speed: survivors_core::JUMP_SPEED,
                ..Default::default()
            };
            let moving = flags & ANY_MOVE != 0;
            view.update_flags(jump, 0., moving, &durations, Some(flags | FALLING));
            jump.airborne = false;
            assert_eq!(
                view.update_flags(jump, 0.9, moving, &durations, Some(flags)),
                expected
            );
            assert_eq!(
                view.update_flags(jump, 0.91, moving, &durations, Some(flags | TURN_LEFT)),
                None,
                "a turn flag edge replaces landing even when moving did not change"
            );
        }
    }

    #[test]
    fn source_standing_air_cast_holds_over_jump_but_running_cast_masks() {
        assert!(!source_cast_layered(0));
        assert!(
            !source_cast_layered(FALLING),
            "spell52 is not a COMBAT airborne mask"
        );
        assert!(source_cast_layered(FORWARD | FALLING));
        assert!(source_cast_layered(STRAFE_LEFT | FALLING));
        assert!(source_cast_layered(TURN_LEFT));
        let input = LocomotionSnapshot {
            active: true,
            ..Default::default()
        };
        let mut jump = JumpSnapshot {
            airborne: true,
            sequence: 1,
            elapsed: 0.2,
            ..Default::default()
        };
        let mut view = LocomotionPresentation::default();
        view.update(input, jump, 1. / 60.);
        view.accepted_cast(jump, source_cast_layered(view.flags));
        assert_eq!(view.airborne_cast_sequence, Some(1));
        // A long downhill arc outlives the authored one-second cast. Source
        // Swing-under-Jump still clamps at its end instead of restoring Jump38.
        for tick in 13..100 {
            jump.elapsed = tick as f32 / 60.;
            view.update(input, jump, 1. / 60.);
            assert_eq!(view.airborne_cast_sequence, Some(1));
        }
        // Landing is the Special edge, so the ordinary 39/187 decision resumes.
        jump.airborne = false;
        view.update(input, jump, 1. / 60.);
        assert_eq!(view.airborne_cast_sequence, None);
        jump.airborne = true;
        jump.sequence = 2;
        let moving = LocomotionSnapshot {
            forward: 1.,
            ..input
        };
        view.update(moving, jump, 1. / 60.);
        view.accepted_cast(jump, source_cast_layered(view.flags));
        assert_eq!(
            view.airborne_cast_sequence, None,
            "moving jump keeps the lower-body base"
        );
        // A new jump also releases a stale same-frame land/relaunch bracket.
        view.airborne_cast_sequence = Some(1);
        view.update(input, jump, 1. / 60.);
        assert_eq!(view.airborne_cast_sequence, None);
    }
    #[test]
    fn step_off_holds_gait_then_far_fall_lands_once() {
        let durations =
            BTreeMap::from([("jump_end".into(), 0.866), ("jump_land_run".into(), 0.666)]);
        let mut view = JumpPresentation::default();
        let mut jump = JumpSnapshot {
            airborne: true,
            sequence: 1,
            launch_y: 20.,
            launch_speed: 0.,
            ..Default::default()
        };
        assert_eq!(
            view.update_flags(jump, 0., true, &durations, Some(FORWARD | FALLING)),
            None
        );
        jump.elapsed = 0.4;
        assert_eq!(
            view.update_flags(jump, 0.4, true, &durations, Some(FORWARD | FALLING)),
            None
        );
        jump.falling_far = true;
        assert_eq!(
            view.update_flags(jump, 0.5, false, &durations, Some(FALLING | FALLING_FAR)),
            Some("fall")
        );
        jump.airborne = false;
        jump.falling_far = false;
        assert_eq!(
            view.update_flags(jump, 1.4, false, &durations, Some(0)),
            Some("jump_end")
        );
        assert_eq!(
            view.update_flags(jump, 1.5, false, &durations, Some(0)),
            Some("jump_end")
        );
        assert_eq!(view.landings, 1);
        assert_eq!(
            view.update_flags(jump, 2.4, false, &durations, Some(0)),
            None
        );
        let mut short = JumpPresentation::default();
        jump.airborne = true;
        assert_eq!(
            short.update_flags(jump, 0., true, &durations, Some(FORWARD | FALLING)),
            None
        );
        jump.airborne = false;
        assert_eq!(
            short.update_flags(jump, 0.15, true, &durations, Some(FORWARD)),
            None
        );
    }

    #[test]
    fn far_edge_keeps_source_pose_directions_and_releases_cast_only_once() {
        let mut body = LocomotionPresentation::default();
        let mut jump = JumpSnapshot {
            airborne: true,
            sequence: 1,
            launch_speed: survivors_core::JUMP_SPEED,
            ..Default::default()
        };
        let input = LocomotionSnapshot {
            forward: 1.,
            ..Default::default()
        };
        body.update(input, jump, 1. / 60.);
        body.airborne_cast_sequence = Some(1);
        let still = LocomotionSnapshot::default();
        body.update(still, jump, 1. / 60.);
        assert_ne!(body.flags & FORWARD, 0);
        jump.falling_far = true;
        body.update(still, jump, 1. / 60.);
        assert_eq!(body.flags & ANY_MOVE, FORWARD);
        assert_ne!(body.flags & FALLING_FAR, 0);
        assert_eq!(body.airborne_cast_sequence, None);
        assert!(
            source_cast_layered(body.flags),
            "a moving launch remains a masked cast even after keys release"
        );
        body.accepted_cast(jump, source_cast_layered(body.flags));
        body.update(still, jump, 1. / 60.);
        assert_eq!(
            body.airborne_cast_sequence, None,
            "a masked cast cannot claim the full-body Fall base"
        );
        jump.airborne = false;
        jump.falling_far = false;
        body.update(still, jump, 1. / 60.);
        assert_eq!(body.airborne_cast_sequence, None);
    }

    #[test]
    fn a_fresh_full_body_cast_on_far_edge_belongs_to_fall_and_holds() {
        // driver.rs routes new one-shots with this frame's Special before
        // driver/mode.rs runs Swing: under=Fall already matches, so it holds.
        let mut body = LocomotionPresentation::default();
        let still = LocomotionSnapshot::default();
        let mut jump = JumpSnapshot {
            airborne: true,
            sequence: 1,
            launch_speed: survivors_core::JUMP_SPEED,
            ..Default::default()
        };
        body.update(still, jump, 1. / 60.);
        body.accepted_cast(jump, source_cast_layered(body.flags));
        assert_eq!(body.airborne_cast_sequence, Some(1));
        jump.falling_far = true;
        body.update(still, jump, 1. / 60.);
        assert_eq!(
            body.airborne_cast_sequence, None,
            "old Jump-under play yields to the edge"
        );
        assert!(!source_cast_layered(body.flags));
        body.accepted_cast(jump, source_cast_layered(body.flags));
        assert_eq!(
            body.airborne_cast_sequence,
            Some(1),
            "fresh play on this same edge owns Fall's base"
        );
        for _ in 0..120 {
            body.update(still, jump, 1. / 60.);
            assert_eq!(
                body.airborne_cast_sequence,
                Some(1),
                "completion is not another Fall event"
            );
        }
        jump.airborne = false;
        jump.falling_far = false;
        body.update(still, jump, 1. / 60.);
        assert_eq!(
            body.airborne_cast_sequence, None,
            "contact releases the bracket"
        );
    }

    #[test]
    fn landed_event_recovers_far_edge_between_render_snapshots() {
        use survivors_core::{Command, Config, Simulation};
        let mut sim = Simulation::with_config(
            42,
            Config {
                start_position: CoreVec2::new(-0.25, 0.),
                max_enemies: 0,
                obstacles: vec![],
                ground_triangles: vec![
                    [[-28., 0., -28.], [28., 0., -28.], [28., 0., 28.]],
                    [[-28., 0., -28.], [28., 0., 28.], [-28., 0., 28.]],
                    [[-4., 3., -4.], [0., 3., -4.], [0., 3., 4.]],
                    [[-4., 3., -4.], [0., 3., 4.], [-4., 3., 4.]],
                ],
                ..Default::default()
            },
        );
        sim.command(Command::Start).unwrap();
        sim.command(Command::Move(CoreVec2::new(1., 0.))).unwrap();
        let durations = BTreeMap::from([("jump_end".into(), 0.866)]);
        let mut view = JumpPresentation::default();
        for frame in 1..=2 {
            sim.step(0.25);
            let jump = sim.snapshot().hero.jump;
            assert!(jump.airborne);
            assert!(!jump.falling_far);
            assert_eq!(
                view.update_flags(
                    jump,
                    frame as f32 * 0.25,
                    true,
                    &durations,
                    Some(FORWARD | FALLING)
                ),
                None
            );
            sim.drain_events();
        }
        sim.command(Command::Move(CoreVec2::ZERO)).unwrap();
        sim.step(0.25);
        let jump = sim.snapshot().hero.jump;
        assert!(!jump.airborne);
        assert!(!jump.falling_far, "contact has cleared the snapshot latch");
        assert!(
            !view.last.falling_far,
            "neither render sample saw the brief far state"
        );
        let (sequence, far) = sim
            .drain_events()
            .into_iter()
            .find_map(|event| match event {
                Event::Landed {
                    sequence,
                    falling_far,
                    ..
                } => Some((sequence, falling_far)),
                _ => None,
            })
            .expect("the real fixed-step simulation contacted terrain");
        assert!(far);
        view.observe_landing(sequence, far);
        assert_eq!(
            view.update_flags(jump, 0.75, false, &durations, Some(0)),
            Some("jump_end")
        );
        assert_eq!(view.landings, 1);
        view.observe_landing(sequence, far); // Duplicate delivery cannot re-arm it.
        assert_eq!(
            view.update_flags(jump, 0.8, false, &durations, Some(0)),
            Some("jump_end")
        );
        assert_eq!(view.landings, 1);
        assert_eq!(
            view.update_flags(jump, 1.7, false, &durations, Some(0)),
            None
        );
        view.observe_landing(sequence.wrapping_sub(1), true);
        assert_eq!(
            view.update_flags(jump, 1.8, false, &durations, Some(0)),
            None
        );
        assert_eq!(view.landings, 1, "a stale arc cannot re-arm a landing");
    }
}
