//! One owner per pointer gesture across egui, stock FrameXML and the world.
//! Re-test hit regions only on the first press, never on a captured release.
use myth::egui::egui::{Pos2, Rect};
use winit::event::{ElementState, MouseButton, WindowEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Egui,
    Stock,
    World,
}

#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub egui: bool,
    pub stock: bool,
    pub camera: bool,
    pub clear_stock: bool,
    pub ui_owned: bool,
}

#[derive(Default)]
pub struct PointerRouting {
    position: Option<Pos2>,
    egui_regions: Vec<Rect>,
    held: Vec<(MouseButton, Owner)>,
    stock_pointer_live: bool,
    world_look: bool,
}

impl PointerRouting {
    /// Relative look releases its physical pointer without releasing the world
    /// button session. A refused lock/modal cancellation still clears its owner.
    pub fn set_world_look(&mut self, looking: bool) {
        if self.world_look && !looking {
            self.held.retain(|(_, owner)| *owner != Owner::World);
        }
        self.world_look = looking;
    }

    pub fn set_egui_regions(&mut self, regions: Vec<Rect>) {
        self.egui_regions = regions;
    }

    pub fn ui_captured(&self) -> bool {
        self.held.iter().any(|(_, owner)| *owner != Owner::World)
    }

    pub fn observe_position(&mut self, event: &WindowEvent, scale: f32) {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let p = Pos2::new(position.x as f32 / scale, position.y as f32 / scale);
                self.position = p.is_finite().then_some(p);
            }
            WindowEvent::Focused(false) => self.position = None,
            WindowEvent::CursorLeft { .. } if !self.world_look => self.position = None,
            _ => {}
        }
    }

    /// A previous egui/world capture can withhold motion from FrameXML. Refresh
    /// its position before a newly owned button, even if the OS sent no new move.
    pub fn stock_pointer_event(&self, event: &WindowEvent, scale: f32) -> Option<WindowEvent> {
        let device_id = match event {
            WindowEvent::MouseInput { device_id, .. }
            | WindowEvent::MouseWheel { device_id, .. } => *device_id,
            _ => return None,
        };
        let p = self.position? * scale;
        Some(WindowEvent::CursorMoved {
            device_id,
            position: winit::dpi::PhysicalPosition::new(p.x as f64, p.y as f64),
        })
    }

    /// Modal takeover also cancels a FrameXML press before it can be released
    /// through the new dialog. The caller sends its existing focus-loss reset.
    pub fn cancel(&mut self) -> bool {
        let clear_stock =
            self.stock_pointer_live || self.held.iter().any(|(_, owner)| *owner == Owner::Stock);
        self.held.clear();
        self.stock_pointer_live = false;
        clear_stock
    }

    fn owner(
        &self,
        stock_hit: &impl Fn(Pos2) -> bool,
        scale: f32,
        world: bool,
        stock: bool,
    ) -> Owner {
        if let Some((_, owner)) = self.held.first() {
            return *owner;
        }
        let Some(p) = self.position else {
            return Owner::Egui;
        };
        if self.egui_regions.iter().any(|r| r.contains(p)) {
            Owner::Egui
        } else if stock && stock_hit(p * scale) {
            Owner::Stock
        } else if world {
            Owner::World
        } else {
            Owner::Egui
        }
    }

    /// `stock_hit` is the current FrameXML hit-test in physical pixels.
    pub fn route(
        &mut self,
        event: &WindowEvent,
        scale: f32,
        stock_hit: impl Fn(Pos2) -> bool,
        world: bool,
        stock: bool,
    ) -> Route {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        self.observe_position(event, scale);
        self.held.retain(|(_, owner)| match owner {
            Owner::World => world,
            Owner::Stock => stock,
            Owner::Egui => true,
        });
        let mut route = Route {
            egui: true,
            stock: false,
            camera: true,
            clear_stock: !stock && self.stock_pointer_live,
            ui_owned: false,
        };
        if !stock {
            self.stock_pointer_live = false;
        }
        match event {
            WindowEvent::Focused(false) => {
                route.clear_stock |= self.cancel();
                self.position = None;
            }
            WindowEvent::CursorLeft { .. } if !self.world_look => {
                route.clear_stock |= self.cancel();
                self.position = None;
            }
            WindowEvent::CursorMoved { .. } => {
                let owner = self.owner(&stock_hit, scale, world, stock);
                // Idle world motion must still send FrameXML OnLeave. During
                // world mouselook or an egui drag it must not hover stock buttons.
                route.stock = stock
                    && owner != Owner::Egui
                    && (self.held.is_empty() || owner == Owner::Stock);
                route.ui_owned = !self.held.is_empty() && owner != Owner::World;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let owner = if *state == ElementState::Pressed {
                    let owner = self.owner(&stock_hit, scale, world, stock);
                    if !self.held.iter().any(|(held, _)| held == button) {
                        self.held.push((*button, owner));
                    }
                    Some(owner)
                } else {
                    self.held
                        .iter()
                        .position(|(held, _)| held == button)
                        .map(|index| self.held.remove(index).1)
                };
                route.egui = owner == Some(Owner::Egui);
                route.stock = owner == Some(Owner::Stock);
                route.camera = owner == Some(Owner::World);
                route.ui_owned = matches!(owner, Some(Owner::Egui | Owner::Stock));
            }
            WindowEvent::MouseWheel { .. } => {
                let owner = self.owner(&stock_hit, scale, world, stock);
                route.egui = owner == Owner::Egui;
                route.stock = owner == Owner::Stock;
                route.camera = owner == Owner::World;
                route.ui_owned = owner != Owner::World;
            }
            _ => return route,
        }
        if route.stock {
            self.stock_pointer_live = true;
        } else if self.stock_pointer_live {
            route.clear_stock = true;
            self.stock_pointer_live = false;
        }
        route
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::{dpi::PhysicalPosition, event::DeviceId};

    fn movement(x: f64, y: f64) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        }
    }
    fn button(button: MouseButton, state: ElementState) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button,
        }
    }
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), myth::egui::egui::vec2(w, h))
    }
    fn apply(router: &mut PointerRouting, event: &WindowEvent, stock: &[Rect]) -> Route {
        router.route(
            event,
            1.,
            |p| stock.iter().any(|r| r.contains(p)),
            true,
            true,
        )
    }

    #[test]
    fn overlay_drag_owns_press_motion_and_release_even_after_leaving_region() {
        let mut router = PointerRouting::default();
        let stock = [rect(50., 50., 100., 100.)];
        router.set_egui_regions(vec![rect(50., 50., 100., 100.)]);
        apply(&mut router, &movement(75., 75.), &stock);
        let down = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Pressed),
            &stock,
        );
        assert!(down.egui && down.ui_owned && !down.stock && !down.camera);
        let motion = apply(&mut router, &movement(300., 200.), &stock);
        assert!(!motion.stock && motion.ui_owned);
        assert!(
            router.ui_captured(),
            "leaving a clamped HUD must not hover the world"
        );
        let up = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Released),
            &stock,
        );
        assert!(up.egui && !up.stock && !up.camera);
        assert!(!router.ui_captured());
        router.set_egui_regions(Vec::new());
        apply(&mut router, &movement(75., 75.), &stock);
        assert!(
            apply(
                &mut router,
                &button(MouseButton::Left, ElementState::Pressed),
                &stock
            )
            .stock
        );
    }

    #[test]
    fn stock_release_is_delivered_once_after_crossing_an_egui_overlay() {
        let mut router = PointerRouting::default();
        let stock = [rect(50., 50., 100., 100.)];
        router.set_egui_regions(vec![rect(250., 150., 100., 100.)]);
        apply(&mut router, &movement(75., 75.), &stock);
        let down = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Pressed),
            &stock,
        );
        assert!(down.stock && !down.egui && !down.camera);
        assert!(apply(&mut router, &movement(275., 175.), &stock).stock);
        let up = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Released),
            &stock,
        );
        assert!(up.stock && !up.egui && !up.camera);
        let duplicate = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Released),
            &stock,
        );
        assert!(!duplicate.stock && !duplicate.camera);
    }

    #[test]
    fn world_drag_and_second_button_stay_world_owned_over_both_ui_layers() {
        let mut router = PointerRouting::default();
        let stock = [rect(50., 50., 100., 100.)];
        router.set_egui_regions(vec![stock[0]]);
        apply(&mut router, &movement(300., 200.), &stock);
        assert!(
            apply(
                &mut router,
                &button(MouseButton::Right, ElementState::Pressed),
                &stock
            )
            .camera
        );
        let movement = apply(&mut router, &movement(75., 75.), &stock);
        assert!(movement.camera && !movement.stock && !movement.ui_owned);
        let second = apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Pressed),
            &stock,
        );
        assert!(second.camera && !second.egui && !second.stock);
        let up = apply(
            &mut router,
            &button(MouseButton::Right, ElementState::Released),
            &stock,
        );
        assert!(up.camera && !up.egui && !up.stock);
        assert!(
            apply(
                &mut router,
                &button(MouseButton::Left, ElementState::Released),
                &stock
            )
            .camera
        );
    }

    #[test]
    fn modal_takeover_and_focus_loss_clear_stock_press_without_late_click() {
        let mut router = PointerRouting::default();
        let stock = [rect(50., 50., 100., 100.)];
        apply(&mut router, &movement(75., 75.), &stock);
        apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Pressed),
            &stock,
        );
        assert!(router.cancel());
        assert!(
            !apply(
                &mut router,
                &button(MouseButton::Left, ElementState::Released),
                &stock
            )
            .stock
        );
        apply(
            &mut router,
            &button(MouseButton::Left, ElementState::Pressed),
            &stock,
        );
        assert!(apply(&mut router, &WindowEvent::Focused(false), &stock).clear_stock);
        assert!(
            !apply(
                &mut router,
                &button(MouseButton::Left, ElementState::Released),
                &stock
            )
            .stock
        );
    }

    #[test]
    fn dpi_and_phase_change_do_not_reinterpret_captured_release() {
        let mut router = PointerRouting::default();
        let stock = [rect(100., 100., 100., 100.)];
        router.route(
            &movement(150., 150.),
            2.,
            |p| stock.iter().any(|r| r.contains(p)),
            true,
            true,
        );
        assert!(
            router
                .route(
                    &button(MouseButton::Left, ElementState::Pressed),
                    2.,
                    |p| stock.iter().any(|r| r.contains(p)),
                    true,
                    true
                )
                .stock
        );
        let up = router.route(
            &button(MouseButton::Left, ElementState::Released),
            2.,
            |p| stock.iter().any(|r| r.contains(p)),
            false,
            false,
        );
        assert!(up.clear_stock && !up.stock && !up.camera);
        router.set_egui_regions(vec![rect(50., 50., 100., 100.)]);
        let next = router.route(
            &button(MouseButton::Left, ElementState::Pressed),
            2.,
            |p| stock.iter().any(|r| r.contains(p)),
            true,
            true,
        );
        assert!(next.egui && !next.stock);
    }

    #[test]
    fn relative_world_look_keeps_its_release_across_absolute_cursor_leave() {
        let mut router = PointerRouting::default();
        apply(&mut router, &movement(400., 300.), &[]);
        assert!(
            apply(
                &mut router,
                &button(MouseButton::Right, ElementState::Pressed),
                &[]
            )
            .camera
        );
        router.set_world_look(true);
        apply(
            &mut router,
            &WindowEvent::CursorLeft {
                device_id: DeviceId::dummy(),
            },
            &[],
        );
        let release = apply(
            &mut router,
            &button(MouseButton::Right, ElementState::Released),
            &[],
        );
        assert!(release.camera && !release.stock && !release.egui);
        router.set_world_look(false);
        assert!(!router.ui_captured());
    }

    #[test]
    fn dragging_hud_cannot_produce_camera_motion_or_target_click() {
        let mut router = PointerRouting::default();
        let mut camera = crate::input::camera_controls::CameraControls::default();
        router.set_egui_regions(vec![rect(50., 50., 100., 100.)]);
        let events = [
            movement(75., 75.),
            button(MouseButton::Left, ElementState::Pressed),
            movement(350., 250.),
            button(MouseButton::Right, ElementState::Pressed),
            movement(450., 250.),
            button(MouseButton::Right, ElementState::Released),
            button(MouseButton::Left, ElementState::Released),
        ];
        for event in events {
            let route = apply(&mut router, &event, &[]);
            if route.camera {
                camera.event(&event, true, 1.);
            }
        }
        assert_eq!(camera.take().drag_pixels, [0., 0.]);
        assert!(!camera.dragging());
        assert!(!camera.dual_button_forward());
        assert_eq!(camera.take_click(), None);
    }
}
