//! Transitional host adapter: native retained layout/input, existing egui paint.
//! Game content and revision-bound commands stay outside the generic UI crate.
use myth::egui::egui::{self, Pos2, Rect, Vec2};
use myth_ui_native::{
    Activation, Justify, Layout, Length, PointerFrame, Style, UiEvent, UiId, UiTree,
    VisualTransform,
};

fn native_point(p: Pos2) -> myth_ui_native::Vec2 {
    myth_ui_native::Vec2::new(p.x, p.y)
}
fn native_rect(r: Rect) -> myth_ui_native::Rect {
    myth_ui_native::Rect::from_min_size(
        native_point(r.min),
        myth_ui_native::Vec2::new(r.width(), r.height()),
    )
}
fn egui_rect(r: myth_ui_native::Rect) -> Rect {
    Rect::from_min_max(Pos2::new(r.min.x, r.min.y), Pos2::new(r.max.x, r.max.y))
}

/// Row layout is shared by spell and jewelry cards; dimensions remain theme data.
pub(crate) fn row(viewport: Rect, size: Vec2, gap: f32, count: usize) -> Vec<Rect> {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            layout: Layout::Row,
            justify: Justify::Center,
            gap,
            ..Default::default()
        },
        vec![],
    )
    .expect("valid card row");
    for index in 0..count {
        tree.upsert(
            UiId(index as u64 + 2),
            Some(UiId(1)),
            Style {
                width: Length::Px(size.x),
                height: Length::Px(size.y),
                ..Default::default()
            },
            vec![],
        )
        .expect("valid card child");
    }
    tree.layout(native_rect(viewport), &mut |_: &str, _, _, _| {
        myth_ui_native::Vec2::ZERO
    });
    (0..count)
        .map(|index| egui_rect(tree.bounds(UiId(index as u64 + 2)).unwrap()))
        .collect()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CardInput {
    pub hovered: Option<usize>,
    pub clicked: Option<usize>,
}

#[derive(Default)]
pub(crate) struct NativeCards {
    tree: UiTree,
    count: usize,
    frame: Option<u64>,
    input: CardInput,
}

impl NativeCards {
    pub fn reset(&mut self) {
        // Keep the tree's input-frame ledger, but never let an old offer's
        // cached click or capture leak into its replacement.
        self.tree.clear();
        self.count = 0;
        self.frame = None;
        self.input = CardInput::default();
    }

    pub fn probe(
        &mut self,
        ui: &egui::Ui,
        motions: &[super::choice_motion::CardMotion],
    ) -> Option<usize> {
        self.prepare(ui, motions, true);
        ui.input(|i| i.pointer.hover_pos())
            .and_then(|point| self.tree.hit_test(native_point(point)))
            .map(|id| id.0 as usize - 1)
    }

    /// Cache the first input pass so repeated egui layout cannot lose a click or
    /// advance pointer capture a second time before the game's single commit.
    pub fn interact(
        &mut self,
        ui: &egui::Ui,
        motions: &[super::choice_motion::CardMotion],
        enabled: bool,
    ) -> CardInput {
        self.prepare(ui, motions, enabled);
        let frame = ui.ctx().cumulative_frame_nr();
        if self.frame != Some(frame) {
            let pointer = ui.input(|i| PointerFrame {
                frame,
                position: i.pointer.hover_pos().map(native_point),
                pressed: i.pointer.button_pressed(egui::PointerButton::Primary),
                released: i.pointer.button_released(egui::PointerButton::Primary),
                cancelled: !i.focused,
            });
            let events = self.tree.handle_pointer(pointer);
            self.input = CardInput {
                hovered: self.tree.hovered().map(|id| id.0 as usize - 1),
                clicked: events.into_iter().find_map(|event| match event {
                    UiEvent::Clicked(id) => Some(id.0 as usize - 1),
                    _ => None,
                }),
            };
            self.frame = Some(frame);
        }
        self.input
    }

