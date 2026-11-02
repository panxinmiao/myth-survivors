use super::*;

pub(super) struct PreparedMapViews {
    pub portrait: unit_portrait::UnitPortrait,
    pub attachments: wow_attachments::AttachmentLibrary,
    pub forms: unit_portrait::PlayerFormModels,
}

impl Game {
    fn appearance_request(&self) -> menilla_assets::CharacterAppearanceRequest {
        self.saved_appearance.native_request(
            &self.simulation.snapshot().gear.equipped,
            class_presentation::weapon_sheathed(self.options.selection.class_id),
            self.client_settings.show_helmet,
        )
    }

    fn appearance_ready_for_run(&self) -> bool {
        let key = crate::assets::content::CharacterAppearanceCacheKey::new(
            &self.options.package.as_ref().unwrap().source.fingerprint,
            self.options.selection.class_id.raw(),
            self.appearance_request(),
        )
        .asset_key();
        self.world_appearance.as_ref().is_some_and(|appearance| {
            appearance.key == key && self.world.mage_appearance_key() == Some(key.as_str())
        }) && self.world_appearance_rig.is_some()
            && self.world_appearance_effects.is_some()
    }

    pub(super) fn select_appearance(
        &mut self,
        appearance: equipment_profile::AppearanceProfile,
    ) -> Result<(), String> {
        if self.simulation.snapshot().phase != Phase::Menu || self.map_loading.active {
            return Err(text("appearance.menu_only").into());
        }
        self.survivors_ui
            .validate_appearance(self.options.selection.class_id, &appearance)?;
        if appearance == self.saved_appearance {
            return Ok(());
        }
        // Save before installing the identity. A failed transaction cannot leave
        // the menu displaying an unsaved choice, or overwrite a recovered save.
        let state = self.simulation.snapshot();
        if let Some(store) = &self.profile_store {
            store
                .save_for_class_progress(
                    self.options.selection.class_id,
                    &state.gear,
                    &state.talents.profile,
                    &appearance,
                    &self.discovered_jewelry,
                    &self.progress.snapshot(),
                )
                .map_err(|error| {
                    message("appearance.save_failed", &[("error", error.to_string())])
                })?;
        } else if self.profile_warning.is_some() {
            return Err(text("client.profile.switch_blocked").into());
        }
        self.simulation
            .select_race(
                survivors_core::RaceId::from_raw(appearance.race_id).expect("validated race"),
            )
            .map_err(|e| format!("{e:?}"))?;
        self.saved_appearance = appearance;
        self.survivors_ui.set_appearance(&self.saved_appearance);
        self.world_appearance = None;
        self.world_appearance_rig = None;
        self.world_appearance_effects = None;
        self.profile_warning = None;
        Ok(())
    }

