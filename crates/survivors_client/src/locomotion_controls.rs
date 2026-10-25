//! Pinned benilla player/input.rs semantics, decoded before the fixed-step core.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
use std::collections::BTreeSet;
use survivors_core::MovementInput;
use winit::{event::ElementState, keyboard::KeyCode};

#[derive(Default)]
pub struct LocomotionControls {
    held: BTreeSet<KeyCode>,
    jump: bool,
    walking: bool,
    run_id: Option<u64>,
}

impl LocomotionControls {
    pub fn sync_run(&mut self, id: u64) {
        if self.run_id != Some(id) {
            self.cancel();
            self.walking = false;
            self.run_id = Some(id);
        }
    }
    pub fn cancel(&mut self) {
        self.held.clear();
        self.jump = false;
    }
    /// UI gates presses, but releases always reach this table. Edges are kept
    /// only until the next application update, never through a modal/focus loss.
    pub fn key(&mut self, code: KeyCode, state: ElementState, repeat: bool, allowed: bool) -> bool {
        if !matches!(
            code,
            KeyCode::KeyW
                | KeyCode::KeyS
                | KeyCode::KeyA
                | KeyCode::KeyD
                | KeyCode::KeyQ
                | KeyCode::KeyE
                | KeyCode::ArrowUp
                | KeyCode::ArrowDown
                | KeyCode::ArrowLeft
                | KeyCode::ArrowRight
                | KeyCode::Space
                | KeyCode::NumpadDivide
        ) {
            return false;
        }
        if state == ElementState::Released {
            self.held.remove(&code);
            return true;
        }
        if !allowed || repeat {
            return true;
        }
        if self.held.insert(code) {
            match code {
                KeyCode::Space => self.jump = true,
                KeyCode::NumpadDivide => self.walking = !self.walking,
                _ => {}
            }
        }
        true
    }
    pub fn take_jump(&mut self) -> bool {
        std::mem::take(&mut self.jump)
    }
    /// Camera arming sees raw held bits, before opposing movement keys net out.
    pub fn camera_command(&self) -> u32 {
        use crate::camera::follow_command as c;
        let mut bits = 0;
        for (keys, bit) in [
            ([KeyCode::KeyW, KeyCode::ArrowUp], c::FORWARD),
            ([KeyCode::KeyS, KeyCode::ArrowDown], c::BACKWARD),
            ([KeyCode::KeyQ, KeyCode::KeyQ], c::STRAFE_LEFT),
            ([KeyCode::KeyE, KeyCode::KeyE], c::STRAFE_RIGHT),
            ([KeyCode::KeyA, KeyCode::ArrowLeft], c::TURN_LEFT),
            ([KeyCode::KeyD, KeyCode::ArrowRight], c::TURN_RIGHT),
        ] {
            if keys.iter().any(|k| self.held.contains(k)) {
                bits |= bit;
            }
        }
        bits
    }
    pub fn movement(&self, mouse_look: bool, both_buttons: bool, camera_yaw: f32) -> MovementInput {
        let key = |a, b| self.held.contains(&a) || self.held.contains(&b);
        let left = key(KeyCode::KeyA, KeyCode::ArrowLeft);
        let right = key(KeyCode::KeyD, KeyCode::ArrowRight);
        let fwd = key(KeyCode::KeyW, KeyCode::ArrowUp);
        let back = key(KeyCode::KeyS, KeyCode::ArrowDown);
        let strafe = (self.held.contains(&KeyCode::KeyE) as i8
            - self.held.contains(&KeyCode::KeyQ) as i8) as f32
            + if mouse_look {
                (right as i8 - left as i8) as f32
            } else {
                0.
            };
        MovementInput {
            forward: (fwd as i8 + both_buttons as i8 - back as i8).clamp(-1, 1) as f32,
            strafe: strafe.clamp(-1., 1.),
            turn: if mouse_look {
                0.
            } else {
                (left as i8 - right as i8) as f32
            },
            facing: mouse_look.then_some(camera_yaw),
            walking: self.walking,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn down(c: &mut LocomotionControls, k: KeyCode) {
        c.key(k, ElementState::Pressed, false, true);
    }
    #[test]
    fn wow_axes_net_and_right_mouse_changes_turn_to_strafe() {
        let mut c = LocomotionControls::default();
        down(&mut c, KeyCode::KeyW);
        down(&mut c, KeyCode::KeyS);
        down(&mut c, KeyCode::KeyA);
        let m = c.movement(false, false, 1.);
        assert_eq!((m.forward, m.strafe, m.turn, m.facing), (0., 0., 1., None));
        let m = c.movement(true, false, 1.);
        assert_eq!(
            (m.forward, m.strafe, m.turn, m.facing),
            (0., -1., 0., Some(1.))
        );
        assert_eq!(c.movement(true, true, 1.).forward, 1.);
        down(&mut c, KeyCode::KeyE);
        assert_eq!(c.movement(true, false, 1.).strafe, 0.);
        c.key(KeyCode::KeyS, ElementState::Released, false, false);
        assert_eq!(c.movement(true, true, 1.).forward, 1.);
    }
    #[test]
    fn modal_focus_and_repeat_cannot_replay_jump_or_stick_movement() {
        let mut c = LocomotionControls::default();
        c.key(KeyCode::KeyW, ElementState::Pressed, false, false);
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        down(&mut c, KeyCode::Space);
        assert!(c.take_jump());
        assert!(!c.take_jump());
        c.key(KeyCode::Space, ElementState::Pressed, true, true);
        assert!(!c.take_jump());
        down(&mut c, KeyCode::KeyQ);
        c.cancel();
        assert_eq!(c.movement(false, false, 0.).strafe, 0.);
        down(&mut c, KeyCode::NumpadDivide);
        assert!(c.movement(false, false, 0.).walking);
        c.sync_run(2);
        assert!(!c.movement(false, false, 0.).walking);
    }
}
