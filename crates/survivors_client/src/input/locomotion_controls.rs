//! Pinned benilla player/input.rs semantics, decoded before the fixed-step core.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
use crate::settings::{Action, Bindings};
use std::collections::BTreeMap;
use survivors_core::MovementInput;
use winit::{event::ElementState, keyboard::KeyCode};

#[derive(Default)]
pub struct LocomotionControls {
    held: BTreeMap<KeyCode, Action>,
    jump: bool,
    walking: bool,
    pitch: [bool; 2],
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
        self.pitch = [false; 2];
    }
    pub fn source_pitch_input(&mut self, inputs: &[benilla_ui::script::BindingInput]) {
        use benilla_ui::script::{BindingInput, HeldInput};
        for input in inputs {
            match input {
                BindingInput::Start(HeldInput::PitchUp) => self.pitch[0] = true,
                BindingInput::Stop(HeldInput::PitchUp) => self.pitch[0] = false,
                BindingInput::Start(HeldInput::PitchDown) => self.pitch[1] = true,
                BindingInput::Stop(HeldInput::PitchDown) => self.pitch[1] = false,
                _ => {}
            }
        }
    }
    pub fn pitch_keys(&self) -> [bool; 2] {
        self.pitch
    }
    pub fn clear_source_pitch(&mut self) {
        self.pitch = [false; 2];
    }
    /// UI gates presses, but releases always reach this table. Edges are kept
    /// only until the next application update, never through a modal/focus loss.
    #[cfg(test)]
    pub fn key(&mut self, code: KeyCode, state: ElementState, repeat: bool, allowed: bool) -> bool {
        self.key_bound(code, state, repeat, allowed, &Bindings::default())
    }
    pub fn key_bound(
        &mut self,
        code: KeyCode,
        state: ElementState,
        repeat: bool,
        allowed: bool,
        bindings: &Bindings,
    ) -> bool {
        // Physical identity is retained so releasing one alias cannot release
        // another held key, and a release still clears an old binding.
        if state == ElementState::Released && self.held.remove(&code).is_some() {
            return true;
        }
        let Some(action) = bindings.action(code) else {
            return false;
        };
        if !matches!(
            action,
            Action::MoveForward
                | Action::MoveBackward
                | Action::TurnLeft
                | Action::TurnRight
                | Action::StrafeLeft
                | Action::StrafeRight
                | Action::Jump
                | Action::ToggleWalk
        ) {
            return false;
        }
        if state == ElementState::Released {
            return true;
        }
        if !allowed || repeat {
            return true;
        }
        if self.held.insert(code, action).is_none() {
            match action {
                Action::Jump => self.jump = true,
                Action::ToggleWalk => self.walking = !self.walking,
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
        use menilla_world::runtime::camera::follow_command as c;
        let mut bits = 0;
        for (action, bit) in [
            (Action::MoveForward, c::FORWARD),
            (Action::MoveBackward, c::BACKWARD),
            (Action::StrafeLeft, c::STRAFE_LEFT),
            (Action::StrafeRight, c::STRAFE_RIGHT),
            (Action::TurnLeft, c::TURN_LEFT),
            (Action::TurnRight, c::TURN_RIGHT),
        ] {
            if self.held.values().any(|a| *a == action) {
                bits |= bit;
            }
        }
        bits
    }
    pub fn movement(&self, mouse_look: bool, both_buttons: bool, camera_yaw: f32) -> MovementInput {
        let held = |action| self.held.values().any(|a| *a == action);
        let axes = menilla_movement::input::move_axes(menilla_movement::input::MoveButtons {
            forward: held(Action::MoveForward),
            backward: held(Action::MoveBackward),
            strafe_left: held(Action::StrafeLeft),
            strafe_right: held(Action::StrafeRight),
            turn_left: held(Action::TurnLeft),
            turn_right: held(Action::TurnRight),
            mouse_look,
            both_buttons,
            ..Default::default()
        });
        MovementInput {
            forward: axes.forward,
            strafe: axes.strafe,
            turn: axes.turn,
            facing: axes.mouse_look.then_some(camera_yaw),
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
    #[test]
    fn rebind_uses_only_new_physical_key_and_keeps_arrow_alias_independent() {
        let mut bindings = Bindings::default();
        bindings.rebind(Action::MoveForward, KeyCode::KeyF).unwrap();
        let mut c = LocomotionControls::default();
        assert!(!c.key_bound(KeyCode::KeyW, ElementState::Pressed, false, true, &bindings));
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        for key in [KeyCode::KeyF, KeyCode::ArrowUp] {
            assert!(c.key_bound(key, ElementState::Pressed, false, true, &bindings));
        }
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
        c.key_bound(
            KeyCode::KeyF,
            ElementState::Released,
            false,
            true,
            &bindings,
        );
        assert_eq!(
            c.movement(false, false, 0.).forward,
            1.,
            "releasing one alias must not cancel another held key"
        );
        c.key_bound(
            KeyCode::ArrowUp,
            ElementState::Released,
            false,
            true,
            &bindings,
        );
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        assert_eq!(c.camera_command(), 0);
    }
    #[test]
    fn blocked_modal_still_releases_old_binding_without_accepting_new_presses() {
        let mut bindings = Bindings::default();
        bindings.rebind(Action::MoveForward, KeyCode::KeyF).unwrap();
        let mut c = LocomotionControls::default();
        c.key_bound(KeyCode::KeyF, ElementState::Pressed, false, true, &bindings);
        c.key_bound(
            KeyCode::ArrowUp,
            ElementState::Pressed,
            false,
            true,
            &bindings,
        );
        bindings.rebind(Action::MoveForward, KeyCode::KeyG).unwrap();
        assert!(c.key_bound(
            KeyCode::KeyF,
            ElementState::Released,
            false,
            false,
            &bindings
        ));
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
        assert!(c.key_bound(
            KeyCode::ArrowUp,
            ElementState::Released,
            false,
            false,
            &bindings
        ));
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        assert!(c.key_bound(
            KeyCode::KeyG,
            ElementState::Pressed,
            false,
            false,
            &bindings
        ));
        assert_eq!(c.camera_command(), 0);
        c.key_bound(
            KeyCode::KeyG,
            ElementState::Released,
            false,
            false,
            &bindings,
        );
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        c.key_bound(KeyCode::KeyG, ElementState::Pressed, false, true, &bindings);
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
    }
    #[test]
    fn rebound_jump_and_walk_are_edges_and_modal_cancel_drops_pending_jump() {
        let mut bindings = Bindings::default();
        bindings.rebind(Action::Jump, KeyCode::KeyJ).unwrap();
        bindings.rebind(Action::ToggleWalk, KeyCode::KeyK).unwrap();
        let mut c = LocomotionControls::default();
        assert!(!c.key_bound(
            KeyCode::Space,
            ElementState::Pressed,
            false,
            true,
            &bindings
        ));
        assert!(!c.key_bound(
            KeyCode::NumpadDivide,
            ElementState::Pressed,
            false,
            true,
            &bindings
        ));
        c.key_bound(KeyCode::KeyJ, ElementState::Pressed, false, true, &bindings);
        assert!(c.take_jump());
        c.key_bound(KeyCode::KeyJ, ElementState::Pressed, true, true, &bindings);
        c.key_bound(KeyCode::KeyJ, ElementState::Pressed, false, true, &bindings);
        assert!(
            !c.take_jump(),
            "repeat or duplicate press without release cannot jump again"
        );
        c.key_bound(
            KeyCode::KeyJ,
            ElementState::Released,
            false,
            false,
            &bindings,
        );
        c.key_bound(
            KeyCode::KeyJ,
            ElementState::Pressed,
            false,
            false,
            &bindings,
        );
        assert!(!c.take_jump());
        c.key_bound(KeyCode::KeyJ, ElementState::Pressed, false, true, &bindings);
        c.key_bound(KeyCode::KeyK, ElementState::Pressed, false, true, &bindings);
        assert!(c.movement(false, false, 0.).walking);
        c.key_bound(KeyCode::KeyK, ElementState::Pressed, true, true, &bindings);
        assert!(c.movement(false, false, 0.).walking);
        c.cancel();
        assert!(
            !c.take_jump(),
            "opening a modal discards an unconsumed jump edge"
        );
        assert_eq!(c.camera_command(), 0);
    }
    #[test]
    fn binding_takeover_changes_action_without_leaving_the_old_movement_held() {
        let mut bindings = Bindings::default();
        let mut c = LocomotionControls::default();
        c.key_bound(KeyCode::KeyW, ElementState::Pressed, false, true, &bindings);
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
        // The client clears held inputs when opening/applying its modal.
        c.cancel();
        assert_eq!(
            bindings.rebind(Action::Jump, KeyCode::KeyW).unwrap(),
            Some(Action::MoveForward)
        );
        c.key_bound(KeyCode::KeyW, ElementState::Pressed, false, true, &bindings);
        assert!(c.take_jump());
        assert_eq!(c.movement(false, false, 0.).forward, 0.);
        assert_eq!(c.camera_command(), 0);
        assert!(!c.key_bound(
            KeyCode::Space,
            ElementState::Pressed,
            false,
            true,
            &bindings
        ));
        c.key_bound(
            KeyCode::KeyW,
            ElementState::Released,
            false,
            true,
            &bindings,
        );
        // Fixed arrow aliases remain an available way to move the hero.
        c.key_bound(
            KeyCode::ArrowUp,
            ElementState::Pressed,
            false,
            true,
            &bindings,
        );
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
        c.cancel();
        // Taking the key back clears Jump; it does not secretly restore Space.
        bindings.rebind(Action::MoveForward, KeyCode::KeyW).unwrap();
        c.key_bound(KeyCode::KeyW, ElementState::Pressed, false, true, &bindings);
        assert_eq!(c.movement(false, false, 0.).forward, 1.);
        assert!(!c.take_jump());
        assert!(!c.key_bound(
            KeyCode::Space,
            ElementState::Pressed,
            false,
            true,
            &bindings
        ));
    }
}
