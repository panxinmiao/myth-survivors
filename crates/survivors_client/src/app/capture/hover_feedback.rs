//! Bounded real-frame validation for hover, after final source material writers.
use super::*;
use myth::prelude::Vec3;
use std::path::Path;
use survivors_core::Snapshot;

pub(super) fn verify(
    engine: &mut Engine,
    world: &mut SceneView,
    benilla: &mut Option<benilla_view::BenillaView>,
    ui: &mut Option<capture_ui::CaptureUi>,
    state: &Snapshot,
    options: &Options,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let (pixel, expected) = if options.capture_ui.as_deref() == Some("guardian") {
        (
            [options.size.0 as f32 * 0.5, options.size.1 as f32 / 3.],
            wow_world::WorldHover::Enemy(
                state
                    .enemies
                    .first()
                    .ok_or("hover fixture enemy missing")?
                    .id,
            ),
        )
    } else {
        let loot = state
            .loot
            .pickups
            .iter()
            .find(|l| l.kind == survivors_core::LootKind::Cache)
            .ok_or("hover fixture cache missing")?;
        let bounds = &options
            .package
            .as_ref()
            .ok_or("hover fixture package missing")?
            .manifest["pickups"]["cache"]["bounds"];
        let read = |key: &str| -> Result<Vec3, Box<dyn std::error::Error>> {
            let v = bounds[key]
                .as_array()
                .filter(|v| v.len() == 3)
                .ok_or("cache bounds missing")?;
            Ok(Vec3::new(
                v[0].as_f64().ok_or("cache x")? as f32,
                v[1].as_f64().ok_or("cache y")? as f32,
                v[2].as_f64().ok_or("cache z")? as f32,
            ))
        };
        let min = read("min")?;
        let max = read("max")?;
        let center = Vec3::new(
            loot.position.x + (min.x + max.x) * 0.5,
            world.ground(loot.position) + (max.y - min.y) * 0.5,
            loot.position.z + (min.z + max.z) * 0.5,
        );
        let (_, _, vp) = world.view_frame(engine);
        let clip = vp * center.extend(1.);
        if clip.w <= 0. {
            return Err("cache fixture is behind camera".into());
        }
        let ndc = clip.truncate() / clip.w;
        (
            [
                (ndc.x * 0.5 + 0.5) * options.size.0 as f32,
                (0.5 - ndc.y * 0.5) * options.size.1 as f32,
            ],
            wow_world::WorldHover::Loot(loot.id),
        )
    };
    let actual = world.hover_object(engine, state, pixel, options.size);
    if actual != Some(expected) {
        return Err(format!("hover pick {actual:?} != {expected:?}, pixel {pixel:?}").into());
    }
    let parent = path.parent().ok_or("capture output parent missing")?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("capture output name missing")?;
    let mut images = Vec::new();
    let mut feedback = Vec::new();
    for (name, hover) in [("off", None), ("on", Some(expected)), ("leave", None)] {
        world.update_interaction_feedback(engine, state, hover, None);
        engine.update(0.);
        if let Some(view) = benilla.as_mut() {
            view.after_animation(engine, world);
        }
        render_capture_frame(engine, world, benilla, ui.as_mut())?;
        let pixels = engine.readback_pixels()?;
        let image = parent.join(format!("{stem}-hover-{name}.png"));
        image::save_buffer(
            &image,
            &pixels,
            options.size.0,
            options.size.1,
            image::ColorType::Rgba8,
        )?;
        feedback.push(world.interaction_stats());
        images.push(pixels);
    }
    let mut changed = 0u64;
    let mut delta = 0i64;
    let mut leave_changed = 0u64;
    let mut rect = [options.size.0, options.size.1, 0, 0];
    for (index, ((off, on), leave)) in images[0]
        .chunks_exact(4)
        .zip(images[1].chunks_exact(4))
        .zip(images[2].chunks_exact(4))
        .enumerate()
    {
        let maximum = (0..3).map(|c| off[c].abs_diff(on[c])).max().unwrap_or(0);
        if maximum > 1 {
            changed += 1;
            let x = index as u32 % options.size.0;
            let y = index as u32 / options.size.0;
            rect[0] = rect[0].min(x);
            rect[1] = rect[1].min(y);
            rect[2] = rect[2].max(x);
            rect[3] = rect[3].max(y);
        }
        for c in 0..3 {
            delta += i64::from(on[c]) - i64::from(off[c]);
        }
        if (0..3).any(|c| off[c].abs_diff(leave[c]) > 1) {
            leave_changed += 1;
        }
    }
    let passed = changed >= 16 && delta > 0 && leave_changed == 0;
    let report = serde_json::json!({"passed":passed,"actual":format!("{actual:?}"),"expected":format!("{expected:?}"),"pixel":pixel,"changed_pixels":changed,"rgb_sum_increase":delta,"changed_rect":rect,"leave_changed_pixels":leave_changed,"feedback":feedback,"scope":"same frozen real scene and actual production pick; hover reason only; zero-time source material refresh between every frame; no OS input or gameplay command"});
    std::fs::write(
        parent.join(format!("{stem}-hover.json")),
        serde_json::to_vec_pretty(&report)?,
    )?;
    if !passed {
        return Err(format!("hover GPU verification failed: {report}").into());
    }
    if matches!(expected, wow_world::WorldHover::Enemy(_)) && benilla.is_some() {
        // Reuse the real pick with no selected target, so selection cannot mask
        // the world-hover UI input. The frozen fixture never submits a command.
        let selected = benilla.as_ref().and_then(|view| view.ui.selected_target());
        benilla.as_mut().unwrap().ui.select_target(None);
        benilla.as_mut().unwrap().ui.probe_nameplates()?;
        let mut samples = Vec::new();
        for (name, hover) in [("off", None), ("on", actual), ("leave", None)] {
            let view = benilla.as_mut().unwrap();
            view.ui.sync_world_hover(state, hover, false);
            view.after_animation(engine, world);
            let script = view.ui.script();
            let exists = script.eval::<bool>("return not not UnitExists('mouseover')")?;
            let unit_name = script.eval::<String>("return UnitName('mouseover') or ''")?;
            let tooltip = script.eval::<bool>("return not not GameTooltip:IsShown()")?;
            if exists != hover.is_some() || (exists && (unit_name.is_empty() || !tooltip)) {
                return Err(format!(
                    "world-hover UI {name}: exists={exists}, name={unit_name:?}, tooltip={tooltip}"
                )
                .into());
            }
            let stats = view.ui.stats();
            let wow_world::WorldHover::Enemy(id) = expected else {
                unreachable!()
            };
            let plate = stats["nameplates"]["units"]
                .as_array()
                .and_then(|units| {
                    units
                        .iter()
                        .find(|unit| unit["guid"].as_u64() == Some(id + 100))
                })
                .ok_or("world-hover fixture nameplate missing")?;
            if plate["lit"].as_bool() != Some(hover.is_some()) {
                return Err(format!(
                    "world-hover UI {name}: unselected nameplate highlight {plate}"
                )
                .into());
            }
            samples.push(serde_json::json!({"stage":name,"mouseover_exists":exists,"unit_name":unit_name,"tooltip_shown":tooltip,"stock_ui":stats}));
            if name == "on" {
                render_capture_frame(engine, world, benilla, ui.as_mut())?;
                image::save_buffer(
                    parent.join(format!("{stem}-world-hover-on.png")),
                    &engine.readback_pixels()?,
                    options.size.0,
                    options.size.1,
                    image::ColorType::Rgba8,
                )?;
            }
        }
        benilla.as_mut().unwrap().ui.select_target(selected);
        std::fs::write(
            parent.join(format!("{stem}-world-hover-ui.json")),
            serde_json::to_vec_pretty(
                &serde_json::json!({"passed":true,"actual_pick":format!("{actual:?}"),"selected_during_probe":null,"samples":samples,"scope":"frozen Native source scene, actual world pick -> production Game binding -> shared StockUi token/tooltip; no OS input or gameplay command"}),
            )?,
        )?;
    }
    Ok(())
}
