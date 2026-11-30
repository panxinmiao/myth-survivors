//! Myth view of the authoritative survivors snapshot using local WoW imports.
//! Scene handles, animation choices and corpse lifetimes are presentation only.
mod audio_host;
mod blob_shadows;
mod body;
mod camera;
mod combat_text_binding;
mod contact;
mod environment;
mod interaction;
mod lighting;
mod live_doodads;
mod markers;
mod model_events;
mod movement;
mod npc_spells;
mod surface_feedback;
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

use crate::{assets::wow_assets::WowPackage, presentation::wow_actor_pose::PreparedAppearanceRig};

use menilla_assets::source_creature_animation::{
    move_flags::FORWARD, AnimRng, MovementState, Wielded,
};
use menilla_world::runtime::actor_pose::{ActorPoseHandle, ActorPoseSource};
use menilla_world::runtime::camera::{CameraInput, CameraRig};
use menilla_world::runtime::source_body_facing::{AirborneFrame, BodyFacing, BodyFacingFrame};
use menilla_world::runtime::source_creature_animation::{CreatureFrame, SourceCreatureAnimation};

const CORPSE_SECONDS: f32 = 5.0;
const MAX_CORPSES: usize = 48;

fn enemy_role(boss: Option<BossId>, archetype_id: u32) -> String {
    boss.map_or_else(|| format!("enemy_{archetype_id}"), |id| id.key().to_owned())
}

// Netted Game controls become the source word; body heading and airborne pose
// state are owned by Menilla rather than a second Game presentation driver.
fn locomotion_flags(input: LocomotionSnapshot) -> u32 {
    menilla_world::runtime::source_body_facing::command_flags(
        input.forward,
        input.strafe,
        input.turn,
        input.walking,
    )
}

fn body_facing_frame(input: LocomotionSnapshot, jump: JumpSnapshot) -> BodyFacingFrame {
    BodyFacingFrame {
        facing: input.facing,
        move_flags: locomotion_flags(input),
        speed: input.speed,
        steering: input.turning,
        turn_rate: survivors_core::TURN_RATE,
        airborne: jump.airborne.then_some(AirborneFrame {
            sequence: jump.sequence,
            horizontal_velocity: [jump.horizontal_velocity.x, jump.horizontal_velocity.z],
            falling_far: jump.falling_far,
        }),
    }
}

struct ModelAsset {
    prefab: PrefabHandle,
    decoded: Arc<menilla_assets::DecodedModel>,
    scale: f32,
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
    body: menilla_world::runtime::source_body_state::SourceBodyState,
    equipment: Option<menilla_world::runtime::source_equipment::EquipmentHandle>,
    equipment_bound: bool,
}

struct Corpse {
    actor: Actor,
    age: f32,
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
    camera_shake_offset: Vec3,
    camera_shake_suspended: bool,
    camera_fov_y: f32,
    camera_rig: CameraRig,
    camera_collision: menilla_world::runtime::camera::collision::CollisionWorld,
    camera_collision_limited: bool,
    pick_state: menilla_world::runtime::source_picking::PickState,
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
    hero: Option<Actor>,
    talent_pet: Option<Actor>,
    summons: BTreeMap<u64, Actor>,
    hero_form: Option<Actor>,
    motion_source: Arc<ActorPoseSource>,
    hero_pose: Option<ActorPoseHandle>,
    hero_animation: Option<SourceCreatureAnimation>,
    animation_rng: AnimRng,
    spell_visual_definitions:
        BTreeMap<u32, Arc<menilla_assets::spell_visual::SpellVisualDefinition>>,
    spell_visual_definitions_ready: bool,
    npc_spells: npc_spells::NpcSpells,
    hero_jump: JumpPresentation,
    hero_locomotion: BodyFacing,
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
    blob_shadows: menilla_world::runtime::source_blob_shadow::SourceBlobShadows,
    surface_feedback: menilla_world::runtime::source_surface_feedback::SurfaceFeedback,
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
    pub(crate) fn needs_spell_visual_definitions(&self) -> bool {
        !self.spell_visual_definitions_ready || self.spell_visual_definitions.is_empty()
    }
    pub(crate) fn set_spell_visual_definitions(
        &mut self,
        facts: BTreeMap<u32, Arc<menilla_assets::spell_visual::SpellVisualDefinition>>,
    ) {
        self.spell_visual_definitions_ready = true;
        self.spell_visual_definitions = facts;
    }

    /// Accepted contact receipts are presented at the real source marker. Core
    /// damage is already settled; source sync consumes the last victim wound.
    pub(crate) fn queue_source_impacts(
        &mut self,
        impacts: &[menilla_world::sound::combat::VictimImpact],
    ) {
        use menilla_assets::source_creature_animation::{WoundEdge, WoundRequest};
        use menilla_world::sound::combat::ImpactKind;
        for impact in impacts {
            // Ordinary spell/periodic damage is not source play_impact(flinch).
            if impact.kind != ImpactKind::Melee {
                continue;
            }
            let driver = if impact.victim == 0 {
                self.hero_form
                    .as_mut()
                    .and_then(|actor| actor.source_animation.as_mut().map(|(_, driver)| driver))
                    .or(self.hero_animation.as_mut())
            } else {
                self.enemies
                    .get_mut(&impact.victim)
                    .and_then(|actor| actor.source_animation.as_mut().map(|(_, driver)| driver))
            };
            if let Some(driver) = driver {
                driver.queue_wound(WoundRequest {
                    edge: WoundEdge::Melee(
                        0x2 | if impact.critical == Some(true) {
                            0x80
                        } else {
                            0
                        },
                    ),
                    no_wound_anim: false,
                    proc11_rate_node: false,
                });
            }
        }
    }

