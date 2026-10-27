//! Presentation clocks recovered from the pinned original client's cards.rs
//! machine code. See artifacts/presentation-polish/ORIGINAL-CARD-MOTION.md.
//! The snapshot stays authoritative; a short, revision-bound visual response
//! finishes before an intent is handed to the caller's single commit point.
#[cfg(test)]
use myth::egui::egui::Pos2;
use myth::egui::egui::{self, Color32, Rect, Vec2};
use myth_ui_native::{Approach, Easing};
use std::sync::Arc;
use survivors_core::Command;

const FIRST_DELAY: f64 = 0.08;
const STAGGER: f64 = 0.11;
const REVEAL: f64 = 0.55;
const CHOOSE: f64 = 0.32;
const INPUT_DELAY: f64 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Choose(usize),
    Reroll,
    Skip,
}

#[derive(Default)]
pub(crate) struct ChoiceMotion {
    key: Option<(u64, u64)>,
    entered: f64,
    pending: Option<(Action, Command, f64)>,
    hover: Vec<Approach>,
    native_cards: super::native_cards::NativeCards,
    motion_frame: Option<u64>,
    prepared: Vec<CardMotion>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CardMotion {
    /// Fixed typography/layout coordinates. Motion never changes font sizes.
    pub layout_rect: Rect,
    pub rect: Rect,
    pub scale: f32,
    pub width: f32,
    pub glow: f32,
    pub ui_scale: f32,
}

impl ChoiceMotion {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn sync(&mut self, run: u64, revision: u64, now: f64) {
        if self.key != Some((run, revision)) {
            self.key = Some((run, revision));
            self.entered = now;
            self.pending = None;
            self.hover.clear();
            self.native_cards.reset();
            self.motion_frame = None;
            self.prepared.clear();
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn input_ready(&self, now: f64) -> bool {
        now - self.entered >= INPUT_DELAY && !self.busy()
    }

    pub fn request(&mut self, action: Action, command: Command, now: f64) {
        // First input wins. Repeated layout, a held key, and click+hotkey cannot
        // restart the flash or replace a choice already acknowledged visually.
        if self.pending.is_none() {
            self.pending = Some((action, command, now));
        }
    }

    /// The source acknowledges a new choice at press time, before the .32 s
    /// rebuild delay. Repeated egui layout must expose the same acknowledgement
    /// to the host's single commit point, but later frames must not replay it.
    pub fn acknowledgement(&self, now: f64) -> Option<Command> {
        self.pending.as_ref().and_then(|(action, command, at)| {
            (matches!(action, Action::Choose(_)) && *at == now).then(|| command.clone())
        })
    }

    pub fn intent(&self, now: f64) -> Option<Command> {
        self.pending.as_ref().and_then(|(action, command, at)| {
            let duration = if matches!(action, Action::Choose(_) | Action::Skip) {
                CHOOSE
            } else {
                // Original reroll dispatches immediately; only the new offer
                // plays the common reveal. No invented pre-exit collapse.
                0.
            };
            (now - at >= duration).then(|| command.clone())
        })
    }

    pub fn hover(&mut self, index: usize, focused: bool, now: f64) -> f32 {
        if self.hover.len() <= index {
            self.hover
                .resize(index + 1, Approach::new(0., self.entered));
        }
        let can_hover = now - self.entered >= FIRST_DELAY + index as f64 * STAGGER + REVEAL
            && !matches!(self.pending, Some((Action::Choose(_), _, _)));
        let target = if focused && can_hover { 1. } else { 0. };
        self.hover[index].step(target, 14., now)
    }

    pub fn interact(
        &mut self,
        ui: &egui::Ui,
        rects: &[Rect],
        scale: f32,
        now: f64,
        keyboard_focus: Option<usize>,
    ) -> super::native_cards::CardInput {
        let frame = ui.ctx().cumulative_frame_nr();
        if self.motion_frame != Some(frame) {
            let previous: Vec<_> = rects
                .iter()
                .enumerate()
                .map(|(index, rect)| {
                    self.card(
                        index,
                        *rect,
                        scale,
                        self.hover.get(index).map_or(0., |h| h.value()),
                        now,
                    )
                })
                .collect();
            let hovered = self.native_cards.probe(ui, &previous);
            // Keyboard navigation is a host accessibility addition. A parked
            // pointer must not keep a second card lit while arrows own focus.
            let focused = if pointer_took_focus(ui.ctx()) {
                hovered
            } else {
                keyboard_focus.or(hovered)
            };
            for index in 0..rects.len() {
                self.hover(index, focused == Some(index), now);
            }
            self.prepared = rects
                .iter()
                .enumerate()
                .map(|(index, rect)| {
                    self.card(
                        index,
                        *rect,
                        scale,
                        self.hover.get(index).map_or(0., |h| h.value()),
                        now,
                    )
                })
                .collect();
            self.motion_frame = Some(frame);
        }
        let enabled = self.input_ready(now);
        self.native_cards.interact(ui, &self.prepared, enabled)
    }

    /// Rendering and picking use this exact same per-input-frame geometry.
    pub fn prepared_card(&self, index: usize) -> CardMotion {
        self.prepared[index]
    }

    pub fn card(&self, index: usize, rect: Rect, s: f32, hover: f32, now: f64) -> CardMotion {
        let progress = ((now - self.entered - FIRST_DELAY - index as f64 * STAGGER) / REVEAL)
            .clamp(0., 1.) as f32;
        let reveal = ease_out_back(progress);
        let mut scale_x = reveal.clamp(0., 1.2) * (1. + 0.035 * hover);
        let mut result = CardMotion {
            layout_rect: rect,
            rect: rect.translate(Vec2::new(0., (80. * (1. - reveal) - 10. * hover) * s)),
            scale: (0.85 + 0.15 * reveal) * (1. + 0.035 * hover),
            width: 1.,
            glow: hover,
            ui_scale: s,
        };
        if let Some((action, _, at)) = &self.pending {
            match *action {
                Action::Choose(chosen) => {
                    let t = ((now - at) / CHOOSE).clamp(0., 1.) as f32;
                    if index == chosen {
                        result.scale *= 1. + 0.10 * t;
                        scale_x *= 1. + 0.10 * t;
                        result.rect = result.rect.translate(Vec2::new(0., -30. * s * t));
                        result.glow = 1.;
                    } else {
                        result.scale *= 1. - 0.12 * t;
                        scale_x *= 1. - 0.12 * t;
                        result.rect = result.rect.translate(Vec2::new(0., 40. * s * t));
                    }
                }
                Action::Reroll | Action::Skip => {}
            }
        }
        result.width = scale_x / result.scale;
        result.rect = Rect::from_center_size(result.rect.center(), rect.size() * result.scale);
        result
    }

    pub fn animate(&self, ctx: &egui::Context, count: usize, now: f64) {
        if self.pending.is_some()
            || now - self.entered < FIRST_DELAY + REVEAL + STAGGER * count as f64
        {
            ctx.request_repaint();
        }
    }

    pub fn evidence(&self, now: f64) -> serde_json::Value {
        serde_json::json!({"age":(now-self.entered).max(0.),"offer":self.key,
            "action":self.pending.as_ref().map(|(a,_,_)|format!("{a:?}")),
            "action_age":self.pending.as_ref().map(|(_,_,at)|(now-at).max(0.)),
            "entry_seconds":REVEAL,"first_delay_seconds":FIRST_DELAY,"stagger_seconds":STAGGER,
            "choose_seconds":CHOOSE,"input_delay_seconds":INPUT_DELAY,"reroll_seconds":0.,"source":"original-exe:0258b8a43d9ba317",
            "pointer_activation":"press","acknowledgement":"press-frame","rays_radians_per_second":0.1,
            "layout_input_motion":"myth_ui_native","paint_backend":"egui-transition-adapter"})
    }
}

fn ease_out_back(t: f32) -> f32 {
    Easing::EaseOutBack { overshoot: 1.4 }.sample(t)
}

/// Recovered cards.rs Rays UiTransform rotation. Geometry remains the current
/// approximation: this restores its clock without inventing a new easing.
pub(crate) fn rays_angle(now: f64) -> f32 {
    if now.is_finite() {
        (now * 0.1).rem_euclid(std::f64::consts::TAU) as f32
    } else {
        0.
    }
}

pub(crate) fn pointer_took_focus(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerMoved(_)
                    | egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    }
            )
        })
    })
}

