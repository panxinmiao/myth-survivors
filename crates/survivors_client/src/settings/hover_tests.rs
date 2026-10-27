use super::*;

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::epaint::TextShape> {
    fn collect(shape: &egui::Shape, out: &mut Vec<egui::epaint::TextShape>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.clone()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| collect(&s.shape, &mut out));
    out
}

#[test]
fn options_modal_is_visible_in_its_first_presented_frame() {
    let ctx = egui::Context::default();
    crate::ui::configure(&ctx);
    let mut options = SettingsUi::default();
    options.open(&ClientSettings::default());
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1600., 900.),
            )),
            time: Some(0.),
            ..Default::default()
        },
        |root| {
            options.draw(root.ctx());
        },
    );
    assert!(texts(&output.shapes).iter().any(|text| {
        text.galley.job.text == i18n::text("settings.title") && text.opacity_factor == 1.
    }));
}

/// Drive the real options page through all label/button hover positions. Hover
/// may change color, but never text anchors, wraps, glyph geometry or panel size.
#[test]
fn options_text_layout_is_stable_across_pointer_motion() {
    for (size, dpi) in [(Vec2::new(960., 640.), 1.), (Vec2::new(1440., 900.), 1.5)] {
        for tab in 0..4 {
            let ctx = egui::Context::default();
            crate::ui::configure(&ctx);
            let mut options = SettingsUi::default();
            options.open(&ClientSettings::default());
            options.tab = tab;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut frame = 0;
            let mut draw = |point| {
                frame += 1;
                let mut input = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame as f64 / 60.),
                    events: vec![egui::Event::PointerMoved(point)],
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(dpi);
                ctx.run_ui(input, |ui| {
                    options.draw(ui.ctx());
                })
            };
            for _ in 0..30 {
                draw(screen.left_top());
            }
            let baseline = texts(&draw(screen.left_top()).shapes);
            assert!(baseline.len() > 10);
            let panel = ctx
                .memory(|m| m.area_rect(egui::Id::new("client-options")))
                .unwrap();
            for hover in &baseline {
                let point = hover.pos + hover.galley.size() * 0.5;
                for _ in 0..4 {
                    let output = draw(point);
                    let current = texts(&output.shapes);
                    for reference in &baseline {
                        let candidates: Vec<_> = current
                            .iter()
                            .filter(|s| s.galley.job.text == reference.galley.job.text)
                            .collect();
                        assert!(
                            candidates.iter().any(|s| {
                                s.pos == reference.pos
                                    && s.galley.rect == reference.galley.rect
                                    && s.galley.rows.iter().map(|r| (r.pos, r.row.size)).eq(
                                        reference.galley.rows.iter().map(|r| (r.pos, r.row.size)),
                                    )
                                    && s.galley
                                        .rows
                                        .iter()
                                        .flat_map(|r| {
                                            r.row
                                                .visuals
                                                .mesh
                                                .vertices
                                                .iter()
                                                .map(|v| (v.pos, v.uv))
                                        })
                                        .eq(reference.galley.rows.iter().flat_map(|r| {
                                            r.row
                                                .visuals
                                                .mesh
                                                .vertices
                                                .iter()
                                                .map(|v| (v.pos, v.uv))
                                        }))
                            }),
                            "tab={tab} dpi={dpi} hovering={:?} changed {:?}: {:?} -> {:?}",
                            hover.galley.job.text,
                            reference.galley.job.text,
                            reference.pos,
                            candidates.iter().map(|s| s.pos).collect::<Vec<_>>()
                        );
                    }
                    assert_eq!(
                        ctx.memory(|m| m.area_rect(egui::Id::new("client-options")))
                            .unwrap(),
                        panel
                    );
                    // Exercise the final tessellator as the real render adapter does.
                    let _ = ctx.tessellate(output.shapes, output.pixels_per_point);
                }
            }
        }
    }
}