    fn source_kit_actor(&self, owner: Option<u64>) -> Option<&Actor> {
        match owner {
            None => self.hero_form.as_ref().or(self.hero.as_ref()),
            Some(super::wow_actor_pose::TALENT_PET_OWNER) => self.talent_pet.as_ref(),
            Some(id) => self
                .enemies
                .get(&id)
                .or_else(|| self.summons.get(&id))
                .or_else(|| self.corpses.get(&id).map(|corpse| &corpse.actor)),
        }
    }

    pub(crate) fn source_kit_owners(&self) -> Vec<Option<u64>> {
        self.source_kit_actor(None)
            .map(|_| None)
            .into_iter()
            .chain(
                self.talent_pet
                    .as_ref()
                    .map(|_| Some(super::wow_actor_pose::TALENT_PET_OWNER)),
            )
            .chain(
                self.enemies
                    .keys()
                    .chain(self.summons.keys())
                    .chain(self.corpses.keys())
                    .copied()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(Some),
            )
            .collect()
    }

    pub(crate) fn source_animation_start_serial(&self, owner: Option<u64>) -> Option<u64> {
        if owner.is_none() && self.hero_form.is_none() {
            return self
                .hero_animation
                .as_ref()
                .map(SourceCreatureAnimation::animation_start_serial);
        }
        let actor = self.source_kit_actor(owner)?;
        actor
            .source_animation
            .as_ref()
            .map(|(_, driver)| driver.animation_start_serial())
    }

    pub(crate) fn source_body_ambient(&self, owner: Option<u64>) -> Option<[f32; 3]> {
        let actor = self.source_kit_actor(owner)?;
        self.source_renderer.node_ambient(actor.root)
    }

    pub(crate) fn source_body_alpha(&self, owner: Option<u64>) -> Option<f32> {
        let actor = self.source_kit_actor(owner)?;
        Some(
            actor.body.alpha()
                * if owner.is_none() {
                    self.camera_rig.self_fade_alpha()
                } else {
                    1.
                },
        )
    }

