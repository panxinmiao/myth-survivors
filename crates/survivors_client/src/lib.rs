mod appearance_runtime;
mod armory_ui;
mod azeroth_verify;
mod battlefield_boundary;
mod benilla_effects;
mod benilla_view;
mod camera;
mod camera_controls;
mod capture_ui;
mod character_preview;
mod class_presentation;
mod combat_text;
mod content_selection;
mod equipment_profile;
mod equipment_ui;
mod locomotion_controls;
mod locomotion_verify;
mod map_loading;
mod motion_verify;
mod pointer_routing;
mod settings;
mod settings_runtime;
mod survivors_ui;
mod ui;
mod unit_portrait;
mod verify;
mod wow_actor_pose;
mod wow_assets;
mod wow_attachments;
mod wow_audio;
mod wow_billboards;
mod wow_cursor;
mod wow_effect_pass;
mod wow_ui;
mod wow_world;

use std::{
    any::Any,
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, OnceLock,
    },
    time::Instant,
};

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
    launch_started: Option<Instant>,
    seed: u64,
    selection: content_selection::RunSelection,
    smoke: Option<PathBuf>,
    smoke_speed: f32,
    verify: Option<PathBuf>,
    verify_content: Option<PathBuf>,
    verify_level: Option<PathBuf>,
    verify_audio: Option<PathBuf>,
    audio_enabled: bool,
    capture: Option<PathBuf>,
    capture_seconds: f32,
    size: (u32, u32),
    assets: PathBuf,
    package: Option<Arc<wow_assets::WowPackage>>,
    inspect: Option<String>,
    pose: String,
    pose_time: f32,
    camera_yaw: f32,
    camera_pitch: f32,
    camera_distance: f32,
    data: PathBuf,
    effect: Option<survivors_core::SkillId>,
    motion_scenario: Option<String>,
    capture_frames: Option<PathBuf>,
    input_lab: bool,
    capture_ui: Option<String>,
    capture_ui_motion: Option<String>,
    capture_ui_time: f32,
    fall_lab: bool,
    profile_directory: Option<PathBuf>,
}
impl Options {
    fn launch_elapsed_ms(&self) -> u128 {
        self.launch_started.map_or(0, |t| t.elapsed().as_millis())
    }
}

static OPTIONS: OnceLock<Options> = OnceLock::new();
static SMOKE_STATUS: AtomicU8 = AtomicU8::new(0);

fn native(window: &dyn Window) -> &winit::window::Window {
    window.as_any().downcast_ref().expect("Myth winit window")
}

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
        let package = options
            .package
            .as_ref()
            .ok_or("asset package was not loaded")?;
        let mut world = wow_world::WowWorld::new(engine, state, package.clone(), &options.data)?;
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
    world_appearance: Option<myth_wow_assets::NativeAppearance>,
    first_frame_logged: bool,
    menu_drawn: bool,
    menu_frame_logged: bool,
    map_fallback: Option<MapFallback>,
}

struct MapFallback {
    target_portrait: unit_portrait::UnitPortrait,
    audio: Option<wow_audio::PreparedRegionAudio>,
    effects: benilla_effects::BenillaEffects,
    world: SceneView,
    scene: myth::assets::SceneHandle,
    simulation: Simulation,
    package: Arc<wow_assets::WowPackage>,
}

impl Game {
    fn sync_appearance(&mut self, engine: &mut Engine) {
        self.appearance.request_for_class(
            self.options.selection.class_id,
            &self
                .saved_appearance
                .visual_equipped(&self.simulation.snapshot().gear.equipped),
            self.client_settings.show_helmet,
        );
        if let Some(ready) = self.appearance.poll() {
            let result = self
                .world
                .queue_mage_appearance(engine, &ready.world)
                .and_then(|_| {
                    self.character_preview
                        .queue_appearance(engine, &ready.preview)
                })
                .and_then(|_| {
                    self.player_portrait
                        .queue_mage_appearance(engine, &ready.world)
                });
            if let Err(error) = result {
                eprintln!("appearance_queue_failed={error}");
                self.appearance.fail(format!("角色外观加载失败：{error}"));
                if self.map_loading.active {
                    self.restore_menu_scene(engine);
                    self.map_loading.fail(error.to_string());
                }
            } else {
                self.world_appearance = Some(ready.world);
            }
            println!(
                "character_appearance={}",
                serde_json::json!({"class":ready.class_id.raw(),"displays":ready.display_ids,"show_helmet":ready.show_helmet,"worker":self.appearance.stats()})
            );
        }
    }
    fn select_content(
        &mut self,
        class: Option<survivors_core::ClassId>,
        region: Option<survivors_core::RegionId>,
    ) -> Result<(), String> {
        if self.simulation.snapshot().phase != Phase::Menu || self.map_loading.active {
            return Ok(());
        }
        let mut selection = self.options.selection;
        if let Some(class) = class {
            selection.class_id = class;
        }
        if let Some(region) = region {
            selection.region_id = region;
        }
        if selection == self.options.selection {
            return Ok(());
        }
        let class_changed = selection.class_id != self.options.selection.class_id;
        let current = self.simulation.snapshot();
        let mut next = Simulation::with_config(
            self.options.seed,
            selection.config(&self.options.package.as_ref().unwrap().config),
        );
        let (gear, talents, appearance, progress) =
            if selection.class_id == self.options.selection.class_id {
                (
                    current.gear,
                    current.talents.profile,
                    self.saved_appearance.clone(),
                    self.progress.snapshot(),
                )
            } else if let Some(store) = &self.profile_store {
                // Commit pending progress before leaving a class; a failed save blocks the switch.
                store
                    .save_for_class_progress(
                        self.options.selection.class_id,
                        &current.gear,
                        &current.talents.profile,
                        &self.saved_appearance,
                        &self.discovered_jewelry,
                        &self.progress.snapshot(),
                    )
                    .map_err(|e| e.to_string())?;
                let loaded = store
                    .load_for_class(selection.class_id)
                    .map_err(|e| e.to_string())?;
                if loaded.recovered_from_backup {
                    return Err("目标职业存档需要恢复，请先保留备份。".into());
                }
                self.discovered_jewelry = loaded.discovered_jewelry;
                (
                    loaded.profile,
                    loaded.talents,
                    loaded.appearance,
                    loaded.progress,
                )
            } else {
                // A read error must never hide/replace an existing character's progress.
                if self.profile_warning.is_some() {
                    return Err("存档未正常读取，暂不切换职业，以保留现有进度。".into());
                }
                let empty = next.snapshot();
                (
                    empty.gear,
                    empty.talents.profile,
                    equipment_profile::AppearanceProfile::default(),
                    survivors_core::ClassProgress::new(selection.class_id).snapshot(),
                )
            };
        let progress =
            survivors_core::ClassProgress::from_snapshot(progress).map_err(|e| format!("{e:?}"))?;
        if !progress.is_unlocked(selection.region_id) {
            if !class_changed {
                return Err("请先用此职业通关前一区域。".into());
            }
            selection.region_id = survivors_core::RegionId::Elwynn;
            next = Simulation::with_config(
                self.options.seed,
                selection.config(&self.options.package.as_ref().unwrap().config),
            );
        }
        next.restore_gear(gear.clone())
            .map_err(|e| format!("装备恢复失败：{e:?}"))?;
        next.restore_talents(talents.clone())
            .map_err(|e| format!("天赋恢复失败：{e:?}"))?;
        self.simulation = next;
        self.options.selection = selection;
        self.progress = progress;
        if class_changed {
            self.saved_progress = self.progress.snapshot();
            self.saved_gear = gear;
            self.saved_talents = talents;
            self.saved_discoveries = self.discovered_jewelry.clone();
        }
        self.saved_appearance = appearance;
        self.survivors_ui.content_changed();
        self.benilla.clear_run();
        self.benilla.ui.select_target(None);
        self.target_portrait.request(None);
        if class_changed {
            self.world_appearance = None;
        }
        self.appearance.request_for_class(
            selection.class_id,
            &self
                .saved_appearance
                .visual_equipped(&self.simulation.snapshot().gear.equipped),
            self.client_settings.show_helmet,
        );
        println!(
            "content_selected={}",
            serde_json::json!({"class":selection.class_id.raw(),"region":selection.region_id.raw(),"seed":self.options.seed})
        );
        Ok(())
    }
    fn submit(&mut self, command: Command) {
        if command == Command::Start && !self.progress.is_unlocked(self.options.selection.region_id)
        {
            self.profile_warning = Some("请先用此职业通关前一区域。".into());
            return;
        }
        if matches!(command, Command::Start)
            && (!self.options.package.as_ref().unwrap().region_ready()
                || self.options.package.as_ref().unwrap().config.region_id
                    != self.options.selection.region_id
                || self.world.class_id != self.options.selection.class_id)
        {
            self.map_loading
                .remember(self.options.package.as_ref().unwrap().clone());
            self.map_loading.begin_region(
                self.options.package.as_ref().unwrap().clone(),
                self.options.data.clone(),
                self.audio.is_some(),
                self.options.selection.region_id,
            );
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            self.pointer_routing.cancel();
            self.benilla.ui.select_target(None);
            println!(
                "map_load_requested={}",
                serde_json::json!({"core_phase":format!("{:?}",self.simulation.snapshot().phase),"elapsed":self.simulation.snapshot().elapsed,"jobs":self.map_loading.jobs_started})
            );
            return;
        }
        match self.simulation.command(command.clone()) {
            Ok(()) => {
                if let Some(audio) = &mut self.audio {
                    audio.accepted_command(&command);
                }
            }
            Err(error) => {
                if let Some(audio) = &mut self.audio {
                    audio.cancel_choice_ack();
                }
                eprintln!("command rejected: {error}");
            }
        }
    }

    fn install_map(
        &mut self,
        engine: &mut Engine,
        prepared: &mut map_loading::PreparedMap,
    ) -> Result<(), String> {
        if prepared.effects.is_none() {
            return Err("地图特效尚未完成准备".into());
        }
        let current = self.simulation.snapshot();
        let mut simulation = Simulation::with_config(
            self.options.seed,
            self.options.selection.config(&prepared.package.config),
        );
        simulation
            .restore_gear(current.gear)
            .map_err(|e| format!("{e:?}"))?;
        simulation
            .restore_talents(current.talents.profile)
            .map_err(|e| format!("{e:?}"))?;
        let mut options = self.options.clone();
        options.package = Some(prepared.package.clone());
        let attachments = wow_attachments::AttachmentLibrary::load(
            &prepared.package.source,
            &prepared.package.manifest,
        )
        .map_err(|e| e.to_string())?;
        let target_portrait = unit_portrait::UnitPortrait::new(engine, &prepared.package)
            .map_err(|e| e.to_string())?;
        let player_form_portraits =
            unit_portrait::UnitPortrait::prepare_player_forms(engine, &prepared.package)
                .map_err(|e| e.to_string())?;
        let previous_scene = engine.scene_manager.active_handle();
        let result = SceneView::new(engine, &simulation.snapshot(), &options);
        let mut world = match result {
            Ok(world) => world,
            Err(error) => {
                if let Some(new) = engine
                    .scene_manager
                    .active_handle()
                    .filter(|h| Some(*h) != previous_scene)
                {
                    engine.scene_manager.remove_scene(new);
                }
                if let Some(old) = previous_scene {
                    engine.scene_manager.set_active(old);
                }
                return Err(error.to_string());
            }
        };
        let (width, height) = engine.size();
        world.resize(engine, width as f32 / height.max(1) as f32);
        if let Some(appearance) = &self.world_appearance {
            if let Err(error) = world.queue_mage_appearance(engine, appearance) {
                if let Some(new) = engine
                    .scene_manager
                    .active_handle()
                    .filter(|h| Some(*h) != previous_scene)
                {
                    engine.scene_manager.remove_scene(new);
                }
                if let Some(old) = previous_scene {
                    engine.scene_manager.set_active(old);
                }
                return Err(error.to_string());
            }
        }
        self.player_portrait
            .install_player_forms(player_form_portraits);
        self.benilla.install_region(&prepared.package, attachments);
        let previous_effects = self
            .benilla
            .replace_effects(prepared.effects.take().expect("checked prepared effects"));
        self.benilla
            .ui
            .set_target_portrait(target_portrait.texture_view());
        let previous_target_portrait =
            std::mem::replace(&mut self.target_portrait, target_portrait);
        self.pointer_routing.cancel();
        self.camera_controls.cancel();
        self.locomotion_controls.cancel();
        self.map_loading
            .remember(self.options.package.as_ref().unwrap().clone());
        // Keep the actual menu scene until the new world has rendered ready.
        // Cancellation and failed GPU preparation can therefore return safely.
        let previous_audio =
            if let (Some(audio), Some(region)) = (&mut self.audio, prepared.audio.take()) {
                Some(audio.install_region(region))
            } else {
                None
            };
        self.map_fallback = Some(MapFallback {
            target_portrait: previous_target_portrait,
            audio: previous_audio,
            effects: previous_effects,
            world: std::mem::replace(&mut self.world, world),
            scene: previous_scene.expect("active menu scene"),
            simulation: std::mem::replace(&mut self.simulation, simulation),
            package: self.options.package.as_ref().unwrap().clone(),
        });
        self.options = options;
        self.map_loading.installing = true;
        self.map_ready_frames = 0;
        println!(
            "map_scene_installed={}",
            self.options.package.as_ref().unwrap().manifest["native_loading"]
        );
        Ok(())
    }

