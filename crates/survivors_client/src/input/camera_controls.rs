//! Window input routing for presentation actions, separate from survivors rules.
use menilla_world::runtime::camera::{follow_command, CameraInput};
use myth::egui::egui::{Pos2, Rect};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

#[derive(Default)]
pub struct CameraControls {
    position: Option<Pos2>,
    left: bool,
    right: bool,
    regions: Vec<Rect>,
    pending: CameraInput,
    click_origin: Option<Pos2>,
    click: Option<Pos2>,
}

impl CameraControls {
    pub fn set_regions(&mut self, regions: Vec<Rect>) {
        self.regions = regions;
    }
    pub fn cancel(&mut self) {
        self.left = false;
        self.right = false;
        self.pending = CameraInput::default();
        self.click_origin = None;
        self.click = None;
    }
    pub fn take_click(&mut self) -> Option<Pos2> {
        self.click.take()
    }
    pub fn dual_button_forward(&self) -> bool {
        self.left && self.right
    }
    pub fn mouse_look(&self) -> bool {
        self.right
    }
    pub fn dragging(&self) -> bool {
        self.left || self.right
    }
    /// Only world-captured buttons reach the source auto-return command word.
    /// A press on the HUD cannot arm or cancel a return by pretending to drag.
    pub fn follow_command(&self) -> u32 {
        (if self.left {
            follow_command::LEFT_MOUSE
        } else {
            0
        }) | (if self.right {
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
        if pressed && (!enabled || self.blocked()) {
            return false;
        }
        match button {
            MouseButton::Left => {
                let captured = self.left;
                if pressed {
                    self.click_origin = if self.right { None } else { self.position };
                } else if captured && enabled {
                    self.click = self.click_origin.take().and(self.position);
                } else {
                    self.click_origin = None;
                }
                self.left = pressed;
                pressed || captured
            }
            MouseButton::Right => {
                self.click_origin = None;
                let captured = self.right;
                self.right = pressed;
                pressed || captured
            }
            _ => false,
        }
    }
    fn pointer(&mut self, p: Pos2, enabled: bool) -> bool {
        if !p.x.is_finite() || !p.y.is_finite() {
            return false;
        }
        let previous = self.position.replace(p);
        if self
            .click_origin
            .is_some_and(|origin| origin.distance(p) > 5.)
        {
            self.click_origin = None;
        }
        let dragging = enabled && (self.left || self.right);
        if dragging {
            if let Some(previous) = previous {
                let delta = p - previous;
                self.pending.drag_pixels[0] += delta.x;
                self.pending.drag_pixels[1] += delta.y;
            }
        }
        dragging
    }
    pub fn event(&mut self, event: &WindowEvent, enabled: bool, scale: f64) -> bool {
        // Releases are processed even after a modal opens, so a world gesture
        // cannot remain held when UI consumes the release or focus changes.
        if !enabled {
            self.left = false;
            self.right = false;
            self.pending = CameraInput::default();
            self.click_origin = None;
            self.click = None;
        }
        let scale = if scale.is_finite() && scale > 0. {
            scale as f32
        } else {
            1.
        };
        match event {
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                self.cancel();
                self.position = None;
                false
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer(
                Pos2::new(position.x as f32 / scale, position.y as f32 / scale),
                enabled,
            ),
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
    fn click_selects_but_camera_drag_or_dual_mouse_never_selects() {
        let mut c = CameraControls::default();
        c.pointer(Pos2::new(400., 300.), true);
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.pointer(Pos2::new(403., 301.), true);
        c.button(MouseButton::Left, ElementState::Released, true);
        assert_eq!(c.take_click(), Some(Pos2::new(403., 301.)));
        assert_eq!(c.take_click(), None);
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.pointer(Pos2::new(450., 301.), true);
        c.pointer(Pos2::new(403., 301.), true);
        c.button(MouseButton::Left, ElementState::Released, true);
        assert_eq!(
            c.take_click(),
            None,
            "returning to press point does not undo a drag"
        );
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        c.button(MouseButton::Left, ElementState::Released, true);
        assert_eq!(c.take_click(), None);
        c.button(MouseButton::Right, ElementState::Released, true);
        c.button(MouseButton::Right, ElementState::Pressed, true);
        c.button(MouseButton::Left, ElementState::Pressed, true);
        c.button(MouseButton::Left, ElementState::Released, true);
        assert_eq!(
            c.take_click(),
            None,
            "right-first dual movement is not a click either"
        );
    }
    #[test]
    fn world_drag_survives_crossing_hud_and_releases_once() {
        let mut c = CameraControls::default();
        c.set_regions(vec![Rect::from_min_max(Pos2::ZERO, Pos2::new(200., 100.))]);
        c.pointer(Pos2::new(400., 300.), true);
        assert!(c.button(MouseButton::Left, ElementState::Pressed, true));
        assert_eq!(c.follow_command(), follow_command::LEFT_MOUSE);
        c.pointer(Pos2::new(100., 50.), true);
        assert_eq!(c.take().drag_pixels, [-300., -250.]);
        assert_eq!(c.take(), CameraInput::default());
        assert!(c.button(MouseButton::Left, ElementState::Released, false));
        assert_eq!(c.follow_command(), 0);
        c.pointer(Pos2::new(200., 150.), true);
        assert_eq!(c.take().drag_pixels, [0., 0.]);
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