    pub(crate) fn source_body_visible(&self, engine: &Engine, owner: Option<u64>) -> bool {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return false;
        };
        let actor = self.source_kit_actor(owner);
        actor.is_some_and(|actor| self.source_renderer.body_visible(scene, actor.root))
    }

    pub(crate) fn source_equipped_props(
        &self,
        engine: &Engine,
        owner: Option<u64>,
    ) -> Vec<menilla_world::runtime::source_equipment::EquippedProp> {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return vec![];
        };
        let actor = self.source_kit_actor(owner);
        actor
            .and_then(|actor| actor.equipment.as_ref())
            .map_or_else(Vec::new, |equipment| equipment.trail_points(scene))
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
        let body_solids = package.body_solids()?;
        let camera_collision = camera::prepare_collision(&package, &body_solids)?;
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
        // Source materials use Menilla's MCSH/probes and blob shadows. The
        // remaining compatibility meshes also disable shadow reception.
        sun.cast_shadows = false;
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
        let feet = Vec3::new(snapshot.hero.position.x, ground, snapshot.hero.position.z);
        let pose = camera_rig.update_subject(
            camera::subject(snapshot, feet, &mage_asset, 0.05, None),
            0.,
            &camera_collision,
        );
        let target = pose.target;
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
        let source_scene =
            menilla_world::runtime::scene_state::SourceSceneState::new_with_body_geometry(
                package.environment.clone(),
                &package.manifest["region"],
                &package.models,
                &body_solids,
            );
        let interaction = interaction::InteractionFeedback::load(
            &package.manifest,
            source_scene.decal_receivers(),
        )?;
        drop(_interaction_timing);
        let origin = array3(&package.manifest["region"]["center_wow"])
            .map(menilla_assets::wow_to_myth)
            .unwrap_or(Vec3::ZERO);
        let blob_shadows = menilla_world::runtime::source_blob_shadow::SourceBlobShadows::new(
            source_scene.decal_receivers(),
            origin,
        );
        let surface_feedback =
            menilla_world::runtime::source_surface_feedback::SurfaceFeedback::new(
                source_scene.liquid_surfaces().unwrap_or(&[]),
                source_scene.decal_receivers(),
                origin,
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
            camera_shake_offset: Vec3::ZERO,
            camera_shake_suspended: false,
            camera_fov_y: pose.fov_y_degrees,
            camera_rig,
            camera_collision,
            camera_collision_limited: false,
            pick_state: Default::default(),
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
            hero: None,
            talent_pet: None,
            summons: BTreeMap::new(),
            hero_form: None,
            motion_source,
            class_id: snapshot.class_id,
            hero_pose: None,
            hero_animation: None,
            animation_rng: AnimRng::default(),
            spell_visual_definitions: BTreeMap::new(),
            spell_visual_definitions_ready: false,
            npc_spells: Default::default(),
            hero_jump: JumpPresentation::default(),
            hero_locomotion: BodyFacing::default(),
            enemies: BTreeMap::new(),
            corpses: BTreeMap::new(),
            gems: BTreeMap::new(),
            gem_geometry,
            gem_material,
            run_id: snapshot.run_id,
            clock: 0.,
            material_clock,
            source_scene,
            blob_shadows,
            surface_feedback,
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

    pub(crate) fn source_audio_minute(&self) -> u32 {
        self.environment.light_inputs().0 as u32
    }

    /// Queue a source-dressed actor. The current hero stays visible until its
    /// replacement prefab, clips and source pose are all ready and validated.
    pub fn queue_appearance_with_rig(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
        rig: &Arc<PreparedAppearanceRig>,
    ) -> Result<(), Box<dyn Error>> {
        rig.validate(appearance)?;
        self.queue_appearance_inner(engine, appearance, Some(rig.clone()))
    }

    fn queue_appearance_inner(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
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

    pub fn camera_follow(&mut self, input: menilla_world::runtime::camera::CameraFollowInput) {
        self.camera_rig.set_follow_input(input);
    }

    pub fn camera_facing_yaw(&self) -> f32 {
        self.camera_rig.facing_yaw()
    }
    pub(crate) fn camera_movement_pitch(&self) -> f32 {
        self.camera_rig.movement_pitch()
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
        self.camera_shake_offset = Vec3::ZERO;
        self.camera_shake_suspended = !animate;
        let visual_dt = if animate { dt } else { 0. };
        self.native_effect_deltas = (visual_dt, dt);
        self.live_doodads.advance(dt);
        self.clock += visual_dt;
        self.material_clock.advance(visual_dt);
        let body_slots = body::BodySlots::from_snapshot(snapshot, &self.spell_visual_definitions);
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
            if prop.node.is_some() {
                continue;
            }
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
            self.npc_spells.clear();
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
            self.hero_locomotion = BodyFacing::default();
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
                    let position = hero_position(&snapshot.hero);
                    scene
                        .edit_node(root)
                        .set_position_vec(position)
                        .set_scale(pending.model.scale)
                        .set_rotation(Quat::from_rotation_y(
                            self.hero_locomotion.output().body_yaw,
                        ));
                    let body = if let Some(mut old) = self.hero.take() {
                        old.body.unbind_model(scene, old.root);
                        scene.remove_node(old.root);
                        old.body
                    } else {
                        Default::default()
                    };
                    self.hero = Some(Actor {
                        role: "mage".into(),
                        root,
                        movement: SampledMovement::new(snapshot.hero.position, snapshot.elapsed),
                        position,
                        facing: self.hero_locomotion.output().body_yaw,
                        clip: String::new(),
                        scale: pending.model.scale,
                        source_animation: None,
                        body,
                        equipment: None,
                        equipment_bound: false,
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
                let position = grounded(&self.package, snapshot.hero.position);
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
                    body: Default::default(),
                    equipment: None,
                    equipment_bound: false,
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
                None
            }
        });
        let requested_kit_intent = cast_request.and_then(|(_, melee, skill)| {
            if melee.is_some() || skill == survivors_core::SkillId::AutoShot {
                return None;
            }
            self.spell_visual_definitions
                .get(&skill.definition().spell_id)
                .and_then(|definition| {
                    definition.kit(menilla_assets::spell_visual::SpellVisualStage::Cast)
                })
                .and_then(|kit| kit.animation_intent())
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
                            let p = grounded(&self.package, position);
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
                            body: Default::default(),
                        equipment: None,
                        equipment_bound: false,
                            })
                        });
                    if let Some(mut actor) = actor {
                        actor.body.set_slots(&[]);
                        actor.position = grounded(&self.package, position);
                        scene.edit_node(actor.root).set_position_vec(actor.position);
                        if let Err(error) = sync_unit_animation(
                            scene,
                            &mut actor,
                            model,
                            self.camera,
                            f64::from(self.clock),
                            visual_dt,
                            None,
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
            let mut movement = body_facing_frame(snapshot.hero.locomotion, snapshot.hero.jump);
            if let Some(up) = snapshot.hero.swim.pitch_keys {
                movement.move_flags |= if up { 0x40 } else { 0x80 };
            }
            if snapshot.hero.swim.swimming {
                movement.move_flags |= menilla_assets::source_creature_animation::move_flags::SWIMMING;
                movement.speed = snapshot.hero.swim.stroke_speed;
                movement.airborne = None;
            }
            self.hero_locomotion.update(
                movement,
                visual_dt,
            );
            // Core remains the sole movement authority. Source animation consumes
            // its current flags and vertical velocity before Myth advances clocks.
            self.hero_jump.observe(snapshot.hero.jump);
            hero.facing = self.hero_locomotion.output().body_yaw;
            if let (Some(driver), Some(pose)) = (&mut self.hero_animation, &self.hero_pose) {
                bind_equipment(scene, hero);
                hero.body.set_slots(body_slots.get(None));
                if self.hero_form.is_none()
                    && crate::presentation::class_presentation::form_display(
                        snapshot.hero.form_spell_id,
                    )
                    .is_none()
                {
                    hero.body.set_model(&self.mage_asset.decoded);
                    hero.body.sync(scene, hero.root, driver, self.clock);
                }
                let requested = requested_animation;
                let melee_tick = cast_request.and_then(|request| request.1);
                if let Some(intent) = requested_kit_intent {
                    driver.queue_kit_intent(intent);
                }
                let frame = CreatureFrame {
                    entity: 0,
                    movement: MovementState {
                        speed: self.hero_locomotion.output().speed,
                        vertical_speed: snapshot.hero.jump.vertical_speed,
                        flags: self.hero_locomotion.output().flags,
                        ..Default::default()
                    },
                    model_scale: hero.scale,
                    walk_speed: snapshot.hero.speed * (2.5 / 7.),
                    dead: snapshot.hero.hp <= 0.,
                    looting: false,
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
                            requested.is_some()
                                || requested_kit_intent.is_some()
                                || melee_tick.is_some(),
                            melee_tick,
                        );
                        if let Some(clip) = update.base_clip {
                            hero.clip = clip;
                        }
                    }
                    Err(error) => self.load_error = Some(format!("source hero animation: {error}")),
                }
                pose.set_body_twist(self.hero_locomotion.output().yaw_gap);
            }
            let position = hero_position(&snapshot.hero);
            hero.position = position;
            scene
                .edit_node(hero.root)
                .set_position_vec(position)
                .set_rotation(menilla_assets::source_creature_animation::select::swim_body_rotation(
                    hero.facing, self.hero_locomotion.output().flags, snapshot.hero.swim.pitch,
                ));
            freeze(scene, hero.root, !animate);
            self.position_samples += 1;
            self.max_ground_error = self.max_ground_error.max(
                (hero.position.y - (snapshot.hero.ground_y + snapshot.hero.jump.height)).abs(),
            );
        }
        let live: BTreeSet<_> = snapshot.enemies.iter().map(|e| e.id).collect();
        self.npc_spells.retain(&live);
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
                    let position = grounded(&self.package, enemy.position);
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
                            body: Default::default(),
                            equipment: None,
                            equipment_bound: false,
                        },
                    );
                }
            }
            if let Some(actor) = self.enemies.get_mut(&enemy.id) {
                actor.body.set_slots(body_slots.get(Some(enemy.id)));
                bind_equipment(scene, actor);
                let wielded = actor
                    .equipment
                    .as_ref()
                    .zip(snapshot.boss_combat.iter().find(|boss| boss.id == enemy.id))
                    .map(|(equipment, boss)| {
                        equipment.set_virtual_items(
                            scene,
                            [
                                menilla_assets::appearance::virtual_items::VirtualItem::display(
                                    boss.main_hand_display,
                                ),
                                menilla_assets::appearance::virtual_items::VirtualItem::display(
                                    boss.off_hand_display,
                                ),
                            ],
                        )
                    })
                    .unwrap_or_default();
                let velocity = actor.movement.observe(enemy.position, snapshot.elapsed);
                let actual_movement = velocity.length_squared() > 1e-7;
                let moving = actual_movement;
                let close = enemy.position.distance(snapshot.hero.position) <= enemy.attack_range;
                let spell_frame = self.npc_spells.frame(
                    enemy,
                    actor.root,
                    snapshot,
                    events,
                    &self.spell_visual_definitions,
                );
                let casting = spell_frame.casting;
                let attacked = spell_frame.melee;
                if moving {
                    actor.facing = facing(velocity, actor.facing);
                } else if close || casting || attacked {
                    actor.facing = facing(snapshot.hero.position - enemy.position, actor.facing);
                }
                actor.position = grounded(&self.package, enemy.position);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_rotation(Quat::from_rotation_y(actor.facing));
                // Proximity does not stop a moving source track. A moving attack
                // belongs on the source upper lane while the gait keeps its rate.
                // Core has already resolved movement locks. An evading guard
                // can move despite retained control; its actual displacement
                // must keep the gait active rather than slide in an idle pose.
                let source_moving = moving;
                let speed = if source_moving { velocity.length() } else { 0. };
                let model_scale = actor.scale;
                if let Err(error) = sync_unit_source_frame(
                    scene,
                    actor,
                    model,
                    self.camera,
                    f64::from(self.clock),
                    CreatureFrame {
                        entity: enemy.id,
                        movement: MovementState {
                            speed,
                            flags: if source_moving { FORWARD } else { 0 },
                            ..Default::default()
                        },
                        model_scale,
                        walk_speed: 2.5,
                        dead: false,
                        looting: false,
                        engaged: spell_frame.casting
                            || spell_frame.melee
                            || !spell_frame.intents.is_empty(),
                        wielded,
                        cast_hold: spell_frame.hold,
                        melee_tick: None,
                        melee_request: spell_frame.melee,
                        cast_request: None,
                        dt: visual_dt,
                    },
                    None,
                    &spell_frame.intents,
                    &mut self.animation_rng,
                ) {
                    self.load_error = Some(format!("source creature animation: {error}"));
                }
                freeze(scene, actor.root, !animate);
                self.position_samples += 1;
                self.max_ground_error = self.max_ground_error.max(
                    (actor.position.y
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
                            position: grounded(&self.package, summon.position),
                            facing: summon.facing,
                            clip: String::new(),
                            scale: summon.scale,
                            source_animation: None,
                            body: Default::default(),
                            equipment: None,
                            equipment_bound: false,
                        },
                    );
                }
            }
            if let Some(actor) = self.summons.get_mut(&summon.id) {
                let attacks: Vec<_> = events
                    .iter()
                    .filter_map(|event| match *event {
                        Event::SummonAttack {
                            summon: id,
                            spell_id,
                            ..
                        } if id == summon.id => Some(spell_id),
                        _ => None,
                    })
                    .collect();
                let melee = attacks.contains(&0);
                let intents: Vec<_> = attacks
                    .iter()
                    .filter(|&&spell| spell != 0)
                    .filter_map(|spell| {
                        self.spell_visual_definitions
                            .get(spell)
                            .and_then(|definition| {
                                definition.kit(menilla_assets::spell_visual::SpellVisualStage::Cast)
                            })
                            .and_then(|kit| kit.animation_intent())
                    })
                    .collect();
                actor.position = grounded(&self.package, summon.position);
                scene
                    .edit_node(actor.root)
                    .set_position_vec(actor.position)
                    .set_scale(summon.scale)
                    .set_rotation(Quat::from_rotation_y(summon.facing));
                let velocity = actor.movement.observe(summon.position, snapshot.elapsed);
                let speed = velocity.length();
                let frame = CreatureFrame {
                    entity: summon.id,
                    movement: MovementState {
                        speed,
                        flags: if speed > 0.001 { FORWARD } else { 0 },
                        ..Default::default()
                    },
                    model_scale: summon.scale,
                    walk_speed: 2.5,
                    dead: false,
                    looting: false,
                    engaged: !attacks.is_empty(),
                    wielded: Wielded::default(),
                    cast_hold: None,
                    melee_tick: None,
                    melee_request: melee,
                    cast_request: None,
                    dt: visual_dt,
                };
                if let Err(error) = sync_unit_source_frame(
                    scene,
                    actor,
                    model,
                    self.camera,
                    f64::from(self.clock),
                    frame,
                    None,
                    &intents,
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
            if let Some(mut actor) = self.hero_form.take() {
                actor.body.unbind_model(scene, actor.root);
                if let Some(hero) = &mut self.hero {
                    hero.body = actor.body;
                    hero.body.set_slots(body_slots.get(None));
                    if form.is_none() {
                        hero.body.set_model(&self.mage_asset.decoded);
                        if let Some(driver) = &mut self.hero_animation {
                            hero.body.sync(scene, hero.root, driver, self.clock);
                        }
                    }
                }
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
                        let body = if let Some(hero) = &mut self.hero {
                            hero.body.unbind_model(scene, hero.root);
                            if let Some(pose) = &self.hero_pose {
                                pose.set_conform_carrier(None);
                            }
                            std::mem::take(&mut hero.body)
                        } else {
                            Default::default()
                        };
                        self.hero_form = Some(Actor {
                            role,
                            root,
                            movement: SampledMovement::new(
                                snapshot.hero.position,
                                snapshot.elapsed,
                            ),
                            position: Vec3::ZERO,
                            facing: self.hero_locomotion.output().body_yaw,
                            clip: String::new(),
                            scale: 1.,
                            source_animation: None,
                            body,
                            equipment: None,
                            equipment_bound: false,
                        });
                    }
                }
                if let Some(actor) = &mut self.hero_form {
                    actor.body.set_slots(body_slots.get(None));
                    let attack = events
                        .iter()
                        .any(|event| matches!(event, Event::MeleeAttackStarted { .. }));
                    let attack_id = events.iter().rev().find_map(|event| match event {
                        Event::MeleeAttackStarted { attack_id, .. } => Some(*attack_id),
                        _ => None,
                    });
                    actor.position = hero_position(&snapshot.hero);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_rotation(menilla_assets::source_creature_animation::select::swim_body_rotation(
                            self.hero_locomotion.output().body_yaw,
                            self.hero_locomotion.output().flags,
                            snapshot.hero.swim.pitch,
                        ))
                        .set_scale(actor.scale);
                    if let Err(error) = sync_unit_animation(
                        scene,
                        actor,
                        model,
                        self.camera,
                        f64::from(self.clock),
                        visual_dt,
                        Some(snapshot.hero.speed * (2.5 / 7.)),
                        MovementState {
                            speed: self.hero_locomotion.output().speed,
                            vertical_speed: snapshot.hero.jump.vertical_speed,
                            flags: self.hero_locomotion.output().flags,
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
                            position: grounded(&self.package, pet.position),
                            facing: pet.facing,
                            clip: String::new(),
                            scale: pet.scale,
                            source_animation: None,
                            body: Default::default(),
                            equipment: None,
                            equipment_bound: false,
                        });
                    }
                }
                if let Some(actor) = &mut self.talent_pet {
                    let velocity = actor.movement.observe(pet.position, snapshot.elapsed);
                    let speed = velocity.length();
                    let intents = events
                        .iter()
                        .filter_map(|event| match event {
                            Event::TalentPetCast { skill, .. } => self
                                .spell_visual_definitions
                                .get(&skill.definition().spell_id)
                                .and_then(|definition| {
                                    definition
                                        .kit(menilla_assets::spell_visual::SpellVisualStage::Cast)
                                })
                                .and_then(|kit| kit.animation_intent()),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    actor.position = grounded(&self.package, pet.position);
                    scene
                        .edit_node(actor.root)
                        .set_position_vec(actor.position)
                        .set_scale(pet.scale)
                        .set_rotation(Quat::from_rotation_y(pet.facing));
                    if let Err(error) = sync_unit_source_frame(
                        scene,
                        actor,
                        model,
                        self.camera,
                        f64::from(self.clock),
                        CreatureFrame {
                            entity: super::wow_actor_pose::TALENT_PET_OWNER,
                            movement: MovementState {
                                speed,
                                flags: if speed > 0.001 { FORWARD } else { 0 },
                                ..Default::default()
                            },
                            model_scale: pet.scale,
                            walk_speed: 2.5,
                            dead: false,
                            looting: false,
                            engaged: !intents.is_empty(),
                            wielded: Wielded::default(),
                            cast_hold: None,
                            melee_tick: None,
                            melee_request: false,
                            cast_request: None,
                            dt: visual_dt,
                        },
                        None,
                        &intents,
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
                None,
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
            self.source_renderer
                .set_body_alpha(hero.root, hero.body.alpha());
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
            self.source_renderer
                .set_body_alpha(actor.root, actor.body.alpha());
        }
        if self.inspection.is_none() {
            let pose = self.update_camera(scene, snapshot, dt);
            let eye = pose.eye;
            self.camera_collision_limited = pose.clipped;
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
                let visible =
                    prop.position.distance(eye) <= self.source_scene.view_distance() + prop.radius;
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
        }
        let origin = array3(&self.package.manifest["region"]["center_wow"])
            .map(menilla_assets::wow_to_myth)
            .unwrap_or(Vec3::ZERO);
        let facing = Quat::from_rotation_y(self.hero_locomotion.output().body_yaw) * Vec3::NEG_Z;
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
        self.sync_source_conform(scene, visual_dt);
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
        let source_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::WorldSourceSync,
        );
        let lighting_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::SourceLightingSync,
        );
        self.source_renderer
            .sync(scene, &self.source_scene, visual_dt);
        drop(lighting_timing);
        let body_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::SourceBodyVisibility,
        );
        // The camera's existing self fade composes with the body's RenderAlpha
        // for the actual player model and its held/native particle owners.
        for actor in self.hero.iter().chain(self.hero_form.iter()) {
            self.source_renderer.set_body_alpha(
                actor.root,
                actor.body.alpha() * self.camera_rig.self_fade_alpha(),
            );
        }
        if self.inspection.is_none() {
            self.source_renderer
                .sync_body_visibility(scene, &self.source_scene);
        }
        drop(body_timing);
        let terrain_timing = crate::app::runtime_metrics::section(
            crate::app::runtime_metrics::Section::SourceTerrainPublish,
        );
        self.source_scene.publish_terrain(scene);
        drop(terrain_timing);
        drop(source_timing);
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
        let position = grounded(&self.package, p);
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
        self.camera_shake_offset = Vec3::ZERO;
        self.camera_target = target;
        self.camera_fov_y = 38.;
        self.camera_collision_limited = false;
        self.inspection = Some(root);
        self.inspection_role = Some(format!("{role}:{clip}:{time:.3}"));
        Ok(())
    }

    pub fn stats(&self) -> Value {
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
            "equipped_appearance":{"key":self.mage_appearance_key,"pending":self.pending_mage_appearance.as_ref().map(|p|&p.key),"error":self.mage_appearance_error,"body_bind_mesh_min_y":self.mage_asset.decoded.metadata["appearance"]["body_bind_min_y"],"unit_root_origin":"source_ground_plus_jump","policy":"keep old actor until new prefab/clip/pose validation passes"},
            "static_instances_within_view_distance":self.statics.iter().filter(|prop|prop.visible).count(),
            "outdoor_visibility":{"render_half_size":self.package.manifest["region"]["render_half_size"],"playable_half_size":self.package.config.arena_half_size,"farclip":self.source_scene.view_distance(),"fog":"same-frame source lighting; no additional fullscreen haze","active":self.inspection.is_none()},
            "camera":{"projection":"perspective","focus_height":self.camera_rig.stats()["pivot"][0],"inspection_override":self.inspection.is_some(),"fov_y_degrees":self.camera_fov_y,"rig":self.camera_rig.stats(),"target":self.camera_target.to_array(),"eye":self.camera_eye.to_array(),"collision_limited":self.camera_collision_limited,"source_collision_triangles":self.camera_collision.counts[0],"body_collision_triangles":self.camera_collision.counts[1],"water_collision_triangles":self.camera_collision.counts[2]},
            "hero_loaded":self.hero.is_some(),"talent_pet":self.talent_pet.as_ref().map(|actor|json!({"role":actor.role,"scale":actor.scale,"clip":actor.clip,"position":actor.position.to_array(),"source_animation_id":actor.source_animation.as_ref().and_then(|(_,driver)|driver.active_anim())})),"live_monsters":self.enemies.len(),"visible_corpses":self.corpses.len(),"corpses_created":self.corpses_created,"gems":self.gems.len(),"animation_transitions":self.transitions,
            "encounter_models":self.enemy_assets.iter().map(|(role,model)| json!({"role":role,"display_id":self.package.manifest["models"][role]["display_id"],"scale":model.scale,"source_missing":self.package.manifest["models"][role]["source_missing"],"presentation_fallback":self.package.manifest["models"][role]["presentation_fallback"]})).collect::<Vec<_>>(),
            "live_actor_models":self.enemies.iter().map(|(id,actor)| json!({"entity_id":id,"role":actor.role,"scale":actor.scale,"clip":actor.clip,"movement_speed":actor.movement.speed(),"source_animation_id":actor.source_animation.as_ref().and_then(|(_,driver)|driver.active_anim())})).collect::<Vec<_>>(),
            "boss_animation_policy":{"windup":"actual spell-id Precast/Channel positive animation from shared Menilla definition","release":"accepted instant Cast, EnemyHazardTriggered or remembered ranged EnemyAttack; no timer-generated GO","charge":"actual core displacement keeps source gait; Charge clears cast hold","missing_cast_clip":"no authored animation intent means no substitute attack","smite_phase_weapon_meshes":false,"qualification":"presentation only; current NPC packages do not contain changing held-weapon attachments"},
            "hero_animation_policy":{"moving":"source directional flags: backwards13, Walk/Run/Sprint; signed source moveSpeed rate","measured_speed":self.hero_locomotion.output().speed,"stationary":"full-body source cast only on accepted new stationary Cast","upper_body_overlay":true},
            "actor_pose":self.hero_pose.as_ref().map(|pose|pose.stats()),
            "locomotion":{"enabled":true,"aim_yaw":self.hero_locomotion.output().aim,"body_yaw":self.hero_locomotion.output().body_yaw,"yaw_gap":self.hero_locomotion.output().yaw_gap,"animation_flags":self.hero_locomotion.output().flags,"achieved_speed":self.hero_locomotion.output().speed,"airborne_direction_flags":self.hero_locomotion.output().airborne_dirs,"base_clip":self.hero.as_ref().map(|hero|hero.clip.as_str()),"source_bindings":&self.package.manifest["models"]["mage"]["animation_bindings"]},
            "jump":{"enabled":true,"airborne":self.hero_jump.last.airborne,"falling_far":self.hero_jump.last.falling_far,"launch_speed":self.hero_jump.last.launch_speed,"launch_y":self.hero_jump.last.launch_y,"height":self.hero_jump.last.height,"vertical_speed":self.hero_jump.last.vertical_speed,"elapsed":self.hero_jump.last.elapsed,"sequence":self.hero_jump.sequence,"takeoffs":self.hero_jump.takeoffs,"landings":self.hero_jump.landings,"driver":"menilla source creature actions","authority":"survivors_core ground_y + jump.height"},
            "source_render":self.source_renderer.diagnostics(),"source_body_alpha":self.source_body_alpha(None),"source_blob_shadows":self.blob_shadows.diagnostics(),"source_surface_feedback":self.surface_feedback.diagnostics(),"source_doodads":self.live_doodads.stats(),"source_environment":source_environment,
            "source_atmosphere":self.environment.diagnostics(),
            "last_sampled_animation_readback":self.pose_readback,"ground_position_samples":self.position_samples,"max_ground_position_error":self.max_ground_error,
            "models":{"mage":{"display_id":self.package.manifest["models"]["mage"]["display_id"],"scale":self.mage_asset.scale},"monster":{"display_id":self.package.manifest["models"]["monster"]["display_id"],"base_scale":self.monster_asset.scale,"radius_scale":"core radius / 0.45 clamped 0.75..2.2"}},"inspection":self.inspection_role,"load_error":self.load_error
        })
    }

    pub fn after_animation(&mut self, engine: &Engine) {
        if let Some(scene) = engine.scene_manager.active_scene() {
            self.source_renderer
                .refresh_after_animation(scene, &self.source_scene);
            self.reapply_interaction_highlight(scene);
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
            .filter_map(|event| self.hero_event_point(engine, event).map(Vec3::from_array))
            .collect();
        frame.fallback = pose
            .missile_fallback_marker()
            .and_then(|(bone, offset)| self.hero_bone_point(engine, bone, offset))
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

    /// Complete source event frame, including the authored point on an unavailable bone.
    pub(crate) fn hero_event_point(
        &self,
        engine: &Engine,
        event: &menilla_world::runtime::actor_pose::CastAnimationEvent,
    ) -> Option<[f32; 3]> {
        let scene = engine.scene_manager.active_scene()?;
        let root = self.hero_form.as_ref().or(self.hero.as_ref())?.root;
        menilla_assets::source_attachments::event_point(
            scene,
            root,
            event.bone,
            event.offset,
            event.source_point,
        )
        .map(|point| point.to_array())
    }
    pub(crate) fn source_unit_origin(
        &self,
        engine: &Engine,
        owner: Option<u64>,
    ) -> Option<[f32; 3]> {
        let actor = self.source_kit_actor(owner)?;
        let world = menilla_world::runtime::source_visibility::live_world(
            engine.scene_manager.active_scene()?,
            actor.root,
        )?;
        Some(Vec3::from(world.translation).to_array())
    }

    /// Offset is already converted from M2 model space relative to this bone's
    /// pivot, exactly like the spell attachment adapter. Never resample a pose.
    fn hero_bone_point(&self, engine: &Engine, bone: u16, offset: [f32; 3]) -> Option<[f32; 3]> {
        let scene = engine.scene_manager.active_scene()?;
        let root = self.hero_form.as_ref().or(self.hero.as_ref())?.root;
        menilla_assets::source_attachments::bone_point(scene, root, usize::from(bone), offset)
            .map(|point| point.to_array())
    }

    pub fn attachment_frame(
        &self,
        engine: &Engine,
        library: &crate::presentation::wow_attachments::AttachmentLibrary,
        actor: Option<u64>,
        request: menilla_assets::source_attachments::Endpoint,
    ) -> Option<Mat4> {
        let scene = engine.scene_manager.active_scene()?;
        let actor = self.source_kit_actor(actor)?;
        if actor.role == "mage" {
            if let Some(rig) = &self.mage_appearance_rig {
                return rig.endpoint_frame(scene, actor.root, request);
            }
        }
        library.sample_endpoint(scene, actor.root, &actor.role, request)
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
        self.source_scene.cast_ground_down(p, 20.)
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
        self.source_scene
            .decal_triangles_in_rect(Vec2::new(min.x, min.z), Vec2::new(max.x, max.z))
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
    decoded: Arc<menilla_assets::DecodedModel>,
) -> Result<ModelAsset, Box<dyn Error>> {
    let clips = value["clips"]
        .as_object()
        .ok_or_else(|| invalid("model clips missing"))?
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.into())))
        .collect();
    Ok(ModelAsset {
        prefab,
        decoded,
        scale,
        clips,
    })
}
fn hero_position(hero: &HeroSnapshot) -> Vec3 {
    Vec3::new(
        hero.position.x,
        hero.ground_y + hero.jump.height,
        hero.position.z,
    )
}
fn grounded(package: &WowPackage, p: CoreVec2) -> Vec3 {
    let y = if package.region_ready() {
        package
            .ground
            .sample(p)
            .expect("validated playable terrain at authoritative actor position")
    } else {
        0.
    };
    Vec3::new(p.x, y, p.z)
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
    player_walk_speed: Option<f32>,
    movement: MovementState,
    hold: Option<&str>,
    request: Option<&str>,
    attack: Option<u64>,
    dead: bool,
    rng: &mut AnimRng,
) -> anyhow::Result<()> {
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
    let request = request.and_then(animation_id);
    let frame = CreatureFrame {
        entity: 0,
        movement,
        model_scale: actor.scale,
        walk_speed: player_walk_speed.unwrap_or(2.5),
        dead,
        looting: false,
        engaged: hold.is_some() || request.is_some(),
        wielded: Wielded::default(),
        cast_hold: hold.and_then(animation_id),
        melee_tick: attack,
        melee_request: request.is_some_and(|id| (16..=19).contains(&id) || id == 85),
        cast_request: request.filter(|id| !((16..=19).contains(id) || *id == 85)),
        dt,
    };
    sync_unit_source_frame(scene, actor, model, camera, now, frame, attack, &[], rng)
}

