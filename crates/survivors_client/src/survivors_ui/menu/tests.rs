//! Real egui pointer/key/wheel input through the current menu. These tests do
//! not load external assets or claim OS input / GPU acceptance.
use super::*;

struct Harness {
    ctx: egui::Context,
    ui: SurvivorsUi,
    state: Snapshot,
    screen: Rect,
    time: f64,
}
impl Harness {
    fn new(width: f32, height: f32) -> Self {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut out = Self {
            ui: super::super::tests::test_ui(&ctx),
            ctx,
            state: survivors_core::Simulation::new(42).snapshot(),
            screen: Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height)),
            time: 0.,
        };
        for _ in 0..3 {
            out.frame(vec![]);
        }
        out
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> (UiIntents, egui::FullOutput) {
        self.time += 1. / 30.;
        let mut intent = UiIntents::default();
        let output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(self.screen),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |root| intent = self.ui.draw(root, &self.state),
        );
        intent.resolve_modal_priority();
        (intent, output)
    }
    fn click(&mut self, point: Pos2, simultaneous: Vec<egui::Event>) -> UiIntents {
        let pressed = self
            .frame(vec![egui::Event::PointerMoved(point), button(point, true)])
            .0;
        assert!(pressed.command.is_none(), "menu click commits at release");
        let mut release = vec![button(point, false)];
        release.extend(simultaneous);
        self.frame(release).0
    }
    fn layout(&self) -> MenuLayout {
        MenuLayout::new(self.screen)
    }
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}
fn enter(pressed: bool) -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed,
        repeat: false,
        modifiers: Default::default(),
    }
}
fn visible_text(output: &egui::FullOutput, expected: &str) -> bool {
    output.shapes.iter().any(|clipped| {
        let egui::Shape::Text(text) = &clipped.shape else {
            return false;
        };
        text.galley.job.text == expected
            && clipped
                .clip_rect
                .intersects(text.galley.rect.translate(text.pos.to_vec2()))
    })
}

#[test]
fn menu_selection_and_actions_follow_the_same_layout_at_supported_sizes() {
    for size in [(960., 540.), (1440., 900.), (2560., 1440.), (809., 661.)] {
        let mut h = Harness::new(size.0, size.1);
        let l = h.layout();
        for panel in [l.class, l.hero, l.zone, l.start] {
            assert!(h.screen.contains_rect(panel), "{size:?}: {panel:?}");
        }
        assert!(l.class.right() < l.hero.left() && l.hero.right() < l.zone.left());
        assert!(l.zone.bottom() < l.start.top());
        let before = h.state.clone();
        let warrior = l.class.min + Vec2::new(146.5, 89.5) * l.scale;
        let selection = h.click(warrior, vec![]);
        assert_eq!(selection.select_class, Some(ClassId::Warrior), "{size:?}");
        assert!(selection.command.is_none());
        assert_eq!(h.state, before, "UI may only emit an intent");

        let duskwood = l.zone.min + Vec2::new(95., 57. + 211. + 7. + 23.5) * l.scale;
        let region = h.click(duskwood, vec![]);
        assert_eq!(region.select_region, Some(RegionId::Duskwood), "{size:?}");
        assert!(region.command.is_none());
        let start = h.click(l.start.center(), vec![]);
        assert_eq!(start.command, Some(Command::Start), "{size:?}");
        assert_eq!(h.state, before);
        assert!(
            h.frame(vec![]).0.command.is_none(),
            "no repeat after release"
        );
    }
}

#[test]
fn unavailable_catalog_entries_cannot_be_selected_or_started() {
    let mut h = Harness::new(1440., 900.);
    let l = h.layout();
    for (index, entry) in CLASSES
        .iter()
        .enumerate()
        .filter(|(_, e)| ClassId::from_raw(e.raw).is_none())
    {
        let point = l.class.min
            + Vec2::new(
                146.5 + (index % 3) as f32 * 82.,
                89.5 + (index / 3) as f32 * 92.,
            ) * l.scale;
        let intent = h.click(point, vec![]);
        assert!(
            intent.select_class.is_none() && intent.command.is_none(),
            "{}",
            entry.name
        );
    }
    let wsg = l.zone.min + Vec2::new(95., 57. + 211. + 7. + 47. + 7. + 23.5) * l.scale;
    let intent = h.click(wsg, vec![]);
    assert!(intent.select_region.is_none() && intent.command.is_none());
    assert_eq!(h.state.class_id, ClassId::Mage);
    assert_eq!(h.state.region_id, RegionId::Elwynn);
}