    fn restore_menu_scene(&mut self, engine: &mut Engine) {
        if let Some(mut fallback) = self.map_fallback.take() {
            if let (Some(audio), Some(previous)) = (&mut self.audio, fallback.audio.take()) {
                audio.install_region(previous);
            }
            let failed_scene = engine.scene_manager.active_handle();
            engine.scene_manager.set_active(fallback.scene);
            if let Some(scene) = failed_scene {
                engine.scene_manager.remove_scene(scene);
            }
            self.target_portrait = fallback.target_portrait;
            self.benilla.replace_effects(fallback.effects);
            self.benilla
                .ui
                .set_target_portrait(self.target_portrait.texture_view());
            self.world = fallback.world;
            let (width, height) = engine.size();
            self.world
                .resize(engine, width as f32 / height.max(1) as f32);
            self.simulation = fallback.simulation;
            let decoded = self.options.package.replace(fallback.package).unwrap();
            self.map_loading.retain_decoded(decoded);
            if let Err(error) = self
                .benilla
                .rebind_region(&self.options.data, self.options.package.as_ref().unwrap())
            {
                eprintln!("rollback_presentation={error}");
            }
            self.map_ready_frames = 0;
        }
    }

    fn update_map_loading(&mut self, engine: &mut Engine, window: &dyn Window, dt: f32) -> bool {
        self.map_loading.poll();
        if !self.map_loading.active {
            return false;
        }
        if let Some(mut prepared) = self.map_loading.take_prepared() {
            if let Err(error) = self.install_map(engine, &mut prepared) {
                self.map_loading.retain_prepared(prepared);
                self.map_loading.fail(error);
            }
        } else if self.map_loading.installing {
            let snapshot = self.simulation.snapshot();
            self.world.sync(engine, &snapshot, &[], 0.);
            if let Some(error) = self
                .world
                .error(engine)
                .or_else(|| self.world.mage_appearance_error().map(str::to_owned))
                .or_else(|| self.appearance.error().map(str::to_owned))
            {
                self.restore_menu_scene(engine);
                self.map_loading.fail(error);
            } else if self.world.ready(engine)
                && self.world_appearance.as_ref().is_some_and(|appearance| {
                    self.world.mage_appearance_key() == Some(appearance.key.as_str())
                })
            {
                self.map_ready_frames += 1;
            }
        }
        // Loading is a presentation state. The core and login transport remain in Menu.
        let snapshot = self.simulation.snapshot();
        if let Some(audio) = &mut self.audio {
            audio.sync(&snapshot, &[], dt, [0., 0., 0.], Quat::IDENTITY.to_array());
        }
        self.benilla.queue(&snapshot, &[], dt, engine.size());
        let input = self.ui.begin_frame(native(window));
        let (intent, output) = input.run(|root| {
            let intent = self.loading_ui.draw(root.ctx(), &self.map_loading);
            self.wow_cursor.draw(
                root.ctx(),
                &snapshot,
                &self.world,
                engine,
                &[root.ctx().content_rect()],
                false,
            );
            intent
        });
        self.ui.end_frame(native(window), output);
        self.wow_cursor.finish_frame(window);
        if intent.cancel {
            self.restore_menu_scene(engine);
            self.map_loading.cancel();
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            self.pointer_routing.cancel();
            println!(
                "map_load_cancelled=core remains Menu; in-flight result retained for next entry"
            );
        } else if intent.retry {
            self.appearance.retry_failed();
            self.map_loading
                .remember(self.options.package.as_ref().unwrap().clone());
            self.map_loading.begin_region(
                self.options.package.as_ref().unwrap().clone(),
                self.options.data.clone(),
                self.audio.is_some(),
                self.options.selection.region_id,
            );
        } else if self.map_loading.installing && self.map_ready_frames >= 2 {
            if let Some(fallback) = self.map_fallback.take() {
                engine.scene_manager.remove_scene(fallback.scene);
                // The scene nodes are gone before the last appearance lease drops.
                drop(fallback);
            }
            self.map_loading.finished();
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            self.submit(Command::Start);
        }
        true
    }

    fn capture_scene(&mut self, engine: &mut Engine, label: &str) {
        let Some(directory) = self.options.smoke.as_ref() else {
            return;
        };
        if self.pending.is_some() || self.captured.contains(label) {
            return;
        }
        match engine.request_frame_readback() {
            Ok(id) => {
                self.pending = Some((id, directory.join(format!("scene-{label}.png"))));
            }
            Err(error) => eprintln!("capture request: {error}"),
        }
    }

    fn finish_capture(&mut self, engine: &mut Engine) {
        let Some((request, path)) = self.pending.as_ref() else {
            return;
        };
        engine.poll_device();
        match engine.try_take_frame_readback(*request) {
            Ok(Some(mut frame)) => {
                if frame.pixel_format == FrameReadbackPixelFormat::Bgra8 {
                    for pixel in frame.pixels.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                    }
                }
                if let Err(error) = image::save_buffer(
                    path,
                    &frame.pixels,
                    frame.width,
                    frame.height,
                    image::ColorType::Rgba8,
                ) {
                    eprintln!("capture save: {error}");
                    self.capture_errors += 1;
                } else if let Some(label) = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("scene-"))
                {
                    self.captured.insert(label.to_owned());
                }
                self.pending = None;
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("capture readback: {error}");
                self.capture_errors += 1;
                self.pending = None;
            }
        }
    }

    fn finish_smoke(&mut self, won: bool) {
        let before = self.simulation.snapshot();
        let outcome_state_hash = self.simulation.state_hash();
        self.submit(Command::Restart);
        let after = self.simulation.snapshot();
        let restarted = after.phase == Phase::Playing
            && after.run_id > before.run_id
            && after.elapsed == 0.0
            && after.kills == 0
            && after.waiting_for_movement
            && after.skills.len() == 1
            && after.skills[0].id == survivors_core::SkillId::Fireball
            && after.skills[0].level == 1
            && after.skills[0].damage_bonus == 0.;
        let captures_passed = self.capture_errors == 0
            && ["menu", "upgrade", "combat", "boss", "victory"]
                .iter()
                .all(|label| self.captured.contains(*label));
        let boss_captures = before
            .bosses
            .iter()
            .all(|boss| self.captured.contains(&format!("boss-{}", boss.id.key())));
        let mut passed = won && restarted && captures_passed && boss_captures;
        if let Some(directory) = &self.options.smoke {
            let report = serde_json::json!({
                "coverage":"native Myth rendering + injected public commands; not OS input",
                "default_config":false,"unmodified_imported_level_balance":true,"simulation_limit_seconds":1800,"client":"myth-survivors","scene":self.world.stats(),"seed":self.options.seed,"outcome":format!("{:?}",before.phase),
                "won":won,"restart_passed":restarted,"elapsed":before.elapsed,"level":before.hero.level,
                "smoke_speed":self.options.smoke_speed,"encounter_trace":self.encounter_trace,
                "all_boss_captures_passed":boss_captures,
                "bosses":before.bosses.iter().map(|b|serde_json::json!({"id":b.id.original_id(),"name":b.id.name(),"scheduled_seconds":b.spawn_seconds,"spawned":b.spawned,"defeated":b.defeated})).collect::<Vec<_>>(),
                "kills":before.kills,"boss_spawned":before.boss_spawned,"boss_defeated":before.boss_defeated,
                "skills":before.skills.iter().map(|v|serde_json::json!({"id":v.id.name(),"level":v.level,"damage":v.damage,"rarity":v.rarity.label_zh(),"damage_bonus":v.damage_bonus})).collect::<Vec<_>>(),
                "outcome_state_hash":format!("{outcome_state_hash:016x}"),"restart_state_hash":format!("{:016x}",self.simulation.state_hash()),"scene_captures":self.captured,
                "captures_passed":captures_passed,"capture_errors":self.capture_errors,
                "capture_scope":"Engine final LDR scene before terminal passes; benilla effects, stock UI and egui excluded. See full-surface headless and OS captures.",
                "benilla":self.benilla.stats(),
                "motion":self.motion_trace.stats(),
            });
            if let Err(error) = std::fs::write(
                directory.join("native-smoke.json"),
                serde_json::to_vec_pretty(&report).unwrap(),
            ) {
                eprintln!("smoke report save: {error}");
                passed = false;
            }
        }
        SMOKE_STATUS.store(if passed { 1 } else { 2 }, Ordering::Relaxed);
        self.exit = true;
    }
}

