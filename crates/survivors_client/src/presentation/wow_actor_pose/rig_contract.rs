use super::*;
use benilla_formats::{BoneKeys, ParentArm, SkeletonBone};
use myth_wow_assets::{DecodedBone, DecodedBoneTrack, DecodedClip, DecodedModel};

fn source_fixture() -> (Arc<ActorPoseSource>, DecodedModel) {
    let skeleton = Skeleton {
        bones: (0..3)
            .map(|i| SkeletonBone {
                parent: i as i16 - 1,
                pivot: [0., 0., i as f32],
                key_bone: if i == 1 { 4 } else { -1 },
                billboard: None,
                parent_arm: (i == 1).then(|| ParentArm::from_bone_flags(4).unwrap()),
            })
            .collect(),
    };
    let clip = ModelAnimation {
        anim_id: 5,
        seq_index: 0,
        start_ms: 0,
        end_ms: 1000,
        duration: 1.,
        looping: true,
        move_speed: 1.,
        blend_time: 0.15,
        bounds_center: [0.; 3],
        bounds_radius: 4.,
        bounds_min: [-4.; 3],
        bounds_max: [4.; 3],
        frequency: 1,
        min_replay: 1,
        max_replay: 1,
        bones: (0..3)
            .map(|i| BoneKeys {
                bone: i,
                translation: vec![(0., [0.; 3]), (1., [0.2 * i as f32, 0., 0.3])],
                rotation: vec![
                    (0., Quat::from_rotation_z(0.6).to_array()),
                    (1., Quat::from_rotation_y(0.7).to_array()),
                ],
                scale: vec![
                    (0., if i == 0 { [2., 0.7, 1.3] } else { [1.; 3] }),
                    (1., if i == 0 { [1.5, 0.8, 1.1] } else { [1.; 3] }),
                ],
            })
            .collect(),
        events: vec![],
    };
    let mut source = ActorPoseSource {
        source: "synthetic-parent-arm".into(),
        skeleton,
        globals: vec![],
        clips: BTreeMap::new(),
        animations: Arc::new(vec![Arc::new(clip.clone())]),
        upper_root: Some(1),
        upper_mask: vec![false, true, true],
    };
    source.clips.insert("run".into(), Arc::new(clip.clone()));
    let mut cast = clip;
    cast.anim_id = 52;
    cast.seq_index = 1;
    source.clips.insert("cast".into(), Arc::new(cast));
    let mut model = DecodedModel::static_mesh(
        "pose_contract",
        vec![[0., 0., 0.], [1., 0., 0.], [0., 2., 0.]],
        vec![[0., 0., 1.]; 3],
        vec![[0., 0.]; 3],
        vec![0, 1, 2],
        vec![255; 4],
        [1, 1],
    )
    .unwrap();
    model.meshes[0].joints = vec![[0, 1, 2, 0]; 3];
    model.meshes[0].weights = vec![[0.2, 0.5, 0.3, 0.]; 3];
    model.bones = source
        .skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| DecodedBone {
            name: format!("m2_bone_{i}"),
            parent: i.checked_sub(1),
            translation: if i == 0 { Vec3::ZERO } else { Vec3::Y },
            inverse_bind: Mat4::from_translation(-Vec3::Y * i as f32),
            billboard: None,
            parent_arm: b.parent_arm,
        })
        .collect();
    model.clips = source
        .clips
        .keys()
        .map(|name| DecodedClip {
            name: name.clone(),
            times: vec![0., 1.],
            events: vec![],
            bones: model
                .bones
                .iter()
                .map(|b| DecodedBoneTrack {
                    translations: vec![b.translation; 2],
                    rotations: vec![Quat::IDENTITY; 2],
                    scales: vec![Vec3::ONE; 2],
                })
                .collect(),
        })
        .collect();
    (Arc::new(source), model)
}

