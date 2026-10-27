use super::*;
use myth::animation::Rig;
#[path = "rig_contract.rs"]
mod rig_contract;

#[test]
fn auto_shot_alone_uses_optional_equipped_ranged_release() {
    use survivors_core::SkillId;
    assert_eq!(release_clip(SkillId::AutoShot, false, true), Some("ranged"));
    assert_eq!(
        release_clip(SkillId::AutoShot, false, false),
        None,
        "visual-zero Auto Shot must not invent SpellCast without a weapon visual"
    );
    for skill in SkillId::RUNTIME {
        if skill != SkillId::AutoShot {
            assert_eq!(release_clip(skill, false, true), Some("cast"));
            assert_eq!(release_clip(skill, true, true), Some("melee"));
        }
    }
}

#[test]
#[ignore = "requires installed MPQ files; exact equipped ranged DBC, rig and pose lifecycle"]
fn installed_hunter_release_changes_with_actual_display_and_layers_over_run() {
    use survivors_core::{ClassId, SkillId};
    let (_, data, _) = local_inputs();
    let assets_source = myth_wow_assets::WowSource::open(&data).unwrap();
    let mut previous: Option<Arc<ActorPoseSource>> = None;
    let mut reports = Vec::new();
    // The tier-three gun-shaped display 33826 has ItemDisplayInfo visual 0 in
    // the installed source. It must clear the previous bow release, not guess
    // AttackRifle from its model name. 6606 and 22929 are actual DBC rifle and
    // crossbow controls with cast kits; only their source kits request 49.
    for (display, expected) in [
        (2786, Some(46)),
        (33826, None),
        (6606, Some(49)),
        (22929, Some(49)),
    ] {
        let mut display_ids = [0; 10];
        display_ids[8] = display;
        let appearance = assets_source
            .character_appearance(
                3,
                myth_wow_assets::MageAppearanceRequest {
                    display_ids,
                    weapon_sheathed: false,
                    show_helmet: true,
                },
            )
            .unwrap();
        let model = &appearance.decoded;
        let manifest = json!({"models":{"mage":model.metadata}});
        let source = match previous.as_ref() {
            Some(old) => old
                .for_appearance(&model.metadata, ClassId::Hunter)
                .unwrap(),
            None => ActorPoseSource::load_for_class(&data, &manifest, ClassId::Hunter).unwrap(),
        };
        assert_eq!(
            model.metadata["appearance"]["ranged_weapon_visual"]["display_id"],
            display
        );
        assert_eq!(
            source.clips["cast"].anim_id, 52,
            "other Hunter spells keep their cast"
        );
        assert_eq!(
            model.metadata["appearance"]["ranged_weapon_visual"]["cast_animation"],
            json!(expected),
            "actual equipped display {display} determines the release"
        );
        let Some(expected) = expected else {
            assert_eq!(
                model.metadata["appearance"]["ranged_weapon_visual"]["spell_visual"],
                0
            );
            assert!(model.metadata["animation_bindings"]["ranged"].is_null());
            assert!(
                !source.clips.contains_key("ranged"),
                "changing to a visual-zero weapon must remove the previous release"
            );
            assert_eq!(source.release_clip(SkillId::AutoShot, false), None);
            reports.push(json!({"display":display,
                "metadata":model.metadata["appearance"]["ranged_weapon_visual"],
                "release_binding":null,"clears_previous_release":true,
                "source_events":[]}));
            previous = Some(source);
            continue;
        };
        assert_eq!(
            model.metadata["animation_bindings"]["ranged"]["requested_id"],
            expected
        );
        assert_eq!(source.clips["ranged"].anim_id, expected);
        assert_eq!(
            source.release_clip(SkillId::AutoShot, false),
            Some("ranged")
        );
        let assets = myth::assets::AssetServer::new();
        let prefab = myth_wow_assets::publish_model(&assets, model).unwrap();
        let prefab = assets.prefabs.get(prefab).unwrap();
        for layered in [false, true] {
            let mut scene = Scene::new();
            let root = scene.instantiate(&prefab);
            let mixer = scene.animation_mixers.get_mut(root).unwrap();
            mixer.stop_all();
            mixer
                .action(if layered { "run" } else { "ranged" })
                .unwrap()
                .play()
                .set_loop_mode(if layered {
                    LoopMode::Loop
                } else {
                    LoopMode::Once
                });
            let pose = source.install(&mut scene, root).unwrap();
            assert!(pose.sync_with_clip(0., Some("ranged"), layered, true));
            pose.bind_attack(990);
            assert!(
                !pose.sync_with_clip(0., Some("cast"), layered, true),
                "simultaneous cast must not replace the accepted release"
            );
            for _ in 0..4 {
                pose.sync_with_clip(0., None, layered, true);
                scene.update(&Default::default(), 0.);
            }
            assert_eq!(pose.state.lock().unwrap().clock.live.unwrap().age, 0.);
            let mut visual_markers = Vec::new();
            let mut audio_markers = Vec::new();
            for _ in 0..((source.clips["ranged"].duration + 0.4) / 0.02).ceil() as usize {
                pose.sync_with_clip(0.02, None, layered, true);
                scene.update(&Default::default(), 0.02);
                let (frame, markers) = pose.missile_release_sample();
                assert_eq!(frame.owner, Some(root));
                visual_markers.extend(markers);
                audio_markers.extend(pose.drain_cast_events());
            }
            let expected: Vec<_> = source.clips["ranged"]
                .events
                .iter()
                .filter(|event| (event.bone as usize) < source.skeleton.bones.len())
                .map(|event| event.ident)
                .collect();
            assert_eq!(
                visual_markers
                    .iter()
                    .map(|event| event.ident)
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(
                audio_markers
                    .iter()
                    .map(|event| event.ident)
                    .collect::<Vec<_>>(),
                expected,
                "visual readback must not consume audio markers"
            );
            assert!(visual_markers.iter().all(|event| event.instance == 1));
            let state = pose.state.lock().unwrap();
            assert!(state.clock.live.is_none());
            assert!(state.error.is_none(), "{:?}", state.error);
            assert!(
                state.lower_error < 1e-5,
                "lower body must retain run/base source matrices"
            );
        }
        reports.push(json!({"display":display,"metadata":model.metadata["appearance"]["ranged_weapon_visual"],
            "release_binding":model.metadata["animation_bindings"]["ranged"],"standing_and_layered":true,
            "source_events":source.clips["ranged"].events.iter().map(|event|
                json!({"tag":String::from_utf8_lossy(&event.ident),"time":event.time})).collect::<Vec<_>>() }));
        previous = Some(source);
    }
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/all-content");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("hunter-ranged-release.json"),
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
}

#[test]
fn cast_dedup_and_transplant_keep_elapsed_pose_and_pause_clock() {
    let mut clock = CastClock::default();
    assert!(clock.sync(0.1, true, false, true, 1., 0.15));
    assert!(!clock.sync(0.1, true, false, true, 1., 0.15));
    assert!(clock.samples().is_empty());
    clock.sync(0.1, false, true, true, 1., 0.15);
    assert_eq!(clock.transplants, 1);
    assert_eq!(clock.samples(), vec![(0.3, 8.)]);
    let before = clock.time;
    for _ in 0..30 {
        clock.sync(0., false, false, true, 1., 0.15);
    }
    assert_eq!(clock.time, before);
    assert_eq!(clock.samples(), vec![(0.3, 8.)]);
    clock.sync(0.01, false, true, false, 1., 0.15);
    assert!(clock.samples().is_empty());
    assert!(clock.live.is_none());
}

#[test]
fn source_smoothstep_release_has_linear_normalized_pose_share() {
    let mut clock = CastClock::default();
    clock.sync(0., true, true, true, 0.5, 0.);
    assert_eq!(clock.samples(), vec![(0., 8.)]);
    clock.sync(0.25, false, true, true, 0.5, 0.);
    clock.sync(0.24, false, true, true, 0.5, 0.);
    clock.sync(0.01, false, true, true, 0.5, 0.);
    // Source fade advances its same frame; continue to exactly half of 150 ms.
    clock.sync(0.065, false, true, true, 0.5, 0.);
    let weight = clock.samples()[0].1;
    assert!((weight / (1. + weight) - 4. / 9.).abs() < 1e-5);
    clock.sync(0.075, false, true, true, 0.5, 0.);
    assert!(clock.samples().is_empty());
}

#[test]
fn new_moving_cast_uses_source_entry_blend_time() {
    let mut clock = CastClock::default();
    clock.sync(0., true, true, true, 1., 0.2);
    assert!(clock.samples().is_empty());
    clock.sync(0.1, false, true, true, 1., 0.2);
    assert!((clock.samples()[0].1 - 4.).abs() < 1e-6);
    clock.sync(0.1, false, true, true, 1., 0.2);
    assert!((clock.samples()[0].1 - 8.).abs() < 1e-6);
}

#[test]
fn airborne_base_hold_blocks_old_transplant_but_keeps_new_request_routing() {
    let mut clock = CastClock::default();
    assert!(clock.sync(0.1, true, false, true, 0.5, 0.));
    clock.hold_airborne_base = true;
    clock.sync(0.2, false, true, true, 0.5, 0.);
    assert!(
        clock.samples().is_empty(),
        "air steering must keep the held base cast"
    );
    assert_eq!(clock.transplants, 0);
    clock.sync(0.2, false, true, true, 0.5, 0.);
    assert!(clock.live.is_none());
    // A fresh cast after the held base finished uses the CURRENT move flags.
    assert!(clock.sync(0.1, true, true, true, 0.5, 0.));
    assert!(!clock.samples().is_empty());
    assert_eq!(clock.transplants, 0);
    clock.sync(0.1, false, true, false, 0.5, 0.);
    assert!(!clock.hold_airborne_base);
    assert!(clock.samples().is_empty());
    // Once the special changes, an ordinary live full-body cast can transplant.
    clock.sync(0.1, true, false, true, 0.5, 0.);
    clock.hold_airborne_base = true;
    clock.sync(0.1, false, true, true, 0.5, 0.);
    clock.hold_airborne_base = false;
    clock.sync(0.1, false, true, true, 0.5, 0.);
    assert_eq!(clock.transplants, 1);
    assert_eq!(clock.samples(), vec![(0.3, 8.)]);
}

fn local_inputs() -> (
    Arc<myth_wow_assets::DecodedModel>,
    std::path::PathBuf,
    Value,
) {
    static MAGE: std::sync::OnceLock<(std::path::PathBuf, Arc<myth_wow_assets::DecodedModel>)> =
        std::sync::OnceLock::new();
    let (data, mage) = MAGE.get_or_init(|| {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .or_else(|| std::env::var_os("WOW_DATA"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let mut chain = Chain::open(&data).unwrap();
        let mage = myth_wow_assets::decode_selected_models(&mut chain, Some(&["mage"]))
            .unwrap()
            .remove("mage")
            .unwrap();
        (data, Arc::new(mage))
    });
    let manifest = serde_json::json!({"models":{"mage":mage.metadata}});
    (mage.clone(), data.clone(), manifest)
}

fn local_source() -> Arc<ActorPoseSource> {
    let (_, data, manifest) = local_inputs();
    ActorPoseSource::load(&data, &manifest).unwrap()
}

#[test]
#[ignore = "requires local WoW MPQs; actual Warrior authored event/pose integration"]
fn warrior_events_follow_live_full_body_and_masked_pose_without_fade_replays() {
    let (model, data, manifest) = local_inputs();
    let source =
        ActorPoseSource::load_for_class(&data, &manifest, survivors_core::ClassId::Warrior)
            .unwrap();
    let cast = &source.clips["cast"];
    assert_eq!(cast.anim_id, 18);
    let imported = model.clips.iter().find(|c| c.name == "melee").unwrap();
    assert_eq!(imported.events.len(), cast.events.len());
    assert!(cast.events.iter().any(|e| e.ident == *b"$CSS"));
    eprintln!(
        "warrior_authored_markers={:?}",
        cast.events
            .iter()
            .map(|e| (String::from_utf8_lossy(&e.ident), e.time))
            .collect::<Vec<_>>()
    );
    assert!(cast
        .events
        .iter()
        .any(|e| e.ident.starts_with(b"$AH") || e.ident == *b"$CAH"));
    for mode in ["standing", "moving", "transplant"] {
        let assets = myth::assets::AssetServer::new();
        let prefab = myth_wow_assets::publish_model(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(prefab).unwrap();
        let mut scene = Scene::new();
        let root = scene.instantiate(&prefab);
        let initial = if mode == "moving" { "run" } else { "melee" };
        let mixer = scene.animation_mixers.get_mut(root).unwrap();
        mixer.stop_all();
        mixer
            .action(initial)
            .unwrap()
            .play()
            .set_loop_mode(if initial == "melee" {
                LoopMode::Once
            } else {
                LoopMode::Loop
            });
        let pose = source.install(&mut scene, root).unwrap();
        let mut fired = Vec::new();
        let frames = ((cast.duration + 0.4) / 0.02).ceil() as usize;
        for frame in 0..frames {
            let layered = mode == "moving" || (mode == "transplant" && frame >= 6);
            if mode == "transplant" && frame == 6 {
                let mixer = scene.animation_mixers.get_mut(root).unwrap();
                mixer.stop_all();
                mixer.action("run").unwrap().play();
            }
            let accepted = pose.sync(0.02, frame == 0, layered, true);
            if accepted {
                pose.bind_attack(41);
            }
            scene.update(&Default::default(), 0.02);
            fired.extend(pose.drain_cast_events());
            assert!(pose.drain_cast_events().is_empty(), "one consumer drain");
            if frame == 8 {
                for _ in 0..4 {
                    pose.sync(0., false, layered, true);
                    scene.update(&Default::default(), 0.);
                    assert!(
                        pose.drain_cast_events().is_empty(),
                        "paused markers replayed"
                    );
                }
            }
        }
        let mut authored: Vec<_> = cast
            .events
            .iter()
            .filter(|e| (e.bone as usize) < source.skeleton.bones.len())
            .collect();
        authored.sort_by(|a, b| a.time.total_cmp(&b.time));
        let expected: Vec<_> = authored.iter().map(|e| e.ident).collect();
        let actual: Vec<_> = fired.iter().map(|e| e.ident).collect();
        assert_eq!(actual, expected, "{mode}: each authored key exactly once");
        assert!(fired.iter().all(|e| e.attack_id == 41
            && e.instance == 1
            && e.offset.iter().all(|x| x.is_finite())));
        crate::presentation::wow_audio::verify_melee_pose_markers(&data, &manifest, &fired, mode)
            .unwrap();
        assert!(pose.state.lock().unwrap().error.is_none());
        // Destruction/death purges pending markers and binding.
        pose.sync(0.02, true, true, true);
        pose.bind_attack(42);
        pose.sync(0.02, false, true, false);
        scene.update(&Default::default(), 0.02);
        assert!(pose.drain_cast_events().is_empty());
        eprintln!(
            "warrior_animation_event_route={mode} source_keys={} emitted={}",
            expected.len(),
            actual.len()
        );
    }
}

#[test]
#[ignore = "requires local WoW MPQs; run explicitly for motion acceptance"]
fn actual_mage_mask_changes_torso_but_keeps_every_lower_model_matrix() {
    let source = local_source();
    // The current native actor is the original client's HumanFemale display 50.
    // Its authored SpineLow (key bone 4) is joint 21, not the old BloodElf's 13.
    assert!(source.source.ends_with("HumanFemale.m2"));
    assert_eq!(source.skeleton.bones[21].key_bone, 4);
    assert_eq!(source.upper_root, Some(21));
    let plain = CastClock::default();
    let mut cast = CastClock::default();
    cast.sync(0.25, true, true, true, 1., 0.);
    cast.sync(0.16, false, true, true, 1., 0.);
    for base in ["idle", "walk", "run"] {
        for time in [0.05, 0.23, 0.45] {
            let (a, _) = source.evaluate(base, time, &plain).unwrap();
            let (b, lower_error) = source.evaluate(base, time, &cast).unwrap();
            assert_eq!(lower_error, 0.);
            let mut changed = 0;
            for (i, (a, b)) in a.iter().zip(&b).enumerate() {
                if source.upper_mask[i] {
                    changed += usize::from(matrix_error(*a, *b) > 1e-4);
                } else {
                    assert_eq!(a, b, "lower joint {i} changed at {base}/{time}");
                }
            }
            assert!(changed > 10, "upper mask failed to animate source torso");
        }
    }
}

#[test]
#[ignore = "requires local WoW MPQs; runs Myth scene without GPU"]
fn after_animation_updates_real_bone_worlds_before_same_frame_attachments() {
    let source = local_source();
    let mut scene = Scene::new();
    // create_node alone is an unattached node; add_node registers the world root.
    let root = scene.add_node(Node::new());
    scene.edit_node(root).set_position(4., 2., -7.);
    let mut joints = Vec::new();
    for i in 0..source.skeleton.bones.len() {
        let node = scene.create_node();
        scene.set_name(node, &format!("m2_bone_{i}"));
        scene.attach(node, root);
        joints.push(node);
    }
    let mut mixer = AnimationMixer::new();
    mixer.set_rig(Rig {
        bones: joints.clone(),
        bone_paths: vec![],
    });
    mixer.add_action(AnimationAction::new(Arc::new(AnimationClip {
        name: "run".into(),
        duration: source.clips["run"].duration,
        tracks: vec![],
        events: vec![],
    })));
    mixer.play("run");
    scene.animation_mixers.insert(root, mixer);
    let handle = source.install(&mut scene, root).unwrap();
    assert!(handle.sync(0.2, true, true, true));
    scene.update(&Default::default(), 0.2);
    let state = handle.state.lock().unwrap();
    let (model, _) = source.evaluate("run", 0.2, &state.clock).unwrap();
    let c = math::basis();
    for (i, &joint) in joints.iter().enumerate() {
        let expected = Mat4::from_translation(Vec3::new(4., 2., -7.)) * c * model[i] * c.inverse();
        let actual = Mat4::from(*scene.node(joint).unwrap().world_matrix());
        assert!(
            matrix_error(expected, actual) < 0.002,
            "bone {i} mismatch: expected={expected:?}, actual={actual:?}, base={}, frames={}, error={:?}, actiontime={}",
            state.base,
            state.frames,
            state.error,
            scene
                .animation_mixers
                .get(root)
                .unwrap()
                .get_action("run")
                .unwrap()
                .time
        );
    }
    assert_eq!(state.frames, 1);
    assert_eq!(state.layered_frames, 1);
    assert_eq!(state.lower_error, 0.);
    assert!(state.error.is_none());
    let (_, data, manifest) = local_inputs();
    let attachments = crate::presentation::wow_attachments::AttachmentLibrary::load(
        &myth_wow_assets::WowSource::open(&data).unwrap(),
        &manifest,
    )
    .unwrap();
    let bytes = Chain::open(&data).unwrap().read(&source.source).unwrap();
    let m2 = benilla_m2::parse_m2(&mut std::io::Cursor::new(bytes.as_slice())).unwrap();
    // Resolve both authored hand tags through the actual FX attachment route,
    // immediately after the SAME scene update as the masked torso pose.
    for tag in [0x15, 0x16] {
        let point = m2.model().attachment(tag).unwrap();
        let bone = point.bone as usize;
        let local =
            Vec3::from_array(point.position) - Vec3::from_array(source.skeleton.bones[bone].pivot);
        let expected = Mat4::from_translation(Vec3::new(4., 2., -7.))
            * c
            * model[bone]
            * Mat4::from_translation(local)
            * c.inverse();
        let actual = attachments.sample(&scene, root, "mage", tag).unwrap();
        assert!(matrix_error(expected, actual) < 0.002, "stale hand {tag}");
    }
    assert_eq!(attachments.stats()["exact"], 2);
    drop(state);
    // Owner destruction removes the late behavior; no stale-joint writes on restart.
    scene.remove_node(root);
    scene.update(&Default::default(), 0.01);
    assert!(scene.behavior_diagnostics().is_empty());
}

/// Compare source-local M2 evaluation with the native publication's complete
/// sampled tracks. This exercises the CPU decoder without a generated GLB or
/// renderer and retains the all-bones/all-frames motion acceptance coverage.
#[test]
#[ignore = "requires local WoW MPQs; checks every native animation sample"]
fn base_source_pose_matches_every_native_sample_before_layering() {
    let (mage, data, manifest) = local_inputs();
    let source = ActorPoseSource::load(&data, &manifest).unwrap();
    assert_eq!(mage.bones.len(), source.skeleton.bones.len());
    let assets = myth::assets::AssetServer::new();
    let prefab = myth_wow_assets::publish_model(&assets, &mage).unwrap();
    let prefab = assets.prefabs.get(prefab).unwrap();
    let mut scene = Scene::new();
    let root = scene.instantiate(&prefab);
    let camera = scene.add_node(Node::new());
    crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
    let joints: Vec<_> = (0..mage.bones.len())
        .map(|i| scene.find_node_by_name(&format!("m2_bone_{i}")).unwrap())
        .collect();
    let c = math::basis();
    let ci = c.inverse();
    let mut sample_count = 0;
    let mut max_error = 0.0f32;
    for animation in &mage.clips {
        let name = animation.name.as_str();
        assert_eq!(animation.bones.len(), mage.bones.len());
        for &time in &animation.times {
            let mixer = scene.animation_mixers.get_mut(root).unwrap();
            mixer.stop_all();
            mixer.action(name).unwrap().play().set_time(time).pause();
            scene.update(&Default::default(), 0.);
            let clock = CastClock {
                time,
                ..Default::default()
            };
            let (models, _) = source.evaluate(name, time, &clock).unwrap();
            let base = base_sample(name, source.clips[name].seq_index, time);
            let (enhanced, _, _) = source.evaluate_layers(&[base], &clock, 0., None).unwrap();
            for (old, new) in models.iter().zip(enhanced) {
                assert!(
                    matrix_error(*old, new) < 2e-6,
                    "enhanced base changed source pose"
                );
            }
            for (bone, model) in models.iter().enumerate() {
                let actual = c * *model * ci;
                // Native local tracks intentionally defer source parent-frame
                // replacement. Compare the actual post-animation scene palette.
                let expected = Mat4::from(scene.world_transform(joints[bone]).unwrap());
                let error = matrix_error(actual, expected);
                max_error = max_error.max(error);
                assert!(error < 0.002, "{name}/{time} bone {bone} error {error}");
                sample_count += 1;
            }
        }
    }
    eprintln!("source/native parity: {sample_count} bone samples, max error {max_error}");
    assert!(sample_count > 10_000);
}

fn base_sample(name: &str, node: usize, time: f32) -> BaseSample {
    BaseSample {
        name: name.into(),
        node,
        time,
        rate: 1.,
        duration: 2.,
        looping: true,
        paused: false,
        weight: 1.,
    }
}

#[test]
fn interrupted_fades_match_pinned_bevy_greedy_weights_and_keep_clocks() {
    let mut transitions = BaseTransitions::default();
    transitions.arm(base_sample("a", 0, 0.5), 1, 1., false);
    let first = transitions.samples(base_sample("b", 1, 0.3), 0.3);
    assert!((first[0].weight - 0.7).abs() < 1e-6);
    assert!((first[1].weight - 0.3).abs() < 1e-6);
    assert!((first[0].time - 0.8).abs() < 1e-6);
    transitions.arm(first[1].clone(), 2, 0.5, false);
    let interrupted = transitions.samples(base_sample("c", 2, 0.), 0.);
    for (sample, expected) in interrupted.iter().zip([0.49, 0.3, 0.21]) {
        assert!((sample.weight - expected).abs() < 1e-6);
    }
    // Interrupted fades retain their original 1/s and 2/s decline, rather than
    // replacing the original blend by a newly frozen mixed-pose snapshot.
    let next = transitions.samples(base_sample("c", 2, 0.1), 0.1);
    for (sample, expected) in next.iter().zip([0.54, 0.1, 0.36]) {
        assert!((sample.weight - expected).abs() < 1e-6);
    }
    assert!((next[0].time - 0.9).abs() < 1e-6);
    assert!((next[1].time - 0.4).abs() < 1e-6);
}

#[test]
fn airborne_exit_freezes_source_cursor_and_rearming_same_resolved_node_cancels_fade() {
    let mut transitions = BaseTransitions::default();
    transitions.arm(base_sample("jump", 0, 0.45), 1, 0.15, true);
    let samples = transitions.samples(base_sample("land", 1, 0.05), 0.05);
    assert_eq!(samples[0].time, 0.45);
    assert!((samples[0].weight - 2. / 3.).abs() < 1e-6);
    transitions.arm(samples[1].clone(), 1, 0.15, false);
    let samples = transitions.samples(base_sample("run", 1, 0.), 0.);
    assert_eq!(samples.iter().filter(|s| s.node == 1).count(), 1);
    transitions.clear();
    assert_eq!(
        transitions.samples(base_sample("death", 2, 0.), 0.).len(),
        1
    );
}

#[test]
fn twist_source_shares_close_ninety_degree_gap_and_cap_larger_gaps() {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    assert_eq!(math::twist_shares(-FRAC_PI_2), (-FRAC_PI_4, -FRAC_PI_4));
    assert_eq!(
        math::twist_shares(FRAC_PI_4),
        (FRAC_PI_4 / 2., FRAC_PI_4 / 2.)
    );
    assert_eq!(math::twist_shares(PI), (FRAC_PI_4, FRAC_PI_4));
    assert_eq!(math::twist_shares(0.), (0., 0.));
}

#[test]
#[ignore = "requires source M2; verifies animated local transitions and twist, not flat matrix lerp"]
fn actual_source_crossfade_endpoints_and_twist_have_no_accumulation() {
    let source = local_source();
    let mut run = base_sample("run", source.clips["run"].seq_index, 0.23);
    let mut idle = base_sample("idle", source.clips["idle"].seq_index, 0.12);
    let clock = CastClock::default();
    let (old, _) = source.evaluate("run", run.time, &clock).unwrap();
    let (start, _, error) = source
        .evaluate_layers(&[run.clone()], &clock, 0., None)
        .unwrap();
    assert_eq!(error, 0.);
    for (a, b) in old.iter().zip(start) {
        assert!(matrix_error(*a, b) < 1e-6);
    }
    let (new, _) = source.evaluate("idle", idle.time, &clock).unwrap();
    let (end, _, _) = source
        .evaluate_layers(&[idle.clone()], &clock, 0., None)
        .unwrap();
    for (a, b) in new.iter().zip(end) {
        assert!(matrix_error(*a, b) < 1e-6);
    }
    run.weight = 0.5;
    idle.weight = 0.5;
    let mut bases = vec![run, idle];
    bases.sort_by_key(|b| b.node);
    let mut cast = CastClock::default();
    cast.sync(0.2, true, true, true, 1., 0.);
    let gap = std::f32::consts::FRAC_PI_2;
    let (first, mut animated, _) = source.evaluate_layers(&bases, &cast, gap, None).unwrap();
    for _ in 0..120 {
        let (next, before_twist, lower_error) = source
            .evaluate_layers(&bases, &cast, gap, Some(&animated))
            .unwrap();
        assert_eq!(lower_error, 0.);
        for (a, b) in first.iter().zip(next) {
            assert_eq!(*a, b, "countertwist accumulated");
        }
        animated = before_twist;
    }
    // The channel local product turns about world up, after already animated
    // source rotations. Head observes the spine modification made before it.
    let mut twisted = animated.clone();
    math::apply_twist(&source.skeleton, &mut twisted, gap);
    let chain_rotation = |locals: &[math::Local], mut bone: usize| {
        let mut rotation = locals[bone].rotation();
        while let Ok(parent) = usize::try_from(source.skeleton.bones[bone].parent) {
            rotation = locals[parent].rotation() * rotation;
            bone = parent;
        }
        rotation
    };
    for (key, angle) in [(4, gap / 2.), (6, gap)] {
        let bone = source
            .skeleton
            .bones
            .iter()
            .position(|b| b.key_bone == key)
            .unwrap();
        let actual = chain_rotation(&twisted, bone);
        let expected = Quat::from_rotation_z(angle) * chain_rotation(&animated, bone);
        assert!(actual.abs_diff_eq(expected, 1e-5) || actual.abs_diff_eq(-expected, 1e-5));
    }
    let (restored, _, _) = source
        .evaluate_layers(&bases, &cast, 0., Some(&animated))
        .unwrap();
    let (plain, _, _) = source.evaluate_layers(&bases, &cast, 0., None).unwrap();
    assert_eq!(restored, plain, "zero twist must restore animated base");
}

#[test]
#[ignore = "requires local M2; exercises source base transition + cast + twist in real Myth Scene"]
fn enhanced_scene_updates_hands_same_frame_and_clears_pause_death_restart() {
    let (_, data, manifest) = local_inputs();
    let source = ActorPoseSource::load(&data, &manifest).unwrap();
    let mut scene = Scene::new();
    let root = scene.add_node(Node::new());
    let root_matrix =
        Mat4::from_rotation_translation(Quat::from_rotation_y(0.6), Vec3::new(3., 2., -5.));
    scene
        .edit_node(root)
        .set_position(3., 2., -5.)
        .set_rotation(Quat::from_rotation_y(0.6));
    let mut joints = Vec::new();
    for i in 0..source.skeleton.bones.len() {
        let node = scene.create_node();
        scene.set_name(node, &format!("m2_bone_{i}"));
        scene.attach(node, root);
        joints.push(node);
    }
    let mut mixer = AnimationMixer::new();
    mixer.set_rig(Rig {
        bones: joints.clone(),
        bone_paths: vec![],
    });
    for (name, clip) in &source.clips {
        mixer.add_action(AnimationAction::new(Arc::new(AnimationClip {
            name: name.clone(),
            duration: clip.duration,
            tracks: vec![],
            events: vec![],
        })));
    }
    mixer.stop_all();
    mixer.play("run");
    scene.animation_mixers.insert(root, mixer);
    let handle = source.install(&mut scene, root).unwrap();
    handle.sync(0.2, true, true, true);
    scene.update(&Default::default(), 0.2);
    handle.sync(0.03, false, true, true);
    handle.set_body_twist(std::f32::consts::FRAC_PI_2);
    handle.prepare_base(&scene, "idle", false, false).unwrap();
    let mixer = scene.animation_mixers.get_mut(root).unwrap();
    mixer.stop_all();
    mixer.play("idle");
    scene.update(&Default::default(), 0.03);
    let state = handle.state.lock().unwrap();
    assert_eq!(state.transitions.arms, 1);
    assert_eq!(state.lower_error, 0.);
    assert!(state.error.is_none());
    let mut locals = state.previous_animated.clone().unwrap();
    math::apply_twist(&source.skeleton, &mut locals, state.yaw_gap);
    let model = compose(&source.skeleton, &locals).unwrap();
    let c = math::basis();
    let attachments = crate::presentation::wow_attachments::AttachmentLibrary::load(
        &myth_wow_assets::WowSource::open(&data).unwrap(),
        &manifest,
    )
    .unwrap();
    let bytes = Chain::open(&data).unwrap().read(&source.source).unwrap();
    let m2 = benilla_m2::parse_m2(&mut std::io::Cursor::new(bytes.as_slice())).unwrap();
    for tag in [0x15, 0x16] {
        let point = m2.model().attachment(tag).unwrap();
        let bone = point.bone as usize;
        let local =
            Vec3::from_array(point.position) - Vec3::from_array(source.skeleton.bones[bone].pivot);
        let expected = root_matrix * c * model[bone] * Mat4::from_translation(local) * c.inverse();
        let actual = attachments.sample(&scene, root, "mage", tag).unwrap();
        assert!(
            matrix_error(expected, actual) < 0.002,
            "stale mixed/twisted hand {tag}"
        );
    }
    drop(state);
    let paused: Vec<_> = joints
        .iter()
        .map(|j| *scene.node(*j).unwrap().world_matrix())
        .collect();
    scene.animation_mixers.get_mut(root).unwrap().time_scale = 0.;
    for _ in 0..5 {
        handle.sync(0., false, true, true);
        handle.set_body_twist(-1.);
        scene.update(&Default::default(), 0.1);
    }
    for (j, old) in joints.iter().zip(paused) {
        assert_eq!(
            *scene.node(*j).unwrap().world_matrix(),
            old,
            "paused pose moved"
        );
    }
    handle.sync(0.1, false, false, false);
    handle.prepare_base(&scene, "death", false, false).unwrap();
    let mixer = scene.animation_mixers.get_mut(root).unwrap();
    mixer.stop_all();
    mixer.play("death");
    mixer.time_scale = 1.;
    scene.update(&Default::default(), 0.1);
    let stats = handle.stats();
    assert_eq!(
        stats["base_transitions"]["outgoing"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(stats["body_yaw_gap"], 0.);
    assert_eq!(stats["overlay_active"], false);
    scene.remove_node(root);
    scene.update(&Default::default(), 0.1);
    assert!(scene.behavior_diagnostics().is_empty());
}