// Keep the content-rich client on the heap across the platform event loop and
// handler initialization; Windows' main thread has only a 1 MiB default stack.
impl AppHandler for Box<Game> {
    fn init(engine: &mut Engine, window: &dyn Window) -> Self {
        native(window).set_min_inner_size(Some(winit::dpi::LogicalSize::new(960.0, 640.0)));
        let options = OPTIONS.get().expect("startup options").clone();
        if options.input_lab {
            println!("input_lab=true: native OS-input fixture; no spawns, no combat acceptance");
        }
        let mut simulation = simulation(&options);
        let mut profile_store =
            if options.smoke.is_none() && !options.input_lab && !options.fall_lab {
                Some(
                    options
                        .profile_directory
                        .as_ref()
                        .map_or_else(equipment_profile::ProfileStore::project_default, |path| {
                            equipment_profile::ProfileStore::in_directory(path)
                        }),
                )
            } else {
                None
            };
        let mut profile_warning = None;
        let mut discovered_jewelry = Vec::new();
        let mut class_progress = survivors_core::ClassProgress::new(options.selection.class_id);
        let mut saved_appearance = equipment_profile::AppearanceProfile::default();
        if let Some(store) = &profile_store {
            match store.load_for_class(options.selection.class_id) {
                Ok(loaded) => {
                    class_progress = survivors_core::ClassProgress::from_snapshot(loaded.progress)
                        .expect("validated progress");
                    println!(
                        "profile_identity={}",
                        serde_json::json!({"class":loaded.class_id.raw(),"legacy_migration_pending":loaded.migrated_from_legacy})
                    );
                    discovered_jewelry = loaded.discovered_jewelry;
                    saved_appearance = loaded.appearance;
                    simulation
                        .restore_gear(loaded.profile)
                        .expect("validated equipment profile");
                    simulation
                        .restore_talents(loaded.talents)
                        .expect("validated talent profile");
                    println!("equipment_profile_loaded={}", store.path().display());
                    if loaded.recovered_from_backup {
                        profile_warning =
                            Some("装备存档损坏，已从备份读取；本次进度暂不覆盖原文件。".into());
                        profile_store = None;
                    }
                }
                Err(error) => {
                    profile_warning =
                        Some(format!("装备存档读取失败：{error}。本次不会覆盖存档。"));
                    profile_store = None;
                }
            }
        }
        let saved_progress = class_progress.snapshot();
        let saved_gear = simulation.snapshot().gear;
        let saved_talents = simulation.snapshot().talents.profile;
        let snapshot = simulation.snapshot();
        let mut world =
            SceneView::new(engine, &snapshot, &options).expect("Creating asset-backed scene");
        let (width, height) = engine.size();
        world.resize(engine, width as f32 / height.max(1) as f32);
        let gpu = engine.renderer.wgpu_ctx().expect("Myth GPU");
        let mut ui = UiPass::new(&gpu.device, gpu.surface_view_format, native(window));
        resize_ui(&mut ui, engine, window);
        ui::configure(ui.context());
        let mut survivors_ui = survivors_ui::SurvivorsUi::new(ui.context(), &options.data)
            .expect("survivors UI assets");
        let mut benilla = benilla_view::BenillaView::new(
            &options.data,
            options.package.as_ref().unwrap(),
            engine.size(),
        )
        .expect("Loading pinned benilla UI and effects");
        benilla
            .combat_text
            .install_font(ui.context(), &options.data)
            .expect("original damage font");
        let target_portrait =
            unit_portrait::UnitPortrait::new(engine, options.package.as_ref().unwrap())
                .expect("target portrait");
        benilla
            .ui
            .set_target_portrait(target_portrait.texture_view());
        let mut player_portrait =
            unit_portrait::UnitPortrait::new(engine, options.package.as_ref().unwrap())
                .expect("source player portrait");
        player_portrait.request(Some("mage".into()));
        benilla
            .ui
            .set_player_portrait(player_portrait.texture_view());
        let player_portrait_id = ui.register_native_texture(
            &gpu.device,
            &player_portrait.texture_view(),
            wgpu::FilterMode::Linear,
        );
        survivors_ui.set_portrait(player_portrait_id);
        println!("benilla_boot={}", benilla.stats());
        let character_preview =
            character_preview::CharacterPreview::new(engine, options.package.as_ref().unwrap())
                .expect("live character preview");
        benilla
            .ui
            .set_character_preview(character_preview.texture_view());
        let preview_id = ui.register_native_texture(
            &gpu.device,
            &character_preview.texture_view(),
            wgpu::FilterMode::Linear,
        );
        survivors_ui.set_preview(preview_id);
        survivors_ui.set_class_progress(class_progress.snapshot());
        survivors_ui.set_discoveries(&discovered_jewelry);
        let appearance = appearance_runtime::AppearanceRuntime::new(Arc::clone(
            &options.package.as_ref().unwrap().source,
        ));
        if let Some(directory) = &options.smoke {
            std::fs::create_dir_all(directory).expect("smoke directory");
        }
        let mut audio = match wow_audio::WowAudio::new_with_source(
            Arc::clone(&options.package.as_ref().unwrap().source),
            &options.package.as_ref().unwrap().manifest,
            options.audio_enabled,
        ) {
            Ok(audio) => {
                println!("audio_boot={}", audio.evidence());
                Some(audio)
            }
            Err(error) => {
                eprintln!("Audio unavailable; continuing without sound: {error:#}");
                None
            }
        };
        let directory = options
            .profile_directory
            .clone()
            .or_else(|| options.smoke.as_ref().map(|p| p.join("settings")))
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/profile")
            });
        if let Err(error) = survivors_ui.configure_hud_profile(&directory) {
            profile_warning.get_or_insert(error);
        }
        let mut settings_store = Some(settings::SettingsStore::new(&directory));
        let client_settings = match settings_store.as_ref().unwrap().load() {
            Ok(settings) => settings,
            Err(error) => {
                profile_warning = Some(format!(
                    "选项读取失败：{error}。本次使用默认选项，保留原设置文件。"
                ));
                settings_store = None;
                settings::ClientSettings::default()
            }
        };
        settings_runtime::apply_video(engine, window, &client_settings.video);
        survivors_ui.set_control_hint(client_settings.bindings.movement_hint());
        if let Some(audio) = &mut audio {
            audio.apply_settings(&client_settings.audio);
        }
        let wow_cursor = wow_cursor::WowCursor::new(ui.context(), &options.data, window);
        let loading_ui = map_loading::LoadingUi::new(ui.context(), &options.data);
        println!(
            "menu_initialized_ms={}",
            OPTIONS.get().unwrap().launch_elapsed_ms()
        );
        Box::new(Game {
            simulation,
            profile_store,
            saved_gear,
            saved_talents,
            progress: class_progress,
            saved_progress,
            saved_appearance,
            saved_discoveries: discovered_jewelry.clone(),
            discovered_jewelry,
            profile_warning,
            world,
            ui,
            survivors_ui,
            benilla,
            audio,
            wow_cursor,
            client_settings,
            settings_ui: settings::SettingsUi::default(),
            settings_store,
            character_preview,
            target_portrait,
            player_portrait,
            appearance,
            camera_controls: camera_controls::CameraControls::default(),
            pointer_routing: pointer_routing::PointerRouting::default(),
            locomotion_controls: locomotion_controls::LocomotionControls::default(),
            options,
            phase: Phase::Menu,
            phase_age: 0.0,
            started: Instant::now(),
            exit: false,
            capture_errors: 0,
            captured: BTreeSet::new(),
            pending: None,
            last_log_second: u32::MAX,
            motion_trace: motion_verify::MotionTrace::default(),
            smoke_accumulator: 0.,
            encounter_trace: Vec::new(),
            map_loading: Default::default(),
            loading_ui,
            map_ready_frames: 0,
            world_appearance: None,
            first_frame_logged: false,
            menu_drawn: false,
            menu_frame_logged: false,
            map_fallback: None,
        })
    }

    fn on_event(&mut self, engine: &mut Engine, window: &dyn Window, event: &dyn Any) -> bool {
        let Some(event) = event.downcast_ref::<winit::event::WindowEvent>() else {
            return false;
        };
        self.wow_cursor.event(window, event);
        self.pointer_routing
            .observe_position(event, window.scale_factor());
        if self.map_loading.active {
            self.ui.handle_input(native(window), event);
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            if matches!(
                event,
                winit::event::WindowEvent::Resized(_)
                    | winit::event::WindowEvent::ScaleFactorChanged { .. }
            ) {
                resize_ui(&mut self.ui, engine, window);
                let (w, h) = engine.size();
                self.world.resize(engine, w as f32 / h.max(1) as f32);
            }
            return !matches!(event, winit::event::WindowEvent::CloseRequested);
        }
        if self.settings_ui.is_open() {
            if self.pointer_routing.cancel() {
                self.benilla.ui.on_event(
                    &winit::event::WindowEvent::Focused(false),
                    window.scale_factor() as f64,
                );
            }
            let capturing = self.settings_ui.is_capturing();
            if !(capturing && matches!(event, winit::event::WindowEvent::KeyboardInput { .. })) {
                self.ui.handle_input(native(window), event);
            }
            self.settings_ui.event(event);
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            if matches!(
                event,
                winit::event::WindowEvent::Resized(_)
                    | winit::event::WindowEvent::ScaleFactorChanged { .. }
            ) {
                resize_ui(&mut self.ui, engine, window);
                let (w, h) = engine.size();
                self.world.resize(engine, w as f32 / h.max(1) as f32);
            }
            return !matches!(event, winit::event::WindowEvent::CloseRequested);
        }
        // egui-winit consumes Tab for focus navigation. Gameplay bindings,
        // including a remapped Tab, win when no widget already owns keyboard focus.
        let gameplay_key = matches!(event,
            winit::event::WindowEvent::KeyboardInput { event, .. }
            if matches!(event.physical_key, winit::keyboard::PhysicalKey::Code(code) if self.client_settings.bindings.action(code).is_some())
                && self.simulation.snapshot().phase == Phase::Playing
                && !self.ui.context().egui_wants_keyboard_input());
        let camera_enabled = matches!(
            self.simulation.snapshot().phase,
            Phase::Menu | Phase::Playing
        );
        // The first press owns the whole gesture. A draggable egui HUD can
        // overlap FrameXML, and moving out of its rectangle must not hand the
        // release to a stock button or turn it into a world/camera gesture.
        let route = self.pointer_routing.route(
            event,
            window.scale_factor(),
            &self.benilla.ui.pointer_regions(),
            camera_enabled,
            self.simulation.snapshot().phase == Phase::Playing,
        );
        if route.clear_stock {
            self.benilla.ui.on_event(
                &winit::event::WindowEvent::Focused(false),
                window.scale_factor() as f64,
            );
        }
        let consumed = !gameplay_key && route.egui && self.ui.handle_input(native(window), event);
        if route.stock {
            if let Some(motion) = self
                .pointer_routing
                .stock_pointer_event(event, window.scale_factor())
            {
                self.benilla
                    .ui
                    .on_event(&motion, window.scale_factor() as f64);
            }
        }
        let stock_consumed = route.stock
            && self
                .benilla
                .ui
                .on_event(event, window.scale_factor() as f64);
        let camera_consumed = (route.camera || !camera_enabled)
            && self
                .camera_controls
                .event(event, camera_enabled, window.scale_factor() as f64);
        if let Some(point) = self.camera_controls.take_click() {
            if self.simulation.snapshot().phase == Phase::Playing && !stock_consumed && !consumed {
                let scale = window.scale_factor();
                let target = self.world.pick_enemy(
                    engine,
                    [point.x * scale, point.y * scale],
                    engine.size(),
                );
                self.benilla.ui.select_target(target);
                println!("selected_target={target:?}");
            }
        }
        match event {
            winit::event::WindowEvent::Resized(_)
            | winit::event::WindowEvent::ScaleFactorChanged { .. } => {
                resize_ui(&mut self.ui, engine, window);
                let (width, height) = engine.size();
                self.world
                    .resize(engine, width as f32 / height.max(1) as f32);
            }
            winit::event::WindowEvent::Focused(false) if self.options.smoke.is_none() => {
                if self.simulation.snapshot().phase == Phase::Playing {
                    self.submit(Command::TogglePause);
                }
                self.submit(Command::Move(RuleVec2::ZERO));
                self.camera_controls.cancel();
                self.locomotion_controls.cancel();
            }
            // Egui sees every key, while Myth receives held movement and invalidates it on focus loss.
            winit::event::WindowEvent::KeyboardInput { event, .. } => {
                let s = self.simulation.snapshot();
                self.locomotion_controls.sync_run(s.run_id);
                if let winit::keyboard::PhysicalKey::Code(code) = event.physical_key {
                    let action = self.client_settings.bindings.action(code);
                    if action == Some(settings::Action::NextTarget)
                        && event.state == winit::event::ElementState::Pressed
                        && !event.repeat
                        && s.phase == Phase::Playing
                        && !consumed
                        && !stock_consumed
                        && !self.ui.context().egui_wants_keyboard_input()
                    {
                        let mut enemies =
                            s.enemies.iter().filter(|e| e.hp > 0.).collect::<Vec<_>>();
                        enemies.sort_by(|a, b| {
                            (a.position - s.hero.position)
                                .length_squared()
                                .total_cmp(&(b.position - s.hero.position).length_squared())
                        });
                        let current = self.benilla.ui.selected_target();
                        let next = enemies
                            .iter()
                            .position(|e| Some(e.id) == current)
                            .map_or(0, |i| i + 1);
                        let selected = if enemies.is_empty() {
                            None
                        } else {
                            Some(enemies[next % enemies.len()].id)
                        };
                        self.benilla.ui.select_target(selected);
                        println!("selected_target={selected:?}");
                        return true;
                    }
                    if self.locomotion_controls.key_bound(
                        code,
                        event.state,
                        event.repeat,
                        s.phase == Phase::Playing && !consumed && !stock_consumed,
                        &self.client_settings.bindings,
                    ) {
                        // The encounter gate consumes a valid movement press edge.
                        // A press and release may both precede the next rendered
                        // frame; sampling only held keys would lose that intent.
                        if s.phase == Phase::Playing
                            && s.waiting_for_movement
                            && event.state == winit::event::ElementState::Pressed
                            && !event.repeat
                            && !consumed
                            && !stock_consumed
                        {
                            let input = self.locomotion_controls.movement(
                                self.camera_controls.mouse_look(),
                                self.camera_controls.dual_button_forward(),
                                self.world.camera_facing_yaw(),
                            );
                            if input.forward != 0. || input.strafe != 0. {
                                self.submit(Command::Locomotion(input));
                            }
                        }
                        return true;
                    }
                    if event.state == winit::event::ElementState::Pressed
                        && !event.repeat
                        && !consumed
                        && !stock_consumed
                    {
                        match action {
                            Some(settings::Action::Character) if s.phase == Phase::Playing => {
                                self.benilla.ui.toggle_character()
                            }
                            Some(settings::Action::Character) if s.phase == Phase::Menu => {
                                self.survivors_ui.open_armory(0)
                            }
                            Some(settings::Action::Talents) if s.phase == Phase::Playing => {
                                self.submit(Command::TogglePause);
                                self.survivors_ui.open_run_talents();
                            }
                            Some(settings::Action::Talents) if s.phase == Phase::Menu => {
                                self.survivors_ui.open_armory(4)
                            }
                            Some(settings::Action::ResetCamera) if camera_enabled => {
                                self.camera_controls.reset()
                            }
                            _ => return false,
                        }
                        return true;
                    }
                }
                return false;
            }
            _ => {}
        }
        consumed || stock_consumed || camera_consumed || route.ui_owned
    }

    fn update(&mut self, engine: &mut Engine, window: &dyn Window, frame: &FrameState) {
        self.sync_appearance(engine);
        self.finish_capture(engine);
        if self.update_map_loading(engine, window, frame.dt) {
            return;
        }
        if let Some(error) = self.world.error(engine) {
            eprintln!("WoW asset loading failed: {error}");
            SMOKE_STATUS.store(2, Ordering::Relaxed);
            self.exit = true;
            return;
        }
        if !self.world.ready(engine) {
            let snapshot = self.simulation.snapshot();
            self.world.sync(engine, &snapshot, &[], 0.0);
            let input = self.ui.begin_frame(native(window));
            let (_, output) = input.run(|root| {
                root.centered_and_justified(|ui| {
                    ui.heading("正在准备角色与界面…");
                });
            });
            self.ui.end_frame(native(window), output);
            if self.started.elapsed().as_secs_f32() > 90.0 {
                eprintln!("Asset loading timed out");
                SMOKE_STATUS.store(2, Ordering::Relaxed);
                self.exit = true;
            }
            return;
        }
        if self.benilla.ui.take_panel_request().as_deref() == Some("talents") {
            if self.simulation.snapshot().phase == Phase::Playing {
                self.submit(Command::TogglePause);
                self.survivors_ui.open_run_talents();
            } else if self.simulation.snapshot().phase == Phase::Menu {
                self.survivors_ui.open_armory(4);
            }
        }
        let before = self.simulation.snapshot();
        self.locomotion_controls.sync_run(before.run_id);
        if before.phase != Phase::Playing {
            self.locomotion_controls.cancel();
        }
        if before.phase != self.phase {
            self.phase = before.phase;
            self.phase_age = 0.0;
        }
        self.phase_age += frame.dt;
        let camera_action = if matches!(before.phase, Phase::Menu | Phase::Playing)
            && !self.settings_ui.is_open()
        {
            let action = settings_runtime::camera_input(
                self.camera_controls.take(),
                &self.client_settings.camera,
            );
            self.world.camera_input(action);
            (action != camera::CameraInput::default()).then_some(action)
        } else {
            self.camera_controls.cancel();
            None
        };
        let smoke = self.options.smoke.is_some();
        let mut locomotion_input_changed = false;
        if smoke {
            let label = match before.phase {
                Phase::Menu => "menu",
                Phase::LevelUp => "upgrade",
                Phase::Won => "victory",
                Phase::Lost => "defeat",
                _ => "",
            };
            if self.phase_age > 0.16 && !label.is_empty() {
                self.capture_scene(engine, label);
            }
            if before.phase == Phase::Playing && before.elapsed > 15.0 {
                self.capture_scene(engine, "combat");
            }
            if before.enemies.iter().any(|enemy| enemy.boss) {
                self.capture_scene(engine, "boss");
                for boss in &before.bosses {
                    if boss.spawned && !boss.defeated {
                        self.capture_scene(engine, &format!("boss-{}", boss.id.key()));
                    }
                }
            }
            match before.phase {
                Phase::Menu if self.phase_age > 1.0 => verify::autopilot(&mut self.simulation),
                Phase::Playing => verify::autopilot(&mut self.simulation),
                Phase::LevelUp | Phase::EquipmentChoice if self.phase_age > 0.35 => {
                    verify::autopilot(&mut self.simulation)
                }
                Phase::Won | Phase::Lost if self.phase_age > 0.8 && self.pending.is_none() => {
                    self.finish_smoke(before.phase == Phase::Won)
                }
                _ => {}
            }
            if (before.elapsed >= 1800.
                || self.started.elapsed().as_secs_f32()
                    > (before.victory_seconds + 900.) / self.options.smoke_speed + 240.)
                && !self.exit
            {
                self.finish_smoke(false);
            }
        } else if before.phase == Phase::Playing {
            let input = self.locomotion_controls.movement(
                self.camera_controls.mouse_look(),
                self.camera_controls.dual_button_forward(),
                self.world.camera_facing_yaw(),
            );
            self.submit(Command::Locomotion(input));
            if self.locomotion_controls.take_jump() && !before.hero.jump.airborne {
                self.submit(Command::Jump);
            }
            let old = before.hero.locomotion;
            if (
                input.forward,
                input.strafe,
                input.turn,
                input.walking,
                input.facing.is_some(),
            ) != (
                old.forward,
                old.strafe,
                old.turn,
                old.walking,
                old.turning && old.turn == 0.,
            ) {
                locomotion_input_changed = true;
                println!("locomotion_input={}", locomotion_verify::input_json(input));
            }
        }
        if smoke && self.simulation.snapshot().phase == Phase::Playing {
            // Accelerated validation still submits ordinary input before every
            // fixed step; no encounter timestamps or damage are skipped/patched.
            self.smoke_accumulator += (frame.dt * self.options.smoke_speed).min(0.25);
            while self.smoke_accumulator >= survivors_core::FIXED_DT {
                locomotion_verify::autopilot(&mut self.simulation);
                self.simulation.step(survivors_core::FIXED_DT);
                self.smoke_accumulator -= survivors_core::FIXED_DT;
                if self.simulation.snapshot().phase != Phase::Playing {
                    self.smoke_accumulator = 0.;
                    break;
                }
            }
        } else {
            self.smoke_accumulator = 0.;
            self.simulation.step(frame.dt);
        }
        let snapshot = self.simulation.snapshot();
        let events = self.simulation.drain_events();
        for event in &events {
            match event {
                survivors_core::Event::BossSpawned { boss_id, .. } => {
                    self.encounter_trace.push(serde_json::json!({"event":"spawn","id":boss_id.original_id(),"name":boss_id.name(),"observed_seconds":snapshot.elapsed}));
                }
                survivors_core::Event::EnemyDied {
                    boss_id: Some(boss),
                    ..
                } => {
                    self.encounter_trace.push(serde_json::json!({"event":"defeated","id":boss.original_id(),"name":boss.name(),"observed_seconds":snapshot.elapsed}));
                }
                _ => {}
            }
        }
        let presentation_dt = if smoke {
            (snapshot.elapsed - before.elapsed).max(0.)
        } else {
            frame.dt
        };
        self.survivors_ui
            .observe_events(&snapshot, &events, presentation_dt);
        if before.phase == Phase::Playing
            && snapshot.run_id == before.run_id
            && !self.camera_controls.dragging()
            && snapshot.hero.locomotion.turn != 0.
        {
            let delta = locomotion_verify::wrap(
                snapshot.hero.locomotion.facing - before.hero.locomotion.facing,
            );
            self.world.turn_camera(delta);
        }
        self.motion_trace.record(&snapshot, &events);
        self.world.camera_follow(camera::CameraFollowInput {
            facing: snapshot.hero.locomotion.facing,
            command: self.locomotion_controls.camera_command()
                | self.camera_controls.follow_command(),
            look_held: self.camera_controls.dragging(),
            enabled: snapshot.phase == Phase::Playing && self.client_settings.camera.auto_follow,
        });
        self.world.sync(engine, &snapshot, &events, presentation_dt);
        if let Some(audio) = &mut self.audio {
            let (eye, target, _) = self.world.view_frame(engine);
            let orientation = Quat::from_mat4(&Mat4::look_at_rh(eye, target, Vec3::Y).inverse());
            // Hero-centered listener, oriented with the freely orbiting camera.
            audio.sync(
                &snapshot,
                &events,
                presentation_dt,
                [
                    snapshot.hero.position.x,
                    snapshot.hero.ground_y + 1.6,
                    snapshot.hero.position.z,
                ],
                orientation.to_array(),
            );
        }
        if locomotion_input_changed {
            println!(
                "locomotion_state={}",
                serde_json::json!({
                "time":snapshot.elapsed,"position":[snapshot.hero.position.x,snapshot.hero.position.z],
                "rules":locomotion_verify::snapshot(&snapshot),"camera":self.world.stats()["camera"]})
            );
        }
        self.benilla
            .queue(&snapshot, &events, presentation_dt, engine.size());
        // Drain even if audio initialization failed: FrameXML queues belong to
        // this frame and must never accumulate or replay after a later action.
        let sounds = self.benilla.ui.take_sounds();
        let music = self.benilla.ui.take_music();
        if let Some(audio) = &mut self.audio {
            audio.ui_requests(sounds);
            audio.music_requests(music);
        }
        if let Some(action) = camera_action {
            println!(
                "camera_input={} camera={} phase={:?} hero=({:.3},{:.3})",
                serde_json::json!({"drag_pixels":action.drag_pixels,"zoom_steps":action.zoom_steps,"reset":action.reset}),
                self.world.stats()["camera"],
                snapshot.phase,
                snapshot.hero.position.x,
                snapshot.hero.position.z
            );
        }
        self.survivors_ui
            .set_character_rect(self.benilla.ui.character_rect().map(|r| {
                myth::egui::egui::Rect::from_min_max(
                    r.min / window.scale_factor(),
                    r.max / window.scale_factor(),
                )
            }));
        let input = self.ui.begin_frame(native(window));
        let ((mut intent, settings_intent), output) =
            input.run(|root| {
                self.benilla
                    .draw_combat_text(root.ctx(), engine, &self.world);
                let (mut intent, settings_intent) = if self.settings_ui.is_open() {
                    (
                        ui::Intent {
                            pointer_regions: vec![root.ctx().content_rect()],
                            ..Default::default()
                        },
                        self.settings_ui.draw(root.ctx()),
                    )
                } else {
                    (
                        self.survivors_ui.draw(root, &snapshot),
                        settings::SettingsIntent::default(),
                    )
                };
                if let Some(error) = self
                    .appearance
                    .error()
                    .or(self.world.mage_appearance_error())
                {
                    if let Some(response) =
                        myth::egui::egui::Window::new("角色外观加载提示").show(root.ctx(), |ui| {
                            ui.label(error);
                        })
                    {
                        intent.pointer_regions.push(response.response.rect);
                    }
                }
                if let Some(warning) = &self.profile_warning {
                    if let Some(window) =
                        myth::egui::egui::Window::new("本机设置与存档提示").show(root.ctx(), |ui| {
                            ui.label(warning);
                        })
                    {
                        intent.pointer_regions.push(window.response.rect);
                    }
                }
                let scale = window.scale_factor().max(0.01);
                let mut regions = intent.pointer_regions.clone();
                if self.pointer_routing.ui_captured() {
                    regions.push(root.ctx().content_rect());
                }
                regions.extend(
                    self.benilla.ui.pointer_regions().into_iter().map(|r| {
                        myth::egui::egui::Rect::from_min_max(r.min / scale, r.max / scale)
                    }),
                );
                self.wow_cursor.draw(
                    root.ctx(),
                    &snapshot,
                    &self.world,
                    engine,
                    &regions,
                    self.camera_controls.dragging(),
                );
                (intent, settings_intent)
            });
        self.ui.end_frame(native(window), output);
        self.menu_drawn = snapshot.phase == Phase::Menu;
        self.wow_cursor.finish_frame(window);
        self.world.update_interaction_feedback(
            engine,
            &snapshot,
            self.wow_cursor.hovered(),
            self.benilla.ui.selected_target(),
        );
        if let Err(error) = self.survivors_ui.persist_hud_layout() {
            self.profile_warning.get_or_insert(error);
        }
        intent.resolve_modal_priority();
        if let Some(settings) = settings_intent.apply {
            let result = self
                .settings_store
                .as_ref()
                .ok_or_else(|| "当前设置文件读取失败，为保留原文件，本次不能覆盖。".to_string())
                .and_then(|store| store.save(&settings));
            if result.is_ok() {
                settings_runtime::apply_video(engine, window, &settings.video);
                if let Some(audio) = &mut self.audio {
                    audio.apply_settings(&settings.audio);
                }
                self.locomotion_controls.cancel();
                self.camera_controls.cancel();
                self.client_settings = settings;
                self.survivors_ui
                    .set_control_hint(self.client_settings.bindings.movement_hint());
                println!("client_settings_applied={:?}", self.client_settings);
            }
            self.settings_ui.apply_result(result);
        } else if settings_intent.close {
            self.settings_ui.dismiss();
            println!("client_settings_cancelled=true");
        }
        if let Some(tab) = intent.open_armory {
            self.survivors_ui.open_armory(tab);
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
        }
        if intent.open_settings {
            if self.simulation.snapshot().phase == Phase::Playing {
                self.submit(Command::TogglePause);
            }
            self.settings_ui.open(&self.client_settings);
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            println!("client_settings_opened=true");
        }
        self.pointer_routing
            .set_egui_regions(intent.pointer_regions.clone());
        let mut regions = intent.pointer_regions;
        {
            let benilla = &self.benilla;
            let scale = window.scale_factor().max(0.01);
            regions.extend(
                benilla
                    .ui
                    .pointer_regions()
                    .into_iter()
                    .map(|r| myth::egui::egui::Rect::from_min_max(r.min / scale, r.max / scale)),
            );
        }
        self.camera_controls.set_regions(regions);
        if let Some(command) = intent.choice_acknowledgement {
            let current = self.simulation.snapshot();
            let stamp = match command {
                Command::ChooseUpgrade {
                    index,
                    offer_revision,
                } => current
                    .offer
                    .as_ref()
                    .filter(|o| o.revision == offer_revision && index < o.choices.len())
                    .map(|_| (offer_revision, false)),
                Command::ChooseEquipment { index, revision } => current
                    .equipment
                    .offer
                    .as_ref()
                    .filter(|o| o.revision == revision && index < o.choices.len())
                    .map(|_| (revision, true)),
                _ => None,
            };
            if let (Some((revision, equipment)), Some(audio)) = (stamp, &mut self.audio) {
                audio.choice_pressed(current.run_id, revision, equipment);
            }
        }
        if intent.select_class.is_some() || intent.select_region.is_some() {
            if let Err(error) = self.select_content(intent.select_class, intent.select_region) {
                self.profile_warning = Some(error);
            }
        }
        if let Some(command) = intent.command {
            let before_ui = self.simulation.snapshot();
            let name = format!("{command:?}");
            self.submit(command);
            let after = self.simulation.snapshot();
            println!(
                "survivors_ui_input={}",
                serde_json::json!({"command":name,"before_phase":format!("{:?}",before_ui.phase),"after_phase":format!("{:?}",after.phase),"before_revision":before_ui.offer.as_ref().map(|o|o.revision),"after_revision":after.offer.as_ref().map(|o|o.revision),"rerolls":after.rerolls_remaining,"layout":self.survivors_ui.stats()})
            );
        }
        let gear = self.simulation.snapshot().gear;
        let talents = self.simulation.snapshot().talents.profile;
        // Original Game+0x6a8 drains every generated offer into Profile.seen.
        // Record both the drawn offer and any newly rerolled one, independently of selection.
        for equipment in [&snapshot.equipment, &self.simulation.snapshot().equipment] {
            let offered = equipment
                .offer
                .iter()
                .flat_map(|o| o.choices.iter().map(|c| c.id));
            for id in equipment.items.iter().map(|i| i.id).chain(offered) {
                if !self.discovered_jewelry.contains(&id) {
                    self.discovered_jewelry.push(id);
                }
            }
        }
        if events
            .iter()
            .any(|event| matches!(event, survivors_core::Event::RunEnded { won: true }))
        {
            if let Err(error) = self.progress.record_victory(snapshot.region_id) {
                self.profile_warning = Some(format!("区域进度未能更新：{error:?}"));
            }
        }
        self.survivors_ui
            .set_class_progress(self.progress.snapshot());
        self.survivors_ui.set_discoveries(&self.discovered_jewelry);
        if self.progress.snapshot() != self.saved_progress
            || gear != self.saved_gear
            || talents != self.saved_talents
            || self.discovered_jewelry != self.saved_discoveries
        {
            if let Some(store) = &self.profile_store {
                if let Err(error) = store.save_for_class_progress(
                    self.options.selection.class_id,
                    &gear,
                    &talents,
                    &self.saved_appearance,
                    &self.discovered_jewelry,
                    &self.progress.snapshot(),
                ) {
                    eprintln!("equipment_profile_save_failed={error}");
                    self.profile_warning = Some(format!(
                        "装备进度保存失败：{error}。请保留游戏窗口以免丢失本次进度。"
                    ));
                } else {
                    self.saved_progress = self.progress.snapshot();
                    self.saved_gear = gear;
                    self.saved_talents = talents;
                    self.saved_discoveries = self.discovered_jewelry.clone();
                }
            }
        }
        self.exit |= intent.quit;
        let second = snapshot.elapsed as u32;
        if second / 10 != self.last_log_second / 10 || snapshot.phase != before.phase {
            println!(
                "phase={:?} t={:.2} level={} hp={:.1} kills={} enemies={} x={:.2} z={:.2} hash={:016x}",
                snapshot.phase,
                snapshot.elapsed,
                snapshot.hero.level,
                snapshot.hero.hp,
                snapshot.kills,
                snapshot.enemies.len(),
                snapshot.hero.position.x,
                snapshot.hero.position.z,
                self.simulation.state_hash()
            );
            self.last_log_second = second;
        }
    }

    fn render(&mut self, engine: &mut Engine, _window: &dyn Window) {
        self.benilla.after_animation(engine, &self.world);
        // Always drain; disabling audio must not queue stale attacks for later.
        let cast_events = self.world.drain_hero_cast_events(engine);
        if let Some(audio) = &mut self.audio {
            let snapshot = self.simulation.snapshot();
            for event in cast_events {
                if let Some(position) =
                    self.world
                        .hero_sound_event_point(engine, event.bone, event.offset)
                {
                    audio.animation_event(
                        &snapshot,
                        event.attack_id,
                        event.instance,
                        event.ident,
                        position,
                    );
                }
            }
            if let Some((clip, time)) = self.world.hero_animation_sample(engine) {
                audio.animation_sample(&snapshot, clip, time, |bone, offset| {
                    self.world.hero_sound_event_point(engine, bone, offset)
                });
            }
        }
        self.target_portrait.request(
            self.benilla
                .ui
                .selected_target()
                .and_then(|id| self.world.enemy_portrait_role(id)),
        );
        self.target_portrait.render(engine);
        self.benilla
            .ui
            .set_target_portrait_ready(self.target_portrait.ready());
        self.player_portrait
            .request(Some(class_presentation::player_portrait_role(
                &self.simulation.snapshot(),
            )));
        self.player_portrait.render(engine);
        self.benilla
            .ui
            .set_player_portrait_ready(self.player_portrait.ready());
        if self.survivors_ui.preview_visible() || !self.character_preview.ready() {
            let rotation = if self.benilla.ui.character_rect().is_some() {
                self.benilla.ui.character_facing()
            } else {
                self.survivors_ui.preview_rotation()
            };
            self.character_preview.render(engine, rotation, 1. / 60.);
        }
        let Some(composer) = engine.compose_frame() else {
            return;
        };
        self.ui
            .resolve_textures(composer.device(), composer.resource_manager());
        let ui = &mut self.ui;
        let benilla = &mut self.benilla;
        let world = &self.world;
        composer
            .add_custom_pass(HookStage::BeforePostProcess, move |graph, bb| {
                world.wire_haze(graph, bb)
            })
            .add_custom_pass(HookStage::AfterPostProcess, move |graph, blackboard| {
                let blackboard = benilla.wire(graph, blackboard);
                let surface_out = graph.add_pass("Survivors HUD", |builder| {
                    let target =
                        builder.mutate_texture(blackboard.surface_out, "Survivors HUD Output");
                    (
                        UiPassNode {
                            pass: ui,
                            target_tex: target,
                        },
                        target,
                    )
                });
                GraphBlackboard {
                    surface_out,
                    ..blackboard
                }
            })
            .render();
        if !self.first_frame_logged {
            println!(
                "first_surface_frame_ms={}",
                self.options.launch_elapsed_ms()
            );
            self.first_frame_logged = true;
        }
        if self.menu_drawn && !self.menu_frame_logged {
            println!("menu_first_frame_ms={}", self.options.launch_elapsed_ms());
            self.menu_frame_logged = true;
        }
    }

    fn should_exit(&self) -> bool {
        self.exit
    }
}

