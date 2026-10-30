//! Deterministic command sequences for the same controller used by native input.
use serde_json::{json, Value};
use survivors_core::{Command, MovementInput, Phase, Simulation, Snapshot};

pub fn wrap(a: f32) -> f32 {
    std::f32::consts::PI - (std::f32::consts::PI - a).rem_euclid(std::f32::consts::TAU)
}
pub fn input_json(m: MovementInput) -> Value {
    json!({"forward":m.forward,"strafe":m.strafe,"turn":m.turn,"facing":m.facing,"walking":m.walking})
}
pub fn snapshot(s: &Snapshot) -> Value {
    let m = s.hero.locomotion;
    json!({"active":m.active,"facing":m.facing,"forward":m.forward,"strafe":m.strafe,
        "turn":m.turn,"turning":m.turning,"walking":m.walking,
        "velocity":[m.velocity.x,m.velocity.z],"speed":m.speed})
}
/// Full-run steering, preserving the old acceptance driver's route but expressing
/// travel through the new local control API. Explicit captures exercise strafing/back/turn.
pub fn autopilot(sim: &mut Simulation) {
    let s = sim.snapshot();
    if s.phase != Phase::Playing {
        return;
    }
    let d = crate::validation::verify::steering(&s);
    let moving = d.length_squared() > 0.;
    let yaw = if moving {
        (-d.x).atan2(-d.z)
    } else {
        s.hero.locomotion.facing
    };
    let _ = sim.command(Command::Locomotion(MovementInput {
        forward: if moving { 1. } else { 0. },
        facing: Some(yaw),
        ..Default::default()
    }));
}

#[cfg(not(target_arch = "wasm32"))]
pub fn drive(sim: &mut Simulation, scenario: &str) {
    let s = sim.snapshot();
    if s.phase != Phase::Playing {
        crate::validation::verify::autopilot(sim);
        return;
    }
    // Enter the encounter with one real movement step before timed idle/jump fixtures.
    if s.waiting_for_movement {
        let _ = sim.command(Command::Move(survivors_core::Vec2::new(0.01, 0.)));
        return;
    }
    let t = s.elapsed;
    let mut m = MovementInput::default();
    let mut jump = false;
    match scenario {
        "strafe-left" => m.strafe = -1.,
        "strafe-right" => m.strafe = 1.,
        "backpedal" => m.forward = -1.,
        "turn" => {
            if t < 1. {
                m.turn = 1.;
            }
        }
        "transitions" => {
            if t < 0.25 {
            } else if t < 1. {
                m.forward = 1.;
            } else if t < 1.6 {
                m.strafe = 1.;
            } else if t < 2.2 {
                m.forward = -1.;
            } else if t < 2.9 {
                m.turn = 1.;
            } else if t < 4. {
                m.forward = 1.;
                jump = t >= 3.1 && s.hero.jump.sequence == 0;
            } else if t < 4.55 {
            } else if t < 5.5 {
                m.forward = -1.;
                jump = t >= 4.7 && s.hero.jump.sequence == 1;
            } else if t < 6.3 {
                m.turn = -1.;
            } else if t < 7.1 {
                m.forward = 1.;
                m.walking = true;
            }
        }
        // Launch across the second automatic bolt so this capture also covers
        // benilla's stationary-airborne full-body cast route.
        "standing-jump" => jump = t >= 1.1 && s.hero.jump.sequence == 0,
        "running-jump" => {
            m.forward = if t > 0.4 { -1. } else { 1. };
            jump = t >= 0.2 && s.hero.jump.sequence == 0;
        }
        _ => m.forward = 1.,
    }
    let _ = sim.command(Command::Locomotion(m));
    if jump && !s.hero.jump.airborne {
        let _ = sim.command(Command::Jump);
    }
}
