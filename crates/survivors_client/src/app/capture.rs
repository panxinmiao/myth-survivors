use super::*;
use crate::presentation::wow_actor_pose;

#[path = "capture/hover_feedback.rs"]
mod hover_feedback;

pub(super) fn capture(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let guardian_return = options.capture_ui_motion.as_deref() == Some("return-home");
    let npc_spell_capture = options.capture_ui.as_deref() == Some("castfx");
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
    let mut capture_appearance = equipment_profile::AppearanceProfile::default();
    if options.inspect.is_none() {
        if let Some(directory) = &options.profile_directory {
            let loaded = equipment_profile::ProfileStore::in_directory(directory)
                .load_for_class(options.selection.class_id)?;
            if loaded.appearance_recorded {
                capture_appearance = loaded.appearance;
                simulation.select_race(
                    survivors_core::RaceId::from_raw(capture_appearance.race_id)
                        .ok_or("invalid capture race")?,
                )?;
            }
        }
    }
    // Run/ready captures can exercise actual, legally restored class talents and
    // forms without inventing a second presentation-only player state. Only an
    // explicit isolated profile directory is read, and captures never save it.
    if options.capture_ui.is_none() || options.capture_ui.as_deref() == Some("ready") {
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
    if let Some(view) = &mut benilla {
        view.ui.set_player_sex(capture_appearance.sex);
        if npc_spell_capture {
            view.ui.probe_nameplates()?;
        }
    }
    // Asset inspections must expose the inspected model without a Menu overlay.
    let mut capture_ui = options
        .inspect
        .is_none()
        .then(|| capture_ui::CaptureUi::new(&engine, options.size));
    let mut survivors_ui = if let Some(ui) = &capture_ui {
        ui::configure(&ui.context);
        let mut game_ui = survivors_ui::SurvivorsUi::new(&ui.context, &options.data)?;
        game_ui.set_appearance(&capture_appearance);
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
                stage: "terrain_textures",
                completed: 4,
                total: 9,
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
            .character_appearance_with_identity(
                options.selection.class_id.raw(),
                capture_appearance.native_request(
                    &simulation.snapshot().gear.equipped,
                    class_presentation::weapon_sheathed(options.selection.class_id),
                    capture_show_helmet,
                ),
            )?;
        let rig = wow_actor_pose::prepare_appearance_rig(
            &options.package.as_ref().unwrap().source,
            options.selection.class_id,
            &appearance,
        )?;
        world.queue_native_effect_assets(wow_assets::load_native_effects(
            &options.package.as_ref().unwrap().source,
            [appearance.decoded.as_ref()],
        )?);
        world.queue_appearance_with_rig(&engine, &appearance, &rig)?;
        if let Some(portrait) = &mut player_portrait {
            portrait.queue_appearance_with_rig(&engine, &appearance, &rig)?;
        }
        initial_appearance_key = Some(appearance.key.clone());
    }
    world.resize(&mut engine, options.size.0 as f32 / options.size.1 as f32);
    let loading = Instant::now();
    loop {
        if let Some(view) = &mut benilla {
            view.prepare_actor_animations(&mut world);
        }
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
            let request = capture_appearance.native_request(
                &simulation.snapshot().gear.equipped,
                false,
                capture_show_helmet,
            );
            let source = &options.package.as_ref().unwrap().source;
            let appearance = source
                .character_appearance_with_identity(options.selection.class_id.raw(), request)?;
            preview.queue_appearance(&engine, &appearance)?;
            let world_appearance = source.character_appearance_with_identity(
                options.selection.class_id.raw(),
                menilla_assets::CharacterAppearanceRequest {
                    weapon_sheathed: class_presentation::weapon_sheathed(
                        options.selection.class_id,
                    ),
                    ..request
                },
            )?;
            let rig = wow_actor_pose::prepare_appearance_rig(
                source,
                options.selection.class_id,
                &world_appearance,
            )?;
            world.queue_native_effect_assets(wow_assets::load_native_effects(
                source,
                [world_appearance.decoded.as_ref()],
            )?);
            world.queue_appearance_with_rig(&engine, &world_appearance, &rig)?;
            if let Some(portrait) = &mut player_portrait {
                portrait.queue_appearance_with_rig(&engine, &world_appearance, &rig)?;
            }
            let loading = Instant::now();
            while !preview.ready()
                || world.mage_appearance_key() != Some(world_appearance.key.as_str())
            {
                engine.update(0.);
                if let Some(view) = &mut benilla {
                    view.prepare_actor_animations(&mut world);
                }
                world.sync(&mut engine, &simulation.snapshot(), &[], 0.);
                preview.set_context(
                    menilla_world::presentation::preview::PreviewContext::from_scene(
                        world.source_scene(),
                        |name| benilla.as_ref().and_then(|b| b.ui.cvar(name)),
                    ),
                );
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
        if let Some(view) = &mut benilla {
            view.prepare_actor_animations(&mut world);
        }
        world.sync(&mut engine, &state, &[], 0.);
        engine.update(0.);
        if let Some(view) = &mut benilla {
            view.queue(&state, &[], 0., options.size);
            view.after_animation(&mut engine, &mut world);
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
                preview.set_context(
                    menilla_world::presentation::preview::PreviewContext::from_scene(
                        world.source_scene(),
                        |name| benilla.as_ref().and_then(|b| b.ui.cvar(name)),
                    ),
                );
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
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
            world.sync(&mut engine, &state, &events, survivors_core::FIXED_DT);
            engine.update(survivors_core::FIXED_DT);
            if let Some(benilla) = &mut benilla {
                benilla.queue(&state, &events, survivors_core::FIXED_DT, options.size);
                benilla.after_animation(&mut engine, &mut world);
            }
            // Silent capture consumes the same one-shot pose queue as native render.
            world.drain_hero_cast_events(&engine);
            world.drain_source_sound_events(&engine);
            world.drain_source_footfalls(&engine);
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
        if guardian_return {
            enemy.position.x -= 4.;
            enemy.hp = enemy.max_hp;
            enemy.root_remaining = 4.;
        }
        state.guardians.lairs = vec![survivors_core::GuardianLairSnapshot {
            index: 0,
            archetype_id: 609,
            position: enemy.position,
            entity_id: Some(enemy.id),
            status: if guardian_return {
                survivors_core::GuardianStatus::Dormant
            } else {
                survivors_core::GuardianStatus::Awake
            },
            respawn_seconds: 0.,
            casting_remaining: 0.,
        }];
        state.enemies = vec![enemy.clone()];
        if matches!(options.capture_ui.as_deref(), Some("bosscast" | "castfx")) {
            let fire = options.capture_ui.as_deref() == Some("castfx");
            if fire {
                // Presentation-only pet beside the hero; no Core talent/profile edit.
                state.talents.pet = Some(survivors_core::TalentPetSnapshot {
                    position: state.hero.position + RuleVec2::new(4., -2.),
                    facing: 0.,
                    display_id: 110,
                    scale: 0.55,
                });
                state.projectiles.clear();
                state.enemies[0].casting = Some(survivors_core::EnemyCastSnapshot {
                    spell_id: 133,
                    remaining: 1.6,
                    total: 1.6,
                });
                state.guardians.lairs[0].casting_remaining = 1.6;
            }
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
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
            world.sync(&mut engine, &state, &[], 1. / 60.);
            engine.update(1. / 60.);
        }
        if let Some(view) = &mut benilla {
            view.queue(&state, &[], 0., options.size);
            view.ui.select_target(Some(enemy.id));
            view.ui.update(&state, 0., options.size);
            view.after_animation(&mut engine, &mut world);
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
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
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
        if let Some(view) = &mut benilla {
            view.prepare_actor_animations(&mut world);
        }
        world.sync(&mut engine, &state, &events, 0.);
        engine.update(0.);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &events, 0., options.size);
            benilla.after_animation(&mut engine, &mut world);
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
        if let Some(view) = &mut benilla {
            view.prepare_actor_animations(&mut world);
        }
        world.sync(&mut engine, &state, &[], 0.0);
        engine.update(0.0);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &[], 0.0, options.size);
            benilla.after_animation(&mut engine, &mut world);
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
        if let Some(view) = &mut benilla {
            view.prepare_actor_animations(&mut world);
        }
        world.sync(&mut engine, &state, &simulation.drain_events(), 0.);
        if let Some(benilla) = &mut benilla {
            benilla.queue(&state, &[], 0., options.size);
            benilla.after_animation(&mut engine, &mut world);
        }
        preview_state = Some(state);
    } else if !matches!(
        options.capture_ui.as_deref(),
        Some("menu" | "loading" | "options")
    ) {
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
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
            world.sync(&mut engine, &state, &events, survivors_core::FIXED_DT);
            engine.update(survivors_core::FIXED_DT);
            if let Some(benilla) = &mut benilla {
                benilla.queue(&state, &events, survivors_core::FIXED_DT, options.size);
                benilla.after_animation(&mut engine, &mut world);
            }
            world.drain_hero_cast_events(&engine);
            world.drain_source_sound_events(&engine);
            world.drain_source_footfalls(&engine);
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
                    render_capture_frame(
                        &mut engine,
                        &mut world,
                        &mut benilla,
                        capture_ui.as_mut(),
                    )?;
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
    let mut npc_marker_samples = Vec::new();
    let mut pet_cast_samples = Vec::new();
    let rotation_direction = match options.capture_ui_motion.as_deref() {
        Some("rotate-left") => Some(-1.),
        Some("rotate-right") => Some(1.),
        _ => None,
    };
    let rotation_start = survivors_ui.as_ref().map(|ui| ui.preview_rotation());
    let mut rotation_samples = Vec::new();
    let mut options_preview = (options.capture_ui.as_deref() == Some("options")).then(|| {
        let mut panel = settings::SettingsUi::default();
        panel.open(&settings::ClientSettings::default());
        panel
    });
    let ui_frames = if capture_ui.is_some() {
        (options.capture_ui_time * 60.).round() as usize + 1
    } else {
        8
    };
    let ui_start = state.elapsed as f64;
    let visual_start = state.clone();
    for frame in 0..ui_frames {
        let presentation_time = frame as f32 / 60.;
        if guardian_return {
            // Inject only the render trajectory; the Core leash test covers real
            // simulation movement. This exercises the same source gait and stop
            // transition without modifying gameplay or inventing an animation rate.
            state.elapsed = visual_start.elapsed + presentation_time;
            state.enemies[0].position = visual_start.enemies[0].position
                + RuleVec2::new(
                    survivors_core::GUARDIAN_RETURN_SPEED * presentation_time.min(0.6),
                    0.,
                );
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
            world.sync(&mut engine, &state, &[], 1. / 60.);
            if let Some(view) = &mut benilla {
                view.queue(&state, &[], 1. / 60., options.size);
            }
        } else if matches!(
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
            if npc_spell_capture {
                let remaining = (1.6 - sample_time).max(0.);
                state.guardians.lairs[0].casting_remaining = remaining;
                state.enemies[0].casting =
                    (remaining > 0.).then_some(survivors_core::EnemyCastSnapshot {
                        spell_id: 133,
                        remaining,
                        total: 1.6,
                    });
            }
            if options.capture_ui.as_deref() == Some("decals") && sample_time >= 2.4 {
                state.enemy_hazards.clear();
            }
            if npc_spell_capture {
                // Existing GO sample also launches one exact pet-caster projectile.
                // Only this cloned render snapshot changes; no rule step or damage.
                let pet = state.talents.pet.expect("castfx pet fixture");
                let target = &state.enemies[0];
                let total = (target.position - pet.position).length() / 20.;
                let age = (sample_time - 1.6).max(0.);
                state.projectiles = if frame >= 96 && age < total {
                    vec![survivors_core::ProjectileSnapshot {
                        id: 90_200,
                        caster: survivors_core::ProjectileCaster::TalentPet,
                        skill: survivors_core::SkillId::Frostbolt,
                        target: target.id,
                        origin: pet.position,
                        total,
                        position: pet.position + (target.position - pet.position) * (age / total),
                        target_position: target.position,
                        remaining: total - age,
                    }]
                } else {
                    vec![]
                };
            }
            let mut cast_events = if frame == 0 && npc_spell_capture {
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
            } else if frame == 96 && npc_spell_capture {
                // Explicit fixture GO, distinct from the deadline. Production
                // animation never turns an elapsed cast clock into a release.
                let hazard = &state.enemy_hazards[0];
                vec![survivors_core::Event::EnemyHazardTriggered {
                    id: hazard.id,
                    owner: hazard.owner,
                    spell_id: hazard.spell_id,
                    position: hazard.position,
                    direction: hazard.direction,
                    shape: hazard.shape,
                    active_remaining: 0.,
                }]
            } else if frame == 192 && npc_spell_capture {
                // An explicit presentation-only melee edge after the cast has
                // settled exercises the live source Swing marker drain too.
                let enemy = &state.enemies[0];
                vec![survivors_core::Event::EnemyAttack {
                    id: enemy.id,
                    position: enemy.position,
                    damage: 1.,
                }]
            } else {
                vec![]
            };
            if frame == 96 && npc_spell_capture {
                let pet = state.talents.pet.expect("castfx pet fixture");
                let target = &state.enemies[0];
                cast_events.push(survivors_core::Event::TalentPetCast {
                    skill: survivors_core::SkillId::Frostbolt,
                    projectile: 90_200,
                    target_id: target.id,
                    origin: pet.position,
                    target: target.position,
                });
            }
            if let Some(view) = &mut benilla {
                view.prepare_actor_animations(&mut world);
            }
            world.sync(
                &mut engine,
                &state,
                &cast_events,
                if npc_spell_capture { 1. / 60. } else { 0. },
            );
            if let Some(view) = &mut benilla {
                view.queue(&state, &cast_events, survivors_core::FIXED_DT, options.size);
            }
        }
        engine.update(if guardian_return || npc_spell_capture {
            1. / 60.
        } else {
            0.
        });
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
            portrait.set_context(
                menilla_world::presentation::preview::PreviewContext::from_scene(
                    world.source_scene(),
                    |name| view.ui.cvar(name),
                ),
            );
            portrait.render(&engine);
            view.ui.set_target_portrait_ready(portrait.ready());
        }
        if let (Some(portrait), Some(view)) = (&mut player_portrait, &mut benilla) {
            portrait.request(Some(class_presentation::player_portrait_role(&state)));
            portrait.set_context(
                menilla_world::presentation::preview::PreviewContext::from_scene(
                    world.source_scene(),
                    |name| view.ui.cvar(name),
                ),
            );
            portrait.render(&engine);
            view.ui.set_player_portrait_ready(portrait.ready());
        }
        if let Some(benilla) = &mut benilla {
            benilla.after_animation(&mut engine, &mut world);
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
            if let Some(direction) = rotation_direction {
                let size = myth::egui::egui::vec2(options.size.0 as f32, options.size.1 as f32);
                let scale = (size.x / 1600.).min(size.y / 900.);
                let origin = myth::egui::egui::Pos2::ZERO
                    + (size - myth::egui::egui::vec2(1600., 900.) * scale) * 0.5;
                let position = origin
                    + myth::egui::egui::vec2(if direction < 0. { 718.5 } else { 896.5 }, 830.5)
                        * scale;
                match frame {
                    5 => events.push(myth::egui::egui::Event::PointerMoved(position)),
                    6 | 126 => events.push(myth::egui::egui::Event::PointerButton {
                        pos: position,
                        button: myth::egui::egui::PointerButton::Primary,
                        pressed: frame == 6,
                        modifiers: Default::default(),
                    }),
                    _ => {}
                }
            }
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
                if let Some(panel) = &mut options_preview {
                    return ui::draw_overlay(root, &state, game_ui, panel).0;
                }
                game_ui.draw(root, &state)
            });
            if rotation_direction.is_some() {
                if intent.command.is_some() {
                    return Err("preview rotation unexpectedly emitted a gameplay command".into());
                }
                if frame % 3 == 0 || matches!(frame, 5 | 125) || frame + 1 == ui_frames {
                    rotation_samples.push(serde_json::json!({
                        "frame":frame,
                        "presentation_time":presentation_time,
                        "rotation":game_ui.preview_rotation(),
                        "pointer_down":(6..126).contains(&frame),
                    }));
                }
            }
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
        if let Some(preview) = &mut character_preview {
            // Sample after real UI input so the saved image uses this frame's
            // actual presentation rotation, including continuous held input.
            let rotation = survivors_ui
                .as_ref()
                .map_or(0.4, |ui| ui.preview_rotation());
            preview.set_context(
                menilla_world::presentation::preview::PreviewContext::from_scene(
                    world.source_scene(),
                    |name| benilla.as_ref().and_then(|b| b.ui.cvar(name)),
                ),
            );
            preview.render(&engine, rotation, 1. / 60.);
        }
        render_capture_frame(&mut engine, &mut world, &mut benilla, capture_ui.as_mut())?;
        if npc_spell_capture {
            if frame % 3 == 0 {
                let owner = Some(wow_actor_pose::TALENT_PET_OWNER);
                let fx = benilla.as_ref().map(|view| view.stats());
                pet_cast_samples.push(serde_json::json!({
                    "frame":frame,"presentation_time":presentation_time,
                    "go":frame == 96,"spell_id":116,"projectile_id":90_200,
                    "caster":"TalentPet","owner":owner,
                    "owner_registered":world.source_kit_owners().contains(&owner),
                    "root":world.source_unit_origin(&engine,Some(crate::presentation::wow_actor_pose::TALENT_PET_OWNER)),
                    "animation_start_serial":world.source_animation_start_serial(owner),
                    "actor":world.stats()["talent_pet"],
                    "active_missiles":fx.as_ref().map(|v| &v["effects"]["active_missiles"]),
                    "scope":"same-scene presentation fixture; actual pet source Kit intent/owner/FX, no Core mutation or invented Hit",
                }));
            }
            for event in world.drain_npc_combat_events(&engine) {
                npc_marker_samples.push(serde_json::json!({
                    "presentation_time":presentation_time,"attacker":event.attacker,
                    "instance":event.instance,"ident":String::from_utf8_lossy(&event.ident),
                    "position":event.position,
                }));
            }
        }
        if frame % 3 == 0 {
            if guardian_return || npc_spell_capture {
                world.refresh_animation_readback(&engine);
            }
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
    if let Some(direction) = rotation_direction {
        ui_interaction = serde_json::json!({
            "source":"headless egui PointerMoved and PointerButton -> real armory rotation controls -> Myth character preview",
            "scope":"GPU UI fixture; no OS input injection or gameplay command",
            "direction":if direction < 0. {"left"} else {"right"},
            "reference_size":[1600,900],
            "reference_pointer":[if direction < 0. {718.5} else {896.5},830.5],
            "injected_events":[
                {"frame":5,"event":"PointerMoved"},
                {"frame":6,"event":"PointerButton Primary pressed"},
                {"frame":126,"event":"PointerButton Primary released"}
            ],
            "initial_rotation":rotation_start,
            "final_rotation":survivors_ui.as_ref().map(|ui|ui.preview_rotation()),
            "samples":rotation_samples,
            "command":null,
            "gameplay_elapsed_unchanged":simulation.snapshot().elapsed == visual_start.elapsed,
        });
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
    let picking_probe = if options.capture_ui.as_deref() == Some("guardian") && !guardian_return {
        // Fixed guardian composition: this pixel is on the visible torso, not
        // a projection calculated by the picking code itself. Exercise the
        // same source unprojection/posed triangle/halo path used by mouse releases.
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
            "npc_live_combat_markers":npc_marker_samples,
            "pet_cast_fixture_samples":pet_cast_samples,
            "benilla":benilla.as_ref().map(|b|b.stats()),"target_portrait":target_portrait.as_ref().map(|p|p.stats()),
            "player_portrait":player_portrait.as_ref().map(|p|p.stats()),
            "native_assets":options.package.as_ref().map(|p|p.manifest["source"].clone()),
            "native_loading":options.package.as_ref().map(|p|p.manifest["native_loading"].clone()),
            "loading_ui_fixture":loading_preview.as_ref().map(|_| "Actual loading UI renderer, original BLPs; synthetic 4/9 ADT layer loading progress for visual inspection only"),
            "appearance_fixture":serde_json::json!({"show_helmet":capture_show_helmet,"equipped_display_ids":state.gear.equipped.map(|id| id.map_or(0, |v| v.definition().display_id)),"read_only_profile":options.profile_directory.is_some() && (options.capture_ui.is_none() || matches!(options.capture_ui.as_deref(),Some("armory-profile" | "ready")))}),
            "fixture":if guardian_return {Some("presentation-only guardian return trajectory at Core return speed, then stop; real source gait/pose/GPU; Core leash rules verified separately, no gameplay or OS input acceptance".to_owned())} else if matches!(options.capture_ui.as_deref(),Some("guardian"|"bosscast"|"castfx")) {Some("presentation-only guardian HP, position and awake fixture; optional cloned cast/hazard timer and source event; no gameplay damage; actual source target portrait and FrameXML".to_owned())} else if options.capture_ui.as_deref()==Some("buffs") {Some("presentation-only shield156 and Perception6/10sec snapshot; original BuffFrame reads same native feed".to_owned())} else if options.capture_ui.as_deref()==Some("equipment") {Some("presentation-only frozen original equipment offer; real core UI command transactions tested separately".to_owned())} else if matches!(options.capture_ui.as_deref(), Some("markers"|"decals")) {Some("presentation-only synthetic four hazard shapes and three pickup kinds; no rule mutation or native interaction acceptance".to_owned())} else if options.fall_lab {Some("explicit 20-yard triangle platform above imported ground; real core contacts, no snapshot edits".to_owned())} else {options.effect.map(|s|format!("presentation-only synthetic {s:?}; no rule mutation"))},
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
    if matches!(options.capture_ui.as_deref(), Some("guardian" | "markers")) && !guardian_return {
        hover_feedback::verify(
            &mut engine,
            &mut world,
            &mut benilla,
            &mut capture_ui,
            &state,
            options,
            path,
        )?;
    }
    println!(
        "Captured current client at {:.2}s: {} (see JSON for complete surface scope)",
        state.elapsed,
        path.display()
    );
    Ok(())
}

fn render_capture_frame(
    engine: &mut Engine,
    world: &mut SceneView,
    benilla: &mut Option<benilla_view::BenillaView>,
    mut ui: Option<&mut capture_ui::CaptureUi>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(ui) = ui.as_mut() {
        ui.upload(engine);
    }
    let (far, near, stock_ui) = if let Some(view) = benilla.as_mut() {
        let (far, near, stock_ui) = view.frame_parts();
        (Some(far), Some(near), Some(stock_ui))
    } else {
        (None, None, None)
    };
    engine
        .compose_frame()
        .ok_or("Myth frame unavailable")?
        .add_custom_pass(HookStage::AfterTransparentDepth(-57_000), |graph, bb| {
            if let Some(far) = far {
                benilla_view::wire_hdr(far, graph, bb)
            } else {
                bb
            }
        })
        .add_custom_pass(HookStage::BeforePostProcess, |graph, bb| {
            let bb = if let Some(near) = near {
                benilla_view::wire_hdr(near, graph, bb)
            } else {
                bb
            };
            world.wire_scene(graph, bb)
        })
        .add_custom_pass(HookStage::AfterPostProcess, |graph, bb| {
            let bb = if let Some(stock_ui) = stock_ui {
                stock_ui.wire(graph, bb, None)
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