fn assert_scene_pose(
    scene: &Scene,
    root: NodeHandle,
    source: &ActorPoseSource,
    pose: &ActorPoseHandle,
    model: &DecodedModel,
) {
    let state = pose.state.lock().unwrap();
    assert!(state.error.is_none(), "{:?}", state.error);
    let mut locals = state.previous_animated.clone().unwrap();
    math::apply_twist(&source.skeleton, &mut locals, state.yaw_gap);
    let expected = compose(&source.skeleton, &locals).unwrap();
    let c = math::basis();
    let root_world = scene.world_transform(root).unwrap();
    let skin = scene.skeleton_pool.keys().next().unwrap();
    let palette = scene.skeleton_pool[skin].joint_matrices.read();
    for (i, matrix) in expected.iter().enumerate() {
        let expected = c * *matrix * c.inverse();
        let node = scene.find_node_by_name(&format!("m2_bone_{i}")).unwrap();
        assert!(
            matrix_error(
                Mat4::from(scene.world_transform(node).unwrap()),
                Mat4::from(root_world) * expected
            ) < 0.002,
            "bone {i} world differs"
        );
        assert!(
            matrix_error(palette[i], expected * model.bones[i].inverse_bind) < 0.002,
            "bone {i} skin differs"
        );
    }
    assert!(scene.behavior_diagnostics().is_empty());
}

#[test]
fn appearance_clip_rebind_reuses_source_keys_and_rejects_unknown_sequences() {
    let (source, _) = source_fixture();
    let metadata = json!({"source_m2":source.source,"validation":{"animations":[{"name":"walk", "sequence_index":0}]}});
    let rebound = source
        .for_appearance(&metadata, survivors_core::ClassId::Mage)
        .unwrap();
    assert!(Arc::ptr_eq(&source.animations, &rebound.animations));
    assert!(Arc::ptr_eq(&source.animations[0], &rebound.clips["walk"]));
    assert_eq!(rebound.clips["walk"].anim_id, source.clips["run"].anim_id);
    let invalid = json!({"source_m2":source.source,"validation":{"animations":[{"name":"walk", "sequence_index":9999}]}});
    assert!(source
        .for_appearance(&invalid, survivors_core::ClassId::Mage)
        .is_err());
    let mut other_body = metadata;
    other_body["source_m2"] = json!("another-body-with-same-sequence-index");
    assert!(source
        .for_appearance(&other_body, survivors_core::ClassId::Mage)
        .is_err());
}

#[test]
fn prepared_rig_wire_preserves_pose_and_attachment_and_rejects_another_body() {
    let (source, mut model) = source_fixture();
    model.metadata = json!({"source_m2":source.source,"source_snapshot":"fixture-source","validation":{"bones":3}});
    let appearance = myth_wow_assets::NativeAppearance {
        key: "fixture-key".into(),
        model: model.metadata.clone(),
        decoded: Arc::new(model),
    };
    let rig = PreparedAppearanceRig::test_from_pose(source);
    rig.validate(&appearance).unwrap();
    let encoded = rig.encode_worker().unwrap();
    let copied = PreparedAppearanceRig::decode_worker(&encoded).unwrap();
    copied.validate(&appearance).unwrap();
    assert_eq!(copied.pose().skeleton.bones.len(), 3);
    assert_eq!(copied.pose().clips["cast"].seq_index, 1);
    assert_eq!(copied.pose().upper_mask, vec![false, true, true]);
    let assets = myth::assets::AssetServer::new();
    let prefab = myth_wow_assets::publish_model(&assets, &appearance.decoded).unwrap();
    let prefab = assets.prefabs.get(prefab).unwrap();
    let mut scene = Scene::new();
    let root = scene.instantiate(&prefab);
    let handle = copied.pose().install(&mut scene, root).unwrap();
    scene.animation_mixers.get_mut(root).unwrap().play("run");
    handle.sync(0.2, false, true, true);
    scene.update(&Default::default(), 0.2);
    let expected = Mat4::from(
        *scene
            .node(scene.find_node_by_name("m2_bone_2").unwrap())
            .unwrap()
            .world_matrix(),
    ) * Mat4::from_translation(Vec3::new(0., 0., 0.5));
    assert!(
        matrix_error(
            copied.attachment_frame(&scene, root, 0x15).unwrap(),
            expected
        ) < 0.0001
    );
    let mut other = appearance.clone();
    other.model["source_m2"] = json!("another-rig");
    assert!(copied.validate(&other).is_err());
    other = appearance;
    other.key = "another-look".into();
    assert!(copied.validate(&other).is_err());
}