#[test]
fn top_tabs_hero_buttons_and_settings_emit_the_correct_modal_intent() {
    let mut h = Harness::new(1440., 900.);
    for tab in 0..5 {
        let point = h
            .layout()
            .at(568. + tab as f32 * 94., 87., 86., 31.)
            .center();
        let intent = h.click(point, vec![]);
        assert_eq!(intent.open_armory, Some(tab));
        assert!(intent.command.is_none() && !intent.open_settings);
    }
    for (index, tab) in [(0, 0), (1, 4)] {
        let l = h.layout();
        let point = l.hero.min + Vec2::new(141. + index as f32 * 254., 451.5) * l.scale;
        let intent = h.click(point, vec![]);
        assert_eq!(intent.open_armory, Some(tab));
        assert!(intent.command.is_none());
    }
    let settings = h.layout().at(1396., 18., 87., 30.).center();
    let intent = h.click(settings, vec![]);
    assert!(intent.open_settings && intent.open_armory.is_none() && intent.command.is_none());
    let quit = h.layout().at(1493., 18., 55., 30.).center();
    assert!(h.click(quit, vec![]).quit);
}

#[test]
fn simultaneous_enter_cannot_start_behind_an_opening_modal_or_content_selection() {
    for target in ["settings", "talents", "class", "region"] {
        let mut h = Harness::new(1440., 900.);
        let l = h.layout();
        let point = match target {
            "settings" => l.at(1396., 18., 87., 30.).center(),
            "talents" => l.at(568. + 4. * 94., 87., 86., 31.).center(),
            "class" => l.class.min + Vec2::new(146.5, 89.5) * l.scale,
            _ => l.zone.min + Vec2::new(95., 298.5) * l.scale,
        };
        let intent = h.click(point, vec![enter(true)]);
        assert!(intent.command.is_none(), "Enter leaked through {target}");
        match target {
            "settings" => assert!(intent.open_settings),
            "talents" => assert_eq!(intent.open_armory, Some(4)),
            "class" => assert_eq!(intent.select_class, Some(ClassId::Warrior)),
            _ => assert_eq!(intent.select_region, Some(RegionId::Duskwood)),
        }
    }
    let mut h = Harness::new(960., 540.);
    assert_eq!(h.frame(vec![enter(true)]).0.command, Some(Command::Start));
    assert!(h.frame(vec![enter(false)]).0.command.is_none());
}

#[test]
fn region_scroll_reaches_the_last_entry_without_moving_the_start_control() {
    for size in [(960., 540.), (1440., 900.), (2560., 1440.), (809., 661.)] {
        let mut h = Harness::new(size.0, size.1);
        let l = h.layout();
        let initial = h.frame(vec![]).1;
        assert!(!visible_text(&initial, "纳克萨玛斯"));
        let point = l.zone.center();
        let mut output = initial;
        for _ in 0..8 {
            let (intent, frame) = h.frame(vec![
                egui::Event::PointerMoved(point),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0., -500. * l.scale),
                    phase: egui::TouchPhase::Move,
                    modifiers: Default::default(),
                },
            ]);
            assert!(intent.select_region.is_none() && intent.command.is_none());
            output = frame;
        }
        assert!(
            visible_text(&output, "纳克萨玛斯"),
            "wheel did not reveal final region at {size:?}"
        );
        assert!(visible_text(&output, "进入艾尔文森林"));
        assert_eq!(h.layout().start, l.start);
        assert_eq!(
            h.click(l.start.center(), vec![]).command,
            Some(Command::Start)
        );
    }
}