    fn prepare(
        &mut self,
        ui: &egui::Ui,
        motions: &[super::choice_motion::CardMotion],
        enabled: bool,
    ) {
        let screen = ui.ctx().content_rect();
        if self.count != motions.len() {
            self.reset();
            self.count = motions.len();
        }
        for (index, motion) in motions.iter().enumerate() {
            let rect = motion.layout_rect;
            let delta = motion.rect.center() - rect.center();
            let id = UiId(index as u64 + 1);
            self.tree
                .upsert(
                    id,
                    None,
                    Style {
                        width: Length::Px(rect.width()),
                        height: Length::Px(rect.height()),
                        offset: myth_ui_native::Vec2::new(
                            rect.min.x - screen.min.x,
                            rect.min.y - screen.min.y,
                        ),
                        interactive: true,
                        focusable: true,
                        // Original cards.rs handles Bevy Interaction::Pressed.
                        // Waiting for release delays both acknowledgement and
                        // the 320 ms choose transition by the mouse hold time.
                        activation: Activation::Press,
                        enabled,
                        ..Default::default()
                    },
                    vec![],
                )
                .expect("valid card hit node");
            self.tree.set_transform(
                id,
                VisualTransform {
                    translation: myth_ui_native::Vec2::new(delta.x, delta.y),
                    scale: myth_ui_native::Vec2::new(motion.scale * motion.width, motion.scale),
                    ..Default::default()
                },
            );
        }
        self.tree
            .layout(native_rect(screen), &mut |_: &str, _, _, _| {
                myth_ui_native::Vec2::ZERO
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::survivors_ui::choice_motion::CardMotion;

    fn motion() -> CardMotion {
        let base = Rect::from_min_size(Pos2::new(100., 100.), Vec2::splat(100.));
        CardMotion {
            layout_rect: base,
            rect: Rect::from_center_size(base.center() + Vec2::new(40., -20.), base.size() * 1.5),
            scale: 1.5,
            width: 0.8,
            glow: 0.,
            ui_scale: 1.,
        }
    }

    fn draw(
        ctx: &egui::Context,
        cards: &mut NativeCards,
        motions: &[CardMotion],
        events: Vec<egui::Event>,
        enabled: bool,
    ) -> [CardInput; 2] {
        let mut outputs = [CardInput::default(); 2];
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                events,
                ..Default::default()
            },
            |ui| {
                outputs[0] = cards.interact(ui, motions, enabled);
                outputs[1] = cards.interact(ui, motions, enabled);
            },
        );
        outputs
    }

    fn button(point: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn transformed_card_press_uses_painted_geometry_and_survives_repeated_pass() {
        let ctx = egui::Context::default();
        let mut cards = NativeCards::default();
        let motions = [motion()];
        // Paint uses center + (point - layout center) * (scale*width, scale).
        // This point is visible in the transformed card but outside old layout.
        let point = Pos2::new(240., 80.);
        assert!(!motions[0].layout_rect.contains(point));
        draw(&ctx, &mut cards, &motions, vec![], true);
        let pressed = draw(
            &ctx,
            &mut cards,
            &motions,
            vec![egui::Event::PointerMoved(point), button(point, true)],
            true,
        );
        assert!(
            pressed
                .iter()
                .all(|output| output.hovered == Some(0) && output.clicked == Some(0)),
            "press acknowledges immediately and repeated layout retains its intent"
        );
        let released = draw(&ctx, &mut cards, &motions, vec![button(point, false)], true);
        assert!(
            released.iter().all(|output| output.clicked.is_none()),
            "release must not select the card a second time"
        );
        assert!(draw(&ctx, &mut cards, &motions, vec![], true)
            .iter()
            .all(|output| output.clicked.is_none()));
        // Conversely, the old untransformed left edge must not remain clickable.
        let old_point = Pos2::new(105., 150.);
        assert!(draw(
            &ctx,
            &mut cards,
            &motions,
            vec![
                egui::Event::PointerMoved(old_point),
                button(old_point, true)
            ],
            true
        )
        .iter()
        .all(|output| output.hovered.is_none()));
        assert!(draw(
            &ctx,
            &mut cards,
            &motions,
            vec![button(old_point, false)],
            true
        )
        .iter()
        .all(|output| output.clicked.is_none()));
    }

    #[test]
    fn collapsed_or_disabled_cards_cannot_capture_and_overlap_follows_paint_order() {
        let ctx = egui::Context::default();
        let mut cards = NativeCards::default();
        let point = Pos2::new(190., 130.);
        let mut collapsed = motion();
        collapsed.width = 0.;
        assert!(draw(
            &ctx,
            &mut cards,
            &[collapsed],
            vec![egui::Event::PointerMoved(point), button(point, true)],
            true
        )
        .iter()
        .all(|output| output.hovered.is_none()));
        assert!(draw(
            &ctx,
            &mut cards,
            &[motion()],
            vec![button(point, false)],
            true
        )
        .iter()
        .all(|output| output.clicked.is_none()));
        draw(
            &ctx,
            &mut cards,
            &[motion()],
            vec![button(point, true)],
            false,
        );
        assert!(draw(
            &ctx,
            &mut cards,
            &[motion()],
            vec![button(point, false)],
            true
        )
        .iter()
        .all(|output| output.clicked.is_none()));
        let overlapping = [motion(), motion()];
        let hovered = draw(
            &ctx,
            &mut cards,
            &overlapping,
            vec![egui::Event::PointerMoved(point)],
            true,
        );
        assert!(
            hovered.iter().all(|output| output.hovered == Some(1)),
            "later painted card owns overlapping input"
        );
    }
}
