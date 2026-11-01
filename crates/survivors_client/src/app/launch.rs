use super::*;
#[path = "asset_location.rs"]
mod asset_location;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    crate::platform::configure_application_identity()?;
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut options = Options {
        launch_started: Some(Instant::now()),
        seed: 42,
        assets: PathBuf::from("cache/native-wow"),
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
    let mut explicit_data = None;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        if argument == "--help" {
            println!("Source environment: --minute 0..1439 (default 720), --weather 'kind,grade[;kind,grade,smooth@seconds]' (1 rain, 2 snow)");
            println!("World feedback capture fixtures: --capture-ui feedback|boundary|guardian");
            println!(
                "Myth Survivors — one current client\n  --data BUNDLE.mpq|WOW_DATA_DIR (explicit override; default bundle is located from the EXE, WOW_DATA env ignored)\n  --assets DIR (optional diagnostic location; no GLB/cache prerequisite)\n  --class mage|warrior|paladin|hunter|rogue|priest|shaman|warlock|druid --region elwynn|duskwood|wsg|ungoro|ab|feralas|arena|sm|av|brm|aq|naxx\n  --seed N --size WIDTHxHEIGHT\n  --locale zh-CN|en-US (session override; settings also persist language)\n  --camera-yaw DEGREES --camera-pitch DEGREES --camera-distance YARDS\n  --verify-core DIR (CPU Mage regression, no assets)\n  --verify-content DIR (CPU 9 classes x 12 maps replay, no assets)\n  --verify-level DIR (CPU native MPQ level acceptance)\n  --verify-audio DIR [--audio true|false] (real MPQ PCM and optional device probe)\n  --audio true|false (native playback, default true)\n  --smoke-dir DIR [--smoke-speed 1..8] (native injected-input acceptance)\n  --capture FILE --capture-seconds N (complete final surface)\n  --capture-ui menu|options|ready|upgrade|reroll|equipment|markers|decals|armory|talents|character|victory|target|guardian|combat|collection|drops|codex|buffs|bosscast|castfx|pause\n  --inspect mage|monster|portrait --pose CLIP --pose-time SECONDS\n  --effect SPELL_KEY (all 103 class spells; capture-only presentation fixture)\n  --profile-dir DIR (isolated native equipment profile)\n  --motion-scenario run-cast|standing-jump|running-jump|strafe-left|strafe-right|backpedal|turn|transitions|fall|jump-fall|camera-follow\n  --capture-ui-motion reveal|hover|hover-cycle|select|reroll|rotate-left|rotate-right --capture-ui-time SECONDS (0..10, default 2; rotation requires armory-profile and runs for at least 3 seconds)\n  --capture-frames DIR (20 FPS motion or UI sequence beside --capture)\n  --fall-lab true (explicit 20-yard validation platform)\n  --input-lab true (native movement fixture without enemy spawns)"
            );
            return Ok(());
        }
        let value = args
            .next()
            .ok_or_else(|| format!("Missing value for {argument}"))?;
        match argument.as_str() {
            "--locale" => options.locale = Some(value.parse()?),
            "--capture-ui" => options.capture_ui = Some(value),
            "--capture-ui-motion" => options.capture_ui_motion = Some(value),
            "--capture-ui-time" => options.capture_ui_time = value.parse()?,
            "--fall-lab" => options.fall_lab = value.parse()?,
            "--input-lab" => options.input_lab = value.parse()?,
            "--assets" => options.assets = value.into(),
            "--data" => explicit_data = Some(PathBuf::from(value)),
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
            "--minute" => {
                let minute = value.parse::<u32>()?;
                if minute >= 1440 {
                    return Err("--minute must be 0..1439".into());
                }
                options.source_minute = Some(minute);
            }
            "--weather" => options.source_weather = Some(value),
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
                        | "options"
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
            "--capture-ui menu|options|loading|ready|upgrade|reroll|equipment|markers|decals|armory|armory-profile|talents|character|victory|target|guardian|combat|collection|drops|codex|buffs|bosscast|castfx|pause requires --capture".into(),
        );
    }
    if !options.capture_ui_time.is_finite() || !(0.0..=10.0).contains(&options.capture_ui_time) {
        return Err("--capture-ui-time must be within 0..10 seconds".into());
    }
    if options.capture_ui_motion.as_deref().is_some_and(|m| {
        !matches!(
            m,
            "reveal"
                | "hover"
                | "hover-cycle"
                | "select"
                | "reroll"
                | "rotate-left"
                | "rotate-right"
                | "return-home"
        )
    }) || (options.capture_ui_motion.is_some() && options.capture_ui.is_none())
    {
        return Err(
            "--capture-ui-motion reveal|hover|hover-cycle|select|reroll|rotate-left|rotate-right|return-home requires --capture-ui"
                .into(),
        );
    }
    if options.capture_ui_motion.as_deref() == Some("return-home")
        && options.capture_ui.as_deref() != Some("guardian")
    {
        return Err("return-home captures require --capture-ui guardian".into());
    }
    if matches!(
        options.capture_ui_motion.as_deref(),
        Some("rotate-left" | "rotate-right")
    ) {
        if options.capture_ui.as_deref() != Some("armory-profile") {
            return Err("rotation captures require --capture-ui armory-profile".into());
        }
        // Two seconds held, followed by release and a stable rest interval.
        options.capture_ui_time = options.capture_ui_time.max(3.0);
    }
    if options
        .motion_scenario
        .as_deref()
        .is_some_and(|s| matches!(s, "fall" | "jump-fall"))
        && !options.fall_lab
    {
        return Err("fall captures require explicit --fall-lab true geometry fixture".into());
    }
    let stored_locale = if options.capture.is_some() && options.profile_directory.is_none() {
        survivors_i18n::Locale::default()
    } else {
        settings::SettingsStore::new(&options.settings_directory())
            .load()
            .map(|settings| settings.locale)
            .unwrap_or_default()
    };
    survivors_i18n::set_locale(settings_runtime::resolve_locale(
        options.locale,
        stored_locale,
    ));
    if let Some(directory) = &options.verify_content {
        return verify::run_content(directory);
    }
    if let Some(directory) = &options.verify {
        return verify::run(directory);
    }
    if options.input_lab && (options.capture.is_some() || options.smoke.is_some()) {
        return Err("--input-lab is only a standalone native locomotion input fixture".into());
    }
    options.data = asset_location::resolve(explicit_data)?;
    let source_started = Instant::now();
    println!("Loading game resources from {}", options.data.display());
    // Explicit capture/rules fixtures load synchronously. Ordinary interactive
    // startup reads menu actors only; Start is gated on the background map job.
    let eager = (options.capture.is_some()
        && !matches!(
            options.capture_ui.as_deref(),
            Some("menu" | "options" | "loading" | "armory-profile")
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
        return capture::capture(&options);
    }
    if let Some(directory) = &options.verify_audio {
        wow_audio::verify(
            &options.data,
            options.package.as_ref().unwrap(),
            directory,
            options.audio_enabled,
        )?;
        return Ok(());
    }
    let size = options.size;
    let smoke = options.smoke.is_some();
    let title = options.window_title();
    OPTIONS.set(options).map_err(|_| "Duplicate startup")?;
    let app = App::new()
        .with_title(title)
        .with_inner_size(size.0, size.1)
        .with_settings(renderer_settings());
    crate::platform::configure_application_window(app).run::<Box<Game>>()?;
    if smoke
        && !runtime_metrics::measurement_completed()
        && SMOKE_STATUS.load(Ordering::Relaxed) != 1
    {
        return Err(
            "Native smoke did not complete a victory and restart; see native-smoke.json".into(),
        );
    }
    Ok(())
}
