//! Shared UI setup and commands for the current Survivors overlay.
use myth::egui::egui::{self, Color32, FontId, Vec2};
use survivors_core::Command;

const INK: Color32 = Color32::from_rgb(17, 28, 40);
const PAPER: Color32 = Color32::from_rgb(233, 239, 244);

#[derive(Default)]
pub struct Intent {
    pub command: Option<Command>,
    /// Presentation acknowledgement on the accepted press edge. The choice's
    /// authoritative command is submitted after its selection animation.
    pub choice_acknowledgement: Option<Command>,
    pub quit: bool,
    /// Logical screen rectangles actually occupied by the current HUD. The
    /// native camera routes world drags around these, never around egui's
    /// full-window root Ui.
    pub pointer_regions: Vec<egui::Rect>,
}

pub fn configure(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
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
