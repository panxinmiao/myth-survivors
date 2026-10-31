//! Explicit acceptance fixtures. Real commands and triangle contacts, never snapshot edits.
use menilla_world::runtime::camera::{follow_command as c, CameraFollowInput, CameraInput};
use survivors_core::{Command, Config, MovementInput, Phase, Simulation};

pub fn configure_fall_lab(config: &mut Config) {
    let p = config.start_position;
    let base = config
        .ground_triangles
        .iter()
        .flatten()
        .min_by(|a, b| {
            let d = |v: &[f32; 3]| (v[0] - p.x).powi(2) + (v[2] - p.z).powi(2);
            d(a).total_cmp(&d(b))
        })
        .map(|v| v[1])
        .unwrap_or(0.);
    let y = base + 20.;
    let [a, b, c, d] = [
        [p.x - 3., y, p.z - 3.],
        [p.x + 3., y, p.z - 3.],
        [p.x + 3., y, p.z + 3.],
        [p.x - 3., y, p.z + 3.],
    ];
    config.ground_triangles.extend([[a, b, c], [a, c, d]]);
    config.obstacles.clear();
    config.max_enemies = 0;
    config.bosses.clear();
    config.victory_seconds = 3600.;
}
pub fn drive(
    sim: &mut Simulation,
    scenario: &str,
    camera_yaw: f32,
) -> (CameraFollowInput, CameraInput) {
    let s = sim.snapshot();
    if s.phase != Phase::Playing {
        crate::validation::verify::autopilot(sim);
        return (CameraFollowInput::default(), CameraInput::default());
    }
    if s.waiting_for_movement {
        let _ = sim.command(Command::Move(survivors_core::Vec2::new(0.01, 0.)));
        return (CameraFollowInput::default(), CameraInput::default());
    }
    if scenario == "camera-follow" {
        return drive_camera(sim, camera_yaw);
    }
    let moving = s.elapsed < 0.65;
    let forward = if moving { 1. } else { 0. };
    let _ = sim.command(Command::Locomotion(MovementInput {
        forward,
        facing: Some(0.),
        ..Default::default()
    }));
    if scenario == "jump-fall" && s.elapsed >= 0.2 && s.hero.jump.sequence == 0 {
        let _ = sim.command(Command::Jump);
    }
    (
        CameraFollowInput {
            facing: s.hero.locomotion.facing,
            command: if moving { c::FORWARD } else { 0 },
            look_held: false,
            // Fixed inspection orbit keeps the elevated platform behind the
            // camera. Auto-return is separately accepted by camera-follow.
            enabled: false,
        },
        CameraInput::default(),
    )
}

/// Scheduled player input, not an animation or snapshot fixture. Timing is on
/// the simulation clock so upgrades pause the script along with the player's run.
fn drive_camera(sim: &mut Simulation, camera_yaw: f32) -> (CameraFollowInput, CameraInput) {
    let s = sim.snapshot();
    let t = s.elapsed;
    let in_window = |start: f32, end: f32| t >= start && t < end;
    let left =
        in_window(0.1, 0.4) || in_window(1.0, 1.2) || in_window(2.0, 2.3) || in_window(4.4, 4.7);
    let right = in_window(3.9, 4.2);
    let forward = if in_window(0.8, 2.0) || in_window(5.7, 6.5) {
        1.
    } else if in_window(2.8, 3.0) {
        -1.
    } else {
        0.
    };
    let strafe = if in_window(3.4, 3.9) { -1. } else { 0. };
    let yaw = drag_step(t, 0.1, 0.4, 90.)
        + drag_step(t, 1.0, 1.2, 30.)
        + drag_step(t, 2.0, 2.3, -90.)
        + drag_step(t, 3.9, 4.2, 60.)
        + drag_step(t, 4.4, 4.7, -60.);
    let pitch = drag_step(t, 0.1, 0.4, 12.) + drag_step(t, 3.9, 4.2, -6.);
    let camera = CameraInput {
        drag_pixels: [-yaw.to_radians() / 0.003, pitch.to_radians() / 0.003],
        ..Default::default()
    };
    let _ = sim.command(Command::Locomotion(MovementInput {
        forward,
        strafe,
        // The same yaw this frame's real CameraInput will produce. The setter
        // is the normal RMB path and cannot affect displacement/air momentum.
        facing: right.then_some(crate::validation::locomotion_verify::wrap(
            camera_yaw + yaw.to_radians(),
        )),
        ..Default::default()
    }));
    if t >= 4.8 && s.hero.jump.sequence == 0 {
        let _ = sim.command(Command::Jump);
    }
    let mut word = 0;
    if left {
        word |= c::LEFT_MOUSE;
    }
    if right {
        word |= c::RIGHT_MOUSE;
    }
    if forward > 0. {
        word |= c::FORWARD;
    }
    if forward < 0. {
        word |= c::BACKWARD;
    }
    if strafe < 0. {
        word |= c::STRAFE_LEFT;
    }
    (
        CameraFollowInput {
            facing: sim.snapshot().hero.locomotion.facing,
            command: word,
            look_held: left || right,
            enabled: true,
        },
        camera,
    )
}

