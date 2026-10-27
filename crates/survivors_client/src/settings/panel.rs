use super::model::{format_text, key_label, Action, ClientSettings};
use myth::egui::egui::{self, Color32, RichText, Stroke, Vec2};
use survivors_i18n::{self as i18n, Locale};
use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{KeyCode, PhysicalKey},
};

const GOLD: Color32 = Color32::from_rgb(241, 202, 100);
const MUTED: Color32 = Color32::from_rgb(171, 158, 112);
const PAPER: Color32 = Color32::from_rgb(232, 226, 205);

#[cfg(test)]
#[path = "hover_tests.rs"]
mod hover_tests;

#[derive(Clone, Default)]
pub struct SettingsIntent {
    pub apply: Option<ClientSettings>,
    pub close: bool,
}

#[derive(Default)]
pub struct SettingsUi {
    open: bool,
    draft: ClientSettings,
    tab: usize,
    capture: Option<Action>,
    message: Option<String>,
    message_error: bool,
    pending: SettingsIntent,
}
impl SettingsUi {
    pub fn open(&mut self, settings: &ClientSettings) {
        self.open = true;
        self.draft = settings.clone();
        self.capture = None;
        self.message = None;
        self.message_error = false;
        self.pending = SettingsIntent::default();
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }
    pub fn dismiss(&mut self) {
        self.open = false;
        self.capture = None;
        self.pending = SettingsIntent::default();
    }
    pub fn apply_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.dismiss(),
            Err(e) => {
                self.message = Some(e);
                self.message_error = true;
                self.pending = SettingsIntent::default();
            }
        }
    }
    /// Consume all modal keys before camera/character/gameplay routing. Physical
    /// capture is independent of text input, and Escape always remains available.
    pub fn event(&mut self, event: &WindowEvent) -> bool {
        if !self.open {
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            if event.state == ElementState::Pressed && !event.repeat {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key_pressed(code);
                }
            }
            return true;
        }
        false
    }
    fn key_pressed(&mut self, code: KeyCode) {
        if code == KeyCode::Escape {
            if self.capture.take().is_some() {
                self.message = None;
            } else {
                self.pending.close = true;
            }
            return;
        }
        if let Some(action) = self.capture {
            match self.draft.bindings.rebind(action, code) {
                Ok(displaced) => {
                    self.capture = None;
                    self.message_error = false;
                    self.message = displaced.map(|previous| {
                        format_text(
                            "settings.binding.reassigned",
                            &[
                                ("key", key_label(Some(code))),
                                ("action", action.label().into()),
                                ("previous", previous.label().into()),
                            ],
                        )
                    });
                }
                Err(e) => {
                    self.message = Some(e);
                    self.message_error = true;
                }
            }
        }
    }
    /// Repeated egui layout passes must retain the same intent. The host calls
    /// apply_result/dismiss exactly once after the completed layout pass.
    pub fn draw(&mut self, ctx: &egui::Context) -> SettingsIntent {
        if !self.open {
            return SettingsIntent::default();
        }
        let screen = ctx.content_rect();
        let width = (screen.width() - 48.).clamp(300., 900.);
        let height = (screen.height() - 48.).clamp(350., 660.);
        let origin = screen.center() - Vec2::new(width, height) * 0.5;
        let layer = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("settings-dim"),
        ));
        layer.rect_filled(screen, 0., Color32::from_black_alpha(155));
        let area_id = egui::Id::new("client-options");
        if egui::AreaState::load(ctx, area_id).is_none_or(|state| state.size.is_none()) {
            ctx.request_discard("measure options modal before presenting");
        }
        egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(origin)
            .fade_in(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 12, 7, 249))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(123, 94, 37)))
                    .corner_radius(10)
                    .inner_margin(24)
                    .show(ui, |ui| {
                        ui.set_width(width - 48.);
                        ui.visuals_mut().override_text_color = Some(PAPER);
                        ui.spacing_mut().item_spacing = Vec2::new(12., 8.);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(i18n::text("settings.title"))
                                    .size(31.)
                                    .color(GOLD),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if button(ui, i18n::text("settings.close"), 70.).clicked() {
                                        self.pending.close = true;
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new(i18n::text("settings.intro"))
                                .color(MUTED)
                                .size(14.),
                        );
                        ui.add_space(5.);
                        ui.horizontal_wrapped(|ui| {
                            for (index, label) in [
                                i18n::text("settings.tab.controls"),
                                i18n::text("settings.tab.bindings"),
                                i18n::text("settings.tab.audio"),
                                i18n::text("settings.tab.video"),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let selected = self.tab == index;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(label).size(18.).color(if selected {
                                                GOLD
                                            } else {
                                                MUTED
                                            }),
                                        )
                                        .fill(if selected {
                                            Color32::from_rgb(59, 24, 14)
                                        } else {
                                            Color32::from_rgb(24, 19, 11)
                                        })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if selected {
                                                GOLD
                                            } else {
                                                Color32::from_rgb(85, 66, 30)
                                            },
                                        ))
                                        .min_size(Vec2::new(116., 38.)),
                                    )
                                    .clicked()
                                {
                                    self.tab = index;
                                    self.capture = None;
                                    self.message = None;
                                }
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .id_salt("client-options-scroll")
                            .auto_shrink([false, false])
                            .max_height((height - 294.).max(100.))
                            .min_scrolled_height((height - 294.).max(100.))
                            .show(ui, |ui| match self.tab {
                                0 => {
                                    row(ui, i18n::text("settings.language"), |ui| {
                                        egui::ComboBox::from_id_salt("client-options-language")
                                            .selected_text(self.draft.locale.label())
                                            .width(155.)
                                            .show_ui(ui, |ui| {
                                                for locale in [Locale::ZhCn, Locale::EnUs] {
                                                    ui.selectable_value(
                                                        &mut self.draft.locale,
                                                        locale,
                                                        locale.label(),
                                                    );
                                                }
                                            });
                                    });
                                    ui.label(
                                        RichText::new(i18n::text("settings.camera"))
                                            .color(GOLD)
                                            .size(20.),
                                    );
                                    row(ui, i18n::text("settings.sensitivity"), |ui| {
                                        ui.add(
                                            egui::Slider::new(
                                                &mut self.draft.camera.mouse_sensitivity,
                                                0.2..=3.,
                                            )
                                            .fixed_decimals(1)
                                            .suffix(i18n::text("settings.unit.multiplier")),
                                        );
                                    });
                                    ui.checkbox(
                                        &mut self.draft.camera.invert_y,
                                        i18n::text("settings.invert_y"),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.camera.auto_follow,
                                        i18n::text("settings.auto_follow"),
                                    );
                                    ui.add_space(10.);
                                    ui.label(
                                        RichText::new(i18n::text("settings.camera_hint"))
                                            .color(MUTED)
                                            .size(14.),
                                    );
                                }
                                1 => {
                                    ui.label(
                                        RichText::new(i18n::text("settings.binding_hint"))
                                            .color(MUTED)
                                            .size(14.),
                                    );
                                    ui.add_space(6.);
                                    egui::Grid::new("client-options-bindings")
                                        .num_columns(2)
                                        .spacing(Vec2::new(28., 8.))
                                        .show(ui, |ui| {
                                            for action in Action::ALL {
                                                ui.label(RichText::new(action.label()).size(17.));
                                                let label = if self.capture == Some(action) {
                                                    i18n::text("settings.press_key").into()
                                                } else {
                                                    key_label(self.draft.bindings.key(action))
                                                };
                                                if button(ui, &label, 150.).clicked() {
                                                    self.capture = Some(action);
                                                    self.message = None;
                                                }
                                                ui.end_row();
                                            }
                                        });
                                    ui.add_space(8.);
                                    ui.label(
                                        RichText::new(i18n::text("settings.reserved_keys_hint"))
                                            .color(MUTED)
                                            .size(13.),
                                    );
                                }
                                2 => {
                                    ui.label(
                                        RichText::new(i18n::text("settings.volume"))
                                            .color(GOLD)
                                            .size(20.),
                                    );
                                    volume(
                                        ui,
                                        i18n::text("settings.volume.master"),
                                        &mut self.draft.audio.master,
                                    );
                                    volume(
                                        ui,
                                        i18n::text("settings.volume.music"),
                                        &mut self.draft.audio.music,
                                    );
                                    volume(
                                        ui,
                                        i18n::text("settings.volume.sfx"),
                                        &mut self.draft.audio.sfx,
                                    );
                                    volume(
                                        ui,
                                        i18n::text("settings.volume.ambience"),
                                        &mut self.draft.audio.ambience,
                                    );
                                    volume(
                                        ui,
                                        i18n::text("settings.volume.ui"),
                                        &mut self.draft.audio.ui,
                                    );
                                }
                                _ => {
                                    ui.label(
                                        RichText::new(i18n::text("settings.display"))
                                            .color(GOLD)
                                            .size(20.),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.video.fullscreen,
                                        i18n::text("settings.fullscreen"),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.video.vsync,
                                        i18n::text("settings.vsync"),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.show_helmet,
                                        i18n::text("settings.show_helmet"),
                                    );
                                    ui.add_space(8.);
                                    ui.label(
                                        RichText::new(i18n::text("settings.effects"))
                                            .color(GOLD)
                                            .size(20.),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.video.fxaa,
                                        i18n::text("settings.fxaa"),
                                    );
                                    ui.checkbox(
                                        &mut self.draft.video.bloom,
                                        i18n::text("settings.bloom"),
                                    );
                                }
                            });
                        ui.separator();
                        if let Some(message) = &self.message {
                            ui.label(
                                RichText::new(message)
                                    .color(if self.message_error {
                                        Color32::from_rgb(255, 115, 84)
                                    } else {
                                        GOLD
                                    })
                                    .size(14.),
                            );
                        } else {
                            ui.label(
                                RichText::new(if self.capture.is_some() {
                                    i18n::text("settings.waiting_key")
                                } else {
                                    i18n::text("settings.apply_hint")
                                })
                                .color(MUTED)
                                .size(14.),
                            );
                        }
                        ui.horizontal(|ui| {
                            if button(ui, i18n::text("settings.defaults"), 116.).clicked() {
                                self.draft = ClientSettings::default();
                                self.capture = None;
                                self.message = None;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if button(ui, i18n::text("settings.cancel"), 100.).clicked() {
                                        self.pending.close = true;
                                    }
                                    if ui
                                        .add_enabled(
                                            self.capture.is_none(),
                                            egui::Button::new(
                                                RichText::new(i18n::text("settings.apply"))
                                                    .color(GOLD)
                                                    .size(18.),
                                            )
                                            .fill(Color32::from_rgb(56, 17, 12))
                                            .stroke(Stroke::new(1.0_f32, GOLD))
                                            .min_size(Vec2::new(100., 36.)),
                                        )
                                        .clicked()
                                    {
                                        self.pending.apply = Some(self.draft.clone());
                                    }
                                },
                            );
                        });
                    });
            });
        self.pending.clone()
    }
}
fn button(ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(GOLD).size(17.))
            .fill(Color32::from_rgb(41, 18, 12))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(137, 103, 40)))
            .min_size(Vec2::new(width, 34.)),
    )
}
fn row(ui: &mut egui::Ui, label: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [155., 30.],
            egui::Label::new(RichText::new(label).size(17.)),
        );
        body(ui);
    });
}
fn volume(ui: &mut egui::Ui, label: &str, value: &mut f32) {
    let mut percent = *value * 100.;
    row(ui, label, |ui| {
        if ui
            .add(
                egui::Slider::new(&mut percent, 0.0..=100.)
                    .fixed_decimals(0)
                    .suffix(i18n::text("settings.unit.percent")),
            )
            .changed()
        {
            *value = percent / 100.;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_tabs_fit_small_and_standard_client_windows() {
        for size in [Vec2::new(960., 640.), Vec2::new(1440., 900.)] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut ui = SettingsUi::default();
            ui.open(&ClientSettings::default());
            for tab in 0..4 {
                ui.tab = tab;
                // Warm the Area sizing pass before checking its painted bounds.
                for _ in 0..2 {
                    let _ = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |root| {
                            ui.draw(root.ctx());
                        },
                    );
                }
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |root| {
                        ui.draw(root.ctx());
                    },
                );
                let panel = ctx
                    .memory(|memory| memory.area_rect(egui::Id::new("client-options")))
                    .expect("settings Area measured");
                assert!(
                    screen.contains_rect(panel),
                    "tab {tab}, {size:?}, panel {panel:?}"
                );
            }
        }
    }
    #[test]
    fn capture_escape_and_modal_escape_are_distinct_and_cancel_preserves_applied_settings() {
        let live = ClientSettings::default();
        let mut ui = SettingsUi::default();
        ui.open(&live);
        ui.capture = Some(Action::Jump);
        ui.key_pressed(KeyCode::KeyR);
        assert_eq!(ui.capture, Some(Action::Jump));
        assert!(ui.message.is_some());
        ui.key_pressed(KeyCode::Escape);
        assert!(ui.capture.is_none());
        assert!(!ui.pending.close);
        ui.capture = Some(Action::Jump);
        ui.key_pressed(KeyCode::KeyJ);
        assert_eq!(ui.draft.bindings.key(Action::Jump), Some(KeyCode::KeyJ));
        assert_eq!(live.bindings.key(Action::Jump), Some(KeyCode::Space));
        ui.key_pressed(KeyCode::Escape);
        assert!(ui.pending.close);
        ui.dismiss();
        ui.open(&live);
        assert_eq!(ui.draft, live);
    }
    #[test]
    fn binding_takeover_is_explained_and_cancel_does_not_unbind_live_action() {
        let live = ClientSettings::default();
        let mut ui = SettingsUi::default();
        ui.open(&live);
        ui.capture = Some(Action::Jump);
        ui.key_pressed(KeyCode::KeyW);
        assert_eq!(ui.capture, None);
        assert_eq!(ui.draft.bindings.key(Action::MoveForward), None);
        assert_eq!(ui.draft.bindings.key(Action::Jump), Some(KeyCode::KeyW));
        let message = ui.message.as_deref().unwrap();
        assert!(message.contains("跳跃") && message.contains("前进") && message.contains("已清除"));
        assert_eq!(
            key_label(ui.draft.bindings.key(Action::MoveForward)),
            "未绑定"
        );
        assert_eq!(live.bindings.key(Action::MoveForward), Some(KeyCode::KeyW));
        ui.dismiss();
        ui.open(&live);
        assert_eq!(ui.draft, live);
    }
    #[test]
    fn pending_apply_survives_repeated_layout_and_errors_remain_reviewable() {
        let mut ui = SettingsUi::default();
        ui.open(&ClientSettings::default());
        ui.draft.audio.master = 0.2;
        ui.pending.apply = Some(ui.draft.clone());
        let context = egui::Context::default();
        for _ in 0..2 {
            let _ = context.run_ui(egui::RawInput::default(), |root| {
                assert_eq!(
                    ui.draw(root.ctx()).apply.as_ref().unwrap().audio.master,
                    0.2
                );
            });
        }
        ui.apply_result(Err("disk full".into()));
        assert!(ui.is_open());
        assert!(ui.pending.apply.is_none());
        assert!(ui.message.is_some());
        ui.apply_result(Ok(()));
        assert!(!ui.is_open());
    }
    #[test]
    fn language_draft_does_not_change_the_live_locale_during_layout_or_cancel() {
        let live_locale = i18n::current_locale();
        let live = ClientSettings::default();
        let mut options = SettingsUi::default();
        options.open(&live);
        options.draft.locale = match live_locale {
            Locale::ZhCn => Locale::EnUs,
            Locale::EnUs => Locale::ZhCn,
        };
        let requested = options.draft.locale;
        options.pending.apply = Some(options.draft.clone());
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let _ = ctx.run_ui(egui::RawInput::default(), |root| {
                assert_eq!(options.draw(root.ctx()).apply.unwrap().locale, requested);
            });
            assert_eq!(i18n::current_locale(), live_locale);
        }
        options.dismiss();
        options.open(&live);
        assert_eq!(options.draft.locale, live.locale);
        assert_eq!(i18n::current_locale(), live_locale);
    }
}