#[test]
#[ignore = "requires standalone MPQ bundle; decodes and samples sixteen actual body rigs in CPU Myth Scenes"]
fn installed_all_sixteen_body_rigs_install_sample_and_round_trip() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let data = std::env::var_os("MYTH_WOW_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("assets/packs"));
    let data = if data.is_dir() {
        data.join("myth-survivors.mpq")
    } else {
        data
    };
    assert!(
        data.parent()
            .unwrap()
            .join("myth-survivors.bundle.json")
            .is_file(),
        "this audit requires the standalone bundle"
    );
    let source = myth_wow_assets::WowSource::open(&data).unwrap();
    let mut reports = vec![];
    for race_id in 1..=8 {
        for sex in 0..=1 {
            let request = myth_wow_assets::CharacterAppearanceRequest {
                race_id,
                sex,
                skin: 0,
                face: 0,
                hair_style: 0,
                hair_color: 0,
                facial_hair: 0,
                display_ids: [0; 10],
                weapon_sheathed: true,
                show_helmet: true,
            };
            let appearance = source
                .character_appearance_with_identity(8, request)
                .unwrap();
            let prepared =
                PreparedAppearanceRig::prepare(&source, survivors_core::ClassId::Mage, &appearance)
                    .unwrap_or_else(|error| panic!("race {race_id} sex {sex}: {error:#}"));
            let bytes = prepared.encode_worker().unwrap();
            let prepared = PreparedAppearanceRig::decode_worker(&bytes).unwrap();
            prepared.validate(&appearance).unwrap();
            let assets = myth::assets::AssetServer::new();
            let prefab = myth_wow_assets::publish_model(&assets, &appearance.decoded).unwrap();
            let prefab = assets.prefabs.get(prefab).unwrap();
            let mut scene = Scene::new();
            let actor = scene.instantiate(&prefab);
            let camera = scene.add_node(Node::new());
            let pose_source = prepared.pose();
            let pose = pose_source.install(&mut scene, actor).unwrap();
            crate::presentation::wow_billboards::attach(&mut scene, actor, camera).unwrap();
            let mut sampled = vec![];
            for clip in [
                "idle",
                "run",
                "walk_backwards",
                "jump",
                "fall",
                "jump_end",
                "cast",
                "melee",
            ] {
                assert!(
                    pose_source.clips.contains_key(clip),
                    "race {race_id} sex {sex}: {clip} missing"
                );
                pose.prepare_base(&scene, clip, false, false).unwrap();
                let mixer = scene.animation_mixers.get_mut(actor).unwrap();
                mixer.stop_all();
                mixer.play(clip);
                pose.sync(0.075, clip == "run", true, true);
                pose.set_body_twist(0.3);
                scene.edit_node_transform(camera, |t| {
                    t.rotation = Quat::from_rotation_y(sampled.len() as f32 * 0.3);
                });
                scene.update(&Default::default(), 0.075);
                let error = pose.state.lock().unwrap().error.clone();
                assert!(error.is_none(), "race {race_id} sex {sex}: {error:?}");
                for i in 0..pose_source.skeleton.bones.len() {
                    let bone = scene.find_node_by_name(&format!("m2_bone_{i}")).unwrap();
                    assert!(scene.node(bone).unwrap().world_matrix().is_finite());
                    if pose_source.skeleton.bones[i].billboard
                        == Some(benilla_formats::BillboardKind::Spherical)
                    {
                        let rotation = scene
                            .world_transform(bone)
                            .unwrap()
                            .to_scale_rotation_translation()
                            .1;
                        let view = scene.node(camera).unwrap().transform.rotation;
                        assert!(
                            (rotation * -Vec3::Z).abs_diff_eq(view * Vec3::Z, 0.002),
                            "race {race_id} sex {sex}: billboard bone {i} facing"
                        );
                    }
                }
                for tag in [0x15, 0x16, 0x0f, 0x13] {
                    assert!(prepared
                        .attachment_frame(&scene, actor, tag)
                        .unwrap()
                        .is_finite());
                }
                assert!(scene.behavior_diagnostics().is_empty());
                sampled.push(clip);
            }
            reports.push(json!({"race_id":race_id,"sex":sex,"body":appearance.model["source_m2"],
                "bones":pose_source.skeleton.bones.len(),"billboard_bones":pose_source.skeleton.bones.iter().filter(|b|b.billboard.is_some()).count(),"wire_bytes":bytes.len(),"sampled":sampled,
                "portrait_camera":prepared.portrait.is_some(),"source_event_keys":pose_source.clips.values().map(|c|c.events.len()).sum::<usize>(),
                "footstep_class":prepared.footsteps().class,"footstep_keys":prepared.footsteps().clips.values().map(|c|c.keys.len()).sum::<usize>()}));
        }
    }
    let output = root.join("artifacts/race-contract/appearance-rig-audit.json");
    std::fs::create_dir_all(output.parent().unwrap()).unwrap();
    std::fs::write(output, serde_json::to_vec_pretty(&json!({"passed":true,"source_fingerprint":source.fingerprint,
        "qualification":"Standalone bundle, actual M2 source pose + binary Worker round trip + CPU Myth Scene palettes/attachments; no GPU rendering or audio-listening claim", "bodies":reports})).unwrap()).unwrap();
    assert_eq!(reports.len(), 16);
}