fn drag_step(time: f32, start: f32, end: f32, degrees: f32) -> f32 {
    if time < start || time >= end {
        return 0.;
    }
    let progress = |t: f32| ((t - start) / (end - start)).clamp(0., 1.);
    (progress(time + survivors_core::FIXED_DT) - progress(time)) * degrees
}

#[cfg(test)]
mod tests {
    use super::*;
    use menilla_world::runtime::camera::CameraRig;
    use myth::prelude::Vec3;
    use survivors_core::{Vec2, FIXED_DT};

    #[test]
    fn camera_script_drives_real_core_and_follow_edges_without_changing_free_pitch() {
        let mut sim = Simulation::with_config(
            42,
            Config {
                max_enemies: 0,
                obstacles: Vec::new(),
                ..Default::default()
            },
        );
        sim.command(Command::Start).unwrap();
        let mut rig = CameraRig::default();
        let mut frames = Vec::new();
        for _ in 0..420 {
            let (follow, action) = drive(&mut sim, "camera-follow", rig.facing_yaw());
            rig.apply_input(action);
            rig.set_follow_input(follow);
            sim.step(FIXED_DT);
            let state = sim.snapshot();
            rig.update_subject(
                menilla_world::runtime::camera::CameraSubject {
                    feet: Vec3::new(state.hero.position.x, 0., state.hero.position.z),
                    pivot_height: Some(1.9),
                    movement: menilla_world::runtime::camera::SubjectState::default(),
                    nearclip: 0.05,
                    surface_y: None,
                },
                FIXED_DT,
                &menilla_world::runtime::camera::EmptyCollision,
            );
            let camera = rig.stats();
            frames.push((
                state.elapsed,
                camera["yaw_degrees"].as_f64().unwrap() as f32,
                state.hero.locomotion.facing.to_degrees(),
                camera["pitch_degrees"].as_f64().unwrap() as f32,
                state.hero.jump.airborne,
                state.hero.position,
            ));
        }
        let at = |time: f32| {
            *frames
                .iter()
                .min_by(|a, b| (a.0 - time).abs().total_cmp(&(b.0 - time).abs()))
                .unwrap()
        };
        let close = |a: f32, b: f32| assert!((a - b).abs() < 0.05, "{a} != {b}");
        close(at(0.6).1, 90.); // stopped release parks the view
        assert!(at(0.95).1 < 90. && at(0.95).1 > 0.);
        assert!(
            at(1.1).1 > at(0.95).1,
            "renewed LMB owns the camera mid-return"
        );
        close(at(1.95).1, 0.); // W held after release completes exactly
        close(at(2.6).1, -90.);
        assert!(at(3.2).1 > -90. && at(3.2).1 < -1.);
        close(at(3.2).1, at(3.35).1); // stopping S cancels mid-return
        close(at(3.85).1, 0.); // sideways command arms despite no forward input
        close(at(4.35).1, 60.);
        close(at(4.35).2, 60.); // same-frame RMB core facing matches actual camera
        assert!(at(5.1).4);
        close(at(5.1).1, 0.); // a standing jump cannot re-arm a parked offset
        close(at(5.65).1, 0.);
        close(at(6.3).1, 60.);
        close(at(6.3).2, 60.);
        close(at(2.6).3, 36.);
        close(at(6.3).3, 30.); // ordinary pitch stays manually chosen
        assert_ne!(
            at(1.95).5,
            Vec2::ZERO,
            "movement still goes through the real core"
        );
    }
}
