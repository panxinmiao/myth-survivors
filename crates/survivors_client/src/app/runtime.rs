use super::*;

// Keep the content-rich client on the heap across the platform event loop and
// handler initialization; Windows' main thread has only a 1 MiB default stack.
impl AppHandler for Box<Game> {
    fn on_window_created(window: &dyn Window) {
        crate::platform::initialize_window_metadata(window);
    }

    fn init(engine: &mut Engine, window: &dyn Window) -> Self {
        native(window).set_min_inner_size(Some(winit::dpi::LogicalSize::new(960.0, 640.0)));
        let options = OPTIONS.get().expect("startup options").clone();
        runtime_metrics::initialize(options.launch_elapsed_ms(), engine);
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
        let mut saved_appearance = equipment_profile::AppearanceProfile::for_new_class(
            &equipment_profile::AppearanceProfile::default(),
            options.selection.class_id,
        );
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
                    if loaded.appearance_recorded {
                        saved_appearance = loaded.appearance;
                    }
                    simulation
                        .restore_gear(loaded.profile)
                        .expect("validated equipment profile");
                    simulation
                        .restore_talents(loaded.talents)
                        .expect("validated talent profile");
                    println!("equipment_profile_loaded={}", store.path().display());
                    if loaded.recovered_from_backup {
                        profile_warning = Some(text("client.profile.backup").into());
                        profile_store = None;
                    }
                }
                Err(error) => {
                    profile_warning = Some(message(
                        "client.profile.read",
                        &[("error", error.to_string())],
                    ));
                    profile_store = None;
                }
            }
        }
        if let Some(race) = survivors_core::RaceId::from_raw(saved_appearance.race_id)
            .filter(|race| race.allows_class(options.selection.class_id))
        {
            simulation.select_race(race).expect("valid menu identity");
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
        // Browser canvas focus may arrive before the async engine creates its
        // UI. Seed the actual focus state; another focus event is not guaranteed.
        ui.handle_input(
            native(window),
            &winit::event::WindowEvent::Focused(native(window).has_focus()),
        );
        resize_ui(&mut ui, engine, window);
        ui::configure(ui.context());
        let mut survivors_ui = survivors_ui::SurvivorsUi::new(ui.context(), &options.data)
            .expect("survivors UI assets");
        survivors_ui.set_appearance(&saved_appearance);
        let mut benilla = benilla_view::BenillaView::new(
            &options.data,
            options.package.as_ref().unwrap(),
            engine.size(),
        )
        .expect("Loading pinned benilla UI and effects");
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
            options.package.as_ref().unwrap().surface_ground.clone(),
        ) {
            Ok(mut audio) => {
                audio.preload_model_sounds(world.source_sound_kit_ids());
                println!("audio_boot={}", audio.evidence());
                Some(audio)
            }
            Err(error) => {
                eprintln!("Audio unavailable; continuing without sound: {error:#}");
                None
            }
        };
        let directory = options.settings_directory();
        if let Err(error) = survivors_ui.configure_hud_profile(&directory) {
            profile_warning.get_or_insert(error);
        }
        let mut settings_store = Some(settings::SettingsStore::new(&directory));
        let mut client_settings = match settings_store.as_ref().unwrap().load() {
            Ok(settings) => settings,
            Err(error) => {
                profile_warning = Some(message(
                    "client.settings.read",
                    &[("error", error.to_string())],
                ));
                settings_store = None;
                settings::ClientSettings::default()
            }
        };
        client_settings.locale =
            settings_runtime::resolve_locale(options.locale, client_settings.locale);
        survivors_i18n::set_locale(client_settings.locale);
        settings_runtime::apply_video(engine, window, &client_settings.video);
        runtime_metrics::configured(
            engine,
            options
                .package
                .as_ref()
                .is_some_and(|package| package.region_ready()),
        );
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
            contacts: Default::default(),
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
            world_appearance_rig: None,
            world_appearance_effects: None,
            first_frame_logged: false,
            menu_drawn: false,
            menu_frame_logged: false,
            map_fallback: None,
            #[cfg(target_arch = "wasm32")]
            map_publication: None,
        })
    }

    fn on_event(&mut self, engine: &mut Engine, window: &dyn Window, event: &dyn Any) -> bool {
        let consumed = (|| {
            let Some(event) = event.downcast_ref::<winit::event::WindowEvent>() else {
                return false;
            };
            self.wow_cursor.event(window, event);
            self.pointer_routing
                .set_world_look(self.camera_controls.dragging());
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
                if !(capturing && matches!(event, winit::event::WindowEvent::KeyboardInput { .. }))
                {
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
            // Stock Escape owns its cancellation/close walk while playing.
            // The Game addon routes only its final menu-open action back to
            // pause; do not also queue the same press into egui's pause handler.
            let stock_escape = self.simulation.snapshot().phase == Phase::Playing
                && !self.ui.context().egui_wants_keyboard_input()
                && matches!(event, winit::event::WindowEvent::KeyboardInput { event, .. }
                    if event.physical_key == winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape));
            if stock_escape {
                self.benilla
                    .ui
                    .on_event(event, window.scale_factor() as f64);
                // Repeats/releases retain this owner even when the source walk
                // declines them; egui never received the corresponding down.
                return true;
            }
            // The first press owns the whole gesture. A draggable egui HUD can
            // overlap FrameXML, and moving out of its rectangle must not hand the
            // release to a stock button or turn it into a world/camera gesture.
            let route = self.pointer_routing.route(
                event,
                window.scale_factor(),
                |point| self.benilla.ui.hit_test_pixel([point.x, point.y]),
                camera_enabled,
                self.simulation.snapshot().phase == Phase::Playing,
            );
            if route.clear_stock {
                self.benilla.ui.on_event(
                    &winit::event::WindowEvent::Focused(false),
                    window.scale_factor() as f64,
                );
            }
            let consumed =
                !gameplay_key && route.egui && self.ui.handle_input(native(window), event);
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
            // Pointer ownership does not route keyboard events. Keep product game
            // bindings ahead of stock WorldFrame bindings, but deliver other keys
            // through the original UI walk. Releases/modifiers must reach its held
            // state even if focus changed after the press.
            let stock_keyboard = match event {
                winit::event::WindowEvent::KeyboardInput { event, .. }
                    if event.state == winit::event::ElementState::Released =>
                {
                    true
                }
                winit::event::WindowEvent::KeyboardInput { .. } => {
                    !gameplay_key && !consumed && !self.ui.context().egui_wants_keyboard_input()
                }
                winit::event::WindowEvent::ModifiersChanged(_) => true,
                winit::event::WindowEvent::Ime(_) => {
                    !consumed
                        && !self.ui.context().egui_wants_keyboard_input()
                        && self.benilla.ui.script().has_keyboard_focus()
                }
                _ => false,
            };
            let stock_consumed = (route.stock || stock_keyboard)
                && self
                    .benilla
                    .ui
                    .on_event(event, window.scale_factor() as f64);
            let camera_consumed = (route.camera || !camera_enabled)
                && self
                    .camera_controls
                    .event(event, camera_enabled, window.scale_factor() as f64);
            if let Some(point) = self.camera_controls.take_click() {
                if self.simulation.snapshot().phase == Phase::Playing
                    && !stock_consumed
                    && !consumed
                {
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
        })();
        self.camera_controls.sync_window(window);
        consumed
    }

    fn update(&mut self, engine: &mut Engine, window: &dyn Window, frame: &FrameState) {
        #[cfg(target_arch = "wasm32")]
        crate::validation::source_input::observe(
            self.phase,
            self.map_loading.active,
            self.camera_controls.dragging(),
            self.camera_controls.captured(),
            [0.; 2],
            self.world.camera_facing_yaw(),
            (false, None, self.world.camera_movement_pitch()),
        );
        let _perf = runtime_metrics::enabled().then(|| {
            runtime_metrics::update(
                self.phase,
                self.map_loading.active,
                engine.size(),
                native(window).has_focus(),
            )
        });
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
                    ui.heading(text("client.ui.preparing"));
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
        match self.benilla.ui.take_panel_request().as_deref() {
            Some("pause") if self.simulation.snapshot().phase == Phase::Playing => {
                self.submit(Command::TogglePause);
            }
            Some("talents") => {
                if self.simulation.snapshot().phase == Phase::Playing {
                    self.submit(Command::TogglePause);
                    self.survivors_ui.open_run_talents();
                } else if self.simulation.snapshot().phase == Phase::Menu {
                    self.survivors_ui.open_armory(4);
                }
            }
            _ => {}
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
        self.world.camera_cvars(|name| self.benilla.ui.cvar(name));
        let rate = |name, fallback| {
            self.benilla
                .ui
                .cvar(name)
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(fallback)
        };
        self.camera_controls.look_rates(
            rate("cameraYawMoveSpeed", 180.),
            rate("cameraPitchMoveSpeed", 90.),
            rate("mousespeed", 1.) * self.client_settings.camera.mouse_sensitivity,
        );
        self.camera_controls.sync_window(window);
        self.camera_controls
            .relative_motion(engine.input.relative_mouse_delta().to_array());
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
        self.locomotion_controls
            .source_pitch_input(&self.benilla.ui.take_binding_input());
        if before.phase != Phase::Playing || self.settings_ui.is_open() {
            self.locomotion_controls.clear_source_pitch();
        }
        let smoke = self.options.smoke.is_some();
        if self.camera_controls.take_cancelled() {
            self.submit(Command::CancelPitchHandoff);
        }
        let both_engaged = self.camera_controls.take_both_engaged();
        #[cfg(target_arch = "wasm32")]
        let mut pitch_handoff_observed = (false, None);
        #[cfg(target_arch = "wasm32")]
        let input_camera_pitch = self.world.camera_movement_pitch();
        let mut locomotion_input_changed = false;
        if smoke {
            if !runtime_metrics::enabled() {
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
            }
            // Playing input is owned by the fixed-step driver below. A second
            // render-frame driver would switch local movement back to world
            // steering and change facing even when no simulation tick runs.
            match before.phase {
                Phase::Menu if self.phase_age > 1.0 => verify::autopilot(&mut self.simulation),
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
            let [pitch_up, pitch_down] = self.locomotion_controls.pitch_keys();
            let right_mouse = self.camera_controls.mouse_look();
            let mouse_motion = camera_action
                .is_some_and(|action| right_mouse && action.drag_pixels.iter().any(|v| *v != 0.));
            let mouse_pitch =
                (both_engaged || mouse_motion).then(|| self.world.camera_movement_pitch());
            #[cfg(target_arch = "wasm32")]
            {
                pitch_handoff_observed = (both_engaged, mouse_pitch);
            }
            self.submit(Command::SwimControl(menilla_movement::swim::Control {
                mouse_pitch,
                right_mouse,
                pitch_up,
                pitch_down,
            }));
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
        self.simulation
            .set_hero_room_reach(self.world.hero_room_reach(engine));
        let core_timing = runtime_metrics::section(runtime_metrics::Section::CoreStep);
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
        drop(core_timing);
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
        self.benilla
            .set_camera_looking(self.camera_controls.dragging());
        let world_timing = runtime_metrics::section(runtime_metrics::Section::WorldSync);
        self.benilla.prepare_actor_animations(&mut self.world);
        self.world.sync(engine, &snapshot, &events, presentation_dt);
        drop(world_timing);
        self.contacts.sync(&snapshot, &events);
        if let Some(audio) = &mut self.audio {
            audio.sync_source_cvars(self.benilla.ui.script(), native(window).has_focus());
            audio.source_audio_environment(self.world.source_audio_environment(engine));
            let (eye, target, _) = self.world.view_frame(engine);
            let orientation = Quat::from_mat4(&Mat4::look_at_rh(eye, target, Vec3::Y).inverse());
            let listener = audio.source_listener(
                self.world.source_listener_character(&snapshot),
                menilla_world::sound::host::ListenerPose {
                    position: eye,
                    rotation: orientation,
                },
            );
            let space = self.benilla.source_audio_space(engine, &self.world);
            audio.sync(
                &snapshot,
                &events,
                presentation_dt,
                listener.position.to_array(),
                listener.rotation.to_array(),
                &space,
                self.world.source_audio_minute(),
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
        let view_timing = runtime_metrics::section(runtime_metrics::Section::ViewQueue);
        self.benilla
            .queue(&snapshot, &events, presentation_dt, engine.size());
        drop(view_timing);
        // Drain even if audio initialization failed: FrameXML queues belong to
        // this frame and must never accumulate or replay after a later action.
        let sounds = self.benilla.ui.take_sounds();
        let music = self.benilla.ui.take_music();
        if let Some(audio) = &mut self.audio {
            audio.ui_requests(sounds);
            audio.music_requests(music);
        }
        #[cfg(target_arch = "wasm32")]
        crate::validation::source_input::observe(
            snapshot.phase,
            self.map_loading.active,
            self.camera_controls.dragging(),
            self.camera_controls.captured(),
            camera_action.unwrap_or_default().drag_pixels,
            self.world.camera_facing_yaw(),
            (
                pitch_handoff_observed.0,
                pitch_handoff_observed.1,
                input_camera_pitch,
            ),
        );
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
        let ui_timing = runtime_metrics::section(runtime_metrics::Section::UiLayout);
        let input = self.ui.begin_frame(native(window));
        let ((mut intent, settings_intent), output) =
            input.run(|root| {
                let (mut intent, settings_intent) = ui::draw_overlay(
                    root,
                    &snapshot,
                    &mut self.survivors_ui,
                    &mut self.settings_ui,
                );
                if let Some(error) = self
                    .appearance
                    .error()
                    .or(self.world.mage_appearance_error())
                {
                    if let Some(response) = myth::egui::egui::Window::new(text(
                        "client.ui.appearance_warning",
                    ))
                    .show(root.ctx(), |ui| {
                        ui.label(error);
                    }) {
                        intent.pointer_regions.push(response.response.rect);
                    }
                }
                if let Some(warning) = &self.profile_warning {
                    if let Some(window) = myth::egui::egui::Window::new(text(
                        "client.ui.profile_warning",
                    ))
                    .show(root.ctx(), |ui| {
                        ui.label(warning);
                    }) {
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
                    self.camera_controls.captured(),
                );
                (intent, settings_intent)
            });
        self.ui.end_frame(native(window), output);
        drop(ui_timing);
        self.menu_drawn = snapshot.phase == Phase::Menu;
        self.wow_cursor.finish_frame(window);
        self.benilla.ui.sync_world_hover(
            &snapshot,
            self.wow_cursor.hovered(),
            self.camera_controls.dragging(),
        );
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
                .ok_or_else(|| text("client.settings.preserve").to_string())
                .and_then(|store| store.save(&settings));
            if result.is_ok() {
                survivors_i18n::set_locale(settings.locale);
                native(window).set_title(self.options.window_title());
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
        if let Some(appearance) = intent.select_appearance {
            if let Err(error) = self.select_appearance(appearance) {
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
                self.profile_warning = Some(message(
                    "client.progress.update",
                    &[("error", format!("{error:?}"))],
                ));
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
                    self.profile_warning = Some(message(
                        "client.profile.save",
                        &[("error", error.to_string())],
                    ));
                } else {
                    self.saved_progress = self.progress.snapshot();
                    self.saved_gear = gear;
                    self.saved_talents = talents;
                    self.saved_discoveries = self.discovered_jewelry.clone();
                }
            }
        }
        self.camera_controls.sync_window(window);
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
        let _perf = runtime_metrics::enabled().then(runtime_metrics::render);
        let source_timing =
            runtime_metrics::section(runtime_metrics::Section::SourceAfterAnimation);
        let sound_timing = runtime_metrics::section(runtime_metrics::Section::SourceSoundGather);
        // Always drain; disabling audio must not queue stale attacks for later.
        let cast_events = self.world.drain_hero_cast_events(engine);
        let npc_combat_events = self.world.drain_npc_combat_events(engine);
        let mut model_events = self.world.drain_source_sound_events(engine);
        // Owner facts are consumed only by the audio pool. With audio present,
        // keep the full live set every frame, including frames without markers.
        let mut model_owners = if self.audio.is_some() {
            self.world.source_sound_owners(engine)
        } else {
            Vec::new()
        };
        let footfalls = self.world.drain_source_footfalls(engine);
        drop(sound_timing);
        let snapshot = self.simulation.snapshot();
        let mut contacts = Vec::new();
        for event in cast_events {
            if let Some(position) = self.world.hero_event_point(engine, &event) {
                contacts.extend(self.contacts.hero_marker(
                    event.attack_id,
                    event.instance,
                    event.ident,
                    position,
                ));
                if let Some(audio) = &mut self.audio {
                    let space = self.benilla.source_audio_space(engine, &self.world);
                    audio.animation_event(
                        &snapshot,
                        event.attack_id,
                        event.instance,
                        event.ident,
                        position,
                        &space,
                    );
                }
            }
        }
        for event in &npc_combat_events {
            contacts.extend(self.contacts.npc_marker(event.clone()));
        }
        let wounds = contacts
            .iter()
            .filter(|receipt| receipt.result.damaging_melee())
            .map(|receipt| menilla_world::sound::combat::VictimImpact {
                victim: receipt.result.victim,
                critical: receipt.result.critical,
                kind: menilla_world::sound::combat::ImpactKind::Melee,
                source_hand: None,
                source_position: receipt.position,
            })
            .collect::<Vec<_>>();
        self.world.queue_source_impacts(&wounds);
        self.benilla
            .present_source_blood(&self.world.source_blood_requests(engine, &contacts));
        if let Some(audio) = &mut self.audio {
            let space = self.benilla.source_audio_space(engine, &self.world);
            audio.npc_animation_events(&snapshot, npc_combat_events, &space);
            audio.source_contact_receipts(&snapshot, &contacts, &space);
            audio.source_footfall_events(&snapshot, footfalls);
        }
        self.benilla.after_animation(engine, &mut self.world);
        let (gameobject_events, gameobject_owners) = self.benilla.take_gameobject_sounds();
        model_events.extend(gameobject_events);
        model_owners.extend(gameobject_owners);
        if let Some(audio) = &mut self.audio {
            audio.source_model_events(model_events, &model_owners);
        }
        let missile_events = self.benilla.take_missile_events();
        if let Some(audio) = &mut self.audio {
            audio.source_missile_events(&missile_events);
        }
        drop(source_timing);
        let preview_timing = runtime_metrics::section(runtime_metrics::Section::PreviewRender);
        let preview_context = menilla_world::presentation::preview::PreviewContext::from_scene(
            self.world.source_scene(),
            |name| self.benilla.ui.cvar(name),
        );
        self.target_portrait.set_context(preview_context);
        self.player_portrait.set_context(preview_context);
        self.character_preview.set_context(preview_context);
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
        drop(preview_timing);
        let Some(composer) = engine.compose_frame() else {
            return;
        };
        self.ui
            .resolve_textures(composer.device(), composer.resource_manager());
        let ui = &mut self.ui;
        let (far, near, stock_ui) = self.benilla.frame_parts();
        let world = &mut self.world;
        composer
            .add_custom_pass(
                HookStage::AfterTransparentDepth(-57_000),
                move |graph, bb| benilla_view::wire_hdr(far, graph, bb),
            )
            .add_custom_pass(HookStage::BeforePostProcess, move |graph, bb| {
                let bb = benilla_view::wire_hdr(near, graph, bb);
                world.wire_scene(graph, bb)
            })
            .add_custom_pass(HookStage::AfterPostProcess, move |graph, blackboard| {
                let blackboard = stock_ui.wire(graph, blackboard, None);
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
        runtime_metrics::presented(
            engine,
            self.phase == Phase::Playing,
            self.map_loading.active,
        );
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
            #[cfg(target_arch = "wasm32")]
            crate::web::notify("ready", "");
        }
    }

    fn should_exit(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if self.exit {
            crate::web::notify("stopped", "");
        }
        runtime_metrics::should_exit(self.exit)
    }
}
