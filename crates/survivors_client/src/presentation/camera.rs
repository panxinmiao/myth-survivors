//! Presentation-only free third-person camera with source Smart follow.
//!
//! The mouse-look/zoom conventions follow the pinned community client's
//! `benilla-app/src/player/{camera,camera_zoom}.rs` (MIT OR Apache-2.0):
//! 0.003 radians per mouse pixel and one yard per wheel notch. This is a
//! deliberately small rig, not a port of its full first-person/terrain solver.
//! The scene adapter owns boom collision and derives the pivot from the same
//! authoritative hero position as rendering; nothing here advances rules.

use myth::prelude::Vec3;
use serde_json::{json, Value};

#[path = "camera_follow.rs"]
mod source_follow;
use source_follow::SourceFollow;
pub use source_follow::{command as follow_command, CameraFollowInput};

pub const DEFAULT_YAW_DEGREES: f32 = 0.0;
pub const DEFAULT_PITCH_DEGREES: f32 = 24.0;
pub const DEFAULT_DISTANCE: f32 = 15.0;
pub const FOV_Y_DEGREES: f32 = 55.0;
pub const MIN_PITCH_DEGREES: f32 = -5.0;
pub const MAX_PITCH_DEGREES: f32 = 85.0;
pub const MIN_DISTANCE: f32 = 3.0;
pub const MAX_DISTANCE: f32 = 42.0;

const MOUSE_RADIANS_PER_PIXEL: f32 = 0.003;
const ZOOM_UNITS_PER_NOTCH: f32 = 1.0;
const ZOOM_UNITS_PER_SECOND: f32 = 8.33;
const FOLLOW_RESPONSE: f32 = 12.0;

/// Accumulated since the previous update. Only submit drag deltas while a
/// world drag is active; GUI capture and focus loss belong to the client.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraInput {
    pub drag_pixels: [f32; 2],
    /// Positive scroll zooms in; negative scroll zooms out.
    pub zoom_steps: f32,
    pub reset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_degrees: f32,
}

/// Yaw zero places the eye on +Z looking toward -Z. Positive yaw places the
/// eye toward +X. Pitch is elevation above the target's horizontal plane.
/// No map bounds or mandatory top-down angle are imposed by this rig.
#[derive(Clone, Debug)]
pub struct CameraRig {
    yaw: f32,
    pitch: f32,
    distance: f32,
    desired_yaw: f32,
    desired_pitch: f32,
    desired_distance: f32,
    smoothed_target: Option<Vec3>,
    source_follow: SourceFollow,
}

impl Default for CameraRig {
    fn default() -> Self {
        let yaw = DEFAULT_YAW_DEGREES.to_radians();
        let pitch = DEFAULT_PITCH_DEGREES.to_radians();
        Self {
            yaw,
            pitch,
            distance: DEFAULT_DISTANCE,
            desired_yaw: yaw,
            desired_pitch: pitch,
            desired_distance: DEFAULT_DISTANCE,
            smoothed_target: None,
            source_follow: SourceFollow::default(),
        }
    }
}

impl CameraRig {
    pub fn set_follow_input(&mut self, input: CameraFollowInput) {
        self.source_follow.set_input(input);
    }

    /// Run restart discards an old descriptor without relocating the free view.
    pub fn reset_source_follow(&mut self) {
        self.source_follow.reset();
    }

