//! Shared UI setup, text adapters and command intents.
pub(crate) mod armory_ui;
pub(crate) mod content_text;
pub(crate) mod equipment_ui;
pub(crate) mod messages;
pub(crate) mod survivors_ui;

use myth::egui::egui::{self, Color32, FontId, Vec2};
use survivors_core::Command;

const INK: Color32 = Color32::from_rgb(17, 28, 40);
const PAPER: Color32 = Color32::from_rgb(233, 239, 244);

/// Fullscreen pages already know their rectangle. Complete egui's initial
/// invisible sizing pass before presenting, and leave transitions to the page
/// itself rather than fading the entire canvas over the staging 3D scene.
pub(crate) fn fullscreen_area(ctx: &egui::Context, id: egui::Id, screen: egui::Rect) -> egui::Area {
    if egui::AreaState::load(ctx, id).is_none_or(|state| state.size.is_none()) {
        ctx.request_discard("measure fullscreen page before presenting");
    }
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .default_size(screen.size())
        .fade_in(false)
}

/// Shared native/headless composition for the options modal. The hidden page
/// contributes only its artwork, so no underlying button or keyboard shortcut
/// can emit gameplay/navigation intents while the modal owns the screen.
pub(crate) fn draw_overlay(
    root: &mut egui::Ui,
    state: &survivors_core::Snapshot,
    game_ui: &mut survivors_ui::SurvivorsUi,
    settings: &mut crate::settings::SettingsUi,
) -> (Intent, crate::settings::SettingsIntent) {
    if settings.is_open() {
        game_ui.draw_settings_background(root.ctx(), state);
        (
            Intent {
                pointer_regions: vec![root.ctx().content_rect()],
                ..Default::default()
            },
            settings.draw(root.ctx()),
        )
    } else {
        (game_ui.draw(root, state), Default::default())
    }
}

#[derive(Default)]
pub struct Intent {
    pub command: Option<Command>,
    pub select_class: Option<survivors_core::ClassId>,
    pub select_region: Option<survivors_core::RegionId>,
    /// Complete cosmetic intent, validated and saved after the layout pass.
    pub select_appearance: Option<crate::profile::AppearanceProfile>,
    /// Presentation acknowledgement on the accepted press edge. The choice's
    /// authoritative command is submitted after its selection animation.
    pub choice_acknowledgement: Option<Command>,
    pub quit: bool,
    pub open_settings: bool,
    pub open_armory: Option<usize>,
    /// Logical screen rectangles actually occupied by the current HUD. The
    /// native camera routes world drags around these, never around egui's
    /// full-window root Ui.
    pub pointer_regions: Vec<egui::Rect>,
}

impl Intent {
    /// Opening a blocking client modal wins over the menu's global Enter/R
    /// shortcuts in the same frame; otherwise a paused run could resume behind it.
    pub fn resolve_modal_priority(&mut self) {
        if self.open_settings || self.open_armory.is_some() {
            if self.open_settings {
                self.open_armory = None;
            }
            self.select_class = None;
            self.select_region = None;
            self.select_appearance = None;
            self.command = None;
            self.choice_acknowledgement = None;
            self.quit = false;
        } else if self.select_class.is_some()
            || self.select_region.is_some()
            || self.select_appearance.is_some()
        {
            self.command = None;
            self.choice_acknowledgement = None;
        }
    }
}

pub fn configure(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    #[cfg(target_arch = "wasm32")]
    if let Some(bytes) = crate::web::UI_FONT.get() {
        fonts.font_data.insert(
            "asset-cjk".into(),
            egui::FontData::from_owned(bytes.clone()).into(),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "asset-cjk".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    for path in [r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\simhei.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("local-cjk".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "local-cjk".into());
            break;
        }
    }
    context.set_fonts(fonts);
    let mut style = (*context.global_style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.override_text_color = Some(PAPER);
    style.visuals.panel_fill = INK;
    style.visuals.window_fill = Color32::from_rgba_unmultiplied(17, 28, 40, 248);
    style.visuals.selection.bg_fill = Color32::from_rgb(38, 100, 123);
    // egui 0.34 computes Button inner_margin from the state stroke BEFORE a
    // caller's .stroke(...) override. Different default widths therefore move
    // fixed-stroke labels on hover and reflow neighbouring rows. Keep geometry
    // invariant; the source-inspired widgets may still vary color/glow.
    for visuals in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        visuals.bg_stroke.width = 1.;
        visuals.expansion = 0.;
    }
    style.spacing.button_padding = Vec2::new(18.0, 10.0);
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(17.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::proportional(18.0));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::proportional(13.0));
    context.set_global_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_options_suppresses_same_frame_start_resume_and_quit() {
        for command in [Command::Start, Command::TogglePause, Command::Restart] {
            let mut intent = Intent {
                command: Some(command),
                open_settings: true,
                quit: true,
                ..Default::default()
            };
            intent.resolve_modal_priority();
            assert!(intent.open_settings && intent.command.is_none() && !intent.quit);
        }
        let mut normal = Intent {
            command: Some(Command::TogglePause),
            ..Default::default()
        };
        normal.resolve_modal_priority();
        assert_eq!(normal.command, Some(Command::TogglePause));
    }
}
