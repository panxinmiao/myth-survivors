use super::*;

fn no_text(_: &str, _: FontId, _: f32, _: f32) -> Vec2 {
    Vec2::ZERO
}
fn screen() -> Rect {
    Rect::from_min_size(Vec2::ZERO, Vec2::new(800.0, 600.0))
}
fn button(width: f32, height: f32) -> Style {
    Style {
        width: Length::Px(width),
        height: Length::Px(height),
        interactive: true,
        focusable: true,
        ..Style::default()
    }
}

#[test]
fn centered_row_keeps_stable_identity_when_content_and_viewport_change() {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            width: Length::Px(600.0),
            height: Length::Px(400.0),
            layout: Layout::Row,
            gap: 24.0,
            anchor: Vec2::new(0.5, 0.5),
            justify: Justify::Center,
            align: Align::Center,
            ..Style::default()
        },
        vec![],
    )
    .unwrap();
    for id in [8, 3, 40] {
        tree.upsert(UiId(id), Some(UiId(1)), button(150.0, 300.0), vec![])
            .unwrap();
    }
    tree.layout(screen(), &mut no_text);
    assert_eq!(tree.bounds(UiId(8)).unwrap().min, Vec2::new(151.0, 150.0));
    assert_eq!(tree.bounds(UiId(3)).unwrap().min, Vec2::new(325.0, 150.0));
    assert_eq!(tree.focus_next(false), Some(UiId(8)));
    tree.upsert(UiId(3), Some(UiId(1)), button(150.0, 300.0), vec![])
        .unwrap();
    tree.layout(
        Rect::from_min_size(Vec2::ZERO, Vec2::new(1200.0, 800.0)),
        &mut no_text,
    );
    assert_eq!(tree.bounds(UiId(8)).unwrap().min, Vec2::new(351.0, 250.0));
    assert_eq!(tree.focus_next(false), Some(UiId(3)));
}

#[test]
fn fill_width_measures_wrapping_at_final_width_and_transform_never_remeasures() {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            width: Length::Px(200.0),
            height: Length::Px(400.0),
            layout: Layout::Row,
            gap: 20.0,
            ..Style::default()
        },
        vec![],
    )
    .unwrap();
    tree.upsert(
        UiId(2),
        Some(UiId(1)),
        Style {
            width: Length::Px(80.0),
            ..Style::default()
        },
        vec![],
    )
    .unwrap();
    tree.upsert(
        UiId(3),
        Some(UiId(1)),
        Style {
            height: Length::Auto,
            ..Style::default()
        },
        vec![Paint::Text {
            value: "中文段落稳定换行".into(),
            font: FontId(0),
            size: 20.0,
            color: Color::WHITE,
            align: Align::Center,
        }],
    )
    .unwrap();
    let mut widths = vec![];
    tree.layout(screen(), &mut |text: &str,
                                _: FontId,
                                size: f32,
                                width: f32| {
        widths.push(width);
        Vec2::new(
            width,
            (text.chars().count() as f32 * size / width).ceil() * size,
        )
    });
    let original = tree.bounds(UiId(3)).unwrap();
    assert_eq!(original.size(), Vec2::new(100.0, 40.0));
    assert!(widths.contains(&100.0));
    let count = widths.len();
    tree.set_transform(
        UiId(3),
        VisualTransform {
            scale: Vec2::new(1.035, 1.035),
            translation: Vec2::new(0.0, -10.0),
            ..Default::default()
        },
    );
    let paint = tree.paint();
    assert_eq!(tree.bounds(UiId(3)).unwrap(), original);
    assert_eq!(paint[0].rect, original);
    assert_eq!(widths.len(), count);
    assert_ne!(tree.visual_bounds(UiId(3)).unwrap(), original);
}