    /// RMB commits the input yaw, not the visually eased camera yaw, to the core.
    pub fn facing_yaw(&self) -> f32 {
        self.desired_yaw
    }
    /// Carry the free camera by the actual fixed-step keyboard turn, as benilla's
    /// seat_camera does. Left-button observation remains independent at the caller.
    pub fn turn_yaw(&mut self, delta: f32) {
        if delta.is_finite() {
            self.yaw = wrap_angle(self.yaw + delta);
            self.desired_yaw = wrap_angle(self.desired_yaw + delta);
        }
    }
    pub fn apply_input(&mut self, input: CameraInput) {
        if input.reset {
            let target = self.smoothed_target;
            *self = Self::default();
            self.smoothed_target = target;
            return;
        }
        if input.drag_pixels[0].is_finite() {
            // Drag right turns the view right: the camera moves left around
            // the hero, just as the community client's mouse-look does.
            self.desired_yaw =
                wrap_angle(self.desired_yaw - input.drag_pixels[0] * MOUSE_RADIANS_PER_PIXEL);
        }
        if input.drag_pixels[1].is_finite() {
            self.desired_pitch =
                (self.desired_pitch + input.drag_pixels[1] * MOUSE_RADIANS_PER_PIXEL).clamp(
                    MIN_PITCH_DEGREES.to_radians(),
                    MAX_PITCH_DEGREES.to_radians(),
                );
        }
        if input.zoom_steps.is_finite() {
            self.desired_distance = (self.desired_distance
                - input.zoom_steps * ZOOM_UNITS_PER_NOTCH)
                .clamp(MIN_DISTANCE, MAX_DISTANCE);
        }
    }

    /// Exact placement for reproducible captures and deliberate view presets.
    /// This does not move the followed hero or depend on a window size.
    pub fn set_orbit_degrees(&mut self, yaw: f32, pitch: f32, distance: f32) {
        if yaw.is_finite() {
            self.yaw = wrap_angle(yaw.to_radians());
            self.desired_yaw = self.yaw;
        }
        if pitch.is_finite() {
            self.pitch = pitch
                .clamp(MIN_PITCH_DEGREES, MAX_PITCH_DEGREES)
                .to_radians();
            self.desired_pitch = self.pitch;
        }
        if distance.is_finite() {
            self.distance = distance.clamp(MIN_DISTANCE, MAX_DISTANCE);
            self.desired_distance = self.distance;
        }
    }

