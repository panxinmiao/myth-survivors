//! Real egui pointer edges through the same overlay composition as the native
//! host. No window/GPU is implied by these lifecycle and paint-shape checks.
use super::*;
use crate::settings::{ClientSettings, SettingsUi};

struct Harness {
    ctx: egui::Context,
    game: SurvivorsUi,
    settings: SettingsUi,
    state: Snapshot,
    size: Vec2,
    frame: u32,
}
impl Harness {
    fn new(size: Vec2) -> Self {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut game = super::tests::test_ui(&ctx);
        game.menu_art = menu_catalog::MenuArt::test_background(&ctx);
        Self {
            ctx,
            game,
            settings: SettingsUi::default(),
            state: survivors_core::Simulation::new(42).snapshot(),
            size,
            frame: 0,
        }
    }
    fn point(&self, x: f32, y: f32) -> Pos2 {
        let s = (self.size.x / 1600.).min(self.size.y / 900.);
        Pos2::ZERO + self.size * 0.5 + Vec2::new(x - 800., y - 450.) * s
    }
    fn draw(&mut self, events: Vec<egui::Event>) -> (crate::ui::Intent, egui::FullOutput) {
        self.frame += 1;
        let mut intents = None;
        let output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.frame as f64 / 60.),
                events,
                ..Default::default()
            },
            |root| {
                intents = Some(crate::ui::draw_overlay(
                    root,
                    &self.state,
                    &mut self.game,
                    &mut self.settings,
                ));
            },
        );
        let (mut intent, settings) = intents.unwrap();
        intent.resolve_modal_priority();
        // Match the host's post-layout navigation transaction. There are no
        // writes to simulation/profile and no fixture-only navigation route.
        assert!(intent.command.is_none());
        assert!(settings.apply.is_none());
        if let Some(tab) = intent.open_armory {
            self.game.open_armory(tab);
        }
        if intent.open_settings {
            self.settings.open(&ClientSettings::default());
        }
        if settings.close {
            self.settings.dismiss();
        }
        (intent, output)
    }
    fn click(&mut self, position: Pos2) -> crate::ui::Intent {
        self.draw(vec![egui::Event::PointerMoved(position)]);
        let event = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.draw(vec![event(true)]);
        self.draw(vec![event(false)]).0
    }
}
fn text_shape<'a>(output: &'a egui::FullOutput, label: &str) -> &'a egui::epaint::TextShape {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing visible page label: {label}"))
}
fn opaque_backdrop(output: &egui::FullOutput, size: Vec2, fill: Color32) {
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Rect(rect) if rect.rect == Rect::from_min_size(Pos2::ZERO, size) && rect.fill == fill)));
}

#[test]
fn menu_pointer_navigation_keeps_modal_background_and_restores_pages_without_flashing() {
    for size in [Vec2::new(1600., 900.), Vec2::new(960., 640.)] {
        let mut h = Harness::new(size);
        let (_, menu) = h.draw(vec![]);
        assert_eq!(text_shape(&menu, slice("game.title")).opacity_factor, 1.);
        let menu_button = h.point(1439., 33.);
        assert!(h.click(menu_button).open_settings);
        assert!(h.settings.is_open());
        let (_, options) = h.draw(vec![]);
        opaque_backdrop(&options, size, Color32::BLACK);
        assert_eq!(
            text_shape(&options, survivors_i18n::text("settings.title")).opacity_factor,
            1.
        );
        assert!(options.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.texture_id == h.game.menu_art.image(menu_catalog::BACKGROUND).unwrap())));

        // The menu's start location lies outside the options panel. It must
        // not activate Start or any hidden menu navigation.
        let start = h.point(800., 827.);
        let blocked = h.click(start);
        assert!(!blocked.open_settings && blocked.open_armory.is_none());
        assert!(!h.game.equipment.armory_open());
        let (_, options) = h.draw(vec![]);
        let close = text_shape(&options, survivors_i18n::text("settings.close"));
        h.click(close.pos + close.galley.size() * 0.5);
        assert!(!h.settings.is_open());
        let (_, menu) = h.draw(vec![]);
        assert_eq!(text_shape(&menu, slice("game.title")).opacity_factor, 1.);
        opaque_backdrop(&menu, size, Color32::BLACK);

        // Open each real hero-panel entry twice, crossing a hidden frame and
        // reusing egui area state, exactly as leaving/reopening the page does.
        for tab in [0, 4, 0, 4] {
            let at = h.point(if tab == 0 { 671. } else { 925. }, 581.5);
            assert_eq!(h.click(at).open_armory, Some(tab));
            let (_, page) = h.draw(vec![]);
            opaque_backdrop(&page, size, Color32::from_rgb(6, 5, 3));
            assert_eq!(text_shape(&page, "军械库").opacity_factor, 1.);
            assert_eq!(
                h.game.equipment.armory.talent_preview_index().is_some(),
                tab == 4
            );
            let done = h.point(1522.5, 57.);
            h.click(done);
            assert!(!h.game.equipment.armory_open());
            let (_, menu) = h.draw(vec![]);
            opaque_backdrop(&menu, size, Color32::BLACK);
            assert_eq!(text_shape(&menu, slice("game.title")).opacity_factor, 1.);
        }
        assert_eq!(h.state.phase, Phase::Menu);
        assert!(h.state.gear.owned.is_empty());
        assert_eq!(h.state.talents.spent_points, 0);
    }
}