#[test]
fn transformed_child_respects_parent_clip_and_rotated_exact_pick() {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            width: Length::Px(100.0),
            height: Length::Px(100.0),
            clip: true,
            offset: Vec2::new(200.0, 200.0),
            ..Style::default()
        },
        vec![],
    )
    .unwrap();
    tree.upsert(
        UiId(2),
        Some(UiId(1)),
        button(100.0, 100.0),
        vec![Paint::Rect {
            color: Color::WHITE,
            stroke: None,
            radius: 0.0,
        }],
    )
    .unwrap();
    tree.layout(screen(), &mut no_text);
    tree.set_transform(
        UiId(2),
        VisualTransform {
            scale: Vec2::new(2.0, 2.0),
            ..Default::default()
        },
    );
    assert_eq!(tree.hit_test(Vec2::new(250.0, 250.0)), Some(UiId(2)));
    assert_eq!(tree.hit_test(Vec2::new(180.0, 250.0)), None);
    assert_eq!(tree.paint()[0].clips.len(), 2);
    assert!(!tree.paint()[0].clips[1].contains(Vec2::new(180.0, 250.0)));
    tree.set_transform(
        UiId(2),
        VisualTransform {
            rotation: std::f32::consts::FRAC_PI_4,
            ..Default::default()
        },
    );
    assert_eq!(
        tree.hit_test(Vec2::new(205.0, 205.0)),
        None,
        "AABB corner is outside the rotated square"
    );
    assert_eq!(tree.hit_test(Vec2::new(250.0, 205.0)), Some(UiId(2)));
}

#[test]
fn capture_requires_same_enabled_target_and_frames_never_double_submit() {
    let mut tree = UiTree::new();
    tree.upsert(UiId(1), None, button(100.0, 100.0), vec![])
        .unwrap();
    tree.layout(screen(), &mut no_text);
    let press = PointerFrame {
        frame: 1,
        position: Some(Vec2::new(50.0, 50.0)),
        pressed: true,
        ..Default::default()
    };
    tree.handle_pointer(press);
    assert_eq!(tree.captured(), Some(UiId(1)));
    assert!(tree.handle_pointer(press).is_empty());
    let release = PointerFrame {
        frame: 2,
        position: press.position,
        released: true,
        ..Default::default()
    };
    assert_eq!(
        tree.handle_pointer(release),
        vec![UiEvent::Clicked(UiId(1))]
    );
    assert!(tree.handle_pointer(release).is_empty());
    assert_eq!(tree.activate_focused(2), None);
    tree.handle_pointer(PointerFrame { frame: 3, ..press });
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 4,
            position: Some(Vec2::new(200.0, 200.0)),
            ..release
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
    tree.handle_pointer(PointerFrame { frame: 5, ..press });
    tree.upsert(
        UiId(1),
        None,
        Style {
            enabled: false,
            ..button(100.0, 100.0)
        },
        vec![],
    )
    .unwrap();
    assert_eq!(tree.captured(), None);
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 6,
            ..release
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
}

#[test]
fn screen_replacement_cannot_inherit_capture_or_replay_one_input_frame() {
    let mut tree = UiTree::new();
    tree.upsert(UiId(1), None, button(100.0, 100.0), vec![])
        .unwrap();
    tree.layout(screen(), &mut no_text);
    let press = PointerFrame {
        frame: 1,
        position: Some(Vec2::new(50.0, 50.0)),
        pressed: true,
        ..Default::default()
    };
    tree.handle_pointer(press);
    tree.clear();
    tree.upsert(UiId(2), None, button(100.0, 100.0), vec![])
        .unwrap();
    tree.layout(screen(), &mut no_text);
    assert!(tree.handle_pointer(press).is_empty());
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 2,
            pressed: false,
            released: true,
            ..press
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
}

#[test]
fn press_activation_is_immediate_and_never_replayed_on_release_or_layout() {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            activation: Activation::Press,
            ..button(100.0, 100.0)
        },
        vec![],
    )
    .unwrap();
    tree.layout(screen(), &mut no_text);
    let press = PointerFrame {
        frame: 1,
        position: Some(Vec2::new(50.0, 50.0)),
        pressed: true,
        ..Default::default()
    };
    assert!(tree
        .handle_pointer(press)
        .contains(&UiEvent::Clicked(UiId(1))));
    assert!(tree.handle_pointer(press).is_empty());
    assert_eq!(
        tree.activate_focused(1),
        None,
        "Enter cannot duplicate a pointer acknowledgement"
    );
    // Rebuilding the same node with another policy cannot convert its held
    // press into a second click on release.
    tree.upsert(UiId(1), None, button(100.0, 100.0), vec![])
        .unwrap();
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 2,
            pressed: false,
            released: true,
            ..press
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
    assert_eq!(tree.captured(), None);
}