    /// `target` is the world-space framing pivot (normally the hero's upper
    /// body), already derived from the level's exact ground sample. Run this
    /// on real presentation time even while gameplay is paused.
    pub fn update(&mut self, target: Vec3, dt: f32) -> CameraPose {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if let Some(yaw) = self.source_follow.advance(self.desired_yaw, dt) {
            self.desired_yaw = yaw;
        }
        // Apply source mouse look directly; extra orbit damping would distort
        // the Smart follow cosine and introduce latency after completion.
        self.yaw = self.desired_yaw;
        self.pitch = self.desired_pitch;
        let zoom_step = ZOOM_UNITS_PER_SECOND * dt;
        self.distance += (self.desired_distance - self.distance).clamp(-zoom_step, zoom_step);

        let previous = self.smoothed_target.unwrap_or(Vec3::ZERO);
        let target = if target.is_finite() { target } else { previous };
        let pivot = match self.smoothed_target {
            None => target,
            Some(previous) => previous.lerp(target, 1.0 - (-FOLLOW_RESPONSE * dt).exp()),
        };
        self.smoothed_target = Some(pivot);
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let offset = Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch) * self.distance;
        CameraPose {
            eye: pivot + offset,
            target: pivot,
            fov_y_degrees: FOV_Y_DEGREES,
        }
    }

    pub fn stats(&self) -> Value {
        json!({
            "projection":"perspective",
            "yaw_degrees":self.yaw.to_degrees(),
            "pitch_degrees":self.pitch.to_degrees(),
            "distance":self.distance,
            "target_yaw_degrees":self.desired_yaw.to_degrees(),
            "target_pitch_degrees":self.desired_pitch.to_degrees(),
            "target_distance":self.desired_distance,
            "fov_y_degrees":FOV_Y_DEGREES,
            "map_boundary_lock":false,
            "source_follow":self.source_follow.stats(),
        })
    }
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0002, "{a} != {b}");
    }

    #[test]
    fn mouse_facing_uses_unsmoothed_input_and_keyboard_turn_carries_the_view() {
        let mut rig = CameraRig::default();
        rig.apply_input(CameraInput {
            drag_pixels: [-100., 0.],
            ..Default::default()
        });
        near(rig.facing_yaw(), 0.3);
        near(rig.yaw, 0.);
        rig.turn_yaw(0.4);
        near(rig.facing_yaw(), 0.7);
        near(rig.yaw, 0.4);
        let mut control = crate::input::locomotion_controls::LocomotionControls::default();
        control.key(
            winit::keyboard::KeyCode::KeyW,
            winit::event::ElementState::Pressed,
            false,
            true,
        );
        assert_eq!(
            control.movement(false, false, rig.facing_yaw()).facing,
            None
        );
        near(
            control
                .movement(true, false, rig.facing_yaw())
                .facing
                .unwrap(),
            0.7,
        );
    }

    #[test]
    fn full_yaw_turn_and_seam_keep_the_same_pose_and_short_path() {
        let mut a = CameraRig::default();
        let mut b = CameraRig::default();
        a.set_orbit_degrees(13.0, 20.0, 12.0);
        b.set_orbit_degrees(733.0, 20.0, 12.0);
        let pa = a.update(Vec3::ZERO, 0.0);
        let pb = b.update(Vec3::ZERO, 0.0);
        assert!((pa.eye - pb.eye).length() < 0.0001);
        a.set_orbit_degrees(179.0, 20.0, 12.0);
        a.apply_input(CameraInput {
            drag_pixels: [-4.0_f32.to_radians() / MOUSE_RADIANS_PER_PIXEL, 0.0],
            ..Default::default()
        });
        a.update(Vec3::ZERO, 1.0 / 60.0);
        // Source mouse look integrates directly even across the +/-180 seam;
        // the retired orbit damping used to advance only part of this delta.
        near(
            wrap_angle(a.yaw - 179.0_f32.to_radians()),
            4.0_f32.to_radians(),
        );
        near(a.yaw.to_degrees(), -177.0);
    }

    #[test]
    fn pitch_zoom_and_non_finite_inputs_preserve_a_valid_free_view() {
        let mut rig = CameraRig::default();
        rig.set_orbit_degrees(10.0, -500.0, -5.0);
        near(rig.pitch.to_degrees(), MIN_PITCH_DEGREES);
        near(rig.distance, MIN_DISTANCE);
        rig.apply_input(CameraInput {
            drag_pixels: [f32::NAN, 99999.0],
            zoom_steps: -99999.0,
            reset: false,
        });
        for _ in 0..300 {
            rig.update(Vec3::ZERO, 1.0 / 60.0);
        }
        near(rig.pitch.to_degrees(), MAX_PITCH_DEGREES);
        near(rig.distance, MAX_DISTANCE);
        let pose = rig.update(Vec3::splat(f32::NAN), f32::NAN);
        assert!(pose.eye.is_finite() && pose.target.is_finite());
        near(pose.fov_y_degrees, FOV_Y_DEGREES);
    }

    #[test]
    fn exponential_follow_and_zoom_are_independent_of_normal_frame_rate() {
        let mut a = CameraRig::default();
        let mut b = CameraRig::default();
        a.update(Vec3::ZERO, 0.0);
        b.update(Vec3::ZERO, 0.0);
        let input = CameraInput {
            drag_pixels: [100.0, -30.0],
            zoom_steps: -8.0,
            reset: false,
        };
        a.apply_input(input);
        b.apply_input(input);
        let mut pa = a.update(Vec3::X * 10.0, 1.0 / 60.0);
        for _ in 1..60 {
            pa = a.update(Vec3::X * 10.0, 1.0 / 60.0);
        }
        let mut pb = b.update(Vec3::X * 10.0, 1.0 / 30.0);
        for _ in 1..30 {
            pb = b.update(Vec3::X * 10.0, 1.0 / 30.0);
        }
        assert!((pa.eye - pb.eye).length() < 0.0002);
        assert!((pa.target - pb.target).length() < 0.0002);
        near(pa.fov_y_degrees, pb.fov_y_degrees);
    }

    #[test]
    fn reset_restores_orbit_without_changing_the_followed_position() {
        let mut rig = CameraRig::default();
        rig.update(Vec3::new(100.0, 20.0, -200.0), 0.0);
        rig.set_orbit_degrees(120.0, 70.0, 40.0);
        rig.apply_input(CameraInput {
            reset: true,
            ..Default::default()
        });
        let pose = rig.update(Vec3::new(100.0, 20.0, -200.0), 0.0);
        near(rig.yaw.to_degrees(), DEFAULT_YAW_DEGREES);
        near(rig.pitch.to_degrees(), DEFAULT_PITCH_DEGREES);
        near((pose.eye - pose.target).length(), DEFAULT_DISTANCE);
        assert_eq!(pose.target, Vec3::new(100.0, 20.0, -200.0));
    }

    #[test]
    fn source_return_lands_on_time_without_overriding_mouse_pitch() {
        let mut source = CameraRig::default();
        source.set_follow_input(CameraFollowInput {
            enabled: true,
            ..Default::default()
        });
        source.update(Vec3::ZERO, 0.);
        source.set_follow_input(CameraFollowInput {
            command: follow_command::LEFT_MOUSE,
            look_held: true,
            enabled: true,
            ..Default::default()
        });
        let drag = CameraInput {
            drag_pixels: [-std::f32::consts::FRAC_PI_2 / MOUSE_RADIANS_PER_PIXEL, 30.],
            ..Default::default()
        };
        source.apply_input(drag);
        source.update(Vec3::ZERO, 1. / 60.);
        near(source.yaw, std::f32::consts::FRAC_PI_2);
        let placed_pitch = source.pitch;
        source.set_follow_input(CameraFollowInput {
            enabled: true,
            ..Default::default()
        });
        source.update(Vec3::ZERO, 0.25);
        near(source.yaw, std::f32::consts::FRAC_PI_2);
        source.set_follow_input(CameraFollowInput {
            command: follow_command::FORWARD,
            enabled: true,
            ..Default::default()
        });
        source.update(Vec3::ZERO, 0.25);
        near(source.yaw, std::f32::consts::FRAC_PI_4);
        source.update(Vec3::ZERO, 0.25);
        near(source.yaw, 0.);
        near(source.pitch, placed_pitch);
        assert_eq!(source.stats()["source_follow"]["active"], false);
    }

    #[test]
    fn source_follow_adds_facing_once_after_keyboard_carry_and_survives_home() {
        let mut rig = CameraRig::default();
        rig.set_orbit_degrees(90., 24., 15.);
        rig.set_follow_input(CameraFollowInput {
            enabled: true,
            ..Default::default()
        });
        rig.update(Vec3::ZERO, 0.);
        let delta = 0.05;
        rig.turn_yaw(delta);
        rig.set_follow_input(CameraFollowInput {
            facing: delta,
            command: follow_command::TURN_LEFT,
            enabled: true,
            ..Default::default()
        });
        rig.update(Vec3::ZERO, 0.25);
        near(rig.yaw, delta + std::f32::consts::FRAC_PI_4);
        rig.apply_input(CameraInput {
            reset: true,
            ..Default::default()
        });
        assert_eq!(rig.stats()["source_follow"]["active"], false);
    }

    #[test]
    fn restarting_clears_source_return_without_moving_the_free_view() {
        let mut rig = CameraRig::default();
        rig.set_orbit_degrees(90., 36., 15.);
        rig.set_follow_input(CameraFollowInput {
            enabled: true,
            ..Default::default()
        });
        rig.update(Vec3::ZERO, 0.);
        rig.set_follow_input(CameraFollowInput {
            command: follow_command::FORWARD,
            enabled: true,
            ..Default::default()
        });
        rig.update(Vec3::ZERO, 0.1);
        let yaw = rig.yaw;
        assert_eq!(rig.stats()["source_follow"]["active"], true);
        rig.reset_source_follow();
        for _ in 0..60 {
            rig.update(Vec3::ZERO, 1. / 60.);
        }
        near(rig.yaw, yaw);
        near(rig.pitch.to_degrees(), 36.);
        assert_eq!(rig.stats()["source_follow"]["active"], false);
    }
}