fn sync_unit_source_frame(
    scene: &mut Scene,
    actor: &mut Actor,
    model: &ModelAsset,
    camera: NodeHandle,
    now: f64,
    frame: CreatureFrame,
    attack: Option<u64>,
    intents: &[menilla_assets::spell_visual::AnimationIntent],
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
    bind_equipment(scene, actor);
    let (pose, driver) = actor
        .source_animation
        .as_mut()
        .expect("installed source animation");
    actor.body.set_model(&model.decoded);
    actor.body.sync(scene, actor.root, driver, now as f32);
    for &intent in intents {
        driver.queue_kit_intent(intent);
    }
    let (dt, alive, requested) = (
        frame.dt,
        !frame.dead,
        frame.cast_request.is_some()
            || frame.melee_request
            || frame.melee_tick.is_some()
            || !intents.is_empty(),
    );
    let update = driver.sync(scene, frame, rng)?;
    pose.source_frame(&update, dt, now, alive, requested, attack);
    if let Some(clip) = update.base_clip {
        actor.clip = clip;
    }
    Ok(())
}

fn bind_equipment(scene: &Scene, actor: &mut Actor) {
    if !actor.equipment_bound {
        actor.equipment = menilla_world::runtime::source_equipment::binding(scene, actor.root);
        actor.equipment_bound = true;
    }
}

