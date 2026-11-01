//! Application composition and lifecycle; no gameplay authority.
use menilla_world::runtime::camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
#[cfg(not(target_arch = "wasm32"))]
mod launch;
mod map_lifecycle;
#[cfg(target_arch = "wasm32")]
mod map_publication;
mod runtime;
pub(crate) mod runtime_metrics;
#[cfg(not(target_arch = "wasm32"))]
pub use launch::run;
#[cfg(target_arch = "wasm32")]
mod web_launch;
#[cfg(target_arch = "wasm32")]
pub(crate) use web_launch::run_browser;

use crate::platform::native_window as native;
use crate::ui::messages::{format as message, text};
use crate::{
    assets::appearance_runtime, assets::content_selection, assets::map_loading, assets::wow_assets,
    input::camera_controls, input::locomotion_controls, input::pointer_routing, input::wow_cursor,
    presentation::benilla_view, presentation::character_preview, presentation::class_presentation,
    presentation::unit_portrait, presentation::wow_attachments, presentation::wow_audio,
    presentation::wow_world, profile as equipment_profile, settings,
    settings::runtime as settings_runtime, ui, ui::survivors_ui, validation::locomotion_verify,
    validation::motion_verify, validation::verify,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    presentation::benilla_effects, ui::armory_ui, validation::azeroth_verify,
    validation::capture_ui,
};
use std::{
    any::Any,
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, OnceLock,
    },
};
use web_time::Instant;

use myth::{
    egui::{UiPass, UiPassNode},
    prelude::*,
    renderer::{
        core::{FrameReadbackPixelFormat, FrameReadbackRequestId},
        graph::core::{GraphBlackboard, HookStage},
    },
};
use survivors_core::{Command, Phase, Simulation, Vec2 as RuleVec2};

#[derive(Clone, Default)]
struct Options {
    locale: Option<survivors_i18n::Locale>,
    launch_started: Option<Instant>,
    seed: u64,
    selection: content_selection::RunSelection,
    smoke: Option<PathBuf>,
    smoke_speed: f32,
    #[cfg(not(target_arch = "wasm32"))]
    verify: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    verify_content: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    verify_level: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    verify_audio: Option<PathBuf>,
    audio_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    capture: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    capture_seconds: f32,
    #[cfg(not(target_arch = "wasm32"))]
    size: (u32, u32),
    #[cfg(not(target_arch = "wasm32"))]
    assets: PathBuf,
    package: Option<Arc<wow_assets::WowPackage>>,
    #[cfg(not(target_arch = "wasm32"))]
    inspect: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    pose: String,
    #[cfg(not(target_arch = "wasm32"))]
    pose_time: f32,
    camera_yaw: f32,
    camera_pitch: f32,
    camera_distance: f32,
    source_minute: Option<u32>,
    source_weather: Option<String>,
    data: PathBuf,
    #[cfg(not(target_arch = "wasm32"))]
    effect: Option<survivors_core::SkillId>,
    #[cfg(not(target_arch = "wasm32"))]
    motion_scenario: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    capture_frames: Option<PathBuf>,
    input_lab: bool,
    #[cfg(not(target_arch = "wasm32"))]
    capture_ui: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    capture_ui_motion: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    capture_ui_time: f32,
    fall_lab: bool,
    profile_directory: Option<PathBuf>,
}
impl Options {
    fn window_title(&self) -> &'static str {
        text(if self.fall_lab {
            "client.window.fall"
        } else if self.input_lab {
            "client.window.input"
        } else {
            "client.window.game"
        })
    }

    fn settings_directory(&self) -> PathBuf {
        self.profile_directory
            .clone()
            .or_else(|| self.smoke.as_ref().map(|p| p.join("settings")))
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/profile")
            })
    }

    fn launch_elapsed_ms(&self) -> u128 {
        self.launch_started.map_or(0, |t| t.elapsed().as_millis())
    }
}

static OPTIONS: OnceLock<Options> = OnceLock::new();
static SMOKE_STATUS: AtomicU8 = AtomicU8::new(0);

fn resize_ui(ui: &mut UiPass, engine: &Engine, window: &dyn Window) {
    let (width, height) = engine.size();
    let logical_width = window.inner_size().x / window.scale_factor().max(0.01);
    ui.resize(width, height, width as f32 / logical_width.max(1.0));
}

/// A single asset-backed presentation. Validation fixtures share this same path.
struct SceneView(wow_world::WowWorld);

impl SceneView {
    fn new(
        engine: &mut Engine,
        state: &survivors_core::Snapshot,
        options: &Options,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_pose(engine, state, options, None)
    }

