//! Myth view of the authoritative survivors snapshot using local WoW imports.
//! Scene handles, animation choices and corpse lifetimes are presentation only.
mod environment;
mod interaction;
mod lighting;
mod live_doodads;
mod markers;
mod movement;
use movement::SampledMovement;
mod picking;
mod source_sounds;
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
    presentation::wow_actor_pose::PreparedAppearanceRig,
};

use menilla_assets::source_creature_animation::{AnimRng, MovementState, Wielded};
use menilla_world::runtime::actor_pose::{ActorPoseHandle, ActorPoseSource};
use menilla_world::runtime::source_creature_animation::{CreatureFrame, SourceCreatureAnimation};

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
}

impl LocomotionPresentation {
    fn update(&mut self, input: LocomotionSnapshot, jump: JumpSnapshot, dt: f32) {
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

struct ModelAsset {
    prefab: PrefabHandle,
    decoded: Arc<myth_wow_assets::DecodedModel>,
    scale: f32,
    min_y: f32,
    clips: BTreeMap<String, String>,
}

struct PendingMageAppearance {
    key: String,
    model: ModelAsset,
    lease: menilla_assets::PublishedModel,
    motion: Arc<ActorPoseSource>,
    rig: Option<Arc<PreparedAppearanceRig>>,
}

#[derive(Default)]
struct JumpPresentation {
    sequence: u64,
    takeoffs: u64,
    landings: u64,
    last: JumpSnapshot,
    last_landed_sequence: Option<u64>,
}
impl JumpPresentation {
    fn observe_landing(&mut self, sequence: u64, _falling_far: bool) {
        if self.last_landed_sequence != Some(sequence) {
            self.landings += 1;
            self.last_landed_sequence = Some(sequence);
        }
    }
    fn observe(&mut self, jump: JumpSnapshot) {
        if jump.sequence != self.sequence {
            self.takeoffs += 1;
            self.sequence = jump.sequence;
        }
        self.last = jump;
    }
}

struct TerrainView {
    source: Arc<benilla_formats::source_terrain::TerrainTile>,
    published: Option<menilla_assets::PublishedTerrainTile>,
    node: Option<NodeHandle>,
}

struct StaticView {
    source_instance: Option<usize>,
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
    movement: SampledMovement,
    position: Vec3,
    facing: f32,
    clip: String,
    scale: f32,
    source_animation: Option<(ActorPoseHandle, SourceCreatureAnimation)>,
}

struct Corpse {
    actor: Actor,
    age: f32,
}

struct CutawayLeaf {
    root: NodeHandle,
    batch: usize,
    node: NodeHandle,
    original_cast_shadows: bool,
    faded: bool,
}

/// The package owns the render/collision coordinate contract. This view never
/// advances rules or writes through the simulation.
pub struct WowWorld {
    pub class_id: survivors_core::ClassId,
    package: Arc<WowPackage>,
    camera: NodeHandle,
    source_gamma: menilla_world::presentation::SourceGammaPresentation,
    environment: environment::WorldEnvironment,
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
    mage_appearance_lease: Option<menilla_assets::PublishedModel>,
    mage_appearance_rig: Option<Arc<PreparedAppearanceRig>>,
    mage_appearance_error: Option<String>,
    monster_asset: ModelAsset,
    enemy_assets: BTreeMap<String, ModelAsset>,
    terrain: Vec<TerrainView>,
    statics: Vec<StaticView>,
    live_doodads: live_doodads::LiveDoodads,
    cutaway_leaves: Vec<CutawayLeaf>,
    hero: Option<Actor>,
    talent_pet: Option<Actor>,
    summons: BTreeMap<u64, Actor>,
    hero_form: Option<Actor>,
    motion_source: Arc<ActorPoseSource>,
    hero_pose: Option<ActorPoseHandle>,
    hero_animation: Option<SourceCreatureAnimation>,
    animation_rng: AnimRng,
    spell_release_animations: BTreeMap<u32, u16>,
    spell_release_animations_ready: bool,
    hero_jump: JumpPresentation,
    hero_locomotion: LocomotionPresentation,
    enemies: BTreeMap<u64, Actor>,
    corpses: BTreeMap<u64, Corpse>,
    gems: BTreeMap<u64, NodeHandle>,
    gem_geometry: GeometryHandle,
    gem_material: MaterialHandle,
    run_id: u64,
    clock: f32,
    material_clock: menilla_world::runtime::wow_material_animation::SceneClock,
    native_effect_deltas: (f32, f32),
    native_effect_assets: Vec<Arc<menilla_world::effects::native::NativeEffectAssets>>,
    native_effect_assets_seen: Vec<Arc<menilla_world::effects::native::NativeEffectAssets>>,
    source_scene: menilla_world::runtime::scene_state::SourceSceneState,
    source_renderer: menilla_world::runtime::source_render::SourceRenderer,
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
    pub(crate) fn needs_spell_release_animations(&self) -> bool {
        !self.spell_release_animations_ready
    }
    pub(crate) fn set_spell_release_animations(&mut self, facts: BTreeMap<u32, u16>) {
        self.spell_release_animations_ready = true;
        self.spell_release_animations = facts;
    }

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
                    .rebind(
                        &package.manifest["models"]["mage"],
                        super::wow_actor_pose::cast_alias(class_id),
                    )
                    .ok()
            })
            .flatten()
    }

    pub(crate) fn new_with_pose(
        engine: &mut Engine,
        snapshot: &Snapshot,
        package: Arc<WowPackage>,
        _data: &Path,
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
            None => super::wow_actor_pose::source_from_metadata(
                &package.manifest["models"]["mage"],
                &mage_asset.decoded,
                snapshot.class_id,
            )?,
        };
        drop(_motion_timing);
        let _static_timing =
            crate::presentation::loading_metrics::Stage::new("scene_static_handles", "");
        let region = &package.manifest["region"];
        let mut statics = Vec::new();
        // Global-WMO maps retain their original source floor model. Outdoor
        // ADT maps are published from typed source terrain, never model atlases.
        if let Some(terrain) = region["asset_key"]
            .as_str()
            .filter(|_| package.region_ready())
        {
            statics.push(StaticView {
                source_instance: None,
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
        if let Some(instances) = region["instances"].as_array() {
            for (source_instance, instance) in instances.iter().enumerate() {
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
                    source_instance: Some(source_instance),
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
        let mut source_gamma = menilla_world::presentation::SourceGammaPresentation::default();
        source_gamma.prepare(&mut engine.renderer);
        let chest = &package.manifest["pickups"]["cache"];
        let chest_prefab = chest["asset_key"]
            .as_str()
            .map(|path| load_prefab(engine, &package, path))
            .transpose()?;
        let material_clock = menilla_world::runtime::wow_material_animation::SceneClock::default();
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
        if package.region_ready() {
            scene.set_background_color(0., 0., 0.);
        } else {
            scene.background.set_mode(BackgroundMode::gradient(
                menilla_world::presentation::linear_to_source_gamma(region_lighting.sky_top)
                    .extend(1.),
                menilla_world::presentation::linear_to_source_gamma(region_lighting.sky_bottom)
                    .extend(1.),
            ));
        }
        scene.environment.set_ambient_light(region_lighting.ambient);
        menilla_world::presentation::SourceGammaPresentation::configure_tone_mapping(scene);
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
        let source_scene = menilla_world::runtime::scene_state::SourceSceneState::new(
            package.environment.clone(),
            &package.manifest["region"],
            &package.models,
        );
        let mut source_renderer = menilla_world::runtime::source_render::SourceRenderer::new();
        source_renderer.register_effect_statics(&package.manifest["region"]);
        let environment =
            environment::WorldEnvironment::new(engine, &package, source_renderer.bindings())?;
        let terrain = package
            .terrain
            .iter()
            .cloned()
            .map(|source| TerrainView {
                source,
                published: None,
                node: None,
            })
            .collect();
        let mut world = Self {
            native_effect_deltas: (0., 0.),
            native_effect_assets: vec![package.native_effects.clone()],
            native_effect_assets_seen: vec![package.native_effects.clone()],
            package,
            camera,
            source_gamma,
            environment,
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
            terrain,
            statics,
            live_doodads: Default::default(),
            cutaway_leaves: Vec::new(),
            hero: None,
            talent_pet: None,
            summons: BTreeMap::new(),
            hero_form: None,
            motion_source,
            class_id: snapshot.class_id,
            hero_pose: None,
            hero_animation: None,
            animation_rng: AnimRng::default(),
            spell_release_animations: BTreeMap::new(),
            spell_release_animations_ready: false,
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
            source_scene,
            source_renderer,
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

    pub(crate) fn configure_source_environment(&mut self, minute: u32, weather: Option<&str>) {
        self.environment.configure(minute, weather);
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
            None => super::wow_actor_pose::source_from_metadata(
                &appearance.model,
                &appearance.decoded,
                self.class_id,
            )?,
        };
        let lease = menilla_assets::publish_appearance(&engine.assets, appearance)?;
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
    /// Complete the shared source atmosphere/FFX before world decode and UI.
    pub fn wire_scene<'a>(
        &'a mut self,
        graph: &mut myth::renderer::graph::core::RenderGraph<'a>,
        bb: myth::renderer::graph::core::GraphBlackboard,
    ) -> myth::renderer::graph::core::GraphBlackboard {
        self.environment.wire(graph, bb, &self.source_gamma)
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

    pub(crate) fn installation_progress(&self) -> crate::assets::wow_assets::RegionLoadProgress {
        crate::assets::wow_assets::RegionLoadProgress {
            stage: "region_publish",
            completed: self.terrain.iter().filter(|t| t.node.is_some()).count()
                + self.statics.iter().filter(|s| s.node.is_some()).count(),
            total: self.terrain.len() + self.statics.len(),
        }
    }

    pub fn ready(&self, engine: &Engine) -> bool {
        self.load_error.is_none()
            && self.markers.ready(&engine.assets)
            && self.hero.is_some()
            && self.hero_pose.is_some()
            && self
                .terrain
                .iter()
                .all(|t| t.node.is_some() && t.published.is_some())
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
        self.native_effect_deltas = (visual_dt, dt);
        self.live_doodads.advance(dt);
        self.clock += visual_dt;
        self.material_clock.advance(visual_dt);
        let assets = engine.assets.clone();
        let Some(scene) = engine.scene_manager.active_scene_mut() else {
            return;
        };
        menilla_world::environment::ffx::configure_source_scene(scene);
        #[cfg(target_arch = "wasm32")]
        let static_started = web_time::Instant::now();
        #[cfg(target_arch = "wasm32")]
        let mut static_installed = 0;
        let origin =
            array3(&self.package.manifest["region"]["center_wow"]).map(menilla_assets::wow_to_myth);
        for tile in &mut self.terrain {
            if tile.node.is_some() {
                continue;
            }
            let Some(origin) = origin else {
                self.load_error = Some("source terrain origin missing".into());
                break;
            };
            let _timing = crate::presentation::loading_metrics::Stage::new(
                "terrain_publish",
                &tile.source.source_path,
            );
            match menilla_assets::source_terrain::publish_tile(
                &assets,
                &tile.source,
                origin,
                self.source_renderer.bindings(),
            ) {
                Ok(published) => {
                    let Some(prefab) = assets.prefabs.get(published.handle) else {
                        self.load_error = Some("source terrain prefab was not published".into());
                        break;
                    };
                    // publish_tile already subtracts this origin from positions.
                    // An identity root preserves source chunk order and winding.
                    let root = scene.instantiate(prefab.as_ref());
                    self.source_scene.bind_terrain(scene, &assets, root);
                    tile.node = Some(root);
                    tile.published = Some(published);
                }
                Err(error) => {
                    self.load_error = Some(format!("source terrain: {error}"));
                    break;
                }
            }
            #[cfg(target_arch = "wasm32")]
            if static_started.elapsed().as_secs_f64() >= 0.004 {
                break;
            }
        }
        for prop in &mut self.statics {
            #[cfg(target_arch = "wasm32")]
            if static_started.elapsed().as_secs_f64() >= 0.004 {
                break;
            }
            if prop.node.is_none() {
                if let Some(prefab) = assets.prefabs.get(prop.prefab) {
                    let _timing = crate::presentation::loading_metrics::Stage::new(
                        "static_instance",
                        &prop.source,
                    );
                    let root = scene.instantiate(prefab.as_ref());
                    scene
                        .edit_node(root)
                        .set_position_vec(prop.position)
                        .set_rotation(prop.rotation)
                        .set_scale(prop.scale);
                    let live = self
                        .package
                        .models
                        .get(&prop.asset_key)
                        .is_some_and(|model| model.metadata["placed_model_live"] == true);
                    if live {
                        let decoded = &self.package.models[&prop.asset_key];
                        let instance = prop
                            .source_instance
                            .and_then(|index| {
                                self.package.manifest["region"]["instances"].get(index)
                            })
                            .unwrap_or(&Value::Null);
                        let world = Affine3A::from_scale_rotation_translation(
                            Vec3::splat(prop.scale),
                            prop.rotation,
                            prop.position,
                        );
                        if let Err(error) = self
                            .live_doodads
                            .attach(scene, root, decoded, instance, world, prop.scale)
                        {
                            self.load_error = Some(error.to_string());
                        }
                    }
                    if let Some(decoded) = self.package.models.get(&prop.asset_key) {
                        if let Err(error) = menilla_world::runtime::wow_material_animation::install_with_lighting(
                            scene,
                            &assets,
                            root,
                            decoded,
                            if live { self.live_doodads.clock() } else { &self.material_clock },
                            menilla_assets::material_animation::ModelAnimationKind::PlacedDoodad,
                            (decoded.metadata["source_model_lighting_version"].as_u64() == Some(1) || decoded.meshes.iter().any(|m| m.wmo_batch.is_some()))
                                .then(|| self.source_renderer.bindings()),
                        ) {
                            self.load_error = Some(error.to_string());
                        }
                    }
                    if live {
                        self.live_doodads.bind_materials(scene, root);
                    }
                    if let Some(decoded) = self.package.models.get(&prop.asset_key) {
                        if decoded.metadata["source_model_lighting_version"].as_u64() == Some(1)
                            || decoded.meshes.iter().any(|m| m.wmo_batch.is_some())
                        {
                            let instance = prop
                                .source_instance
                                .and_then(|index| {
                                    self.package.manifest["region"]["instances"].get(index)
                                })
                                .unwrap_or(&Value::Null);
                            self.source_renderer
                                .register_static(scene, root, decoded, instance);
                        }
                    }
                    if !live || !self.live_doodads.owns_pose(root) {
                        if let Err(error) =
                            menilla_assets::billboard::attach(scene, root, self.camera)
                        {
                            self.load_error = Some(error.to_string());
                        }
                    }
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
            self.hero_animation = None;
            self.hero_jump = JumpPresentation::default();
            self.hero_locomotion = LocomotionPresentation::default();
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
            if let Err(error) = menilla_assets::billboard::attach(scene, root, self.camera) {
                self.load_error = Some(error.to_string());
            }
            let installed = check_clips(scene, root, &pending.model.clips).and_then(|_| {
                install_actor_animation(
                    scene,
                    root,
                    self.camera,
                    &pending.model.decoded,
                    &pending.motion,
                )
                .map_err(|e| e.to_string())
            });
            match installed {
                Ok((pose, driver)) => {
                    if let Err(error) =
                        menilla_world::runtime::wow_material_animation::install_with_lighting(
                            scene,
                            &assets,
                            root,
                            &pending.model.decoded,
                            &self.material_clock,
                            menilla_assets::material_animation::ModelAnimationKind::Unit,
                            self.package
                                .region_ready()
                                .then(|| self.source_renderer.bindings()),
                        )
                    {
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
                        movement: SampledMovement::new(snapshot.hero.position, snapshot.elapsed),
                        position,
                        facing: self.hero_locomotion.body_yaw,
                        clip: String::new(),
                        scale: pending.model.scale,
                        source_animation: None,
                    });
                    self.hero_pose = Some(pose);
                    self.hero_animation = Some(driver);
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
                if let Err(error) = menilla_assets::billboard::attach(scene, root, self.camera) {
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
                    movement: SampledMovement::new(snapshot.hero.position, snapshot.elapsed),
                    position,
                    facing: 0.,
                    clip: String::new(),
                    scale: self.mage_asset.scale,
                    source_animation: None,
                });
            }
        }
        if self.hero_pose.is_none() {
            if let Some(hero) = &self.hero {
                match install_actor_animation(
                    scene,
                    hero.root,
                    self.camera,
                    &self.mage_asset.decoded,
                    &self.motion_source,
                ) {
                    Ok((handle, driver)) => {
                        self.hero_pose = Some(handle);
                        self.hero_animation = Some(driver);
                        if let Err(error) =
                            menilla_world::runtime::wow_material_animation::install_with_lighting(
                                scene,
                                &assets,
                                hero.root,
                                &self.mage_asset.decoded,
                                &self.material_clock,
                                menilla_assets::material_animation::ModelAnimationKind::Unit,
                                self.package
                                    .region_ready()
                                    .then(|| self.source_renderer.bindings()),
                            )
                        {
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
        let requested_animation = cast_request.and_then(|(_, melee, skill)| {
            if melee.is_some() {
                None
            } else if skill == survivors_core::SkillId::AutoShot {
                self.motion_source
                    .clips
                    .get("ranged")
                    .map(|clip| clip.anim_id)
            } else {
                self.spell_release_animations
                    .get(&skill.definition().spell_id)
                    .copied()
            }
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
                            if let Err(error) = menilla_world::runtime::wow_material_animation::install_with_lighting(
                                scene,
                                &assets,
                                root,
                                &model.decoded,
                                &self.material_clock,
                                menilla_assets::material_animation::ModelAnimationKind::Unit,
                            self.package.region_ready().then(|| self.source_renderer.bindings()),
                            ) {
                                self.load_error = Some(error.to_string());
                            }
                            if let Err(error) = menilla_assets::billboard::attach(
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
                                movement: SampledMovement::new(position, snapshot.elapsed),
                                position: p,
                                facing: 0.,
                                clip: String::new(),
                                scale: model.scale,
                                source_animation: None,
                            })
                        });
                    if let Some(mut actor) = actor {
                        actor.position =
                            grounded(&self.package, position, model.min_y, actor.scale);
                        scene.edit_node(actor.root).set_position_vec(actor.position);
                        if let Err(error) = sync_unit_animation(
                            scene,
                            &mut actor,
                            model,
                            self.camera,
                            f64::from(self.clock),
                            visual_dt,
                            MovementState::default(),
                            None,
                            None,
                            None,
                            true,
                            &mut self.animation_rng,
                        ) {
                            self.load_error = Some(format!("source death animation: {error}"));
                        }
                        self.corpses.insert(id, Corpse { actor, age: 0. });
                        self.corpses_created += 1;
                    }
                }
                _ => {}
            }
        }
        if let Some(hero) = &mut self.hero {
            self.hero_locomotion
                .update(snapshot.hero.locomotion, snapshot.hero.jump, visual_dt);
            // Core remains the sole movement authority. Source animation consumes
            // its current flags and vertical velocity before Myth advances clocks.
            self.hero_jump.observe(snapshot.hero.jump);
            hero.facing = self.hero_locomotion.body_yaw;
            if let (Some(driver), Some(pose)) = (&mut self.hero_animation, &self.hero_pose) {
                let requested = requested_animation;
                let melee_tick = cast_request.and_then(|request| request.1);
                let frame = CreatureFrame {
                    entity: 0,
                    movement: MovementState {
                        speed: self.hero_locomotion.speed,
                        vertical_speed: snapshot.hero.jump.vertical_speed,
                        flags: self.hero_locomotion.flags,
                        ..Default::default()
                    },
                    model_scale: hero.scale,
                    walk_speed: snapshot.hero.speed * (2.5 / 7.),
                    dead: snapshot.hero.hp <= 0.,
                    engaged: cast_request.is_some(),
                    wielded: super::wow_actor_pose::wielded(
                        snapshot,
                        &self.mage_asset.decoded.metadata,
                    ),
                    cast_hold: None,
                    melee_tick,
                    melee_request: false,
                    cast_request: requested,
                    dt: visual_dt,
                };
                match driver.sync(scene, frame, &mut self.animation_rng) {
                    Ok(update) => {
                        pose.source_frame(
                            &update,
                            visual_dt,
                            f64::from(self.clock),
                            snapshot.hero.hp > 0.,
                            requested.is_some() || melee_tick.is_some(),
                            melee_tick,
                        );
                        if let Some(clip) = update.base_clip {
                            hero.clip = clip;
                        }
                    }
                    Err(error) => self.load_error = Some(format!("source hero animation: {error}")),
                }
                pose.set_body_twist(self.hero_locomotion.yaw_gap);
            }
            let position = hero_position(&snapshot.hero, self.mage_asset.min_y, hero.scale);
            hero.position = position;
            scene
                .edit_node(hero.root)
                .set_position_vec(position)
                .set_rotation(Quat::from_rotation_y(hero.facing));
            freeze(scene, hero.root, !animate);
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
                    if let Err(error) =
                        menilla_world::runtime::wow_material_animation::install_with_lighting(
                            scene,
                            &assets,
                            root,
                            &model.decoded,
                            &self.material_clock,
                            menilla_assets::material_animation::ModelAnimationKind::Unit,
                            self.package
                                .region_ready()
                                .then(|| self.source_renderer.bindings()),
                        )
                    {
                        self.load_error = Some(error.to_string());
                    }
                    if let Err(error) = menilla_assets::billboard::attach(scene, root, self.camera)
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
                            movement: SampledMovement::new(enemy.position, snapshot.elapsed),
                            position,
                            facing: facing(snapshot.hero.position - enemy.position, 0.),
                            clip: String::new(),
                            scale,
                            source_animation: None,
                        },
                    );
                }
            }
            if let Some(actor) = self.enemies.get_mut(&enemy.id) {
                let velocity = actor.movement.observe(enemy.position, snapshot.elapsed);
                let actual_movement = velocity.length_squared() > 1e-7;
                let moving = actual_movement;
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
                    actor.facing = facing(velocity, actor.facing);
                } else if close || casting || attacked {
                    actor.facing = facing(snapshot.hero.position - enemy.position, actor.facing);
                }
                actor.position = grounded(&self.package, enemy.position, model.min_y, actor.scale);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_rotation(Quat::from_rotation_y(actor.facing));
                // Proximity does not stop a moving source track. A moving attack
                // belongs on the source upper lane while the gait keeps its rate.
                let source_moving = moving && enemy.root_remaining <= 0.;
                let speed = if source_moving { velocity.length() } else { 0. };
                let cast_clip = if model.clips.contains_key("cast") {
                    "cast"
                } else {
                    "attack"
                };
                if let Err(error) = sync_unit_animation(
                    scene,
                    actor,
                    model,
                    self.camera,
                    f64::from(self.clock),
                    visual_dt,
                    MovementState {
                        speed,
                        flags: if source_moving { FORWARD } else { 0 },
                        ..Default::default()
                    },
                    casting.then_some(cast_clip).filter(|_| !charging),
                    if cast_started {
                        Some(cast_clip)
                    } else if attacked {
                        Some("attack")
                    } else {
                        None
                    },
                    None,
                    false,
                    &mut self.animation_rng,
                ) {
                    self.load_error = Some(format!("source creature animation: {error}"));
                }
                freeze(
                    scene,
                    actor.root,
                    !animate || (enemy.root_remaining > 0. && actor.clip == "idle"),
                );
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
                    if let Err(error) =
                        menilla_world::runtime::wow_material_animation::install_with_lighting(
                            scene,
                            &assets,
                            root,
                            &model.decoded,
                            &self.material_clock,
                            menilla_assets::material_animation::ModelAnimationKind::Unit,
                            self.package
                                .region_ready()
                                .then(|| self.source_renderer.bindings()),
                        )
                    {
                        self.load_error = Some(error.to_string());
                    }
                    if let Err(error) = menilla_assets::billboard::attach(scene, root, self.camera)
                    {
                        self.load_error = Some(error.to_string());
                    }
                    self.summons.insert(
                        summon.id,
                        Actor {
                            role: role.clone(),
                            root,
                            movement: SampledMovement::new(summon.position, snapshot.elapsed),
                            position: grounded(
                                &self.package,
                                summon.position,
                                model.min_y,
                                summon.scale,
                            ),
                            facing: summon.facing,
                            clip: String::new(),
                            scale: summon.scale,
                            source_animation: None,
                        },
                    );
                }
            }
            if let Some(actor) = self.summons.get_mut(&summon.id) {
                let attack = events.iter().any(
                    |event| matches!(event,Event::SummonAttack{summon:id,..} if *id==summon.id),
                );
                actor.position =
                    grounded(&self.package, summon.position, model.min_y, summon.scale);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_scale(summon.scale)
                    .set_rotation(Quat::from_rotation_y(summon.facing));
                let velocity = actor.movement.observe(summon.position, snapshot.elapsed);
                let speed = velocity.length();
                if let Err(error) = sync_unit_animation(
                    scene,
                    actor,
                    model,
                    self.camera,
                    f64::from(self.clock),
                    visual_dt,
                    MovementState {
                        speed,
                        flags: if speed > 0.001 { FORWARD } else { 0 },
                        ..Default::default()
                    },
                    None,
                    attack.then_some("attack"),
                    None,
                    false,
                    &mut self.animation_rng,
                ) {
                    self.load_error = Some(format!("source summon animation: {error}"));
                }
                freeze(scene, actor.root, !animate);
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
        }
        if let Some(display) = form {
            let role = format!("display_{display}");
            if let Some(model) = self.enemy_assets.get(&role) {
                if self.hero_form.is_none() {
                    if let Some(prefab) = assets.prefabs.get(model.prefab) {
                        let root = scene.instantiate(prefab.as_ref());
                        if let Err(error) =
                            menilla_world::runtime::wow_material_animation::install_with_lighting(
                                scene,
                                &assets,
                                root,
                                &model.decoded,
                                &self.material_clock,
                                menilla_assets::material_animation::ModelAnimationKind::Unit,
                                self.package
                                    .region_ready()
                                    .then(|| self.source_renderer.bindings()),
                            )
                        {
                            self.load_error = Some(error.to_string());
                        }
                        self.hero_form = Some(Actor {
                            role,
                            root,
                            movement: SampledMovement::new(
                                snapshot.hero.position,
                                snapshot.elapsed,
                            ),
                            position: Vec3::ZERO,
                            facing: self.hero_locomotion.body_yaw,
                            clip: String::new(),
                            scale: 1.,
                            source_animation: None,
                        });
                    }
                }
                if let Some(actor) = &mut self.hero_form {
                    let attack = events
                        .iter()
                        .any(|event| matches!(event, Event::MeleeAttackStarted { .. }));
                    let attack_id = events.iter().rev().find_map(|event| match event {
                        Event::MeleeAttackStarted { attack_id, .. } => Some(*attack_id),
                        _ => None,
                    });
                    actor.position = hero_position(&snapshot.hero, model.min_y, actor.scale);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_rotation(Quat::from_rotation_y(self.hero_locomotion.body_yaw))
                        .set_scale(actor.scale);
                    if let Err(error) = sync_unit_animation(
                        scene,
                        actor,
                        model,
                        self.camera,
                        f64::from(self.clock),
                        visual_dt,
                        MovementState {
                            speed: self.hero_locomotion.speed,
                            vertical_speed: snapshot.hero.jump.vertical_speed,
                            flags: self.hero_locomotion.flags,
                            ..Default::default()
                        },
                        None,
                        attack.then_some("attack"),
                        attack_id,
                        snapshot.hero.hp <= 0.,
                        &mut self.animation_rng,
                    ) {
                        self.load_error = Some(format!("source form animation: {error}"));
                    }
                    freeze(scene, actor.root, !animate);
                }
            }
        }
        if let Some(pet) = snapshot.talents.pet {
            if let Some(model) = self.enemy_assets.get("water_elemental") {
                if self.talent_pet.is_none() {
                    if let Some(prefab) = assets.prefabs.get(model.prefab) {
                        let root = scene.instantiate(prefab.as_ref());
                        if let Err(error) =
                            menilla_world::runtime::wow_material_animation::install_with_lighting(
                                scene,
                                &assets,
                                root,
                                &model.decoded,
                                &self.material_clock,
                                menilla_assets::material_animation::ModelAnimationKind::Unit,
                                self.package
                                    .region_ready()
                                    .then(|| self.source_renderer.bindings()),
                            )
                        {
                            self.load_error = Some(error.to_string());
                        }
                        if let Err(error) =
                            menilla_assets::billboard::attach(scene, root, self.camera)
                        {
                            self.load_error = Some(error.to_string());
                        }
                        self.talent_pet = Some(Actor {
                            role: "water_elemental".into(),
                            root,
                            movement: SampledMovement::new(pet.position, snapshot.elapsed),
                            position: grounded(&self.package, pet.position, model.min_y, pet.scale),
                            facing: pet.facing,
                            clip: String::new(),
                            scale: pet.scale,
                            source_animation: None,
                        });
                    }
                }
                if let Some(actor) = &mut self.talent_pet {
                    let velocity = actor.movement.observe(pet.position, snapshot.elapsed);
                    let speed = velocity.length();
                    let cast = events
                        .iter()
                        .any(|e| matches!(e, Event::TalentPetCast { .. }));
                    actor.position = grounded(&self.package, pet.position, model.min_y, pet.scale);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_scale(pet.scale)
                        .set_rotation(Quat::from_rotation_y(pet.facing));
                    if let Err(error) = sync_unit_animation(
                        scene,
                        actor,
                        model,
                        self.camera,
                        f64::from(self.clock),
                        visual_dt,
                        MovementState {
                            speed,
                            flags: if speed > 0.001 { FORWARD } else { 0 },
                            ..Default::default()
                        },
                        None,
                        cast.then_some("attack"),
                        None,
                        false,
                        &mut self.animation_rng,
                    ) {
                        self.load_error = Some(format!("source pet animation: {error}"));
                    }
                    freeze(scene, actor.root, !animate);
                }
            }
        } else if let Some(actor) = self.talent_pet.take() {
            scene.remove_node(actor.root);
        }
        for corpse in self.corpses.values_mut() {
            corpse.age += visual_dt;
            let model = self
                .enemy_assets
                .get(&corpse.actor.role)
                .unwrap_or(&self.monster_asset);
            if let Err(error) = sync_unit_animation(
                scene,
                &mut corpse.actor,
                model,
                self.camera,
                f64::from(self.clock),
                visual_dt,
                MovementState::default(),
                None,
                None,
                None,
                true,
                &mut self.animation_rng,
            ) {
                self.load_error = Some(format!("source corpse animation: {error}"));
            }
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
            &mut self.source_renderer,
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
                if prop
                    .node
                    .is_some_and(|root| self.live_doodads.contains(root))
                {
                    continue;
                }
                let visible = prop.position.distance(eye)
                    <= menilla_world::runtime::scene_state::SOURCE_VIEW_DISTANCE + prop.radius;
                if visible != prop.visible {
                    if let Some(root) = prop.node {
                        if let Some(inputs) =
                            menilla_world::runtime::wow_material_animation::visibility_inputs(
                                scene, root,
                            )
                        {
                            let count = self
                                .package
                                .models
                                .get(&prop.asset_key)
                                .map_or(0, |m| m.meshes.len());
                            inputs.publish(scene, &(0..count).map(|i| (i, visible)).collect());
                        }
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
        // Register actual generational instances only once. Package models and
        // prefab materials stay immutable across worlds, previews and portraits.
        if let Some(hero) = &self.hero {
            if !self.source_renderer.contains_entity(hero.root) {
                self.source_renderer.register_entity(
                    scene,
                    hero.root,
                    &self.mage_asset.decoded,
                    true,
                );
            }
        }
        for actor in self
            .enemies
            .values()
            .chain(self.summons.values())
            .chain(self.talent_pet.iter())
            .chain(self.hero_form.iter())
            .chain(self.corpses.values().map(|c| &c.actor))
        {
            if !self.source_renderer.contains_entity(actor.root) {
                let model = self
                    .enemy_assets
                    .get(&actor.role)
                    .unwrap_or(&self.monster_asset);
                self.source_renderer
                    .register_entity(scene, actor.root, &model.decoded, true);
            }
        }
        let origin = array3(&self.package.manifest["region"]["center_wow"])
            .map(menilla_assets::wow_to_myth)
            .unwrap_or(Vec3::ZERO);
        let facing = Quat::from_rotation_y(self.hero_locomotion.body_yaw) * Vec3::NEG_Z;
        self.environment.begin_frame(
            dt,
            Vec3::new(
                snapshot.hero.position.x,
                snapshot.hero.ground_y + snapshot.hero.jump.height,
                snapshot.hero.position.z,
            ) + origin,
            facing,
            snapshot.hero.locomotion.speed,
        );
        let (minute, sky_density) = self.environment.light_inputs();
        self.source_scene.sync_environment(
            scene.camera(self.camera),
            scene.node(self.camera).map(|node| &node.transform),
            dt,
            self.inspection.is_some(),
            self.package.lighting_catalog.as_deref(),
            minute,
            sky_density,
        );
        let doodad_camera = Affine3A::from_mat4(
            Mat4::look_at_rh(self.camera_eye, self.camera_target, Vec3::Y).inverse(),
        );
        if let Err(error) = self
            .live_doodads
            .sync(scene, &self.source_scene, doodad_camera, dt)
        {
            self.load_error = Some(error.to_string());
        }
        for prop in &mut self.statics {
            if let Some(root) = prop.node.filter(|root| self.live_doodads.contains(*root)) {
                prop.visible = scene.node(root).is_some_and(|node| node.visible);
            }
        }
        self.source_renderer
            .sync(scene, &self.source_scene, visual_dt);
        self.source_scene.publish_terrain(scene);
        self.environment.sync(
            scene,
            &self.source_scene,
            self.package.lighting_catalog.as_deref(),
        );
        for tile in &self.terrain {
            if let Some(material) = tile
                .published
                .as_ref()
                .and_then(|p| assets.materials.get(p.material))
            {
                if let Some(surface) =
                    material.as_custom::<menilla_assets::source_terrain::SourceTerrainMaterial>()
                {
                    surface.set_enabled(u32::from(
                        self.source_renderer.is_published() && self.inspection.is_none(),
                    ));
                }
            }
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
                mesh.cast_shadows = leaf.original_cast_shadows;
            }
            menilla_world::runtime::wow_material_animation::set_batch_camera_fade(
                scene, leaf.root, leaf.batch, 1.,
            );
            leaf.faded = false;
        }
        for root in self.terrain.iter().filter_map(|t| t.node) {
            set_subtree_visible(scene, root, false);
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
        menilla_world::runtime::wow_material_animation::install_with_lighting(
            scene,
            &engine.assets,
            root,
            &model.decoded,
            &self.material_clock,
            menilla_assets::material_animation::ModelAnimationKind::Unit,
            self.package
                .region_ready()
                .then(|| self.source_renderer.bindings()),
        )?;
        if let Err(error) = menilla_assets::billboard::attach(scene, root, self.camera) {
            self.load_error = Some(error.to_string());
        }
        let p = self
            .hero
            .as_ref()
            .map(|a| CoreVec2::new(a.position.x, a.position.z))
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
        menilla_world::runtime::actor_pose::offworld::install_fixed(
            scene,
            root,
            &model.decoded,
            &actual,
            time.clamp(0., duration),
            f64::from(time),
        )?;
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
        let tree_sources: BTreeSet<_> = self
            .statics
            .iter()
            .filter(|prop| is_canopy_source(&prop.source))
            .map(|prop| prop.source.as_str())
            .collect();
        let mut source_environment = self.source_scene.diagnostics();
        source_environment["lighting_used_by_renderer"] =
            json!(self.source_renderer.is_published());
        source_environment["render_consumers"] = json!([
            "source_terrain",
            "source_sky",
            "source_weather",
            "source_liquids",
            "model_materials",
            "entity_room_lighting",
            "point_lights"
        ]);
        source_environment["renderer_remaining"] =
            json!("source audio consumption remains a separate node");
        json!({
            "terrain_loaded":self.package.region_ready() && if self.terrain.is_empty() {
                self.statics.first().is_some_and(|s|s.node.is_some())
            } else { self.terrain.iter().all(|t|t.node.is_some()) },
            "source_terrain":{"tiles":self.terrain.len(),"published_tiles":self.terrain.iter().filter(|t|t.published.is_some()).count(),"instantiated_tiles":self.terrain.iter().filter(|t|t.node.is_some()).count(),
                "chunks":self.terrain.iter().map(|t|t.source.chunks.len()).sum::<usize>(),
                "layer_bytes":self.terrain.iter().map(|t|t.source.layer_array.bytes.len()).sum::<usize>(),
                "alpha_bytes":self.terrain.iter().map(|t|t.source.alpha_array.bytes.len()).sum::<usize>(),
                "shadow_bytes":self.terrain.iter().map(|t|t.source.shadow_array.bytes.len()).sum::<usize>(),
                "source_light_enabled":self.source_renderer.is_published() && self.inspection.is_none(),
                "atlas":false,"cpu_atlas_bakes":0,"mip_bias":0.,"texture_domain":"authored gamma, source mips",
                "publication":"menilla-assets source_terrain"},
            "static_instances_loaded":self.statics.iter().filter(|s|s.node.is_some()).count(),
            "static_instances_requested":self.statics.len(),
            "encounter_markers":self.markers.stats(),
            "interaction_feedback":self.interaction_stats(),
            "equipped_appearance":{"key":self.mage_appearance_key,"pending":self.pending_mage_appearance.as_ref().map(|p|&p.key),"error":self.mage_appearance_error,"body_anchor_y":self.mage_asset.min_y,"policy":"keep old actor until new prefab/clip/pose validation passes"},
            "static_instances_within_view_distance":self.statics.iter().filter(|prop|prop.visible).count(),
            "outdoor_visibility":{"render_half_size":self.package.manifest["region"]["render_half_size"],"playable_half_size":self.package.config.arena_half_size,"farclip":menilla_world::runtime::scene_state::SOURCE_VIEW_DISTANCE,"fog":"same-frame source lighting; no additional fullscreen haze","active":self.inspection.is_none()},
            "foliage_cutaway":{"mode":"camera-to-hero occlusion only","enabled":self.inspection.is_none(),"leaf_meshes":self.cutaway_leaves.len(),"faded_leaf_meshes":self.cutaway_leaves.iter().filter(|leaf|leaf.faded).count(),"occluded_opacity":CANOPY_OPACITY,"unoccluded_opacity":1.0,"source_models":tree_sources,"opaque_trunks_preserved":true},
            "camera":{"projection":"perspective","focus_height":CAMERA_FOCUS_HEIGHT,"inspection_override":self.inspection.is_some(),"fov_y_degrees":self.camera_fov_y,"rig":self.camera_rig.stats(),"target":self.camera_target.to_array(),"eye":self.camera_eye.to_array(),"collision_limited":self.camera_collision_limited,"source_collision_triangles":self.camera_solids.len()},
            "hero_loaded":self.hero.is_some(),"talent_pet":self.talent_pet.as_ref().map(|actor|json!({"role":actor.role,"scale":actor.scale,"clip":actor.clip,"position":actor.position.to_array()})),"live_monsters":self.enemies.len(),"visible_corpses":self.corpses.len(),"corpses_created":self.corpses_created,"gems":self.gems.len(),"animation_transitions":self.transitions,
            "encounter_models":self.enemy_assets.iter().map(|(role,model)| json!({"role":role,"display_id":self.package.manifest["models"][role]["display_id"],"scale":model.scale,"source_missing":self.package.manifest["models"][role]["source_missing"],"presentation_fallback":self.package.manifest["models"][role]["presentation_fallback"]})).collect::<Vec<_>>(),
            "live_actor_models":self.enemies.iter().map(|(id,actor)| json!({"entity_id":id,"role":actor.role,"scale":actor.scale,"clip":actor.clip,"movement_speed":actor.movement.speed(),"source_animation_id":actor.source_animation.as_ref().and_then(|(_,driver)|driver.active_anim())})).collect::<Vec<_>>(),
            "boss_animation_policy":{"windup":"core boss_combat.casting_remaining and BossAction::Cast","release":"core EnemyHazardTriggered.owner and EnemyAttack.id","charge":"actual core displacement during action uses source Run","missing_cast_clip":"explicit Attack pose fallback","smite_phase_weapon_meshes":false,"qualification":"presentation only; current NPC packages do not contain changing held-weapon attachments"},
            "hero_animation_policy":{"moving":"source directional flags: backwards13, Walk/Run/Sprint; signed source moveSpeed rate","measured_speed":self.hero_locomotion.speed,"stationary":"full-body source cast only on accepted new stationary Cast","upper_body_overlay":true},
            "actor_pose":self.hero_pose.as_ref().map(|pose|pose.stats()),
            "locomotion":{"enabled":true,"aim_yaw":self.hero_locomotion.aim,"body_yaw":self.hero_locomotion.body_yaw,"yaw_gap":self.hero_locomotion.yaw_gap,"animation_flags":self.hero_locomotion.flags,"achieved_speed":self.hero_locomotion.speed,"airborne_direction_flags":self.hero_locomotion.airborne_dirs,"base_clip":self.hero.as_ref().map(|hero|hero.clip.as_str()),"source_bindings":&self.package.manifest["models"]["mage"]["animation_bindings"]},
            "jump":{"enabled":true,"airborne":self.hero_jump.last.airborne,"falling_far":self.hero_jump.last.falling_far,"launch_speed":self.hero_jump.last.launch_speed,"launch_y":self.hero_jump.last.launch_y,"height":self.hero_jump.last.height,"vertical_speed":self.hero_jump.last.vertical_speed,"elapsed":self.hero_jump.last.elapsed,"sequence":self.hero_jump.sequence,"takeoffs":self.hero_jump.takeoffs,"landings":self.hero_jump.landings,"driver":"menilla source creature actions","authority":"survivors_core ground_y + jump.height"},
            "source_render":self.source_renderer.diagnostics(),"source_doodads":self.live_doodads.stats(),"source_environment":source_environment,
            "source_atmosphere":self.environment.diagnostics(),
            "last_sampled_animation_readback":self.pose_readback,"ground_position_samples":self.position_samples,"max_ground_position_error":self.max_ground_error,
            "models":{"mage":{"display_id":self.package.manifest["models"]["mage"]["display_id"],"scale":self.mage_asset.scale},"monster":{"display_id":self.package.manifest["models"]["monster"]["display_id"],"base_scale":self.monster_asset.scale,"radius_scale":"core radius / 0.45 clamped 0.75..2.2"}},"inspection":self.inspection_role,"load_error":self.load_error
        })
    }

    pub fn after_animation(&mut self, engine: &Engine) {
        if let Some(scene) = engine.scene_manager.active_scene() {
            self.source_renderer
                .refresh_after_animation(scene, &self.source_scene);
        }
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
    ) -> menilla_world::runtime::actor_pose::MissileReleaseFrame {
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
        _engine: &Engine,
    ) -> Vec<menilla_world::runtime::actor_pose::CastAnimationEvent> {
        let human = self
            .hero_pose
            .as_ref()
            .map(|pose| pose.drain_cast_events())
            .unwrap_or_default();
        if let Some((pose, _)) = self
            .hero_form
            .as_ref()
            .and_then(|actor| actor.source_animation.as_ref())
        {
            return pose.drain_cast_events();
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

    pub(crate) fn source_scene(&self) -> &menilla_world::runtime::scene_state::SourceSceneState {
        &self.source_scene
    }

    pub(crate) fn effect_frame(&self) -> Option<menilla_world::effects::SourceEffectFrame> {
        self.source_renderer.effect_frame()
    }

    pub(crate) fn native_emitter_frames(
        &self,
        engine: &Engine,
    ) -> Vec<menilla_world::effects::NativeEmitterFrame> {
        engine
            .scene_manager
            .active_scene()
            .map_or_else(Vec::new, |scene| {
                self.source_renderer.native_emitter_frames(scene)
            })
    }

    pub(crate) fn take_native_effect_deltas(&mut self) -> (f32, f32) {
        // Repeated zero-delta render/readback frames must not consume a prior update twice.
        std::mem::take(&mut self.native_effect_deltas)
    }

    pub(crate) fn queue_native_effect_assets(
        &mut self,
        assets: Arc<menilla_world::effects::native::NativeEffectAssets>,
    ) {
        if self
            .native_effect_assets_seen
            .iter()
            .any(|seen| Arc::ptr_eq(seen, &assets))
        {
            return;
        }
        self.native_effect_assets_seen.push(assets.clone());
        self.native_effect_assets.push(assets);
    }

    pub(crate) fn take_native_effect_assets(
        &mut self,
    ) -> Vec<Arc<menilla_world::effects::native::NativeEffectAssets>> {
        std::mem::take(&mut self.native_effect_assets)
    }

    /// Native FX collision asks in local render space, like actor grounding.
    pub(crate) fn source_effect_ground(&self, p: Vec3) -> Option<f32> {
        self.package.ground.sample(CoreVec2::new(p.x, p.z))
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
    pub fn telegraph_textures() -> Vec<menilla_assets::effects::FxTexture> {
        markers::WorldMarkers::textures()
    }
    /// No simulation or projection work occurs during render submission.
    pub fn telegraph_frame(&self, texture_base: usize) -> menilla_assets::effects::FxFrame {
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
        let Some(batch) = menilla_world::runtime::source_batch_index(scene, node) else {
            continue;
        };
        leaves.push(CutawayLeaf {
            root,
            batch,
            node,
            original_cast_shadows,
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
                mesh.cast_shadows = !faded && leaf.original_cast_shadows;
            }
            menilla_world::runtime::wow_material_animation::set_batch_camera_fade(
                scene,
                leaf.root,
                leaf.batch,
                if faded { CANOPY_OPACITY } else { 1. },
            );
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
    Ok(ModelAsset {
        prefab,
        decoded,
        scale,
        min_y,
        clips,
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

/// Shared animation consumes source facts and reads only real action clocks.
fn sync_unit_animation(
    scene: &mut Scene,
    actor: &mut Actor,
    model: &ModelAsset,
    camera: NodeHandle,
    now: f64,
    dt: f32,
    movement: MovementState,
    hold: Option<&str>,
    request: Option<&str>,
    attack: Option<u64>,
    dead: bool,
    rng: &mut AnimRng,
) -> anyhow::Result<()> {
    if model.decoded.bones.is_empty() {
        return Ok(());
    }
    if actor.source_animation.is_none() {
        let source = super::wow_actor_pose::source_from_model(
            &model.decoded,
            survivors_core::ClassId::Mage,
        )?;
        actor.source_animation = Some(install_actor_animation(
            scene,
            actor.root,
            camera,
            &model.decoded,
            &source,
        )?);
    }
    let animation_id = |semantic: &str| -> Option<u16> {
        let canonical = model
            .clips
            .get(semantic)
            .map(String::as_str)
            .unwrap_or(semantic);
        model.decoded.metadata["validation"]["animations"]
            .as_array()?
            .iter()
            .find(|row| row["name"].as_str() == Some(canonical))?["animation_id"]
            .as_u64()
            .and_then(|id| id.try_into().ok())
    };
    let (pose, driver) = actor
        .source_animation
        .as_mut()
        .expect("installed source animation");
    let request = request.and_then(animation_id);
    let update = driver.sync(
        scene,
        CreatureFrame {
            entity: 0,
            movement,
            model_scale: actor.scale,
            walk_speed: 2.5,
            dead,
            engaged: hold.is_some() || request.is_some(),
            wielded: Wielded::default(),
            cast_hold: hold.and_then(animation_id),
            melee_tick: None,
            melee_request: false,
            cast_request: request,
            dt,
        },
        rng,
    )?;
    pose.source_frame(&update, dt, now, !dead, request.is_some(), attack);
    if let Some(clip) = update.base_clip {
        actor.clip = clip;
    }
    Ok(())
}

fn install_actor_animation(
    scene: &mut Scene,
    root: NodeHandle,
    camera: NodeHandle,
    model: &myth_wow_assets::DecodedModel,
    source: &Arc<ActorPoseSource>,
) -> anyhow::Result<(ActorPoseHandle, SourceCreatureAnimation)> {
    // Retire generic palette writers before the sole source-local pose writer.
    menilla_assets::billboard::claim_source_pose_palette(scene, root)?;
    let driver = SourceCreatureAnimation::attach(scene, root, model)?;
    let pose = source.install_with_camera(
        scene,
        root,
        Some(menilla_world::runtime::actor_pose::CameraFrame::Node(
            camera,
        )),
    )?;
    pose.enable_source_driver(model)?;
    Ok((pose, driver))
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
}