/// Lay out at the viewport's fixed UI scale, then transform the whole card.
/// Text stays a TextShape until egui finishes the frame: normalizing glyph UVs
/// here would use an atlas size that later UI text can still grow.
pub(crate) fn paint_card(
    painter: &egui::Painter,
    id: egui::Id,
    motion: CardMotion,
    color: Color32,
    draw: impl FnOnce(&egui::Painter, Rect),
) {
    if motion.width <= 0.001 {
        return;
    }
    let layer = egui::LayerId::new(egui::Order::Foreground, id.with("card-layout"));
    let p = painter.clone().with_layer_id(layer);
    let r = motion.layout_rect;
    let shadow_scale = motion.ui_scale;
    p.add(
        egui::epaint::RectShape::filled(
            r.translate(Vec2::new(0., (18. + 6. * motion.glow) * shadow_scale)),
            16. * shadow_scale,
            Color32::from_black_alpha(191),
        )
        .with_blur_width(40. * shadow_scale),
    );
    if motion.glow > 0.001 {
        // Epaint's blurred rectangle creates a continuous penumbra. Repeating
        // thin outline strokes produced visible contour bands in GPU captures.
        p.add(
            egui::epaint::RectShape::filled(
                r.expand(4. * shadow_scale),
                16. * shadow_scale,
                color.gamma_multiply(0.55 * motion.glow),
            )
            .with_blur_width(34. * shadow_scale),
        );
    }
    draw(&p, r);
    let shapes: Vec<_> = painter.ctx().graphics_mut(|graphics| {
        let list = std::mem::take(graphics.entry(layer));
        list.all_entries().cloned().collect()
    });
    #[cfg(test)]
    painter.ctx().data_mut(|data| {
        data.insert_temp(
            id.with("layout-audit"),
            CardPaintAudit::new(&shapes, motion),
        );
    });
    let mut options = painter.ctx().tessellation_options(|options| *options);
    // Non-text shapes use solid white UVs or their own icon texture. Keeping
    // circles geometric makes this pass independent of the growing font atlas.
    options.prerasterized_discs = false;
    options.coarse_tessellation_culling = false;
    let mut tessellator =
        egui::epaint::Tessellator::new(painter.pixels_per_point(), options, [1, 1], Vec::new());
    for shape in shapes {
        let clip = card_clip_rect(shape.clip_rect, painter.clip_rect(), motion);
        paint_transformed_shape(
            &painter.with_clip_rect(clip),
            shape.shape,
            motion,
            &mut tessellator,
        );
    }
}