#[test]
fn press_activation_cannot_be_inherited_by_entering_or_replacing_a_widget() {
    let mut tree = UiTree::new();
    let style = Style {
        activation: Activation::Press,
        ..button(100., 100.)
    };
    tree.upsert(UiId(1), None, style.clone(), vec![]).unwrap();
    tree.layout(screen(), &mut no_text);
    tree.handle_pointer(PointerFrame {
        frame: 1,
        position: Some(Vec2::new(150., 150.)),
        pressed: true,
        ..Default::default()
    });
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 2,
            position: Some(Vec2::new(50., 50.)),
            released: true,
            ..Default::default()
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
    let press = PointerFrame {
        frame: 3,
        position: Some(Vec2::new(50., 50.)),
        pressed: true,
        ..Default::default()
    };
    assert!(tree
        .handle_pointer(press)
        .contains(&UiEvent::Clicked(UiId(1))));
    tree.clear();
    tree.upsert(UiId(2), None, style, vec![]).unwrap();
    tree.layout(screen(), &mut no_text);
    assert!(tree.handle_pointer(press).is_empty());
    assert!(!tree
        .handle_pointer(PointerFrame {
            frame: 4,
            pressed: false,
            released: true,
            ..press
        })
        .iter()
        .any(|event| matches!(event, UiEvent::Clicked(_))));
}

#[test]
fn invalid_parent_is_atomic_and_hidden_ancestor_removes_focus() {
    let mut tree = UiTree::new();
    tree.upsert(UiId(1), None, Style::default(), vec![])
        .unwrap();
    tree.upsert(UiId(2), Some(UiId(1)), button(100.0, 100.0), vec![])
        .unwrap();
    tree.layout(screen(), &mut no_text);
    assert!(tree.set_focus(Some(UiId(2))));
    assert_eq!(
        tree.upsert(UiId(1), Some(UiId(2)), Style::default(), vec![]),
        Err(TreeError::Cycle)
    );
    assert_eq!(tree.focused(), Some(UiId(2)));
    tree.upsert(
        UiId(1),
        None,
        Style {
            visible: false,
            ..Default::default()
        },
        vec![],
    )
    .unwrap();
    assert_eq!(tree.focused(), None);
    assert_eq!(tree.hit_test(Vec2::new(50.0, 50.0)), None);
    assert!(tree.remove(UiId(1)));
    assert_eq!(tree.bounds(UiId(2)), None);
}

#[test]
fn raising_a_card_changes_paint_order_without_moving_layout_or_tab_order() {
    let mut tree = UiTree::new();
    tree.upsert(
        UiId(1),
        None,
        Style {
            layout: Layout::Row,
            ..Default::default()
        },
        vec![],
    )
    .unwrap();
    let paint = vec![Paint::Rect {
        color: Color::WHITE,
        stroke: None,
        radius: 0.0,
    }];
    tree.upsert(UiId(2), Some(UiId(1)), button(100.0, 100.0), paint.clone())
        .unwrap();
    tree.upsert(UiId(3), Some(UiId(1)), button(100.0, 100.0), paint.clone())
        .unwrap();
    tree.layout(screen(), &mut no_text);
    let before = tree.bounds(UiId(2)).unwrap();
    tree.upsert(
        UiId(2),
        Some(UiId(1)),
        Style {
            z_index: 9,
            ..button(100.0, 100.0)
        },
        paint,
    )
    .unwrap();
    tree.layout(screen(), &mut no_text);
    assert_eq!(tree.bounds(UiId(2)).unwrap(), before);
    assert_eq!(
        tree.paint()
            .iter()
            .map(|item| item.node)
            .collect::<Vec<_>>(),
        vec![UiId(3), UiId(2)]
    );
    assert_eq!(tree.focus_next(false), Some(UiId(2)));
    assert_eq!(tree.focus_next(false), Some(UiId(3)));
}