fn install_actor_animation(
    scene: &mut Scene,
    root: NodeHandle,
    camera: NodeHandle,
    model: &menilla_assets::DecodedModel,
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
        // This unit-origin API accepts no mesh minimum, equipment or scale.
        // A low staff/robe/bind vertex cannot become a unit position input.
        let place: fn(&HeroSnapshot) -> Vec3 = hero_position;
        let root = place(&hero);
        assert!((root.y - 6.15).abs() < 1e-6);
        assert_eq!((root.x, root.z), (12., -9.));
        let mut scene = Scene::new();
        let unit = scene.create_node();
        let equipment = scene.create_node();
        scene.attach(equipment, unit);
        scene.edit_node(unit).set_position_vec(root).set_scale(1.25);
        scene
            .edit_node(equipment)
            .set_position_vec(Vec3::NEG_Y * 8.);
        assert_eq!(
            Vec3::from(
                menilla_world::runtime::source_visibility::live_world(&scene, unit)
                    .unwrap()
                    .translation
            ),
            root
        );
        hero.jump.height = 0.;
        assert_eq!(place(&hero).y, 4.5);
    }

    #[test]
    fn source_body_chase_holds_while_steering_then_shuffles_and_settles() {
        use menilla_assets::source_creature_animation::move_flags::{TURN_LEFT, TURN_RIGHT};
        let mut body = BodyFacing::default();
        let mut input = LocomotionSnapshot {
            active: true,
            ..Default::default()
        };
        body.update(body_facing_frame(input, JumpSnapshot::default()), 1. / 60.);
        input.facing = 1.;
        input.turning = true;
        input.turn = 1.;
        body.update(body_facing_frame(input, JumpSnapshot::default()), 1. / 60.);
        assert_eq!(body.output().body_yaw, 0.);
        assert_eq!(
            body.output().flags & (TURN_LEFT | TURN_RIGHT),
            0,
            "raw turn does not trigger frozen feet"
        );
        assert!((body.output().yaw_gap - 1.).abs() < 1e-6);
        input.facing = 2.;
        body.update(body_facing_frame(input, JumpSnapshot::default()), 1. / 60.);
        assert!((body.output().yaw_gap - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(body.output().flags & TURN_LEFT, TURN_LEFT);
        input.turn = 0.;
        input.turning = false;
        for _ in 0..8 {
            body.update(body_facing_frame(input, JumpSnapshot::default()), 1. / 60.);
        }
        assert!(body.output().yaw_gap.abs() < 1e-6);
        assert!((body.output().body_yaw - 2.).abs() < 1e-6);
        assert_eq!(body.output().flags & (TURN_LEFT | TURN_RIGHT), 0);
    }

    #[test]
    fn source_airborne_direction_latch_preserves_strafe_pose_until_contact() {
        use menilla_assets::source_creature_animation::move_flags::{
            ANY_MOVE, STRAFE_LEFT, STRAFE_RIGHT,
        };
        let mut body = BodyFacing::default();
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
            body.update(body_facing_frame(input, jump), 1. / 60.);
        }
        assert!((body.output().body_yaw - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        input.strafe = 1.;
        body.update(body_facing_frame(input, jump), 1. / 60.);
        assert_eq!(
            body.output().flags & ANY_MOVE,
            STRAFE_LEFT,
            "reverse input cannot replace airborne directions"
        );
        jump.airborne = false;
        body.update(body_facing_frame(input, jump), 1. / 60.);
        assert_eq!(
            body.output().flags & ANY_MOVE,
            STRAFE_RIGHT,
            "touchdown uses live directions"
        );
        assert!(body.output().body_yaw < std::f32::consts::FRAC_PI_2);
        // A standing launch can acquire the direction of its single air nudge.
        input.strafe = 0.;
        jump = JumpSnapshot {
            airborne: true,
            sequence: 2,
            ..Default::default()
        };
        body.update(body_facing_frame(input, jump), 1. / 60.);
        assert_eq!(body.output().airborne_dirs, 0);
        input.forward = 1.;
        jump.horizontal_velocity = CoreVec2::new(0., -2.5);
        body.update(body_facing_frame(input, jump), 1. / 60.);
        assert_eq!(body.output().airborne_dirs, FORWARD);
    }
}
