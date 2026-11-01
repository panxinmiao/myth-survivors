//! Survivors HUD/command binding over Menilla's source look session.
use menilla_world::{
    runtime::{
        camera::{follow_command, CameraInput, LookConfig},
        source_input::{LookButton, LookSession, PressGesture},
    },
    ui::cursor::CursorCapture,
};
use myth::{
    app::Window,
    egui::egui::{Pos2, Rect},
};
use web_time::Instant;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

pub struct CameraControls {
    position: Option<Pos2>,
    physical: Option<[f32; 2]>,
    regions: Vec<Rect>,
    session: LookSession,
    capture: CursorCapture,
    pending: CameraInput,
    click_origin: Option<Pos2>,
    gesture: Option<PressGesture>,
    click: Option<Pos2>,
    clock: Instant,
    look_rates: [f32; 2],
    skip_motion: bool,
    cancelled: bool,
}
impl Default for CameraControls {
    fn default() -> Self {
        Self {
            position: None,
            physical: None,
            regions: Vec::new(),
            session: LookSession::default(),
            capture: CursorCapture::default(),
            pending: CameraInput::default(),
            click_origin: None,
            gesture: None,
            click: None,
            clock: Instant::now(),
            look_rates: LookConfig::default().rates(),
            skip_motion: false,
            cancelled: false,
        }
    }
}
impl CameraControls {
    pub fn set_regions(&mut self, regions: Vec<Rect>) {
        self.regions = regions;
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.session.cancel();
        self.pending = CameraInput::default();
        self.click_origin = None;
        self.gesture = None;
        self.click = None;
    }
    pub fn sync_window(&mut self, window: &dyn Window) {
        let state = self.capture.sync(
            window,
            self.session.looking(),
            self.session.focused(),
            self.physical,
        );
        if state.lost {
            self.cancel();
        }
        if state.just_acquired {
            self.skip_motion = true;
        }
    }
    /// Match source LookConfig rates only for the click travel budget. CameraRig
    /// receives the unscaled raw units and applies those rates exactly once itself.
    pub fn look_rates(&mut self, yaw_speed: f32, pitch_speed: f32, sensitivity: f32) {
        if [yaw_speed, pitch_speed, sensitivity]
            .iter()
            .all(|v| v.is_finite())
        {
            self.look_rates = LookConfig {
                yaw_speed,
                pitch_speed,
                sensitivity,
                ..Default::default()
            }
            .rates();
        }
    }
    pub fn relative_motion(&mut self, delta: [f32; 2]) {
        if std::mem::take(&mut self.skip_motion)
            || !self.capture.accepts_motion()
            || !self.session.wants_capture()
        {
            return;
        }
        if delta.iter().any(|v| !v.is_finite()) {
            return;
        }
        self.pending.drag_pixels[0] += delta[0];
        self.pending.drag_pixels[1] += delta[1];
        if let Some(gesture) = &mut self.gesture {
            gesture.add_travel(
                delta[0].abs() * self.look_rates[0],
                delta[1].abs() * self.look_rates[1],
            );
        }
    }
    pub fn take_click(&mut self) -> Option<Pos2> {
        self.click.take()
    }
    pub fn dual_button_forward(&self) -> bool {
        self.session.both()
    }
    pub fn take_both_engaged(&mut self) -> bool {
        self.session.take_both_engaged()
    }
    pub fn take_cancelled(&mut self) -> bool {
        std::mem::take(&mut self.cancelled)
    }
    pub fn mouse_look(&self) -> bool {
        self.session.body_looking()
    }
    pub fn dragging(&self) -> bool {
        self.session.looking()
    }
    pub fn captured(&self) -> bool {
        self.capture.captured()
    }
    pub fn follow_command(&self) -> u32 {
        (if self.session.held(LookButton::Left) {
            follow_command::LEFT_MOUSE
        } else {
            0
        }) | (if self.session.held(LookButton::Right) {
            follow_command::RIGHT_MOUSE
        } else {
            0
        })
    }
    pub fn take(&mut self) -> CameraInput {
        std::mem::take(&mut self.pending)
    }
    pub fn reset(&mut self) {
        self.pending.reset = true;
    }
    fn blocked(&self) -> bool {
        self.position
            .is_none_or(|p| self.regions.iter().any(|r| r.contains(p)))
    }
    fn button(&mut self, button: MouseButton, state: ElementState, enabled: bool) -> bool {
        let pressed = state == ElementState::Pressed;
        if pressed && (!enabled || (!self.dragging() && self.blocked())) {
            return false;
        }
        let Some(button) = (match button {
            MouseButton::Left => Some(LookButton::Left),
            MouseButton::Right => Some(LookButton::Right),
            _ => None,
        }) else {
            return false;
        };
        let captured = self.session.held(button);
        if button == LookButton::Left {
            if pressed {
                self.click_origin = (!self.session.held(LookButton::Right))
                    .then_some(self.position)
                    .flatten();
                self.gesture = self
                    .click_origin
                    .map(|_| PressGesture::new(self.clock.elapsed().as_secs_f64()));
            } else if captured && enabled {
                if self
                    .gesture
                    .take()
                    .is_some_and(|g| g.is_click(self.clock.elapsed().as_secs_f64()))
                {
                    self.click = self.click_origin.take();
                }
                self.click_origin = None;
            } else {
                self.click_origin = None;
                self.gesture = None;
            }
        } else {
            self.click_origin = None;
            self.gesture = None;
        }
        self.session.button(button, pressed);
        pressed || captured
    }
    fn pointer(&mut self, p: Pos2, enabled: bool) -> bool {
        if !p.x.is_finite() || !p.y.is_finite() {
            return false;
        }
        // The stored pointer remains the original pick while locked; warped or
        // synthetic CursorMoved events must not charge the camera a second time.
        if !self.capture.captured() {
            self.position = Some(p);
        }
        enabled && self.dragging()
    }
    pub fn event(&mut self, event: &WindowEvent, enabled: bool, scale: f64) -> bool {
        if !enabled {
            self.cancel();
        }
        let scale = if scale.is_finite() && scale > 0. {
            scale as f32
        } else {
            1.
        };
        match event {
            WindowEvent::Focused(focused) => {
                self.session.focus(*focused);
                if !focused {
                    self.cancelled = true;
                    self.pending = CameraInput::default();
                    self.click_origin = None;
                    self.gesture = None;
                    self.position = None;
                    self.physical = None;
                }
                false
            }
            WindowEvent::CursorLeft { .. } => {
                if !self.session.looking() {
                    self.position = None;
                    self.physical = None;
                }
                false
            }
            WindowEvent::CursorMoved { position, .. } => {
                if !self.capture.captured() {
                    self.physical = Some([position.x as f32, position.y as f32]);
                }
                self.pointer(
                    Pos2::new(position.x as f32 / scale, position.y as f32 / scale),
                    enabled,
                )
            }
            WindowEvent::MouseInput { button, state, .. } => self.button(*button, *state, enabled),
            WindowEvent::MouseWheel { delta, .. } if enabled && !self.blocked() => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / (48. * scale),
                };
                if steps.is_finite() {
                    self.pending.zoom_steps += steps;
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_motion_both_press_hands_pitch_once_and_disabled_input_discards_it() {
        let mut c = CameraControls::default();
        c.pointer(Pos2::new(400., 300.), true);
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        assert_eq!(c.take(), CameraInput::default());
        assert!(c.take_both_engaged());
        assert!(!c.take_both_engaged());
        c.button(MouseButton::Right, ElementState::Released, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        c.event(&WindowEvent::Focused(false), true, 1.);
        c.event(&WindowEvent::Focused(true), true, 1.);
        assert!(!c.take_both_engaged());
        assert!(c.take_cancelled());
        assert!(!c.take_cancelled());
        c.button(MouseButton::Right, ElementState::Released, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        c.event(&WindowEvent::Focused(true), false, 1.);
        assert!(!c.take_both_engaged());
        assert!(!c.dual_button_forward());
        assert!(c.take_cancelled());
    }

    #[test]
    fn ui_press_cannot_turn_camera_or_activate_dual_mouse_movement() {
        let mut c = CameraControls::default();
        c.set_regions(vec![Rect::from_min_max(Pos2::ZERO, Pos2::new(200., 100.))]);
        c.pointer(Pos2::new(50., 50.), true);
        assert!(!c.button(MouseButton::Right, ElementState::Pressed, true));
        assert_eq!(c.follow_command(), 0);
        c.pointer(Pos2::new(400., 300.), true);
        assert_eq!(c.take(), CameraInput::default());
        assert!(!c.dual_button_forward());
    }
    #[test]
    fn focus_cancel_releases_both_buttons_and_discards_pending_motion() {
        let mut c = CameraControls::default();
        c.pointer(Pos2::new(400., 300.), true);
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        assert!(c.dual_button_forward());
        assert_eq!(
            c.follow_command(),
            follow_command::LEFT_MOUSE | follow_command::RIGHT_MOUSE
        );
        c.pointer(Pos2::new(450., 310.), true);
        c.cancel();
        assert!(!c.dual_button_forward());
        assert_eq!(c.follow_command(), 0);
        assert_eq!(c.take(), CameraInput::default());
        c.pointer(Pos2::new(500., 330.), true);
        assert_eq!(c.take(), CameraInput::default());
    }

    #[test]
    fn source_camera_word_keeps_raw_opposing_keys_and_world_mouse_ownership() {
        use crate::input::locomotion_controls::LocomotionControls;
        use winit::keyboard::KeyCode;
        let mut keys = LocomotionControls::default();
        for key in [
            KeyCode::KeyW,
            KeyCode::KeyS,
            KeyCode::KeyA,
            KeyCode::KeyD,
            KeyCode::KeyQ,
            KeyCode::KeyE,
        ] {
            keys.key(key, ElementState::Pressed, false, true);
        }
        let raw = follow_command::FORWARD
            | follow_command::BACKWARD
            | follow_command::TURN_LEFT
            | follow_command::TURN_RIGHT
            | follow_command::STRAFE_LEFT
            | follow_command::STRAFE_RIGHT;
        assert_eq!(keys.camera_command(), raw);
        let mut mouse = CameraControls::default();
        mouse.set_regions(vec![Rect::from_min_max(Pos2::ZERO, Pos2::new(200., 100.))]);
        mouse.pointer(Pos2::new(50., 50.), true);
        assert!(!mouse.button(MouseButton::Right, ElementState::Pressed, true));
        assert_eq!(keys.camera_command() | mouse.follow_command(), raw);
        mouse.pointer(Pos2::new(400., 300.), true);
        mouse.button(MouseButton::Right, ElementState::Pressed, true);
        let movement = keys.movement(mouse.mouse_look(), false, 0.);
        assert_eq!(
            (movement.forward, movement.strafe, movement.turn),
            (0., 0., 0.)
        );
        assert_eq!(
            keys.camera_command() | mouse.follow_command(),
            raw | follow_command::RIGHT_MOUSE,
            "camera commands are raw bindings, not the cancelled/remapped body axes"
        );
        mouse.cancel();
        keys.cancel();
        assert_eq!(keys.camera_command() | mouse.follow_command(), 0);
        keys.key(KeyCode::Space, ElementState::Pressed, false, true);
        keys.key(KeyCode::NumpadDivide, ElementState::Pressed, false, true);
        assert!(keys.take_jump());
        assert!(keys.movement(false, false, 0.).walking);
        assert_eq!(
            keys.camera_command(),
            0,
            "jump and walking mode are not camera arm edges"
        );
    }
}