#[test]
fn source_pose_billboards_follow_camera_and_children_in_both_install_orders() {
    use benilla_formats::BillboardKind;
    for kind in [
        BillboardKind::Spherical,
        BillboardKind::LockX,
        BillboardKind::LockY,
        BillboardKind::LockZ,
    ] {
        let (mut source, mut model) = source_fixture();
        Arc::get_mut(&mut source).unwrap().skeleton.bones[1].billboard = Some(kind);
        model.bones[1].billboard = Some(kind);
        model.meshes[0].welded_billboard = true;
        // The same source flags must survive the appearance Worker boundary.
        let wire = PreparedAppearanceRig::test_from_pose(source)
            .encode_worker()
            .unwrap();
        let source = PreparedAppearanceRig::decode_worker(&wire).unwrap().pose();
        assert_eq!(source.skeleton.bones[1].billboard, Some(kind));
        let assets = myth::assets::AssetServer::new();
        let prefab = myth_wow_assets::publish_model(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(prefab).unwrap();
        for generic_first in [true, false] {
            let mut scene = Scene::new();
            let root = scene.instantiate(&prefab);
            scene.edit_node_transform(root, |t| {
                t.position = Vec3::new(3., 2., -5.);
                t.rotation = Quat::from_rotation_y(0.6);
                t.scale = Vec3::new(1.2, 0.8, 1.1);
            });
            let camera = scene.add_node(Node::new());
            if generic_first {
                crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
            }
            let pose = source.install(&mut scene, root).unwrap();
            if !generic_first {
                crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
            }
            assert!(!scene
                .behavior_instances()
                .any(|b| b.metadata().id.starts_with("wow-palette-")));
            scene.animation_mixers.get_mut(root).unwrap().play("run");
            let body = scene.find_node_by_name("m2_bone_0").unwrap();
            let facing = scene.find_node_by_name("m2_bone_1").unwrap();
            let child = scene.find_node_by_name("m2_bone_2").unwrap();
            let mut previous = None;
            for (dt, yaw) in [(0.2, 0.), (0., 0.), (0., 0.9), (0.1, -0.5), (0., -0.5)] {
                scene.edit_node_transform(camera, |t| {
                    t.rotation = Quat::from_euler(EulerRot::YXZ, yaw, -0.2, 0.)
                });
                pose.sync(dt, true, true, true);
                pose.set_body_twist(0.3);
                scene.update(&Default::default(), dt);
                let state = pose.state.lock().unwrap();
                assert!(state.error.is_none(), "{:?}", state.error);
                let mut locals = state.previous_animated.clone().unwrap();
                math::apply_twist(&source.skeleton, &mut locals, state.yaw_gap);
                let plain = compose(&source.skeleton, &locals).unwrap();
                let c = math::basis();
                let actual = Mat4::from(scene.world_transform(facing).unwrap());
                let parent = Mat4::from(scene.world_transform(body).unwrap());
                let expected_parent =
                    Mat4::from(scene.world_transform(root).unwrap()) * c * plain[0] * c.inverse();
                assert!(
                    matrix_error(parent, expected_parent) < 0.002,
                    "billboard rotated its parent"
                );
                let expected_child = actual * c * plain[1].inverse() * plain[2] * c.inverse();
                assert!(
                    matrix_error(
                        Mat4::from(scene.world_transform(child).unwrap()),
                        expected_child
                    ) < 0.002,
                    "billboard facing did not reach descendant"
                );
                if kind == BillboardKind::Spherical {
                    let rotation = actual.to_scale_rotation_translation().1;
                    let camera_rotation = scene.node(camera).unwrap().transform.rotation;
                    assert!((rotation * -Vec3::Z).abs_diff_eq(camera_rotation * Vec3::Z, 0.002));
                }
                if let Some((old_yaw, old)) = previous {
                    if dt == 0. && yaw == old_yaw {
                        assert!(
                            matrix_error(actual, old) < 0.002,
                            "stationary billboard accumulated"
                        );
                    }
                }
                previous = Some((yaw, actual));
                let skin = scene.skeleton_pool.keys().next().unwrap();
                let palette = scene.skeleton_pool[skin].joint_matrices.read();
                let root_inverse = Mat4::from(scene.world_transform(root).unwrap().inverse());
                for (i, bone) in [body, facing, child].into_iter().enumerate() {
                    let expected = root_inverse
                        * Mat4::from(scene.world_transform(bone).unwrap())
                        * model.bones[i].inverse_bind;
                    assert!(matrix_error(palette[i], expected) < 0.002);
                }
                assert!(scene.behavior_diagnostics().is_empty());
            }
        }
    }
}

#[test]
fn hierarchical_source_pose_has_one_palette_writer_in_either_install_order() {
    let (source, model) = source_fixture();
    let assets = myth::assets::AssetServer::new();
    let prefab = myth_wow_assets::publish_model(&assets, &model).unwrap();
    let prefab = assets.prefabs.get(prefab).unwrap();
    for generic_first in [true, false] {
        let mut scene = Scene::new();
        let root = scene.instantiate(&prefab);
        scene.edit_node_transform(root, |t| {
            t.position = Vec3::new(3., 2., -5.);
            t.rotation = Quat::from_rotation_y(0.6);
            t.scale = Vec3::new(1.2, 0.8, 1.1);
        });
        let camera = scene.add_node(Node::new());
        if generic_first {
            assert_eq!(
                crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap(),
                1
            );
        }
        let pose = source.install(&mut scene, root).unwrap();
        if !generic_first {
            assert_eq!(
                crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap(),
                0
            );
        }
        assert!(!scene
            .behavior_instances()
            .any(|b| b.metadata().id.starts_with("wow-palette-")));
        scene.animation_mixers.get_mut(root).unwrap().play("run");
        for (dt, cast, yaw) in [
            (0.2, false, 0.),
            (0., false, 0.8),
            (0.1, true, 0.8),
            (0.1, false, -0.7),
            (0., false, -0.7),
        ] {
            scene.edit_node_transform(camera, |t| t.rotation = Quat::from_rotation_y(yaw));
            pose.sync(dt, cast, true, true);
            scene.update(&Default::default(), dt);
            assert_scene_pose(&scene, root, &source, &pose, &model);
        }
        assert!(
            pose.state.lock().unwrap().trs_error > 0.002,
            "fixture must exercise affine shear, not just TRS"
        );
    }
}

#[test]
#[ignore = "requires installed MPQs; validates the live Human source pose against actual skin matrices"]
fn installed_human_hierarchical_skin_matches_mixed_source_pose() {
    let (_, data, _) = local_inputs();
    let assets_source = myth_wow_assets::WowSource::open(&data).unwrap();
    let appearance = assets_source
        .character_appearance(
            4,
            myth_wow_assets::MageAppearanceRequest {
                display_ids: [0; 10],
                weapon_sheathed: false,
                show_helmet: true,
            },
        )
        .unwrap();
    let model = &appearance.decoded;
    assert!(model.bones.iter().any(|b| b.parent_arm.is_some()));
    let source = ActorPoseSource::load_for_class(
        &data,
        &json!({"models":{"mage":model.metadata}}),
        survivors_core::ClassId::Rogue,
    )
    .unwrap();
    let assets = myth::assets::AssetServer::new();
    let prefab = myth_wow_assets::publish_model(&assets, model).unwrap();
    let prefab = assets.prefabs.get(prefab).unwrap();
    let mut scene = Scene::new();
    let root = scene.instantiate(&prefab);
    let camera = scene.add_node(Node::new());
    assert!(crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap() > 0);
    let pose = source.install(&mut scene, root).unwrap();
    scene.animation_mixers.get_mut(root).unwrap().play("run");
    for step in 0..24 {
        scene.edit_node_transform(camera, |t| {
            t.rotation = Quat::from_rotation_y(step as f32 * 0.2)
        });
        pose.sync(0.03, step == 3, true, true);
        scene.update(&Default::default(), 0.03);
        assert_scene_pose(&scene, root, &source, &pose, model);
    }
}

#[test]
fn source_pose_preserves_equipment_billboard_ownership_in_both_install_orders() {
    let (source, mut model) = source_fixture();
    let anchor = model.bones.len();
    model.bones.push(DecodedBone {
        name: "wow_attachment_root_0".into(),
        parent: Some(2),
        translation: Vec3::new(0.2, 0.4, 0.),
        inverse_bind: Mat4::IDENTITY,
        billboard: None,
        parent_arm: None,
    });
    model.bones.push(DecodedBone {
        name: format!("m2_bone_{}", anchor + 1),
        parent: Some(anchor),
        translation: Vec3::Y * 0.3,
        inverse_bind: Mat4::from_translation(-Vec3::Y * 0.3),
        billboard: Some(benilla_formats::BillboardKind::Spherical),
        parent_arm: None,
    });
    for clip in &mut model.clips {
        for position in [Vec3::new(0.2, 0.4, 0.), Vec3::Y * 0.3] {
            clip.bones.push(DecodedBoneTrack {
                translations: vec![position; clip.times.len()],
                rotations: vec![Quat::IDENTITY; clip.times.len()],
                scales: vec![Vec3::ONE; clip.times.len()],
            });
        }
    }
    let assets = myth::assets::AssetServer::new();
    let handle = myth_wow_assets::publish_model(&assets, &model).unwrap();
    let prefab = assets.prefabs.get(handle).unwrap();
    for generic_first in [true, false] {
        let mut scene = Scene::new();
        let root = scene.instantiate(&prefab);
        let camera = scene.add_node(Node::new());
        if generic_first {
            crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
        }
        let pose = source.install(&mut scene, root).unwrap();
        if !generic_first {
            crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
        }
        scene.animation_mixers.get_mut(root).unwrap().play("run");
        for step in 0..6 {
            let angle = step as f32 * 0.4;
            scene.edit_node_transform(camera, |t| t.rotation = Quat::from_rotation_y(angle));
            pose.sync(0.1, step == 2, true, true);
            scene.update(&Default::default(), 0.1);
            assert_scene_pose(&scene, root, &source, &pose, &model);
            let item = scene
                .find_node_by_name(&format!("m2_bone_{}", anchor + 1))
                .unwrap();
            let world = scene.world_transform(item).unwrap();
            assert!((world.to_scale_rotation_translation().1 * -Vec3::Z)
                .abs_diff_eq(Quat::from_rotation_y(angle) * Vec3::Z, 0.002));
            let anchor_node = scene.find_node_by_name("wow_attachment_root_0").unwrap();
            let expected_position = scene
                .world_transform(anchor_node)
                .unwrap()
                .transform_point3(Vec3::Y * 0.3);
            assert!(
                Vec3::from(world.translation).abs_diff_eq(expected_position, 0.002),
                "equipment uses the current mixed body pose, not last frame's hand"
            );
        }
    }
}

#[test]
#[ignore = "requires installed MPQs; publishes and installs all 54 original class outfits"]
fn installed_all_class_outfits_preserve_live_preview_and_actor_palettes() {
    let (_, data, _) = local_inputs();
    let source_assets = myth_wow_assets::WowSource::open(&data).unwrap();
    let mut source_chain = Chain::open(&data).unwrap();
    let source_data: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../survivors_core/src/content/classes-source.json"
    )))
    .unwrap();
    let mut evidence = Vec::new();
    for class_data in source_data["classes"].as_array().unwrap() {
        let class =
            survivors_core::ClassId::from_raw(class_data["class_id"].as_u64().unwrap() as u8)
                .unwrap();
        for quality in 0..6 {
            let mut display_ids = [0; 10];
            for row in class_data["gear"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["quality"].as_u64() == Some(quality))
            {
                display_ids[row["slot_index"].as_u64().unwrap() as usize] =
                    row["display_id"].as_u64().unwrap() as u32;
            }
            let appearance = source_assets
                .character_appearance(
                    class.raw(),
                    myth_wow_assets::MageAppearanceRequest {
                        display_ids,
                        weapon_sheathed: false,
                        show_helmet: true,
                    },
                )
                .unwrap();
            let model = &appearance.decoded;
            let actor_source = ActorPoseSource::load_for_class(
                &data,
                &json!({"models":{"mage":model.metadata}}),
                class,
            )
            .unwrap();
            let assets = myth::assets::AssetServer::new();
            let lease = myth_wow_assets::publish_model_scoped(&assets, model)
                .unwrap_or_else(|error| panic!("{} quality {quality}: {error:#}", class.key()));
            let prefab = assets.prefabs.get(lease.handle).unwrap();
            let mut live_equipment = 0;
            for item in model.metadata["appearance"]["attachments"]
                .as_array()
                .unwrap()
            {
                if item["requires_live_palette"] == true {
                    live_equipment += 1;
                    assert!(item["palette_bone_count"].as_u64().unwrap() > 0);
                    let start = item["palette_bone_start"].as_u64().unwrap() as usize;
                    let count = item["palette_bone_count"].as_u64().unwrap() as usize;
                    assert!(model.bones[start..start + count]
                        .iter()
                        .any(|b| b.billboard.is_some() || b.parent_arm.is_some()));
                    let mesh_start = item["mesh_start"].as_u64().unwrap() as usize;
                    let mesh_count = item["mesh_count"].as_u64().unwrap() as usize;
                    let original = benilla_formats::load_m2_mesh_skinned(
                        &mut source_chain,
                        item["source_m2"].as_str().unwrap(),
                        &[None, None, None],
                    )
                    .unwrap();
                    assert_eq!(original.len(), mesh_count);
                    for (mesh, original) in model.meshes[mesh_start..mesh_start + mesh_count]
                        .iter()
                        .zip(&original)
                    {
                        assert_eq!(mesh.indices, original.indices);
                        assert_eq!(mesh.welded_billboard, original.welded_billboard);
                        for (position, original) in mesh.positions.iter().zip(&original.positions) {
                            assert_eq!(*position, [-original[1], original[2], -original[0]]);
                        }
                        for (joints, weights) in mesh.joints.iter().zip(&mesh.weights) {
                            assert!(joints
                                .iter()
                                .zip(weights)
                                .all(|(&joint, &weight)| weight == 0.
                                    || (start..start + count).contains(&(joint as usize))));
                        }
                        for ((joints, weights), (source_joints, source_weights)) in mesh
                            .joints
                            .iter()
                            .zip(&mesh.weights)
                            .zip(original.joints.iter().zip(&original.weights))
                        {
                            let sum: f32 = source_weights.iter().sum();
                            for lane in 0..4 {
                                assert!((weights[lane] - source_weights[lane] / sum).abs() < 1e-6);
                                if source_weights[lane] > 0. {
                                    assert_eq!(
                                        joints[lane] as usize,
                                        start + source_joints[lane] as usize
                                    );
                                }
                            }
                        }
                    }
                }
            }
            if class == survivors_core::ClassId::Priest && quality == 1 {
                assert!(
                    live_equipment > 0,
                    "the original failed priest outfit must exercise its source palette"
                );
            }
            for mode in 0..3 {
                let mut scene = Scene::new();
                let root = scene.instantiate(&prefab);
                let camera = scene.add_node(Node::new());
                if mode == 0 {
                    crate::presentation::wow_billboards::attach_fixed(
                        &mut scene,
                        root,
                        Affine3A::from_rotation_translation(
                            Quat::from_rotation_y(0.7),
                            Vec3::new(2., 2., 5.),
                        ),
                    )
                    .unwrap();
                } else if mode == 1 {
                    crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
                }
                let pose = (mode != 0).then(|| actor_source.install(&mut scene, root).unwrap());
                if mode == 2 {
                    crate::presentation::wow_billboards::attach(&mut scene, root, camera).unwrap();
                }
                scene
                    .animation_mixers
                    .get_mut(root)
                    .unwrap()
                    .play(if mode == 0 { "idle" } else { "run" });
                for step in 0..5 {
                    scene.edit_node_transform(camera, |t| {
                        t.rotation = Quat::from_rotation_y(step as f32 * 0.3)
                    });
                    if let Some(pose) = &pose {
                        pose.sync(0.04, step == 1, true, true);
                    }
                    scene.update(&Default::default(), 0.04);
                    if let Some(pose) = &pose {
                        assert_scene_pose(&scene, root, &actor_source, pose, model);
                    }
                    assert!(scene.behavior_diagnostics().is_empty());
                    for bone in &model.bones {
                        let node = scene.find_node_by_name(&bone.name).unwrap();
                        assert!(scene.world_transform(node).unwrap().is_finite());
                        if bone.billboard.is_some() {
                            assert!(scene
                                .node(node)
                                .unwrap()
                                .transform
                                .local_affine_override()
                                .is_some());
                            if bone.billboard == Some(benilla_formats::BillboardKind::Spherical) {
                                let rotation = scene
                                    .world_transform(node)
                                    .unwrap()
                                    .to_scale_rotation_translation()
                                    .1;
                                let expected = Quat::from_rotation_y(if mode == 0 {
                                    0.7
                                } else {
                                    step as f32 * 0.3
                                }) * Vec3::Z;
                                assert!(
                                    (rotation * -Vec3::Z).abs_diff_eq(expected, 0.002),
                                    "{} quality {quality} mode {mode}: {}",
                                    class.key(),
                                    bone.name
                                );
                            }
                        }
                    }
                    for skin in scene.skeleton_pool.values() {
                        assert!(skin
                            .joint_matrices
                            .read()
                            .iter()
                            .all(|matrix| matrix.is_finite()));
                    }
                }
            }
            evidence.push(json!({"class":class.key(),"quality":quality,"display_ids":display_ids,
                "live_equipment_palettes":live_equipment,"bones":model.bones.len(),
                "preview":true,"world_both_install_orders":true,"attachments":model.metadata["appearance"]["attachments"]}));
        }
    }
    assert_eq!(evidence.len(), 54);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts/all-content/outfit-live-palettes.json");
    std::fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
}
