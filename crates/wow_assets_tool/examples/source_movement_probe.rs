//! One default-map standalone-MPQ movement probe. No renderer, save, fixture floor or tuning.
//! Only public Simulation::step(FIXED_DT) is timed; command/snapshot/report work stays outside.
use anyhow::{anyhow, ensure, Context, Result};
use menilla_movement::{BodyShape, BodyWorld};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf, time::Instant};
use survivors_client::assets::{RunSelection, WowPackage};
use survivors_core::{
    Command, Config, MovementInput, Phase, RegionId, Simulation, Snapshot, Vec2, FIXED_DT,
};

const TICKS: usize = 1200;
fn submit(sim: &mut Simulation, command: Command) -> Result<()> {
    sim.command(command.clone())
        .map_err(|e| anyhow!("command {command:?}: {e:?}"))
}
fn playing(sim: &mut Simulation) -> Result<usize> {
    let mut choices = 0;
    for _ in 0..8 {
        let s = sim.snapshot();
        match s.phase {
            Phase::Playing => return Ok(choices),
            Phase::Menu => submit(sim, Command::Start)?,
            Phase::Paused => submit(sim, Command::TogglePause)?,
            Phase::LevelUp => {
                let offer = s.offer.context("LevelUp without actual offer")?;
                ensure!(!offer.choices.is_empty(), "empty upgrade offer");
                submit(
                    sim,
                    Command::ChooseUpgrade {
                        index: 0,
                        offer_revision: offer.revision,
                    },
                )?;
                choices += 1;
            }
            Phase::EquipmentChoice => {
                let offer = s
                    .equipment
                    .offer
                    .context("equipment phase without actual offer")?;
                ensure!(!offer.choices.is_empty(), "empty equipment offer");
                submit(
                    sim,
                    Command::ChooseEquipment {
                        index: 0,
                        revision: offer.revision,
                    },
                )?;
                choices += 1;
            }
            phase => {
                return Err(anyhow!(
                    "run ended before bounded movement finished: {phase:?}"
                ))
            }
        }
    }
    Err(anyhow!(
        "could not resolve actual offer/pause through public commands"
    ))
}
fn feet(s: &Snapshot) -> [f32; 3] {
    [
        s.hero.position.x,
        s.hero.ground_y + s.hero.jump.height,
        s.hero.position.z,
    ]
}
fn finite(s: &Snapshot) -> bool {
    feet(s)
        .into_iter()
        .chain([
            s.hero.ground_y,
            s.hero.jump.height,
            s.hero.jump.vertical_speed,
            s.hero.jump.elapsed,
            s.hero.jump.launch_y,
            s.hero.jump.launch_speed,
            s.hero.jump.horizontal_velocity.x,
            s.hero.jump.horizontal_velocity.z,
            s.hero.locomotion.velocity.x,
            s.hero.locomotion.velocity.z,
            s.hero.locomotion.facing,
            s.hero.locomotion.speed,
        ])
        .all(f32::is_finite)
        && s.enemies
            .iter()
            .all(|e| e.position.x.is_finite() && e.position.z.is_finite() && e.hp.is_finite())
}
fn sample(tick: usize, s: &Snapshot) -> Value {
    json!({"tick":tick,"elapsed":s.elapsed,"feet":feet(s),"ground_y":s.hero.ground_y,"grounded":!s.hero.jump.airborne,"jump_sequence":s.hero.jump.sequence,"vertical_speed":s.hero.jump.vertical_speed,"enemies":s.enemies.len(),"phase":format!("{:?}",s.phase)})
}
fn percentile(sorted: &[u128], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.;
    }
    sorted[((sorted.len() - 1) as f64 * q).ceil() as usize] as f64 / 1000.
}
// Diagnostic only: use one already loaded map's original ADT wet cells. No liquid
// mesh, floor or mover state is fabricated, and no region matrix is searched.
fn swim_probe(
    package: &WowPackage,
    selection: RunSelection,
    mut config: Config,
    data: &PathBuf,
    output: &PathBuf,
    expand_arena: bool,
) -> Result<()> {
    use menilla_movement::{liquid_world::LiquidSubject, swim};
    let normal_start = config.start_position;
    let normal_half = config.arena_half_size;
    let normal_radius = config.battlefield_radius;
    let liquids = &config.body_geometry.liquids;
    let adt_count = package
        .environment
        .as_ref()
        .context("loaded region has no source environment")?
        .adt_liquids
        .len();
    let source_origin = liquids.origin();
    let threshold = swim::enter_depth(menilla_movement::mover::CAPSULE_HEIGHT);
    let mut selected = None;
    let mut sampled_cells = 0usize;
    // Normal battle bounds get first preference. The optional second pass is
    // explicit diagnostic configuration, never a production arena change.
    for expanded in [false, true] {
        if expanded && !expand_arena {
            break;
        }
        for (surface_index, surface) in liquids.surfaces().iter().take(adt_count).enumerate() {
            surface.for_each_wet_cell(|corners| {
                if selected.is_some() {
                    return;
                }
                sampled_cells += 1;
                let wx = corners.iter().map(|p| p[0]).sum::<f32>() * 0.25;
                let wy = corners.iter().map(|p| p[1]).sum::<f32>() * 0.25;
                let Some(wz) = surface.surface_z_at(wx, wy) else {
                    return;
                };
                let absolute = menilla_assets::wow_to_myth([wx, wy, wz]);
                let point = Vec2::new(absolute.x - source_origin[0], absolute.z - source_origin[2]);
                let in_normal = point.x.abs() < normal_half - 2.
                    && point.z.abs() < normal_half - 2.
                    && normal_radius.is_none_or(|r| point.length() < r - 2.);
                if (!expanded && !in_normal) || point.x.abs() >= 498. || point.z.abs() >= 498. {
                    return;
                }
                let Some(ground) = package.ground.sample(point) else {
                    return;
                };
                let mut subject = LiquidSubject::default();
                let Some(actual_surface) =
                    liquids.surface_at([point.x, ground, point.z], &mut subject, 2.)
                else {
                    return;
                };
                if !actual_surface.is_finite() || actual_surface - ground <= threshold + 0.25 {
                    return;
                }
                selected = Some((
                    surface_index,
                    [wx, wy, wz],
                    corners,
                    point,
                    ground,
                    actual_surface,
                    !in_normal,
                ));
            });
            if selected.is_some() {
                break;
            }
        }
        if selected.is_some() {
            break;
        }
    }
    let Some((surface_index, source_point, corners, start, ground, surface, expanded)) = selected
    else {
        let report = json!({"passed":false,"scope":"single-map real ADT liquid candidate selection only; no Core run","region":selection.region_id.key(),"liquid_surfaces":liquids.surface_count(),"adt_surfaces":adt_count,"sampled_wet_cells":sampled_cells,"diagnostic_expand_arena_requested":expand_arena,"reason":"No original wet-cell center with real support and source enter-depth inside permitted bounds. No fake liquid or floor substituted.","normal_battlefield_deep_water_reachability_verified":false});
        if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
        return Err(anyhow!(
            "no eligible source liquid sample; see {}",
            output.display()
        ));
    };
    if expanded {
        config.arena_half_size = 500.;
        config.battlefield_radius = None;
        config.ground_triangles = package
            .ground
            .triangles_in_rect(Vec2::new(-500., -500.), Vec2::new(500., 500.));
    }
    config.start_position = start;
    let world = config.body_geometry.clone();
    let mut sim = Simulation::with_config(selection.seed, config);
    playing(&mut sim)?;
    let initial = sim.snapshot();
    let mut subject = LiquidSubject::default();
    let initial_queried_surface = world.liquids.surface_at(feet(&initial), &mut subject, 2.);
    let mut trace = Vec::new();
    let mut failures = Vec::new();
    let (mut swimming_samples, mut exits, mut pitch_samples, mut steps) =
        (0usize, 0usize, 0usize, 0usize);
    let mut previous_swimming = false;
    let mut peak_speed = 0f32;
    let mut peak_pitch = 0f32;
    for tick in 0..240 {
        if let Err(error) = playing(&mut sim) {
            failures.push(error.to_string());
            break;
        }
        submit(
            &mut sim,
            Command::Locomotion(MovementInput {
                forward: 1.,
                facing: Some(0.),
                ..Default::default()
            }),
        )?;
        let pitch = if tick < 60 { -0.20 } else { 0.35 };
        submit(
            &mut sim,
            Command::SwimControl(swim::Control {
                mouse_pitch: Some(pitch),
                right_mouse: true,
                ..Default::default()
            }),
        )?;
        if tick == 120 {
            submit(&mut sim, Command::Jump)?;
        }
        sim.step(FIXED_DT);
        steps += 1;
        let snapshot = sim.snapshot();
        let state = snapshot.hero.swim;
        if !finite(&snapshot)
            || !state.pitch.is_finite()
            || !state.stroke_speed.is_finite()
            || state.liquid_surface.is_some_and(|y| !y.is_finite())
        {
            failures.push(format!("non-finite source swim state at step {}", tick + 1));
            break;
        }
        if state.swimming {
            swimming_samples += 1;
            peak_speed = peak_speed.max(state.stroke_speed);
            peak_pitch = peak_pitch.max(state.pitch.abs());
            if state.pitch.abs() > 0.05 {
                pitch_samples += 1;
            }
        }
        if previous_swimming && !state.swimming {
            exits += 1;
        }
        if tick % 15 == 0 || previous_swimming != state.swimming {
            trace.push(json!({"step":tick+1,"feet":feet(&snapshot),"elapsed":snapshot.elapsed,"grounded":!snapshot.hero.jump.airborne,"swimming":state.swimming,"pitch":state.pitch,"stroke_speed":state.stroke_speed,"liquid_surface":state.liquid_surface,"input_pitch":pitch,"jump_sequence":snapshot.hero.jump.sequence}));
        }
        previous_swimming = state.swimming;
        sim.drain_events();
    }
    let final_state = sim.snapshot();
    let last = feet(&final_state);
    let first = feet(&initial);
    let distance = ((last[0] - first[0]).powi(2) + (last[2] - first[2]).powi(2)).sqrt();
    if swimming_samples == 0 {
        failures.push("Core never entered source swimming".into());
    }
    if pitch_samples == 0 && exits == 0 {
        failures.push("Neither actual swim pitch nor a swim exit was observed".into());
    }
    if distance <= 0.1 || peak_speed <= 0. {
        failures.push("No actual source stroke displacement/speed was observed".into());
    }
    let report = json!({"passed":failures.is_empty(),"failures":failures,"scope":"One actual imported ADT wet cell -> independent LiquidWorld player query -> public Core commands/fixed steps. Not a renderer or normal battlefield reachability test.","source":{"data":data,"region":selection.region_id.key(),"seed":selection.seed,"surface_index":surface_index,"surface_count":world.liquids.surface_count(),"adt_surface_count":adt_count,"source_world_origin_render":source_origin,"original_wow_cell_center":source_point,"original_wow_wet_cell_corners":corners,"sampled_support_y":ground,"queried_surface_y":surface,"enter_depth":threshold,"initial_core_surface_query":initial_queried_surface},"diagnostic":{"spawn_relocated_to_actual_liquid":true,"normal_spawn":[normal_start.x,normal_start.z],"probe_spawn":[start.x,start.z],"arena_expanded":expanded,"normal_arena_half_size":normal_half,"normal_battlefield_radius":normal_radius,"probe_arena_half_size":sim.config().arena_half_size,"probe_battlefield_radius":sim.config().battlefield_radius,"source_support_triangle_faces":sim.config().ground_triangles.len(),"normal_battlefield_deep_water_reachability_verified":false,"note":"If arena expands, only the offline Config uses the already loaded real support triangles; production rules, liquid mesh and mover algorithms are unchanged."},"core":{"steps":steps,"swimming_samples":swimming_samples,"exit_transitions":exits,"pitched_swim_samples":pitch_samples,"peak_abs_swim_pitch":peak_pitch,"peak_stroke_speed":peak_speed,"horizontal_displacement":distance,"initial_feet":first,"final_feet":last,"trajectory":trace,"fingerprint":format!("{:016x}",sim.state_hash())},"gpu_or_fps_measured":false,"performance_measured":false});
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "source swim passed={} output={}",
        failures.is_empty(),
        output.display()
    );
    ensure!(
        failures.is_empty(),
        "source swim probe failed: {}",
        failures.join("; ")
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut data = PathBuf::from("assets/packs/myth-survivors.mpq");
    let mut output = None;
    let mut region = RegionId::Elwynn;
    let mut observe_swim = false;
    let mut expand_arena = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => data = PathBuf::from(args.next().context("--data PATH")?),
            "--output" => output = Some(PathBuf::from(args.next().context("--output JSON")?)),
            "--region" => {
                region = RegionId::from_key(&args.next().context("--region KEY")?)
                    .context("unknown region key")?
            }
            "--swim" => observe_swim = true,
            "--diagnostic-expand-arena" => expand_arena = true,
            "--help" | "-h" => {
                println!("source_movement_probe --data STANDALONE.mpq --output JSON [--region KEY] [--swim [--diagnostic-expand-arena]]");
                return Ok(());
            }
            _ => return Err(anyhow!("unknown argument {arg}")),
        }
    }
    let output = output.context("--output JSON is required")?;
    ensure!(
        data.is_file(),
        "--data must name the standalone MPQ, not an installation directory"
    );
    let load_started = Instant::now();
    let menu = WowPackage::load_menu(&data)?;
    let menu_ms = load_started.elapsed().as_secs_f64() * 1000.;
    ensure!(
        !expand_arena || observe_swim,
        "--diagnostic-expand-arena requires --swim"
    );
    let selection = RunSelection {
        region_id: region,
        ..RunSelection::default()
    };
    let region_started = Instant::now();
    let package = menu.load_region_for(selection.region_id, |_| {})?;
    let region_ms = region_started.elapsed().as_secs_f64() * 1000.;
    let config = selection.config(&package.config);
    if observe_swim {
        return swim_probe(&package, selection, config, &data, &output, expand_arena);
    }
    ensure!(package.region_ready(), "actual region package not ready");
    ensure!(
        !config.body_geometry.meshes.is_empty(),
        "loaded source body geometry is empty"
    );
    let mut audiences = BTreeMap::<String, [usize; 4]>::new();
    for mesh in &config.body_geometry.meshes {
        let row = audiences.entry(format!("{:?}", mesh.audience)).or_default();
        row[0] += 1;
        match &mesh.shape {
            BodyShape::Triangles(faces) => row[1] += faces.len(),
            BodyShape::ConvexHull(points) => {
                row[2] += 1;
                row[3] += points.len();
            }
        }
    }
    let audiences=audiences.into_iter().map(|(name,[meshes,triangle_faces,convex_hulls,hull_vertices])|(name,json!({"meshes":meshes,"triangle_faces":triangle_faces,"convex_hulls":convex_hulls,"hull_vertices":hull_vertices}))).collect::<BTreeMap<_,_>>();
    let body_started = Instant::now();
    let body = BodyWorld::shared(&config.body_geometry)?;
    let body_prepare_ms = body_started.elapsed().as_secs_f64() * 1000.;
    let floor_min = config
        .ground_triangles
        .iter()
        .flatten()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    let geometry = json!({"meshes":config.body_geometry.meshes.len(),"audiences":audiences,"resident":config.body_geometry.resident,"resident_bounds":config.body_geometry.resident_bounds,"resident_tiles_raw":config.body_geometry.terrain_tiles,"world_origin_wow":config.body_geometry.world_origin_wow,"ground_triangle_faces":config.ground_triangles.len(),"ground_y_min":floor_min.is_finite().then_some(floor_min),"source_terrain_tiles":package.terrain.iter().map(|tile|tile.source_path.clone()).collect::<Vec<_>>(),"body_fingerprint":format!("{:016x}",body.fingerprint())});
    let sim_started = Instant::now();
    let mut sim = Simulation::with_config(selection.seed, config);
    let sim_prepare_ms = sim_started.elapsed().as_secs_f64() * 1000.;
    let mut choices = playing(&mut sim)?;
    let initial = sim.snapshot();
    let start = feet(&initial);
    let mut previous = start;
    let mut durations = Vec::with_capacity(TICKS);
    let mut trace = vec![sample(0, &initial)];
    let mut quarters = Vec::new();
    let mut failures = Vec::new();
    let (mut min_y, mut max_y, mut distance, mut max_radius) = (start[1], start[1], 0f32, 0f32);
    let (mut grounded, mut airborne, mut jump_presses, mut event_count, mut max_enemies) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut trajectory_hash = 0xcbf29ce484222325u64;
    for tick in 0..TICKS {
        match playing(&mut sim) {
            Ok(n) => choices += n,
            Err(error) => {
                failures.push(error.to_string());
                break;
            }
        }
        let yaw = [
            0.,
            -std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
            std::f32::consts::FRAC_PI_2,
        ][tick / 300];
        submit(
            &mut sim,
            Command::Locomotion(MovementInput {
                forward: 1.,
                facing: Some(yaw),
                ..Default::default()
            }),
        )?;
        if tick == 120 {
            submit(&mut sim, Command::Jump)?;
            jump_presses += 1;
        }
        let before = sim.snapshot().elapsed;
        let timed = Instant::now();
        sim.step(FIXED_DT);
        let nanos = timed.elapsed().as_nanos();
        durations.push(nanos);
        let s = sim.snapshot();
        let p = feet(&s);
        let actual_dt = s.elapsed - before;
        if (actual_dt - FIXED_DT).abs() > 1e-4 {
            failures.push(format!(
                "tick {} did not advance exactly one fixed step: {actual_dt}",
                tick + 1
            ));
        }
        if !finite(&s) {
            failures.push(format!("non-finite state at tick {}", tick + 1));
            break;
        }
        if floor_min.is_finite() && p[1] < floor_min - 2. {
            failures.push(format!(
                "feet below actual loaded ground minimum at tick {}: {} < {}",
                tick + 1,
                p[1],
                floor_min - 2.
            ));
            break;
        }
        distance += ((p[0] - previous[0]).powi(2) + (p[2] - previous[2]).powi(2)).sqrt();
        max_radius = max_radius.max(((p[0] - start[0]).powi(2) + (p[2] - start[2]).powi(2)).sqrt());
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
        previous = p;
        if s.hero.jump.airborne {
            airborne += 1;
        } else {
            grounded += 1;
        }
        max_enemies = max_enemies.max(s.enemies.len());
        for word in [
            p[0].to_bits(),
            p[1].to_bits(),
            p[2].to_bits(),
            u32::from(s.hero.jump.airborne),
        ] {
            trajectory_hash = (trajectory_hash ^ u64::from(word)).wrapping_mul(0x100000001b3);
        }
        if (tick + 1) % 60 == 0 {
            trace.push(sample(tick + 1, &s));
        }
        if (tick + 1) % 300 == 0 {
            quarters.push(sample(tick + 1, &s));
        }
        event_count += sim.drain_events().len();
    }
    let final_state = sim.snapshot();
    if durations.len() != TICKS {
        failures.push(format!(
            "completed {} of {TICKS} requested ticks",
            durations.len()
        ));
    }
    if distance <= 10. || max_radius <= 2. {
        failures.push(format!(
            "no substantial actual movement: distance={distance}, max_radius={max_radius}"
        ));
    }
    if jump_presses != 1 || final_state.hero.jump.sequence == 0 || airborne == 0 {
        failures.push("single real jump was not observed".into());
    }
    if grounded == 0 {
        failures.push("no grounded state observed".into());
    }
    let mut sorted = durations.clone();
    sorted.sort_unstable();
    let total_ns: u128 = durations.iter().sum();
    let report = json!({"passed":failures.is_empty(),"failures":failures,"source":{"data":data,"region":format!("{:?}",selection.region_id),"class":format!("{:?}",selection.class_id),"seed":selection.seed,"package_source":package.manifest["source"],"native_loading":package.manifest["native_loading"]},"timing":{"menu_load_ms":menu_ms,"region_load_ms":region_ms,"body_world_shared_prepare_ms":body_prepare_ms,"simulation_prepare_ms":sim_prepare_ms,"measurement":"Only one public Simulation::step(FIXED_DT) call per sample, containing one private tick plus its fixed-step wrapper; commands, snapshots, event drain, tracing and statistics excluded","ticks":durations.len(),"tick_us":{"p50":percentile(&sorted,0.5),"p95":percentile(&sorted,0.95),"p99":percentile(&sorted,0.99),"max":percentile(&sorted,1.),"mean":if durations.is_empty(){0.}else{total_ns as f64/durations.len() as f64/1000.}},"body_cache":"Shared BodyWorld retained so Simulation reuses this exact prepared geometry"},"geometry":geometry,"trajectory":{"initial_feet":start,"final":sample(durations.len(),&final_state),"feet_y_min":min_y,"feet_y_max":max_y,"horizontal_path_yards":distance,"max_radius_from_start":max_radius,"grounded_samples":grounded,"airborne_samples":airborne,"jump_press_commands":jump_presses,"actual_jump_sequence":final_state.hero.jump.sequence,"max_enemies":max_enemies,"accepted_offer_choices":choices,"drained_events":event_count,"quarter_endpoints":quarters,"samples_each_60_ticks":trace,"trajectory_fingerprint":format!("{trajectory_hash:016x}"),"simulation_fingerprint":format!("{:016x}",sim.state_hash())},"limits":["One default Elwynn map, 1200 fixed steps, four five-second directions and one jump command","Full loaded package and default RunSelection configuration; no synthetic floor or gameplay tuning","Convex hull face counts are not invented; report hull count and authored vertex count separately","No GPU, FPS, listening, OS input or multi-map performance acceptance"]});
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&output, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "source_movement_probe passed={} output={}",
        failures.is_empty(),
        output.display()
    );
    ensure!(
        failures.is_empty(),
        "movement probe failed: {}",
        failures.join("; ")
    );
    Ok(())
}