fn capture(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let capture_show_helmet = options
        .profile_directory
        .as_ref()
        .map(|path| settings::SettingsStore::new(path).load())
        .transpose()?
        .unwrap_or_default()
        .show_helmet;
    let path = options.capture.as_ref().unwrap();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut simulation = simulation(options);
    // A ready capture can exercise actual, legally restored class talents and
    // forms without inventing a second presentation-only player state. Only an
    // explicit isolated profile directory is read, and captures never save it.
    if options.capture_ui.as_deref() == Some("ready") {
        if let Some(directory) = &options.profile_directory {
            let loaded = equipment_profile::ProfileStore::in_directory(directory)
                .load_for_class(options.selection.class_id)?;
            simulation.restore_gear(loaded.profile)?;
            simulation.restore_talents(loaded.talents)?;
        }
    }
    let mut engine = Engine::new(RendererInitConfig::default(), renderer_settings());
    pollster::block_on(engine.init_headless(options.size.0, options.size.1, None))?;
    let mut world = SceneView::new(&mut engine, &simulation.snapshot(), options)?;
    let mut benilla = if options.inspect.is_none() {
        Some(benilla_view::BenillaView::new(
            &options.data,
            options.package.as_ref().unwrap(),
            options.size,
        )?)
    } else {
        None
    };
    // Asset inspections must expose the inspected model without a Menu overlay.
    let mut capture_ui = options
        .inspect
        .is_none()
        .then(|| capture_ui::CaptureUi::new(&engine, options.size));
    let mut survivors_ui = if let Some(ui) = &capture_ui {
        ui::configure(&ui.context);
        let game_ui = survivors_ui::SurvivorsUi::new(&ui.context, &options.data)?;
        if let Some(view) = &mut benilla {
            view.combat_text.install_font(&ui.context, &options.data)?;
        }
        Some(game_ui)
    } else {
        None
    };
    let loading_preview = capture_ui
        .as_ref()
        .filter(|_| options.capture_ui.as_deref() == Some("loading"))
        .map(|ui| {
            let mut progress = map_loading::MapLoading::preview(options.selection.region_id);
            progress.progress = Some(wow_assets::RegionLoadProgress {
                stage: "terrain_near_atlas",
                completed: 2048,
                total: 4096,
            });
            (
                map_loading::LoadingUi::new(&ui.context, &options.data),
                progress,
            )
        });
    let mut target_portrait = if let Some(view) = &mut benilla {
        let portrait =
            unit_portrait::UnitPortrait::new(&engine, options.package.as_ref().unwrap())?;
        view.ui.set_target_portrait(portrait.texture_view());
        Some(portrait)
    } else {
        None
    };
    let mut player_portrait = if let Some(view) = &mut benilla {
        let mut portrait =
            unit_portrait::UnitPortrait::new(&engine, options.package.as_ref().unwrap())?;
        portrait.request(Some("mage".into()));
        view.ui.set_player_portrait(portrait.texture_view());
        if let (Some(ui), Some(game_ui)) = (&mut capture_ui, &mut survivors_ui) {
            let id = ui.register_preview(&engine, &portrait.texture_view());
            game_ui.set_portrait(id);
        }
        Some(portrait)
    } else {
        None
    };
    let mut initial_appearance_key = None;
    if options.inspect.is_none() {
        let appearance = options
            .package
            .as_ref()
            .unwrap()
            .source
            .character_appearance(
                options.selection.class_id.raw(),
                myth_wow_assets::MageAppearanceRequest {
                    display_ids: simulation
                        .snapshot()
                        .gear
                        .equipped
                        .map(|id| id.map_or(0, |id| id.definition().display_id)),
                    weapon_sheathed: class_presentation::weapon_sheathed(
                        options.selection.class_id,
                    ),
                    show_helmet: capture_show_helmet,
                },
            )?;
        world.queue_mage_appearance(&engine, &appearance)?;
        if let Some(portrait) = &mut player_portrait {
            portrait.queue_mage_appearance(&engine, &appearance)?;
        }
        initial_appearance_key = Some(appearance.key.clone());
    }
    world.resize(&mut engine, options.size.0 as f32 / options.size.1 as f32);
    let loading = Instant::now();
    loop {
        world.sync(&mut engine, &simulation.snapshot(), &[], 0.0);
        engine.update(0.0);
        if let Some(error) = world.error(&engine) {
            return Err(error.into());
        }
        if !engine.render_active_scene() {
            return Err("Myth scene render failed".into());
        }
        if let Some(error) = world.mage_appearance_error() {
            return Err(error.into());
        }
        if world.ready(&engine)
            && initial_appearance_key
                .as_deref()
                .is_none_or(|key| world.mage_appearance_key() == Some(key))
        {
            break;
        }
        if loading.elapsed().as_secs() > 90 {
            return Err("Asset loading timeout".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut preview_state = None;
    let mut character_preview = if matches!(
        options.capture_ui.as_deref(),
        Some(
            "menu"
                | "armory"
                | "armory-profile"
                | "talents"
                | "character"
                | "collection"
                | "drops"
                | "codex"
        )
    ) {
        let preview =
            character_preview::CharacterPreview::new(&engine, options.package.as_ref().unwrap())?;
        benilla
            .as_mut()
            .unwrap()
            .ui
            .set_character_preview(preview.texture_view());
        let id = capture_ui
            .as_mut()
            .unwrap()
            .register_preview(&engine, &preview.texture_view());
        survivors_ui.as_mut().unwrap().set_preview(id);
        Some(preview)
    } else {
        None
    };
    if matches!(
        options.capture_ui.as_deref(),
        Some(
            "menu"
                | "armory"
                | "armory-profile"
                | "talents"
                | "character"
                | "victory"
                | "collection"
                | "drops"
                | "codex"
        )
    ) {
        if options.capture_ui.as_deref() != Some("menu") {
            // Explicit presentation fixtures, never restored into the user's profile.
            let owned = (0..options.selection.class_id.gear_slot_count())
                .filter_map(|s| {
                    survivors_core::GearId::from_parts_for_class(
                        options.selection.class_id,
                        s,
                        if s < 2 { 1 } else { 0 },
                    )
                })
                .collect::<Vec<_>>();
            simulation.restore_gear(survivors_core::GearProfileSnapshot {
                equipped: std::array::from_fn(|i| owned.get(i).copied()),
                owned,
            })?;
            let mut profile = survivors_core::TalentProfile::from_snapshot(
                survivors_core::TalentProfileSnapshot {
                    total_xp: (0..34).map(|i| 80 + 15 * i).sum::<u32>() + 339,
                    ..survivors_core::TalentProfileSnapshot::for_class(options.selection.class_id)
                },
            )
            .unwrap();
            if options.selection.class_id == survivors_core::ClassId::Mage {
                for (index, rank) in [
                    (1, 5),
                    (13, 5),
                    (14, 5),
                    (15, 2),
                    (17, 1),
                    (18, 2),
                    (19, 2),
                    (20, 3),
                    (21, 1),
                    (22, 5),
                    (24, 1),
                ] {
                    for _ in 0..rank {
                        profile.learn(index).unwrap();
                    }
                }
            } else {
                // A legal first-row Warrior allocation, using the same commands as the UI.
                for index in [0, 1, 13, 14, 26, 27] {
                    for _ in 0..5 {
                        if profile.learn(index).is_err() {
                            break;
                        }
                    }
                }
            }
            simulation.restore_talents(profile.snapshot())?;
        }
        if options.capture_ui.as_deref() == Some("armory-profile")
            || (options.capture_ui.as_deref() == Some("menu")
                && options.profile_directory.is_some())
        {
            let directory = options
                .profile_directory
                .as_ref()
                .ok_or("armory-profile capture requires an explicit --profile-dir")?;
            let saved = equipment_profile::ProfileStore::in_directory(directory)
                .load_for_class(options.selection.class_id)?;
            survivors_ui
                .as_mut()
                .unwrap()
                .set_class_progress(saved.progress.clone());
            simulation.restore_gear(saved.profile)?;
            simulation.restore_talents(saved.talents)?;
        }
        if let Some(preview) = &mut character_preview {
            let display_ids = simulation
                .snapshot()
                .gear
                .equipped
                .map(|id| id.map_or(0, |v| v.definition().display_id));
            let request = myth_wow_assets::MageAppearanceRequest {
                display_ids,
                weapon_sheathed: false,
                show_helmet: capture_show_helmet,
            };
            let appearance = options
                .package
                .as_ref()
                .unwrap()
                .source
                .character_appearance(options.selection.class_id.raw(), request)?;
            preview.queue_appearance(&engine, &appearance)?;
            let world_appearance = options
                .package
                .as_ref()
                .unwrap()
                .source
                .character_appearance(
                    options.selection.class_id.raw(),
                    myth_wow_assets::MageAppearanceRequest {
                        display_ids,
                        weapon_sheathed: class_presentation::weapon_sheathed(
                            options.selection.class_id,
                        ),
                        show_helmet: capture_show_helmet,
                    },
                )?;
            world.queue_mage_appearance(&engine, &world_appearance)?;
            if let Some(portrait) = &mut player_portrait {
                portrait.queue_mage_appearance(&engine, &world_appearance)?;
            }
            let loading = Instant::now();
            while !preview.ready()
                || world.mage_appearance_key() != Some(world_appearance.key.as_str())
            {
                engine.update(0.);
                world.sync(&mut engine, &simulation.snapshot(), &[], 0.);
                preview.render(&engine, 0.4, 1. / 60.);
                if let Some(error) = world.mage_appearance_error() {
                    return Err(error.into());
                }
                if loading.elapsed().as_secs() > 60 {
                    return Err("appearance fixture load timed out".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        if matches!(options.capture_ui.as_deref(), Some("character" | "victory")) {
            simulation.command(Command::Start)?;
        }
        let mut state = simulation.snapshot();
        if options.capture_ui.as_deref() == Some("victory") {
            state.phase = Phase::Won;
            state.elapsed = 964.;
            state.kills = 5770;
            state.hero.level = 53;
            state.damage_done = 12_870_012.;
            state.guardians.kills = 18;
            state.loot.gold_earned = 5513;
            state.loot.caches_opened = 14;
            state.loot.gear_drops = [0, 1, 2]
                .into_iter()
                .filter_map(|s| {
                    survivors_core::GearId::from_parts_for_class(options.selection.class_id, s, 0)
                })
                .collect();
            state.result = Some(survivors_core::RunResult {
                won: true,
                elapsed: 964.,
                level: 53,
                kills: 5770,
                damage_done: 12_870_012.,
                damage_taken: 1414.,
                elite_kills: 40,
                guardian_kills: 18,
                gold_earned: 5513,
                caches_opened: 14,
                gear_drops: state.loot.gear_drops.clone(),
                new_gear_drops: vec![],
                boss_defeated: true,
                bosses_defeated: 5,
                bosses_total: 5,
            });
            state.talents.settlement = Some(survivors_core::TalentSettlement {
                points_before: 32,
                points_after: 34,
                points_gained: 2,
                ..survivors_core::TalentSettlement::from_run(964., 5770, 5, true, 1., 0)
            });
            for boss in &mut state.bosses {
                boss.spawned = true;
                boss.defeated = true;
            }
        }
        world.sync(&mut engine, &state, &[], 0.);
        engine.update(0.);
        if let Some(view) = &mut benilla {
            view.queue(&state, &[], 0., options.size);
            view.after_animation(&engine, &world);
            if options.capture_ui.as_deref() == Some("character") {
                view.ui.toggle_character();
                survivors_ui
                    .as_mut()
                    .unwrap()
                    .set_character_rect(view.ui.character_rect());
                view.ui.update(&state, 0., options.size);
            }
        }
        if matches!(
            options.capture_ui.as_deref(),
            Some("armory" | "armory-profile" | "talents" | "collection" | "drops" | "codex")
        ) {
            survivors_ui
                .as_mut()
                .unwrap()
                .open_armory(match options.capture_ui.as_deref() {
                    Some("talents") => 4,
                    Some("collection") => 1,
                    Some("drops") => 2,
                    Some("codex") => 3,
                    _ => 0,
                });
        }
        if let Some(preview) = &mut character_preview {
            for _ in 0..4 {
                preview.render(&engine, 0.4, 1. / 60.);
            }
        }
        preview_state = Some(state);
    } else if let Some(role) = &options.inspect {
        world.inspect(&mut engine, role, &options.pose, options.pose_time)?;
    } else if let Some(skill) = options.effect {
        if benilla.is_none() {
            return Err("--effect cannot be combined with --inspect".into());
        }
        simulation.command(Command::Start)?;
        let base = simulation.snapshot();
        let frames = (options.capture_seconds * 60.).round() as usize;
        for frame in 0..=frames {
            let (state, events) = benilla_effects::preview_step(&base, skill, frame as f32 / 60.);
            world.sync(&mut engine, &state, &events, survivors_core::FIXED_DT);
            engine.update(survivors_core::FIXED_DT);
            if let Some(benilla) = &mut benilla {
                benilla.queue(&state, &events, survivors_core::FIXED_DT, options.size);
                benilla.after_animation(&engine, &world);
            }
            // Silent capture consumes the same one-shot pose queue as native render.
            world.drain_hero_cast_events(&engine);
            preview_state = Some(state);
        }
    } else if matches!(
        options.capture_ui.as_deref(),
        Some("guardian" | "bosscast" | "castfx")
    ) {
        simulation.command(Command::Start)?;
        simulation.command(Command::Move(RuleVec2::new(1., 0.)))?;
        for _ in 0..120 {
            simulation.step(survivors_core::FIXED_DT);
        }
        let mut state = simulation.snapshot();
        state.phase = Phase::Playing;
        let mut enemy = state
            .enemies
            .first()
            .ok_or("guardian fixture needs source spawn")?
            .clone();
        enemy.archetype_id = 609;
        enemy.elite = true;
        enemy.hp = 2400.;
        enemy.max_hp = 4000.;
        enemy.position = state.hero.position + RuleVec2::new(0., -9.);
        state.guardians.lairs = vec![survivors_core::GuardianLairSnapshot {
            index: 0,
            archetype_id: 609,
            position: enemy.position,
            entity_id: Some(enemy.id),
            status: survivors_core::GuardianStatus::Awake,
            respawn_seconds: 0.,
            casting_remaining: 0.,
        }];
        state.enemies = vec![enemy.clone()];
        if matches!(options.capture_ui.as_deref(), Some("bosscast" | "castfx")) {
            let fire = options.capture_ui.as_deref() == Some("castfx");
            state.enemy_hazards = vec![survivors_core::EnemyHazardSnapshot {
                id: 90_100,
                owner: enemy.id,
                boss_id: None,
                spell_id: if fire { 133 } else { 100 },
                position: if fire {
                    state.hero.position
                } else {
                    enemy.position
                },
                direction: RuleVec2::new(0., 1.),
                shape: if fire {
                    survivors_core::HazardShape::Circle { radius: 3.5 }
                } else {
                    survivors_core::HazardShape::Line {
                        length: 13.,
                        width: 4.,
                    }
                },
                remaining: 1.6,
                active_remaining: 0.,
                cast_time: 1.6,
                active: false,
                safe: false,
                damage: 0.,
            }];
        }
        for _ in 0..60 {
            world.sync(&mut engine, &state, &[], 1. / 60.);
            engine.update(1. / 60.);
        }
        if let Some(view) = &mut benilla {
            view.queue(&state, &[], 0., options.size);
            view.ui.select_target(Some(enemy.id));
            view.ui.update(&state, 0., options.size);
            view.after_animation(&engine, &world);
        }
        preview_state = Some(state);
    } else if matches!(options.capture_ui.as_deref(), Some("feedback" | "boundary")) {
        simulation.command(Command::Start)?;
        let mut state = simulation.snapshot();
        state.phase = Phase::Playing;
        state.waiting_for_movement = false;
        // Explicit render fixtures; the authoritative simulation and profile are untouched.
        if options.capture_ui.as_deref() == Some("boundary") {
            state.hero.position = RuleVec2::new(0., -118.);
            state.hero.ground_y = world.ground(state.hero.position);
        } else {
            state.runes.pickups = survivors_core::RuneKind::ALL
                .into_iter()
                .enumerate()
                .map(|(i, kind)| survivors_core::RunePickupSnapshot {
                    id: 91_000 + i as u64,
                    kind,
                    position: state.hero.position + RuleVec2::new((i as f32 - 1.) * 5., -7.),
                })
                .collect();
            state.runes.buffs = [
                survivors_core::RuneKind::Speed,
                survivors_core::RuneKind::Berserking,
            ]
            .into_iter()
            .map(|kind| survivors_core::RuneBuffSnapshot {
                kind,
                duration: kind.definition().duration,
                remaining: 8.,
            })
            .collect();
        }
        for _ in 0..120 {
            world.sync(&mut engine, &state, &[], survivors_core::FIXED_DT);
            engine.update(survivors_core::FIXED_DT);
        }
        preview_state = Some(state);
    } else if matches!(options.capture_ui.as_deref(), Some("markers" | "decals")) {
        // Presentation-only fixture: no command or simulation-state mutation.
        let (mut state, events) =
            wow_world::WowWorld::markers_presentation_fixture(&simulation.snapshot());
        if options.capture_ui.as_deref() == Some("decals") {
            for hazard in &mut state.enemy_hazards {
                hazard.active = false;
                hazard.remaining = 2.;
                hazard.cast_time = 2.;
            }
        }
        world.sync(&mut engine, &state, &events, 0.);
        engine.update(0.);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &events, 0., options.size);
            benilla.after_animation(&engine, &world);
        }
        preview_state = Some(state);
    } else if options.capture_ui.as_deref() == Some("equipment") {
        simulation.command(Command::Start)?;
        let mut state = simulation.snapshot();
        let mut equipment = survivors_core::EquipmentState::default();
        let picks = [("accuria", 1), ("quick_strike", 2), ("lifegiving", 3)]
            .map(|(key, q)| (survivors_core::JewelryId::from_key(key).unwrap(), q));
        equipment
            .open_offer(survivors_core::EquipmentSource::Cache, &picks)
            .expect("source equipment preview");
        state.phase = Phase::EquipmentChoice;
        state.equipment = equipment.snapshot();
        world.sync(&mut engine, &state, &[], 0.0);
        engine.update(0.0);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &[], 0.0, options.size);
            benilla.after_animation(&engine, &world);
        }
        preview_state = Some(state);
    } else if matches!(
        options.capture_ui.as_deref(),
        Some("ready" | "buffs" | "pause")
    ) {
        simulation.command(Command::Start)?;
        // Observe the actual pre-movement gate, without scripted combat input.
        simulation.step(0.25);
        if options.capture_ui.as_deref() == Some("pause") {
            simulation.command(Command::TogglePause)?;
        }
        let mut state = simulation.snapshot();
        if options.capture_ui.as_deref() == Some("buffs") {
            state.hero.shield = 156.;
            state.racial.active_remaining = 6.;
            state.racial.duration = 10.;
            state.racial.damage_bonus = 0.15;
            state.waiting_for_movement = false;
        }
        world.sync(&mut engine, &state, &simulation.drain_events(), 0.);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &[], 0., options.size);
            benilla.after_animation(&engine, &world);
        }
        preview_state = Some(state);
    } else if !matches!(options.capture_ui.as_deref(), Some("menu" | "loading")) {
        simulation.command(Command::Start)?;
        let mut sequence_records = Vec::new();
        for frame in 0..(options.capture_seconds * 60.0 + 2000.0) as usize {
            if let Some(scenario) = &options.motion_scenario {
                if matches!(scenario.as_str(), "fall" | "jump-fall" | "camera-follow") {
                    let (input, action) =
                        azeroth_verify::drive(&mut simulation, scenario, world.camera_facing_yaw());
                    world.camera_input(action);
                    world.camera_follow(input);
                } else {
                    locomotion_verify::drive(&mut simulation, scenario);
                }
            } else {
                verify::autopilot(&mut simulation);
                locomotion_verify::autopilot(&mut simulation);
            }
            simulation.step(survivors_core::FIXED_DT);
            let events = simulation.drain_events();
            let state = simulation.snapshot();
            world.sync(&mut engine, &state, &events, survivors_core::FIXED_DT);
            engine.update(survivors_core::FIXED_DT);
            if let Some(benilla) = &mut benilla {
                benilla.queue(&state, &events, survivors_core::FIXED_DT, options.size);
                benilla.after_animation(&engine, &world);
            }
            world.drain_hero_cast_events(&engine);
            if frame % 3 == 0 {
                if let Some(directory) = options
                    .capture_frames
                    .as_ref()
                    .filter(|_| options.motion_scenario.is_some())
                {
                    std::fs::create_dir_all(directory)?;
                    if let (Some(ui), Some(game_ui)) = (&mut capture_ui, &mut survivors_ui) {
                        ui.frame(state.elapsed as f64, vec![], |root| {
                            game_ui.draw(root, &state)
                        });
                    }
                    render_capture_frame(&mut engine, &world, &mut benilla, capture_ui.as_mut())?;
                    let file = directory.join(format!("frame-{:04}.png", sequence_records.len()));
                    image::save_buffer(
                        &file,
                        &engine.readback_pixels()?,
                        options.size.0,
                        options.size.1,
                        image::ColorType::Rgba8,
                    )?;
                    world.refresh_animation_readback(&engine);
                    sequence_records.push(serde_json::json!({"file":file,"time":state.elapsed,
                        "hero":[state.hero.position.x,state.hero.position.z],
                        "motion":motion_verify::snapshot(&state),"scene":world.stats()}));
                }
            }
            if (state.phase == Phase::LevelUp
                && options
                    .capture_ui
                    .as_deref()
                    .is_some_and(|s| matches!(s, "upgrade" | "reroll")))
                || state.elapsed >= options.capture_seconds
                || matches!(state.phase, Phase::Won | Phase::Lost)
            {
                break;
            }
        }
        if let Some(directory) = options
            .capture_frames
            .as_ref()
            .filter(|_| options.motion_scenario.is_some())
        {
            std::fs::write(
                directory.join("frames.json"),
                serde_json::to_vec_pretty(&sequence_records)?,
            )?;
        }
    }
    let state = preview_state.unwrap_or_else(|| simulation.snapshot());
    if options
        .capture_ui
        .as_deref()
        .is_some_and(|s| matches!(s, "upgrade" | "reroll"))
        && state.phase != Phase::LevelUp
    {
        return Err("capture did not reach a real upgrade offer".into());
    }
    let mut state = state;
    if matches!(options.capture_ui.as_deref(), Some("target" | "combat")) {
        if let Some(view) = &mut benilla {
            let id = state
                .enemies
                .iter()
                .min_by(|a, b| {
                    (a.position - state.hero.position)
                        .length_squared()
                        .total_cmp(&(b.position - state.hero.position).length_squared())
                })
                .map(|e| e.id);
            view.ui.select_target(id);
            view.ui.update(&state, 0., options.size);
        }
    }
    if options.capture_ui.as_deref() == Some("feedback") {
        if let Some(game_ui) = &mut survivors_ui {
            game_ui.observe_events(
                &state,
                &[
                    survivors_core::Event::GearLooted {
                        id: survivors_core::GearId::from_parts(0, 0).unwrap(),
                        is_new: true,
                    },
                    survivors_core::Event::GearLooted {
                        id: survivors_core::GearId::from_parts(1, 0).unwrap(),
                        is_new: false,
                    },
                ],
                0.,
            );
        }
    }
    let mut ui_interaction = serde_json::Value::Null;
    let mut ui_sequence = Vec::new();
    let ui_frames = if capture_ui.is_some() {
        (options.capture_ui_time * 60.).round() as usize + 1
    } else {
        8
    };
    let ui_start = state.elapsed as f64;
    let visual_start = state.clone();
    for frame in 0..ui_frames {
        let presentation_time = frame as f32 / 60.;
        if matches!(
            options.capture_ui.as_deref(),
            Some("markers" | "decals" | "bosscast" | "castfx" | "feedback" | "boundary")
        ) {
            // Isolated presentation sampling. Gameplay never sees these cloned times.
            // Decal acceptance includes a paused interval and explicit despawn.
            // This mutates only the cloned render fixture, never core time/rules.
            let sample_time = if options.capture_ui.as_deref() == Some("decals") {
                if presentation_time < 1. {
                    presentation_time
                } else if presentation_time < 1.6 {
                    1.
                } else {
                    presentation_time - 0.6
                }
            } else {
                presentation_time
            };
            state.elapsed = visual_start.elapsed + sample_time;
            for (hazard, initial) in state
                .enemy_hazards
                .iter_mut()
                .zip(&visual_start.enemy_hazards)
            {
                hazard.remaining = (initial.remaining - sample_time).max(0.);
                hazard.active = initial.active || hazard.remaining == 0.;
            }
            if options.capture_ui.as_deref() == Some("decals") && sample_time >= 2.4 {
                state.enemy_hazards.clear();
            }
            let cast_events = if frame == 0 && options.capture_ui.as_deref() == Some("castfx") {
                state
                    .enemies
                    .first()
                    .map(|enemy| survivors_core::Event::EnemyCastStarted {
                        id: enemy.id,
                        spell_id: 133,
                        position: enemy.position,
                        target: state.hero.position,
                        cast_time: 1.6,
                    })
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                vec![]
            };
            world.sync(&mut engine, &state, &cast_events, 0.);
            if let Some(view) = &mut benilla {
                view.queue(&state, &cast_events, survivors_core::FIXED_DT, options.size);
            }
        }
        engine.update(0.0);
        let selected = benilla.as_ref().and_then(|view| view.ui.selected_target());
        let hovered = if options.capture_ui.as_deref() == Some("guardian") {
            selected.map(wow_world::WorldHover::Enemy)
        } else {
            None
        };
        world.update_interaction_feedback(&mut engine, &state, hovered, selected);
        if let (Some(portrait), Some(view)) = (&mut target_portrait, &mut benilla) {
            portrait.request(
                view.ui
                    .selected_target()
                    .and_then(|id| world.enemy_portrait_role(id)),
            );
            portrait.render(&engine);
            view.ui.set_target_portrait_ready(portrait.ready());
        }
        if let Some(preview) = &mut character_preview {
            preview.render(&engine, 0.4, 1. / 60.);
        }
        if let (Some(portrait), Some(view)) = (&mut player_portrait, &mut benilla) {
            portrait.request(Some(class_presentation::player_portrait_role(&state)));
            portrait.render(&engine);
            view.ui.set_player_portrait_ready(portrait.ready());
        }
        if let Some(benilla) = &mut benilla {
            benilla.after_animation(&engine, &world);
        }
        if let (Some(ui), Some(game_ui)) = (&mut capture_ui, &mut survivors_ui) {
            game_ui.observe_events(&state, &[], survivors_core::FIXED_DT);
            let action = options
                .capture_ui_motion
                .as_deref()
                .or_else(|| (options.capture_ui.as_deref() == Some("reroll")).then_some("reroll"));
            let events = if frame == 60 && matches!(action, Some("reroll" | "select")) {
                vec![myth::egui::egui::Event::Key {
                    key: if action == Some("select") {
                        myth::egui::egui::Key::Num1
                    } else {
                        myth::egui::egui::Key::R
                    },
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }]
            } else {
                vec![]
            };
            let mut events = events;
            let talent_hover = options.capture_ui.as_deref() == Some("talents")
                && matches!(action, Some("hover" | "hover-cycle"))
                && frame >= 48;
            if talent_hover {
                let index = if action == Some("hover-cycle") {
                    [13, 29, 38][((frame - 48) / 36) % 3]
                } else {
                    29 // Locked Frost node: preview must work without learning it.
                };
                let screen = myth::egui::egui::Rect::from_min_size(
                    myth::egui::egui::Pos2::ZERO,
                    myth::egui::egui::vec2(options.size.0 as f32, options.size.1 as f32),
                );
                let rect = armory_ui::ArmoryUi::talent_node_bounds_for_class(
                    screen,
                    options.selection.class_id,
                    index,
                )
                .expect("capture fixture references an existing talent");
                events.push(myth::egui::egui::Event::PointerMoved(rect.center()));
            } else if matches!(action, Some("hover" | "hover-cycle")) && frame >= 48 {
                // Follow reported spell-card bounds; equipment's symmetric
                // three-card fixture uses its left/right quarter centers.
                let stats = game_ui.stats();
                let cycle = if action == Some("hover-cycle") {
                    ((frame - 48) / 36) % 4
                } else {
                    0
                };
                let card_index = if cycle == 2 { 2 } else { 0 };
                let rect = &stats["layout"]["cards"][card_index];
                let position = if cycle == 1 {
                    myth::egui::egui::pos2(20., options.size.1 as f32 * 0.45)
                } else if let Some(r) = rect.as_array().filter(|r| r.len() == 4) {
                    myth::egui::egui::pos2(
                        ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) * 0.5) as f32,
                        ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) * 0.5) as f32,
                    )
                } else {
                    myth::egui::egui::pos2(
                        options.size.0 as f32 * if card_index == 2 { 0.75 } else { 0.25 },
                        options.size.1 as f32 * 0.5,
                    )
                };
                events.push(myth::egui::egui::Event::PointerMoved(position));
            }
            let intent = ui.frame(ui_start + frame as f64 / 60., events, |root| {
                if let Some((loading_ui, progress)) = &loading_preview {
                    loading_ui.draw(root.ctx(), progress);
                    return Default::default();
                }
                if let Some(view) = &mut benilla {
                    view.draw_combat_text(root.ctx(), &engine, &world);
                }
                game_ui.draw(root, &state)
            });
            if talent_hover {
                if intent.command.is_some() {
                    return Err("talent hover unexpectedly emitted a gameplay command".into());
                }
                ui_interaction = serde_json::json!({"source":"headless egui PointerMoved -> immediate talent details","presentation_time":presentation_time,"preview":game_ui.stats()["talent_preview"],"command":null,"profile_unchanged":simulation.snapshot().talents.profile==visual_start.talents.profile});
            }
            if let Some(command) = intent.command {
                let before = state.clone();
                simulation.command(command)?;
                state = simulation.snapshot();
                ui_interaction = serde_json::json!({"source":"headless egui key -> animated UI intent -> core command","presentation_time":presentation_time,"before_phase":format!("{:?}",before.phase),"after_phase":format!("{:?}",state.phase),"before_revision":before.offer.as_ref().map(|o|o.revision),"after_revision":state.offer.as_ref().map(|o|o.revision),"before_rerolls":before.rerolls_remaining,"after_rerolls":state.rerolls_remaining});
            }
        }
        render_capture_frame(&mut engine, &world, &mut benilla, capture_ui.as_mut())?;
        if frame % 3 == 0 {
            if let Some(directory) = options
                .capture_frames
                .as_ref()
                .filter(|_| options.capture_ui.is_some() && options.motion_scenario.is_none())
            {
                std::fs::create_dir_all(directory)?;
                let file = directory.join(format!("frame-{:04}.png", ui_sequence.len()));
                image::save_buffer(
                    &file,
                    &engine.readback_pixels()?,
                    options.size.0,
                    options.size.1,
                    image::ColorType::Rgba8,
                )?;
                ui_sequence.push(serde_json::json!({"file":file,"presentation_time":presentation_time,"gameplay_elapsed":simulation.snapshot().elapsed,"phase":format!("{:?}",state.phase),"ui":survivors_ui.as_ref().map(|ui|ui.stats()),"stock_ui":benilla.as_ref().map(|b|b.stats()),"scene":world.stats()}));
            }
        }
    }
    if let Some(directory) = options
        .capture_frames
        .as_ref()
        .filter(|_| options.capture_ui.is_some() && options.motion_scenario.is_none())
    {
        std::fs::write(
            directory.join("frames.json"),
            serde_json::to_vec_pretty(&ui_sequence)?,
        )?;
    }
    world.refresh_animation_readback(&engine);
    let picking_probe = if options.capture_ui.as_deref() == Some("guardian") {
        // Fixed guardian composition: this pixel is on the visible torso, not
        // a projection calculated by the picking code itself. Exercise the
        // same unprojection/terrain/AABB path used by native mouse releases.
        let pixel = [options.size.0 as f32 * 0.5, options.size.1 as f32 / 3.0];
        let actual = world.pick_enemy(&engine, pixel, options.size);
        let expected = state.enemies.first().map(|e| e.id);
        if actual != expected || actual.is_none() {
            return Err(format!(
                "guardian visible torso picking failed: {actual:?} != {expected:?}"
            )
            .into());
        }
        serde_json::json!({"pixel":pixel,"actual":actual,"expected":expected,"scope":"same native ray path; fixed GPU guardian scene, no OS mouse injection"})
    } else {
        serde_json::Value::Null
    };
    std::fs::write(
        path.with_extension("json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "client":"myth-survivors","elapsed":state.elapsed,"inspect":options.inspect,"pose":options.pose,"pose_time":options.pose_time,
            "hero":[state.hero.position.x,state.hero.position.z],"scene":world.stats(),"picking_probe":picking_probe,
            "motion":motion_verify::snapshot(&state),"motion_scenario":options.motion_scenario,
            "benilla":benilla.as_ref().map(|b|b.stats()),"target_portrait":target_portrait.as_ref().map(|p|p.stats()),
            "player_portrait":player_portrait.as_ref().map(|p|p.stats()),
            "native_assets":options.package.as_ref().map(|p|p.manifest["source"].clone()),
            "native_loading":options.package.as_ref().map(|p|p.manifest["native_loading"].clone()),
            "loading_ui_fixture":loading_preview.as_ref().map(|_| "Actual loading UI renderer, original BLPs; synthetic 2048/4096 near-atlas progress for visual inspection only"),
            "appearance_fixture":serde_json::json!({"show_helmet":capture_show_helmet,"equipped_display_ids":state.gear.equipped.map(|id| id.map_or(0, |v| v.definition().display_id)),"read_only_profile":options.capture_ui.as_deref()==Some("armory-profile") || (options.capture_ui.as_deref()==Some("ready") && options.profile_directory.is_some())}),
            "fixture":if matches!(options.capture_ui.as_deref(),Some("guardian"|"bosscast"|"castfx")) {Some("presentation-only guardian HP, position and awake fixture; optional cloned cast/hazard timer and source event; no gameplay damage; actual source target portrait and FrameXML".to_owned())} else if options.capture_ui.as_deref()==Some("buffs") {Some("presentation-only shield156 and Perception6/10sec snapshot; original BuffFrame reads same native feed".to_owned())} else if options.capture_ui.as_deref()==Some("equipment") {Some("presentation-only frozen original equipment offer; real core UI command transactions tested separately".to_owned())} else if matches!(options.capture_ui.as_deref(), Some("markers"|"decals")) {Some("presentation-only synthetic four hazard shapes and three pickup kinds; no rule mutation or native interaction acceptance".to_owned())} else if options.fall_lab {Some("explicit 20-yard triangle platform above imported ground; real core contacts, no snapshot edits".to_owned())} else {options.effect.map(|s|format!("presentation-only synthetic {s:?}; no rule mutation"))},
            "world_feedback_fixture":match options.capture_ui.as_deref() {
                Some("feedback")=>Some("presentation-only three original rune models, two timed buffs, one new and one duplicate GearLooted notification; no rule or profile mutation"),
                Some("boundary")=>Some("presentation-only hero at (0,-118), original circular zone beacons; no movement-rule validation"),
                Some("guardian")=>Some("presentation-only selected and hovered guardian; common native materials, ray and original decal pass"),
                _=>None,
            },
            "phase":format!("{:?}",state.phase),"presentation_seconds":options.capture_ui_time,"ui_motion":options.capture_ui_motion,"ui_interaction":ui_interaction,"survivors_ui":survivors_ui.as_ref().map(|ui|ui.stats()),
            "capture_scope":if capture_ui.is_some(){"Myth full final surface: world, spells, stock FrameXML HUD and real survivors egui dialogs"}else if benilla.is_some(){"Myth final surface with benilla effects and stock FrameXML UI; no egui survivors dialogs"}else{"Myth GPU final LDR scene; no egui overlays"}
        }))?,
    )?;
    let pixels = engine.readback_pixels()?;
    image::save_buffer(
        path,
        &pixels,
        options.size.0,
        options.size.1,
        image::ColorType::Rgba8,
    )?;
    println!(
        "Captured current client at {:.2}s: {} (see JSON for complete surface scope)",
        state.elapsed,
        path.display()
    );
    Ok(())
}