    pub(super) fn sync_appearance(&mut self, engine: &mut Engine) {
        self.benilla.ui.set_player_sex(self.saved_appearance.sex);
        let expected = self.appearance_request();
        self.appearance
            .request_for_identity(self.options.selection.class_id, expected);
        if let Some(ready) = self.appearance.poll() {
            if ready.class_id != self.options.selection.class_id || ready.request != expected {
                return;
            }
            let result = self
                .world
                .queue_appearance_with_rig(engine, &ready.world, &ready.rig)
                .and_then(|_| {
                    self.character_preview
                        .queue_appearance(engine, &ready.preview)
                })
                .and_then(|_| {
                    self.player_portrait
                        .queue_appearance_with_rig(engine, &ready.world, &ready.rig)
                });
            if let Err(error) = result {
                eprintln!("appearance_queue_failed={error}");
                self.appearance.fail(message(
                    "client.appearance.load",
                    &[("error", error.to_string())],
                ));
                if self.map_loading.active {
                    self.restore_menu_scene(engine);
                    self.map_loading.fail(error.to_string());
                }
            } else {
                if let Some(audio) = &mut self.audio {
                    audio.install_appearance_rig(&ready.rig);
                    audio.preload_model_sounds(
                        menilla_world::runtime::source_equipment::model_sound_kit_ids(
                            &ready.world.decoded,
                        ),
                    );
                }
                self.world
                    .queue_native_effect_assets(ready.native_effects.clone());
                self.world_appearance_effects = Some(ready.native_effects);
                self.world_appearance = Some(ready.world);
                self.world_appearance_rig = Some(ready.rig);
            }
            println!(
                "character_appearance={}",
                serde_json::json!({"class":ready.class_id.raw(),"displays":ready.display_ids,"show_helmet":ready.show_helmet,"worker":self.appearance.stats()})
            );
        }
    }
    pub(super) fn select_content(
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
                    return Err(text("client.profile.target_recovery").into());
                }
                self.discovered_jewelry = loaded.discovered_jewelry;
                (
                    loaded.profile,
                    loaded.talents,
                    if loaded.appearance_recorded {
                        loaded.appearance
                    } else {
                        equipment_profile::AppearanceProfile::for_new_class(
                            &self.saved_appearance,
                            selection.class_id,
                        )
                    },
                    loaded.progress,
                )
            } else {
                // A read error must never hide/replace an existing character's progress.
                if self.profile_warning.is_some() {
                    return Err(text("client.profile.switch_blocked").into());
                }
                let empty = next.snapshot();
                (
                    empty.gear,
                    empty.talents.profile,
                    equipment_profile::AppearanceProfile::for_new_class(
                        &self.saved_appearance,
                        selection.class_id,
                    ),
                    survivors_core::ClassProgress::new(selection.class_id).snapshot(),
                )
            };
        let progress =
            survivors_core::ClassProgress::from_snapshot(progress).map_err(|e| format!("{e:?}"))?;
        if !progress.is_unlocked(selection.region_id) {
            if !class_changed {
                return Err(text("client.progress.locked").into());
            }
            selection.region_id = survivors_core::RegionId::Elwynn;
            next = Simulation::with_config(
                self.options.seed,
                selection.config(&self.options.package.as_ref().unwrap().config),
            );
        }
        next.restore_gear(gear.clone())
            .map_err(|e| message("client.gear.restore", &[("error", format!("{e:?}"))]))?;
        next.restore_talents(talents.clone())
            .map_err(|e| message("client.talents.restore", &[("error", format!("{e:?}"))]))?;
        if let Some(race) = survivors_core::RaceId::from_raw(appearance.race_id)
            .filter(|race| race.allows_class(selection.class_id))
        {
            next.select_race(race).map_err(|e| format!("{e:?}"))?;
        }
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
        self.survivors_ui.set_appearance(&self.saved_appearance);
        self.survivors_ui.content_changed();
        self.benilla.clear_run();
        self.benilla.ui.select_target(None);
        self.target_portrait.request(None);
        if class_changed {
            self.world_appearance = None;
            self.world_appearance_rig = None;
            self.world_appearance_effects = None;
        }
        self.appearance
            .request_for_identity(selection.class_id, self.appearance_request());
        println!(
            "content_selected={}",
            serde_json::json!({"class":selection.class_id.raw(),"region":selection.region_id.raw(),"seed":self.options.seed})
        );
        Ok(())
    }
    pub(super) fn submit(&mut self, command: Command) {
        if command == Command::Start {
            if let Err(error) = self
                .survivors_ui
                .validate_appearance(self.options.selection.class_id, &self.saved_appearance)
            {
                self.profile_warning = Some(error);
                return;
            }
        }
        if command == Command::Start && !self.progress.is_unlocked(self.options.selection.region_id)
        {
            self.profile_warning = Some(text("client.progress.locked").into());
            return;
        }
        if matches!(command, Command::Start)
            && (!self.options.package.as_ref().unwrap().region_ready()
                || self.options.package.as_ref().unwrap().config.region_id
                    != self.options.selection.region_id
                || self.world.class_id != self.options.selection.class_id
                || !self.appearance_ready_for_run())
        {
            if let Some(audio) = &mut self.audio {
                audio.begin_world_entry();
            }
            runtime_metrics::map_requested();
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

    pub(super) fn install_map(
        &mut self,
        engine: &mut Engine,
        prepared: &mut map_loading::PreparedMap,
        views: Option<PreparedMapViews>,
    ) -> Result<(), String> {
        let _install_timing = crate::presentation::loading_metrics::Stage::new("install_map", "");
        if prepared.effects.is_none() {
            return Err(text("client.load.fx_not_ready").into());
        }
        let _simulation_timing =
            crate::presentation::loading_metrics::Stage::new("simulation_config", "");
        let current = self.simulation.snapshot();
        let observe = runtime_metrics::enabled();
        let config = {
            let _timing = observe
                .then(|| crate::presentation::loading_metrics::Stage::new("selection_config", ""));
            self.options.selection.config(&prepared.package.config)
        };
        let prepared_body_world = prepared
            .package
            .prepare_body_world()
            .map_err(|error| error.to_string())?;
        let mut simulation = {
            let _timing = observe.then(|| {
                crate::presentation::loading_metrics::Stage::new("simulation_construct", "")
            });
            Simulation::with_config_observed(self.options.seed, config, |name| {
                observe.then(|| crate::presentation::loading_metrics::Stage::new(name, ""))
            })
        };
        drop(prepared_body_world);
        {
            let _timing = observe
                .then(|| crate::presentation::loading_metrics::Stage::new("restore_profile", ""));
            simulation
                .restore_gear(current.gear)
                .map_err(|e| format!("{e:?}"))?;
            simulation
                .restore_talents(current.talents.profile)
                .map_err(|e| format!("{e:?}"))?;
            simulation
                .select_race(
                    survivors_core::RaceId::from_raw(self.saved_appearance.race_id)
                        .ok_or_else(|| text("appearance.invalid_race").to_owned())?,
                )
                .map_err(|e| format!("{e:?}"))?;
        }
        drop(_simulation_timing);
        let mut options = self.options.clone();
        options.package = Some(prepared.package.clone());
        let PreparedMapViews {
            portrait: target_portrait,
            attachments,
            forms: player_form_portraits,
        } = if let Some(views) = views {
            views
        } else {
            PreparedMapViews {
                attachments: wow_attachments::AttachmentLibrary::load(
                    &prepared.package.source,
                    &prepared.package.manifest,
                )
                .map_err(|e| e.to_string())?,
                portrait: unit_portrait::UnitPortrait::new(engine, &prepared.package)
                    .map_err(|e| e.to_string())?,
                forms: unit_portrait::UnitPortrait::prepare_player_forms(engine, &prepared.package)
                    .map_err(|e| e.to_string())?,
            }
        };
        let previous_scene = engine.scene_manager.active_handle();
        let _world_timing = crate::presentation::loading_metrics::Stage::new("scene_new", "");
        let pose = self
            .world
            .reusable_pose(&prepared.package, options.selection.class_id);
        let result = SceneView::new_with_pose(engine, &simulation.snapshot(), &options, pose);
        drop(_world_timing);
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
        if let Some((appearance, rig)) = self
            .world_appearance
            .as_ref()
            .zip(self.world_appearance_rig.as_ref())
        {
            let _timing = crate::presentation::loading_metrics::Stage::new("queue_appearance", "");
            if let Err(error) = world.queue_appearance_with_rig(engine, appearance, rig) {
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
        if let Some(assets) = &self.world_appearance_effects {
            world.queue_native_effect_assets(assets.clone());
        }
        let _timing = crate::presentation::loading_metrics::Stage::new("install_presentation", "");
        self.player_portrait
            .install_player_forms(player_form_portraits);
        let _region_timing =
            crate::presentation::loading_metrics::Stage::new("install_region_ui", "");
        self.benilla.install_region(&prepared.package, attachments);
        drop(_region_timing);
        let _effects_timing =
            crate::presentation::loading_metrics::Stage::new("install_effects", "");
        let previous_effects = self
            .benilla
            .replace_effects(prepared.effects.take().expect("checked prepared effects"));
        drop(_effects_timing);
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
        let _audio_timing = crate::presentation::loading_metrics::Stage::new("install_audio", "");
        let previous_audio =
            if let (Some(audio), Some(region)) = (&mut self.audio, prepared.audio.take()) {
                let previous = audio.install_region(region);
                audio.preload_model_sounds(world.source_sound_kit_ids());
                if let Some(rig) = &self.world_appearance_rig {
                    audio.install_appearance_rig(rig);
                }
                Some(previous)
            } else {
                None
            };
        drop(_audio_timing);
        self.map_fallback = Some(MapFallback {
            target_portrait: previous_target_portrait,
            audio: previous_audio,
            effects: previous_effects,
            world: std::mem::replace(&mut self.world, world),
            scene: previous_scene.expect("active menu scene"),
            simulation: std::mem::replace(&mut self.simulation, simulation),
            package: self.options.package.as_ref().unwrap().clone(),
        });
        drop(_timing);
        self.options = options;
        self.map_loading.installing = true;
        self.map_ready_frames = 0;
        println!(
            "map_scene_installed={}",
            self.options.package.as_ref().unwrap().manifest["native_loading"]
        );
        Ok(())
    }

    pub(super) fn restore_menu_scene(&mut self, engine: &mut Engine) {
        if let Some(audio) = &mut self.audio {
            audio.cancel_world_entry();
        }
        if let Some(mut fallback) = self.map_fallback.take() {
            if let (Some(audio), Some(previous)) = (&mut self.audio, fallback.audio.take()) {
                audio.install_region(previous);
                if let Some(rig) = &self.world_appearance_rig {
                    audio.install_appearance_rig(rig);
                }
            }
            let failed_scene = engine.scene_manager.active_handle();
            engine.scene_manager.set_active(fallback.scene);
            if let Some(scene) = failed_scene {
                engine.scene_manager.remove_scene(scene);
            }
            self.target_portrait = fallback.target_portrait;
            self.benilla.restore_effects(fallback.effects);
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

    pub(super) fn update_map_loading(
        &mut self,
        engine: &mut Engine,
        window: &dyn Window,
        dt: f32,
    ) -> bool {
        self.map_loading.poll();
        if !self.map_loading.active {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(mut prepared) = self.map_loading.take_prepared() {
            if let Err(error) = self.install_map(engine, &mut prepared, None) {
                self.map_loading.retain_prepared(prepared);
                self.map_loading.fail(error);
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.advance_map_publication(engine);
        if self.map_loading.installing {
            let snapshot = self.simulation.snapshot();
            self.world.sync(engine, &snapshot, &[], 0.);
            self.map_loading.progress = Some(self.world.installation_progress());
            if let Some(error) = self
                .world
                .error(engine)
                .or_else(|| self.world.mage_appearance_error().map(str::to_owned))
                .or_else(|| self.appearance.error().map(str::to_owned))
            {
                self.restore_menu_scene(engine);
                self.map_loading.fail(error);
            } else if self.world.ready(engine)
                && self.benilla.textures_ready()
                && self.world_appearance.as_ref().is_some_and(|appearance| {
                    self.world.mage_appearance_key() == Some(appearance.key.as_str())
                })
            {
                self.map_ready_frames += 1;
            }
        }
        // Core stays Menu while the accepted entry's audio handoff has begun.
        let snapshot = self.simulation.snapshot();
        if let Some(audio) = &mut self.audio {
            if self.map_loading.error.is_some() {
                audio.cancel_world_entry();
            }
            let space = self.benilla.source_audio_space(engine, &self.world);
            audio.sync(
                &snapshot,
                &[],
                dt,
                [0., 0., 0.],
                Quat::IDENTITY.to_array(),
                &space,
                self.world.source_audio_minute(),
            );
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
                false,
            );
            intent
        });
        self.ui.end_frame(native(window), output);
        self.wow_cursor.finish_frame(window);
        if intent.cancel {
            #[cfg(target_arch = "wasm32")]
            if let Some(publication) = self.map_publication.take() {
                // No new scene is active yet. Keep decoded assets for an
                // explicit retry, but drop unpublished portrait view leases.
                self.map_loading.retain_prepared(publication.prepared);
            }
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
            if let Some(audio) = &mut self.audio {
                audio.begin_world_entry();
            }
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
            runtime_metrics::map_ready();
            self.camera_controls.cancel();
            self.locomotion_controls.cancel();
            self.submit(Command::Start);
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn advance_map_publication(&mut self, engine: &mut Engine) {
        if self.map_publication.is_none() {
            if let Some(prepared) = self.map_loading.take_prepared() {
                self.map_publication = Some(map_publication::MapPublication::new(prepared));
                // Let the first publication label paint before copying model
                // buffers into Myth's resource storages.
                self.map_loading.progress = self.map_publication.as_ref().map(|p| p.progress());
                return;
            }
        }
        let Some(mut publication) = self.map_publication.take() else {
            return;
        };
        match publication.advance(engine) {
            Ok(false) => {
                self.map_loading.progress = Some(publication.progress());
                self.map_publication = Some(publication);
            }
            Ok(true) => {
                self.map_loading.progress = Some(publication.progress());
                let views = publication.take_views();
                if let Err(error) = self.install_map(engine, &mut publication.prepared, Some(views))
                {
                    self.map_loading.retain_prepared(publication.prepared);
                    self.map_loading.fail(error);
                }
            }
            Err(error) => {
                self.map_loading.retain_prepared(publication.prepared);
                self.map_loading.fail(error);
            }
        }
    }

    pub(super) fn capture_scene(&mut self, engine: &mut Engine, label: &str) {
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

    pub(super) fn finish_capture(&mut self, engine: &mut Engine) {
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

    pub(super) fn finish_smoke(&mut self, won: bool) {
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