/// Move card-local paragraph clips with their contents, while retaining the
/// original viewport scissor. A side inherited from the viewport stays fixed.
fn card_clip_rect(local: Rect, viewport: Rect, motion: CardMotion) -> Rect {
    let scale = Vec2::new(motion.scale * motion.width, motion.scale);
    let transform =
        |point: egui::Pos2| motion.rect.center() + (point - motion.layout_rect.center()) * scale;
    let mut result = Rect::from_min_max(transform(local.min), transform(local.max));
    if local.left() <= viewport.left() {
        result.min.x = viewport.min.x;
    }
    if local.top() <= viewport.top() {
        result.min.y = viewport.min.y;
    }
    if local.right() >= viewport.right() {
        result.max.x = viewport.max.x;
    }
    if local.bottom() >= viewport.bottom() {
        result.max.y = viewport.max.y;
    }
    result.intersect(viewport)
}

fn paint_transformed_shape(
    painter: &egui::Painter,
    shape: egui::Shape,
    motion: CardMotion,
    tessellator: &mut egui::epaint::Tessellator,
) {
    let scale = Vec2::new(motion.scale * motion.width, motion.scale);
    let transform =
        |point: egui::Pos2| motion.rect.center() + (point - motion.layout_rect.center()) * scale;
    match shape {
        egui::Shape::Text(mut text) => {
            let offset = transform(text.pos) - text.pos;
            // Keep the text's rasterization anchor fixed. Epaint snaps this
            // anchor to pixels; putting motion in the row geometry prevents
            // individual paragraphs snapping at different animation frames.
            let galley = Arc::make_mut(&mut text.galley);
            let scale_rect = |r: Rect| {
                Rect::from_min_max(
                    (r.min.to_vec2() * scale).to_pos2(),
                    (r.max.to_vec2() * scale).to_pos2(),
                )
            };
            galley.rect = scale_rect(galley.rect).translate(offset);
            galley.mesh_bounds = scale_rect(galley.mesh_bounds).translate(offset);
            for row in &mut galley.rows {
                row.pos = (row.pos.to_vec2() * scale + offset).to_pos2();
                let row = Arc::make_mut(&mut row.row);
                row.size = row.size * scale;
                row.visuals.mesh_bounds = scale_rect(row.visuals.mesh_bounds);
                for vertex in &mut row.visuals.mesh.vertices {
                    vertex.pos = (vertex.pos.to_vec2() * scale).to_pos2();
                }
            }
            painter.add(text);
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                paint_transformed_shape(painter, shape, motion, tessellator);
            }
        }
        shape => {
            let mut mesh = egui::Mesh::default();
            tessellator.tessellate_shape(shape, &mut mesh);
            for vertex in &mut mesh.vertices {
                vertex.pos = transform(vertex.pos);
            }
            painter.add(mesh);
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct CardPaintAudit {
    pub texts: Vec<egui::epaint::TextShape>,
    pub motion: CardMotion,
}

#[cfg(test)]
impl CardPaintAudit {
    fn new(shapes: &[egui::epaint::ClippedShape], motion: CardMotion) -> Self {
        Self {
            texts: shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            motion,
        }
    }

    pub fn read(ctx: &egui::Context, id: egui::Id) -> Self {
        ctx.data(|data| data.get_temp(id.with("layout-audit")))
            .expect("card was painted")
    }
}

/// Exercise the real UI entrypoint with pointer motion, not an isolated font
/// helper. Comparing TextShape includes font jobs, line breaks, glyph geometry,
/// and atlas pixel UVs before the whole-card visual transform.
#[cfg(test)]
pub(crate) fn assert_hover_sequence_is_stable(
    ctx: &egui::Context,
    screen: Rect,
    ids: &[egui::Id],
    hover_point: Pos2,
    mut draw: impl FnMut(&mut egui::Ui) -> Option<Command>,
) {
    let raw = |time, point| egui::RawInput {
        screen_rect: Some(screen),
        time: Some(time),
        events: vec![egui::Event::PointerMoved(point)],
        ..Default::default()
    };
    for time in [0., 0.1, 1.] {
        let _ = ctx.run_ui(raw(time, screen.left_top()), |root| {
            assert!(draw(root).is_none());
        });
    }
    let baseline: Vec<_> = ids
        .iter()
        .map(|id| CardPaintAudit::read(ctx, *id))
        .collect();
    assert!(baseline.iter().all(|card| !card.texts.is_empty()));
    let mut maximum_scale = 1_f32;
    let mut last_scale = 1_f32;
    for frame in 0..180 {
        let hovered = (frame / 30) % 2 == 0;
        let point = if hovered {
            hover_point
        } else {
            screen.left_top()
        };
        let output = ctx.run_ui(raw(1. + (frame + 1) as f64 / 60., point), |root| {
            assert!(draw(root).is_none());
        });
        for (id, expected) in ids.iter().zip(&baseline) {
            let actual = CardPaintAudit::read(ctx, *id);
            assert_eq!(
                actual.texts, expected.texts,
                "card {id:?}, frame {frame}: typography changed during hover"
            );
        }
        let actual = CardPaintAudit::read(ctx, ids[0]);
        maximum_scale = maximum_scale.max(actual.motion.scale);
        last_scale = actual.motion.scale;
        assert!(
            output
                .textures_delta
                .set
                .iter()
                .all(|(id, _)| *id != egui::TextureId::Managed(0)),
            "hover frame {frame} uploaded new font glyphs"
        );
        // All card text must still reach final frame tessellation as text.
        assert!(
            output
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::Text(_)))
                .count()
                >= baseline.iter().map(|card| card.texts.len()).sum::<usize>()
        );
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                if !baseline
                    .iter()
                    .flat_map(|card| &card.texts)
                    .any(|base| base.galley.job.text == text.galley.job.text)
                {
                    continue;
                }
                assert!(
                    shape
                        .clip_rect
                        .expand(1.)
                        .contains_rect(text.visual_bounding_rect()),
                    "frame {frame}: local clip {:?} crops {} at {:?}",
                    shape.clip_rect,
                    text.galley.job.text,
                    text.visual_bounding_rect()
                );
            }
        }
        assert!(!ctx
            .tessellate(output.shapes, output.pixels_per_point)
            .is_empty());
    }
    assert!(
        maximum_scale > 1.034,
        "test must actually hover and scale the card"
    );
    assert!(last_scale < 1.001, "hover must settle back after leaving");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_paragraph_clips_follow_the_card_without_expanding_viewport_scissor() {
        let viewport = Rect::from_min_max(Pos2::ZERO, Pos2::new(800., 600.));
        let card = Rect::from_min_size(Pos2::new(240., 70.), Vec2::new(280., 440.));
        let body = Rect::from_min_max(
            card.min + Vec2::new(18., 251.),
            card.max - Vec2::new(18., 45.),
        );
        let mut motion = ChoiceMotion::default();
        motion.sync(1, 1, 0.);
        for selected in [false, true] {
            if selected {
                motion.request(
                    Action::Choose(0),
                    Command::ChooseUpgrade {
                        index: 0,
                        offer_revision: 1,
                    },
                    1.,
                );
            }
            let visual = motion.card(0, card, 1., 1., 1.32);
            let local = card_clip_rect(body, viewport, visual);
            let expected = Rect::from_center_size(
                visual.rect.center() + (body.center() - card.center()) * visual.scale,
                body.size() * visual.scale,
            );
            assert!((local.min - expected.min).length() < 0.001);
            assert!((local.max - expected.max).length() < 0.001);
            assert!(
                local.top() < body.top(),
                "paragraph scissor must rise with hover/selection"
            );
            assert_eq!(card_clip_rect(viewport, viewport, visual), viewport);
            let edge_clip = Rect::from_min_max(Pos2::new(0., body.top()), body.max);
            let clipped = card_clip_rect(edge_clip, viewport, visual);
            assert_eq!(clipped.left(), viewport.left());
            assert!(viewport.contains_rect(clipped));
        }
    }

    #[test]
    fn card_glyph_uvs_use_the_final_frame_atlas_after_later_text_grows_it() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        let mut before = [0, 0];
        let mut after = [0, 0];
        let output = ctx.run_ui(egui::RawInput::default(), |root| {
            let rect = Rect::from_min_size(Pos2::new(20., 20.), Vec2::new(280., 300.));
            let mut motion = ChoiceMotion::default();
            motion.sync(1, 1, 0.);
            paint_card(
                root.painter(),
                egui::Id::new("atlas-test"),
                motion.card(0, rect, 1., 0.7, 1.),
                Color32::WHITE,
                |p, r| {
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Card glyph UV",
                        egui::FontId::proportional(18.),
                        Color32::WHITE,
                    );
                },
            );
            before = ctx.fonts(|fonts| fonts.font_image_size());
            let alphabet: String = ('!'..='~').collect();
            for size in (24..80).step_by(2) {
                let _ = root.painter().layout_no_wrap(
                    alphabet.clone(),
                    egui::FontId::proportional(size as f32),
                    Color32::WHITE,
                );
            }
            after = ctx.fonts(|fonts| fonts.font_image_size());
        });
        assert!(
            after[1] > before[1],
            "test must grow the atlas after the card is drawn"
        );
        let shape = output
            .shapes
            .into_iter()
            .find(|shape| {
                matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.job.text == "Card glyph UV")
            })
            .expect("deferred card text");
        let egui::Shape::Text(text) = &shape.shape else {
            unreachable!()
        };
        let expected: Vec<_> = text
            .galley
            .rows
            .iter()
            .flat_map(|row| {
                row.visuals.mesh.vertices.iter().map(|vertex| {
                    Pos2::new(vertex.uv.x / after[0] as f32, vertex.uv.y / after[1] as f32)
                })
            })
            .collect();
        let primitives = ctx.tessellate(vec![shape], output.pixels_per_point);
        let actual: Vec<_> = primitives
            .iter()
            .flat_map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => {
                    mesh.vertices.iter().map(|vertex| vertex.uv).collect()
                }
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn transforms_match_original_executable_arithmetic_samples() {
        // Values emitted by the pinned executable's 0x14005660c..0x1400567a8
        // arithmetic block under Unicorn, not computed by this implementation.
        let samples = [
            (0.4, 0, 0., None, [-5.5451584, 1.0693145, 1.0103972]),
            (0.4, 1, 0., None, [2.5569248, 0.96803844, 0.99520576]),
            (0.63, 2, 0.38333333, None, [-9.465333, 1.0847611, 1.0241184]),
            (1., 0, 0., Some(0), [-15.000004, 1.05, 1.05]),
            (1., 0, 0., Some(1), [20.000004, 0.94, 0.94]),
            (0.19, 0, 0., None, [26.624002, 0.66719997, 0.95008004]),
        ];
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300., 460.));
        for (age, index, h, selected, expected) in samples {
            let mut motion = ChoiceMotion::default();
            motion.sync(1, 1, 0.);
            if let Some(chosen) = selected {
                motion.request(
                    Action::Choose(chosen),
                    Command::ChooseUpgrade {
                        index: chosen,
                        offer_revision: 1,
                    },
                    age - 0.16,
                );
            }
            let card = motion.card(index, rect, 1., h, age);
            let actual = [
                card.rect.center().y - rect.center().y,
                card.scale * card.width,
                card.scale,
            ];
            for (a, b) in actual.into_iter().zip(expected) {
                assert!(
                    (a - b).abs() < 0.0001,
                    "age={age}, card={index}: {actual:?} != {expected:?}"
                );
            }
        }
    }

    #[test]
    fn original_hover_smoothing_advances_once_per_timestamp_and_card() {
        let mut motion = ChoiceMotion::default();
        motion.sync(1, 1, 0.);
        assert_eq!(motion.hover(0, true, 0.2), 0., "entry gates hover");
        motion.hover(0, false, 1.);
        let h = motion.hover(0, true, 1. + 1. / 60.);
        assert!((h - 14. / 60.).abs() < 1e-6);
        assert_eq!(motion.hover(0, true, 1. + 1. / 60.), h, "repeat layout");
        motion.hover(2, false, 1. + 1. / 60.);
        assert_eq!(
            motion.hover(0, true, 1. + 1. / 60.),
            h,
            "another card must not reset state"
        );
    }

    #[test]
    fn click_feedback_keeps_first_intent_revision_and_run_bound() {
        let mut motion = ChoiceMotion::default();
        motion.sync(1, 7, 0.);
        let command = Command::ChooseUpgrade {
            index: 2,
            offer_revision: 7,
        };
        motion.request(Action::Choose(2), command.clone(), 1.);
        assert_eq!(motion.acknowledgement(1.), Some(command.clone()));
        assert_eq!(
            motion.acknowledgement(1.),
            Some(command.clone()),
            "repeated layout retains first frame acknowledgement"
        );
        assert_eq!(motion.acknowledgement(1.01), None);
        motion.request(
            Action::Reroll,
            Command::RerollUpgrade { offer_revision: 7 },
            1.01,
        );
        assert!(motion.intent(1.1).is_none());
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(300., 460.));
        let selected = motion.card(2, rect, 1., 0., 1.16);
        let other = motion.card(0, rect, 1., 0., 1.16);
        assert!((selected.scale - 1.05).abs() < 1e-5 && selected.glow == 1.);
        assert!((other.scale - 0.94).abs() < 1e-5);
        assert_eq!(motion.intent(1.33), Some(command.clone()));
        assert_eq!(motion.intent(1.33), Some(command));
        motion.sync(1, 8, 1.34);
        assert_eq!(
            motion.acknowledgement(1.),
            None,
            "revision replacement clears acknowledgement"
        );
        assert!(
            motion.intent(2.).is_none(),
            "old click cannot choose a rerolled offer"
        );
        motion.request(
            Action::Choose(0),
            Command::ChooseUpgrade {
                index: 0,
                offer_revision: 8,
            },
            2.,
        );
        motion.sync(2, 8, 2.01);
        assert!(
            motion.intent(3.).is_none(),
            "same revision in a new run cannot reuse pending input"
        );
    }

    #[test]
    fn rays_use_original_constant_angular_speed_and_finite_clock() {
        assert_eq!(rays_angle(0.), 0.);
        assert!((rays_angle(1.) - 0.1).abs() < 1e-6);
        assert!((rays_angle(2.) - rays_angle(1.) - 0.1).abs() < 1e-6);
        assert!(rays_angle(std::f64::consts::TAU * 10.).abs() < 1e-6);
        assert_eq!(rays_angle(f64::NAN), 0.);
    }
}
