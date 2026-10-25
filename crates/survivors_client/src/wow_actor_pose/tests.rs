use super::*;
use myth::animation::Rig;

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

fn local_inputs() -> (std::path::PathBuf, std::path::PathBuf, Value) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cache = std::env::var_os("MYTH_WOW_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("cache/original-client"));
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(cache.join("manifest.json")).unwrap()).unwrap();
    let data = std::env::var_os("WOW_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| r"Data".into());
    (cache, data, manifest)
}

fn local_source() -> Arc<ActorPoseSource> {
    let (_, data, manifest) = local_inputs();
    ActorPoseSource::load(&data, &manifest).unwrap()
}

#[test]
#[ignore = "requires local WoW M2 and imported manifest; run explicitly for motion acceptance"]
fn actual_mage_mask_changes_torso_but_keeps_every_lower_model_matrix() {
    let source = local_source();
    // Current imported actor is the original client's HumanFemale display 50.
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
#[ignore = "requires local WoW M2 and imported manifest; runs Myth scene without GPU"]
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
            state.base,state.frames,state.error,scene.animation_mixers.get(root).unwrap().get_action("run").unwrap().time
        );
    }
    assert_eq!(state.frames, 1);
    assert_eq!(state.layered_frames, 1);
    assert_eq!(state.lower_error, 0.);
    assert!(state.error.is_none());
    let (_, data, manifest) = local_inputs();
    let attachments = crate::wow_attachments::AttachmentLibrary::load(&data, &manifest).unwrap();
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

/// Independent GLB accessor reader, so this compares the shipped baked data
/// against source-local evaluation, not another call to the runtime sampler.
fn glb_floats(json: &Value, bin: &[u8], accessor: usize, row: usize) -> Vec<f32> {
    let a = &json["accessors"][accessor];
    assert_eq!(a["componentType"], 5126);
    let width = match a["type"].as_str().unwrap() {
        "SCALAR" => 1,
        "VEC3" => 3,
        "VEC4" => 4,
        other => panic!("unexpected baked accessor {other}"),
    };
    assert!(row < a["count"].as_u64().unwrap() as usize);
    let view = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let stride = view["byteStride"].as_u64().unwrap_or(width * 4) as usize;
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize
        + row * stride;
    (0..width as usize)
        .map(|c| f32::from_le_bytes(bin[offset + c * 4..offset + c * 4 + 4].try_into().unwrap()))
        .collect()
}

#[test]
#[ignore = "requires local WoW M2 and actual exported GLB; checks every baked sample"]
fn base_source_pose_matches_every_exported_glb_sample_before_layering() {
    let (cache, data, manifest) = local_inputs();
    let source = ActorPoseSource::load(&data, &manifest).unwrap();
    let bytes =
        std::fs::read(cache.join(manifest["models"]["mage"]["glb"].as_str().unwrap())).unwrap();
    assert_eq!(&bytes[0..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let bin = &bytes[20 + json_len + 8..];
    let c = math::basis();
    let ci = c.inverse();
    let mut sample_count = 0;
    let mut max_error = 0.0f32;
    for animation in json["animations"].as_array().unwrap() {
        let name = animation["name"].as_str().unwrap();
        let samplers = animation["samplers"].as_array().unwrap();
        let input = samplers[0]["input"].as_u64().unwrap() as usize;
        let count = json["accessors"][input]["count"].as_u64().unwrap() as usize;
        for row in 0..count {
            let time = glb_floats(&json, bin, input, row)[0];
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
            let mut baked = vec![(Vec3::ONE, Quat::IDENTITY, Vec3::ZERO); models.len()];
            for channel in animation["channels"].as_array().unwrap() {
                let node = channel["target"]["node"].as_u64().unwrap() as usize;
                let bone = json["nodes"][node]["name"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("m2_bone_")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                let sampler = &samplers[channel["sampler"].as_u64().unwrap() as usize];
                assert_eq!(sampler["input"].as_u64().unwrap() as usize, input);
                let values = glb_floats(
                    &json,
                    bin,
                    sampler["output"].as_u64().unwrap() as usize,
                    row,
                );
                match channel["target"]["path"].as_str().unwrap() {
                    "translation" => baked[bone].2 = Vec3::from_slice(&values),
                    "rotation" => baked[bone].1 = Quat::from_slice(&values),
                    "scale" => baked[bone].0 = Vec3::from_slice(&values),
                    path => panic!("unexpected baked path {path}"),
                }
            }
            for (bone, (model, (scale, rotation, translation))) in
                models.iter().zip(baked).enumerate()
            {
                let actual = c * *model * ci;
                let expected = Mat4::from_scale_rotation_translation(scale, rotation, translation);
                let error = matrix_error(actual, expected);
                max_error = max_error.max(error);
                assert!(error < 0.002, "{name}/{time} bone {bone} error {error}");
                sample_count += 1;
            }
        }
    }
    eprintln!("source/GLB parity: {sample_count} bone samples, max error {max_error}");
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
    let attachments = crate::wow_attachments::AttachmentLibrary::load(&data, &manifest).unwrap();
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