fn render_capture_frame(
    engine: &mut Engine,
    world: &SceneView,
    benilla: &mut Option<benilla_view::BenillaView>,
    mut ui: Option<&mut capture_ui::CaptureUi>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(ui) = ui.as_mut() {
        ui.upload(engine);
    }
    engine
        .compose_frame()
        .ok_or("Myth frame unavailable")?
        .add_custom_pass(HookStage::BeforePostProcess, |graph, bb| {
            world.wire_haze(graph, bb)
        })
        .add_custom_pass(HookStage::AfterPostProcess, |graph, bb| {
            let bb = if let Some(benilla) = benilla {
                benilla.wire(graph, bb)
            } else {
                bb
            };
            if let Some(ui) = ui {
                ui.wire(graph, bb)
            } else {
                bb
            }
        })
        .render();

    Ok(())
}

fn renderer_settings() -> RendererSettings {
    RendererSettings {
        path: RenderPath::HighFidelity,
        ..Default::default()
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut options = Options {
        launch_started: Some(Instant::now()),
        seed: 42,
        assets: PathBuf::from("cache/native-wow"),
        data: std::env::var_os("WOW_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"Data")),
        camera_yaw: camera::DEFAULT_YAW_DEGREES,
        camera_pitch: camera::DEFAULT_PITCH_DEGREES,
        camera_distance: camera::DEFAULT_DISTANCE,
        pose: "idle".into(),
        pose_time: 0.35,
        size: (1440, 900),
        capture_seconds: 20.0,
        capture_ui_time: 2.0,
        smoke_speed: 1.,
        audio_enabled: true,
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--help" {
            println!("World feedback capture fixtures: --capture-ui feedback|boundary|guardian");
            println!(
                "Myth Survivors — one current client\n  --data WOW_DATA_DIR (native MPQ resources, no import step)\n  --assets DIR (optional diagnostic location; no GLB/cache prerequisite)\n  --class mage|warrior|paladin|hunter|rogue|priest|shaman|warlock|druid --region elwynn|duskwood|wsg|ungoro|ab|feralas|arena|sm|av|brm|aq|naxx\n  --seed N --size WIDTHxHEIGHT\n  --camera-yaw DEGREES --camera-pitch DEGREES --camera-distance YARDS\n  --verify-core DIR (CPU Mage regression, no assets)\n  --verify-content DIR (CPU 9 classes x 12 maps replay, no assets)\n  --verify-level DIR (CPU native MPQ level acceptance)\n  --verify-audio DIR [--audio true|false] (real MPQ PCM and optional device probe)\n  --audio true|false (native playback, default true)\n  --smoke-dir DIR [--smoke-speed 1..8] (native injected-input acceptance)\n  --capture FILE --capture-seconds N (complete final surface)\n  --capture-ui menu|ready|upgrade|reroll|equipment|markers|decals|armory|talents|character|victory|target|guardian|combat|collection|drops|codex|buffs|bosscast|castfx|pause\n  --inspect mage|monster|portrait --pose CLIP --pose-time SECONDS\n  --effect SPELL_KEY (all 103 class spells; capture-only presentation fixture)\n  --profile-dir DIR (isolated native equipment profile)\n  --motion-scenario run-cast|standing-jump|running-jump|strafe-left|strafe-right|backpedal|turn|transitions|fall|jump-fall|camera-follow\n  --capture-ui-motion reveal|hover|hover-cycle|select|reroll --capture-ui-time SECONDS (0..10, default 2)\n  --capture-frames DIR (20 FPS motion or UI sequence beside --capture)\n  --fall-lab true (explicit 20-yard validation platform)\n  --input-lab true (native movement fixture without enemy spawns)"
            );
            return Ok(());
        }
        let value = args
            .next()
            .ok_or_else(|| format!("Missing value for {argument}"))?;
        match argument.as_str() {
            "--capture-ui" => options.capture_ui = Some(value),
            "--capture-ui-motion" => options.capture_ui_motion = Some(value),
            "--capture-ui-time" => options.capture_ui_time = value.parse()?,
            "--fall-lab" => options.fall_lab = value.parse()?,
            "--input-lab" => options.input_lab = value.parse()?,
            "--assets" => options.assets = value.into(),
            "--data" => options.data = value.into(),
            "--inspect" => options.inspect = Some(value),
            "--pose" => options.pose = value,
            "--pose-time" => options.pose_time = value.parse()?,
            "--profile-dir" => options.profile_directory = Some(PathBuf::from(value)),
            "--seed" => options.seed = value.parse()?,
            "--class" => {
                options.selection.class_id = survivors_core::ClassId::ALL
                    .into_iter()
                    .find(|id| id.key() == value)
                    .ok_or_else(|| {
                        format!(
                            "Unknown class {value}; expected {}",
                            survivors_core::ClassId::ALL.map(|id| id.key()).join("|")
                        )
                    })?;
            }
            "--region" => {
                options.selection.region_id = survivors_core::RegionId::ALL
                    .into_iter()
                    .find(|id| id.key() == value)
                    .ok_or_else(|| {
                        format!(
                            "Unknown region {value}; expected {}",
                            survivors_core::RegionId::ALL.map(|id| id.key()).join("|")
                        )
                    })?;
            }
            "--camera-yaw" => options.camera_yaw = value.parse()?,
            "--camera-pitch" => options.camera_pitch = value.parse()?,
            "--camera-distance" => options.camera_distance = value.parse()?,
            "--smoke-dir" => options.smoke = Some(value.into()),
            "--smoke-speed" => options.smoke_speed = value.parse()?,
            "--verify-core" => options.verify = Some(value.into()),
            "--verify-content" => options.verify_content = Some(value.into()),
            "--verify-level" => options.verify_level = Some(value.into()),
            "--verify-audio" => options.verify_audio = Some(value.into()),
            "--audio" => options.audio_enabled = value.parse()?,
            "--capture" => options.capture = Some(value.into()),
            "--capture-seconds" => options.capture_seconds = value.parse()?,
            "--capture-frames" => options.capture_frames = Some(value.into()),
            "--effect" => {
                options.effect = Some(
                    survivors_core::SkillId::ALL
                        .into_iter()
                        .find(|skill| {
                            skill.definition().key == value
                                || (*skill == survivors_core::SkillId::FrostNova && value == "nova")
                        })
                        .ok_or("Unknown spell key for --effect")?,
                )
            }
            "--motion-scenario" => {
                if !matches!(
                    value.as_str(),
                    "run-cast"
                        | "standing-jump"
                        | "running-jump"
                        | "strafe-left"
                        | "strafe-right"
                        | "backpedal"
                        | "turn"
                        | "transitions"
                        | "fall"
                        | "jump-fall"
                        | "camera-follow"
                ) {
                    return Err("Unknown motion scenario; see --help".into());
                }
                options.motion_scenario = Some(value);
            }
            "--size" => {
                let (w, h) = value.split_once('x').ok_or("Size must be WIDTHxHEIGHT")?;
                options.size = (w.parse()?, h.parse()?);
            }
            _ => return Err(format!("Unknown argument: {argument}").into()),
        }
    }
    if options.size.0 < 640
        || options.size.1 < 480
        || !options.capture_seconds.is_finite()
        || options.capture_seconds < 0.0
        || !options.pose_time.is_finite()
        || options.pose_time < 0.0
        || !options.camera_yaw.is_finite()
        || !options.camera_pitch.is_finite()
        || !options.camera_distance.is_finite()
    {
        return Err("Invalid size or capture time".into());
    }
    if !options.smoke_speed.is_finite()
        || !(1. ..=8.).contains(&options.smoke_speed)
        || (options.smoke_speed != 1. && options.smoke.is_none())
    {
        return Err(
            "--smoke-speed 1..8 requires --smoke-dir; ordinary play always runs at real time"
                .into(),
        );
    }
    if options.capture.is_none() && (options.size.0 < 960 || options.size.1 < 640) {
        return Err("The native window requires at least 960x640".into());
    }
    if options.motion_scenario.is_some() && options.capture.is_none() {
        return Err("--motion-scenario requires --capture".into());
    }
    if options.capture_frames.is_some()
        && (options.capture.is_none()
            || (options.motion_scenario.is_none() && options.capture_ui.is_none()))
    {
        return Err(
            "--capture-frames requires --capture and --motion-scenario or --capture-ui".into(),
        );
    }
    if options.capture_ui.is_some()
        && (options.capture.is_none()
            || !matches!(
                options.capture_ui.as_deref(),
                Some(
                    "menu"
                        | "loading"
                        | "armory-profile"
                        | "ready"
                        | "upgrade"
                        | "reroll"
                        | "equipment"
                        | "markers"
                        | "decals"
                        | "armory"
                        | "talents"
                        | "character"
                        | "victory"
                        | "target"
                        | "guardian"
                        | "feedback"
                        | "boundary"
                        | "combat"
                        | "collection"
                        | "drops"
                        | "codex"
                        | "buffs"
                        | "bosscast"
                        | "castfx"
                        | "pause"
                )
            ))
    {
        return Err(
            "--capture-ui menu|loading|ready|upgrade|reroll|equipment|markers|decals|armory|armory-profile|talents|character|victory|target|guardian|combat|collection|drops|codex|buffs|bosscast|castfx|pause requires --capture".into(),
        );
    }
    if !options.capture_ui_time.is_finite() || !(0.0..=10.0).contains(&options.capture_ui_time) {
        return Err("--capture-ui-time must be within 0..10 seconds".into());
    }
    if options
        .capture_ui_motion
        .as_deref()
        .is_some_and(|m| !matches!(m, "reveal" | "hover" | "hover-cycle" | "select" | "reroll"))
        || (options.capture_ui_motion.is_some() && options.capture_ui.is_none())
    {
        return Err(
            "--capture-ui-motion reveal|hover|hover-cycle|select|reroll requires --capture-ui"
                .into(),
        );
    }
    if options
        .motion_scenario
        .as_deref()
        .is_some_and(|s| matches!(s, "fall" | "jump-fall"))
        && !options.fall_lab
    {
        return Err("fall captures require explicit --fall-lab true geometry fixture".into());
    }
    if let Some(directory) = &options.verify_content {
        return verify::run_content(directory);
    }
    if let Some(directory) = &options.verify {
        return verify::run(directory);
    }
    if options.input_lab && (options.capture.is_some() || options.smoke.is_some()) {
        return Err("--input-lab is only a standalone native locomotion input fixture".into());
    }
    let source_started = Instant::now();
    println!(
        "Loading native WoW resources from {}",
        options.data.display()
    );
    // Explicit capture/rules fixtures load synchronously. Ordinary interactive
    // startup reads menu actors only; Start is gated on the background map job.
    let eager = (options.capture.is_some()
        && !matches!(
            options.capture_ui.as_deref(),
            Some("menu" | "loading" | "armory-profile")
        ))
        || options.verify_level.is_some()
        || options.verify_audio.is_some()
        || options.smoke.is_some()
        || options.input_lab
        || options.fall_lab;
    let mut package = if eager {
        wow_assets::WowPackage::load_menu(&options.data)?
            .load_region_for(options.selection.region_id, |_| {})?
    } else {
        wow_assets::WowPackage::load_menu(&options.data)?
    };
    package.manifest["source"]["decode_seconds"] =
        serde_json::json!(source_started.elapsed().as_secs_f64());
    package.manifest["source"]["native_models"] = serde_json::json!(package.models.len());
    package.manifest["source"]["disk_cache_required"] = serde_json::json!(false);
    println!("native_assets={}", package.manifest["source"]);
    package.config.hero_speed = 7.;
    options.selection.seed = options.seed;
    if options.input_lab {
        package.config.max_enemies = 0;
        package.config.bosses.clear();
        package.config.victory_seconds = 3600.;
    }
    if options.fall_lab {
        azeroth_verify::configure_fall_lab(&mut package.config);
    }
    options.package = Some(Arc::new(package));
    if let Some(directory) = &options.verify_level {
        let config = options
            .package
            .as_ref()
            .map(|package| options.selection.config(&package.config))
            .unwrap_or_default();
        return verify::run_level(directory, &config);
    }
    if options.capture.is_some() {
        return capture(&options);
    }
    if let Some(directory) = &options.verify_audio {
        wow_audio::verify(
            &options.data,
            &options.package.as_ref().unwrap().manifest,
            directory,
            options.audio_enabled,
        )?;
        return Ok(());
    }
    let size = options.size;
    let smoke = options.smoke.is_some();
    let title = if options.fall_lab {
        "Myth Survivors — 长坠落验证平台"
    } else if options.input_lab {
        "Myth Survivors — 移动输入验证场"
    } else {
        "Myth Survivors — 艾泽拉斯生存者"
    };
    OPTIONS.set(options).map_err(|_| "Duplicate startup")?;
    App::new()
        .with_title(title)
        .with_inner_size(size.0, size.1)
        .with_settings(renderer_settings())
        .run::<Box<Game>>()?;
    if smoke && SMOKE_STATUS.load(Ordering::Relaxed) != 1 {
        return Err(
            "Native smoke did not complete a victory and restart; see native-smoke.json".into(),
        );
    }
    Ok(())
}