    fn new_with_pose(
        engine: &mut Engine,
        state: &survivors_core::Snapshot,
        options: &Options,
        pose: Option<Arc<menilla_world::runtime::actor_pose::ActorPoseSource>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let package = options
            .package
            .as_ref()
            .ok_or("asset package was not loaded")?;
        let mut world = wow_world::WowWorld::new_with_pose(
            engine,
            state,
            package.clone(),
            &options.data,
            pose,
        )?;
        world.configure_source_environment(
            options.source_minute.unwrap_or(720),
            options.source_weather.as_deref(),
        );
        world.set_camera_orbit(
            options.camera_yaw,
            options.camera_pitch,
            options.camera_distance,
        );
        if options.fall_lab {
            let p = package.config.start_position;
            let y = package
                .config
                .ground_triangles
                .last()
                .expect("fixture platform")[0][1];
            let geometry = engine
                .assets
                .geometries
                .add(Geometry::new_box(6., 0.35, 6.));
            let material = engine
                .assets
                .materials
                .add(PhysicalMaterial::new(Vec4::new(0.18, 0.30, 0.36, 1.)).with_roughness(0.9));
            if let Some(scene) = engine.scene_manager.active_scene_mut() {
                let node = scene.add_mesh(Mesh::new(geometry, material));
                scene.edit_node(node).set_position(p.x, y - 0.175, p.z);
            }
        }
        Ok(Self(world))
    }
}
impl std::ops::Deref for SceneView {
    type Target = wow_world::WowWorld;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for SceneView {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

fn simulation(options: &Options) -> Simulation {
    let package = options
        .package
        .as_ref()
        .expect("asset package was not loaded");
    let mut selection = options.selection;
    selection.seed = options.seed;
    let mut config = selection.config(&package.config);
    if options.input_lab {
        config.max_enemies = 0;
        config.bosses.clear();
        config.victory_seconds = 3600.;
    }
    Simulation::with_config(options.seed, config)
}

struct Game {
    simulation: Simulation,
    profile_store: Option<equipment_profile::ProfileStore>,
    saved_gear: survivors_core::GearProfileSnapshot,
    saved_talents: survivors_core::TalentProfileSnapshot,
    progress: survivors_core::ClassProgress,
    saved_progress: survivors_core::ClassProgressSnapshot,
    saved_appearance: equipment_profile::AppearanceProfile,
    discovered_jewelry: Vec<survivors_core::JewelryId>,
    saved_discoveries: Vec<survivors_core::JewelryId>,
    profile_warning: Option<String>,
    world: SceneView,
    ui: UiPass,
    survivors_ui: survivors_ui::SurvivorsUi,
    benilla: benilla_view::BenillaView,
    audio: Option<wow_audio::WowAudio>,
    contacts: crate::presentation::source_contact::ContactHost,
    wow_cursor: wow_cursor::WowCursor,
    client_settings: settings::ClientSettings,
    settings_ui: settings::SettingsUi,
    settings_store: Option<settings::SettingsStore>,
    character_preview: character_preview::CharacterPreview,
    target_portrait: unit_portrait::UnitPortrait,
    player_portrait: unit_portrait::UnitPortrait,
    appearance: appearance_runtime::AppearanceRuntime,
    camera_controls: camera_controls::CameraControls,
    pointer_routing: pointer_routing::PointerRouting,
    locomotion_controls: locomotion_controls::LocomotionControls,
    options: Options,
    phase: Phase,
    phase_age: f32,
    started: Instant,
    exit: bool,
    capture_errors: usize,
    captured: BTreeSet<String>,
    pending: Option<(FrameReadbackRequestId, PathBuf)>,
    last_log_second: u32,
    motion_trace: motion_verify::MotionTrace,
    smoke_accumulator: f32,
    encounter_trace: Vec<serde_json::Value>,
    map_loading: map_loading::MapLoading,
    loading_ui: map_loading::LoadingUi,
    map_ready_frames: u8,
    world_appearance: Option<menilla_assets::NativeAppearance>,
    world_appearance_rig: Option<Arc<crate::presentation::wow_actor_pose::PreparedAppearanceRig>>,
    world_appearance_effects: Option<Arc<menilla_world::effects::native::NativeEffectAssets>>,
    first_frame_logged: bool,
    menu_drawn: bool,
    menu_frame_logged: bool,
    map_fallback: Option<MapFallback>,
    #[cfg(target_arch = "wasm32")]
    map_publication: Option<map_publication::MapPublication>,
}

struct MapFallback {
    target_portrait: unit_portrait::UnitPortrait,
    audio: Option<wow_audio::PreparedRegionAudio>,
    effects: benilla_view::RetainedEffects,
    world: SceneView,
    scene: myth::assets::SceneHandle,
    simulation: Simulation,
    package: Arc<wow_assets::WowPackage>,
}

pub(crate) fn renderer_settings() -> RendererSettings {
    RendererSettings {
        path: RenderPath::HighFidelity,
        ..Default::default()
    }
}
