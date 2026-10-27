//! Pinned benilla billboard_joint_palette: replace source joint frames rather
//! than split a welded mesh. All source indices, weights and descendants stay.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use benilla_formats::{ParentArm, ParentBasis};
use myth::math::{Mat3A, Vec3A};

#[derive(Clone, Copy)]
struct Joint {
    node: NodeHandle,
    parent: NodeHandle,
    root: NodeHandle,
    kind: Option<BillboardKind>,
    arm: Option<ParentArm>,
    bind: Vec3,
}

pub(super) fn attach(
    scene: &mut Scene,
    owner: NodeHandle,
    camera: CameraFrame,
    nodes: &[NodeHandle],
) -> Result<usize> {
    let body_owned = scene
        .behavior_instances()
        .any(|behavior| behavior.metadata().id == format!("wow-actor-pose-{owner:?}"));
    let mut joints = Vec::new();
    for &descriptor in nodes {
        let Some(name) = scene
            .name(descriptor)
            .and_then(|name| name.strip_prefix("wow_palette_"))
        else {
            continue;
        };
        let mut parts = name.split('_');
        let index: usize = parts
            .next()
            .context("palette source index missing")?
            .parse()?;
        let kind = match parts.next() {
            Some("None") => None,
            Some("Spherical") => Some(BillboardKind::Spherical),
            Some("LockX") => Some(BillboardKind::LockX),
            Some("LockY") => Some(BillboardKind::LockY),
            Some("LockZ") => Some(BillboardKind::LockZ),
            _ => anyhow::bail!("invalid palette kind {name}"),
        };
        let flags: u32 = parts
            .next()
            .context("palette parent arm missing")?
            .parse()?;
        let node = scene
            .node(descriptor)
            .and_then(|node| node.parent())
            .context("palette descriptor has no bone")?;
        anyhow::ensure!(
            scene.name(node) == Some(format!("m2_bone_{index}").as_str()),
            "palette descriptor attached to wrong bone"
        );
        let parent = scene
            .node(node)
            .and_then(|node| node.parent())
            .context("palette bone has no parent")?;
        let mut root = parent;
        while scene.name(root) != Some("model_root")
            && !scene
                .name(root)
                .is_some_and(|name| name.starts_with("wow_attachment_root_"))
        {
            root = scene
                .node(root)
                .and_then(|node| node.parent())
                .context("palette model root missing")?;
        }
        // The torso mixer owns only the source body rig. Equipment keeps its
        // own palette below its authored attachment, including on mixed poses.
        if body_owned && scene.name(root) == Some("model_root") {
            continue;
        }
        joints.push((
            index,
            Joint {
                node,
                parent,
                root,
                kind,
                arm: ParentArm::from_bone_flags(flags),
                bind: scene.node(descriptor).unwrap().transform.position,
            },
        ));
    }
    // Follow the actual hierarchy even when a valid file uses non-topological
    // bone indices. Context reads refresh an edited ancestor before its child.
    joints.sort_by_key(|(index, joint)| {
        let mut depth = 0;
        let mut current = joint.parent;
        while current != joint.root {
            depth += 1;
            let Some(parent) = scene.node(current).and_then(|node| node.parent()) else {
                break;
            };
            current = parent;
        }
        (depth, *index)
    });
    let joints: Vec<_> = joints.into_iter().map(|(_, joint)| joint).collect();
    if joints.is_empty() {
        return Ok(0);
    }
    let mut before = BehaviorMetadata::new(format!("wow-palette-source-{owner:?}"));
    before.owner = BehaviorOwner::Node(owner);
    before.phase = BehaviorPhase::BeforeAnimation;
    scene.add_behavior(
        before,
        Restore {
            joints: joints.iter().map(|joint| joint.node).collect(),
        },
    )?;
    let mut after = BehaviorMetadata::new(format!("wow-palette-facing-{owner:?}"));
    after.owner = BehaviorOwner::Node(owner);
    after.phase = BehaviorPhase::AfterAnimation;
    let count = joints.len();
    scene.add_behavior(after, Face { camera, joints })?;
    Ok(count)
}

pub(super) fn installed_camera(scene: &Scene, owner: NodeHandle) -> Option<CameraFrame> {
    scene
        .behavior_instances()
        .find(|b| b.metadata().id == format!("wow-palette-facing-{owner:?}"))
        .and_then(|b| (b.logic() as &dyn std::any::Any).downcast_ref::<Face>())
        .map(|face| face.camera)
}

struct Restore {
    joints: Vec<NodeHandle>,
}
impl SceneLogic for Restore {
    fn update_context(&mut self, context: &mut BehaviorContext<'_>) -> BehaviorResult {
        for &joint in &self.joints {
            context.set_local_affine_override(joint, None);
        }
        Ok(())
    }
}
struct Face {
    camera: CameraFrame,
    joints: Vec<Joint>,
}
impl SceneLogic for Face {
    fn update_context(&mut self, context: &mut BehaviorContext<'_>) -> BehaviorResult {
        let camera = match self.camera {
            CameraFrame::Fixed(frame) => frame,
            CameraFrame::Node(node) => match context.world_transform(node) {
                Some(frame) => frame,
                None => return Ok(()),
            },
        };
        for joint in &self.joints {
            let Some(parent) = context.world_transform(joint.parent) else {
                continue;
            };
            let Some(root) = context.world_transform(joint.root) else {
                continue;
            };
            let Some(node) = context.scene().node(joint.node) else {
                continue;
            };
            let local = Affine3A::from_scale_rotation_translation(
                node.transform.scale,
                node.transform.rotation,
                node.transform.position,
            );
            if parent.matrix3.determinant().abs() < 1e-12 {
                continue;
            }
            let world = joint_world(
                parent, root, local, joint.bind, joint.arm, joint.kind, camera,
            );
            if world.is_finite() {
                context.set_local_affine_override(joint.node, Some(parent.inverse() * world));
            }
        }
        Ok(())
    }
}

fn joint_world(
    parent: Affine3A,
    root: Affine3A,
    local: Affine3A,
    bind: Vec3,
    arm: Option<ParentArm>,
    kind: Option<BillboardKind>,
    camera: Affine3A,
) -> Affine3A {
    let world = arm.map_or(parent, |arm| parent_arm_matrix(arm, parent, root, bind)) * local;
    let Some(kind) = kind else {
        return world;
    };
    let (scale, kept, position) = world.to_scale_rotation_translation();
    let view = camera.to_scale_rotation_translation().1;
    Affine3A::from_scale_rotation_translation(
        scale,
        billboard_basis(kind, kept, view * -Vec3::Z, view * Vec3::X, view * Vec3::Y),
        position,
    )
}

/// Source flags & 0x7 rewrite the parent before the billboard switch. The
/// pivot-preserving tail keeps parent motion while replacing only its basis.
fn parent_arm_matrix(arm: ParentArm, parent: Affine3A, root: Affine3A, pivot: Vec3) -> Affine3A {
    const UNIT_EPS: f32 = 1.0 / (1 << 22) as f32;
    const RATIO_EPS: f32 = 1e-5;
    let (p, r) = (parent.matrix3, root.matrix3);
    let per_axis = |f: &dyn Fn(usize) -> Vec3A| Mat3A::from_cols(f(0), f(1), f(2));
    let matrix3 = match arm.basis {
        ParentBasis::Keep => p,
        ParentBasis::UnitNormalize => per_axis(&|k| {
            let len = p.col(k).length();
            if len > UNIT_EPS {
                p.col(k) / len
            } else {
                p.col(k)
            }
        }),
        ParentBasis::RootDirection => per_axis(&|k| {
            let rl2 = r.col(k).length_squared();
            r.col(k)
                * if rl2 <= RATIO_EPS {
                    1.
                } else {
                    p.col(k).length() / rl2.sqrt()
                }
        }),
        ParentBasis::RootBasis => r,
    };
    Affine3A {
        matrix3,
        translation: if arm.ignore_translate {
            root.translation
        } else {
            parent.transform_point3a(pivot.into()) - matrix3 * Vec3A::from(pivot)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use myth::assets::{AssetServer, SceneExt};
    use myth::resources::Input;
    use myth_wow_assets::{
        publish_model_scoped, DecodedBone, DecodedBoneTrack, DecodedClip, DecodedModel,
    };

    fn assert_source_skin_streams(
        assets: &AssetServer,
        prefab: &myth::assets::Prefab,
        model: &DecodedModel,
    ) {
        for (batch, source) in model.meshes.iter().enumerate() {
            if source.billboard.is_some() {
                continue;
            }
            let node = &prefab.nodes[batch + 1];
            assert_eq!(node.skin_index, Some(0));
            let geometry = assets
                .geometries
                .get(node.mesh.as_ref().unwrap().geometry)
                .unwrap();
            for i in 0..source.positions.len() {
                assert_eq!(
                    geometry
                        .get_attribute("position")
                        .unwrap()
                        .read::<[f32; 3]>(i as u32),
                    Some(source.positions[i])
                );
                assert_eq!(
                    geometry
                        .get_attribute("joints")
                        .unwrap()
                        .read::<[u16; 4]>(i as u32),
                    Some(source.joints[i])
                );
                assert_eq!(
                    geometry
                        .get_attribute("weights")
                        .unwrap()
                        .read::<[f32; 4]>(i as u32),
                    Some(source.weights[i])
                );
            }
        }
        assert_eq!(prefab.skeletons[0].bone_indices.len(), model.bones.len());
    }

    fn weighted_triangle() -> DecodedModel {
        let mut model = DecodedModel::static_mesh(
            "weighted",
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0., 0., 1.]; 3],
            vec![[0., 0.]; 3],
            vec![0, 1, 2],
            vec![255; 4],
            [1, 1],
        )
        .unwrap();
        model.meshes[0].welded_billboard = true;
        model.meshes[0].joints = vec![[0, 1, 2, 0]; 3];
        model.meshes[0].weights = vec![[0.2, 0.5, 0.3, 0.]; 3];
        let bind = [Vec3::ZERO, Vec3::Y * 2., Vec3::X];
        model.bones = (0usize..3)
            .map(|i| DecodedBone {
                name: format!("m2_bone_{i}"),
                parent: i.checked_sub(1),
                translation: bind[i],
                inverse_bind: Mat4::IDENTITY,
                billboard: (i == 1).then_some(BillboardKind::Spherical),
                parent_arm: None,
            })
            .collect();
        model.clips = vec![DecodedClip {
            name: "run".into(),
            times: vec![0., 1.],
            events: vec![],
            bones: (0..3)
                .map(|i| DecodedBoneTrack {
                    translations: vec![bind[i], bind[i] + Vec3::Y * (i as f32 + 1.)],
                    rotations: vec![Quat::IDENTITY, Quat::from_rotation_z(0.3 * (i as f32 + 1.))],
                    scales: vec![Vec3::ONE; 2],
                })
                .collect(),
        }];
        model
    }

    #[test]
    fn welded_palette_tracks_animation_camera_and_descendants_without_touching_weights() {
        let assets = AssetServer::new();
        let model = weighted_triangle();
        let published = publish_model_scoped(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(published.handle).unwrap();
        assert_source_skin_streams(&assets, &prefab, &model);
        let mut scene = Scene::new();
        let owner = scene.instantiate(&prefab);
        scene.edit_node_transform(owner, |t| {
            t.scale = Vec3::new(1.7, 0.8, 2.1);
            t.rotation = Quat::from_rotation_y(0.4);
        });
        let camera = scene.add_node(Node::new());
        assert_eq!(super::super::attach(&mut scene, owner, camera).unwrap(), 1);
        scene.animation_mixers.get_mut(owner).unwrap().play("run");
        let body = scene.find_node_by_name("m2_bone_0").unwrap();
        let leaf = scene.find_node_by_name("m2_bone_1").unwrap();
        let child = scene.find_node_by_name("m2_bone_2").unwrap();
        let skeleton = scene.skeleton_pool.keys().next().unwrap();
        let mut last_vertex = None;
        for (dt, yaw) in [(0.2, 0.), (0., 0.), (0., 1.1), (0.3, 1.1), (0., -0.7)] {
            scene.edit_node_transform(camera, |t| t.rotation = Quat::from_rotation_y(yaw));
            scene.update(&Input::default(), dt);
            let parent = scene.world_transform(body).unwrap();
            let authored = scene.node(leaf).unwrap().transform;
            let local = Affine3A::from_scale_rotation_translation(
                authored.scale,
                authored.rotation,
                authored.position,
            );
            let expected = joint_world(
                parent,
                scene.world_transform(owner).unwrap(),
                local,
                Vec3::Y * 2.,
                None,
                Some(BillboardKind::Spherical),
                scene.world_transform(camera).unwrap(),
            );
            assert!(scene
                .world_transform(leaf)
                .unwrap()
                .abs_diff_eq(expected, 2e-5));
            let child_local = scene.node(child).unwrap().transform.local_matrix;
            assert!(scene
                .world_transform(child)
                .unwrap()
                .abs_diff_eq(expected * child_local, 2e-5));
            let matrices = scene.skeleton_pool[skeleton].joint_matrices.read();
            let model_inv = scene.world_transform(owner).unwrap().inverse();
            assert!(matrices[1].abs_diff_eq(Mat4::from(model_inv * expected), 2e-5));
            let point = Vec3::new(0.4, 0.7, -0.2);
            let blended = matrices[0].transform_point3(point) * 0.2
                + matrices[1].transform_point3(point) * 0.5
                + matrices[2].transform_point3(point) * 0.3;
            assert!(blended.is_finite());
            if let Some(last) = last_vertex {
                if dt == 0. && yaw == 0. {
                    assert!(
                        blended.abs_diff_eq(last, 2e-5),
                        "stationary source pose drifted"
                    );
                } else {
                    assert!(
                        !blended.abs_diff_eq(last, 1e-4),
                        "camera/animation did not reach the skin palette"
                    );
                }
            }
            last_vertex = Some(blended);
            assert!(
                (authored.position.y
                    - (2.
                        + scene
                            .animation_mixers
                            .get(owner)
                            .unwrap()
                            .get_action("run")
                            .unwrap()
                            .time
                            * 2.))
                    .abs()
                    < 1e-5
            );
        }
        assert_source_skin_streams(&assets, &prefab, &model);
    }

    #[test]
    fn parent_arms_keep_the_authored_pivot_and_source_basis_rules() {
        let parent = Affine3A::from_scale_rotation_translation(
            Vec3::new(2., 3., 4.),
            Quat::from_rotation_y(0.8),
            Vec3::new(4., 5., 6.),
        );
        let root = Affine3A::from_scale_rotation_translation(
            Vec3::splat(0.7),
            Quat::from_rotation_z(0.3),
            Vec3::new(-1., 2., 3.),
        );
        let pivot = Vec3::new(0.5, 1.2, -0.7);
        for flags in 1..8 {
            let arm = ParentArm::from_bone_flags(flags).unwrap();
            let frame = parent_arm_matrix(arm, parent, root, pivot);
            if arm.ignore_translate {
                assert!(frame.translation.abs_diff_eq(root.translation, 1e-5));
            } else {
                assert!(frame
                    .transform_point3(pivot)
                    .abs_diff_eq(parent.transform_point3(pivot), 1e-5));
            }
            for k in 0..3 {
                let axis = frame.matrix3.col(k);
                let expected = match arm.basis {
                    ParentBasis::Keep => parent.matrix3.col(k),
                    ParentBasis::UnitNormalize => parent.matrix3.col(k).normalize(),
                    ParentBasis::RootDirection => {
                        root.matrix3.col(k).normalize() * parent.matrix3.col(k).length()
                    }
                    ParentBasis::RootBasis => root.matrix3.col(k),
                };
                assert!(axis.abs_diff_eq(expected, 1e-5));
            }
        }
    }

    #[test]
    fn parent_arm_only_palette_keeps_shear_animation_and_descendant_skinning() {
        let assets = AssetServer::new();
        let mut model = weighted_triangle();
        model.meshes[0].welded_billboard = false;
        model.bones[1].billboard = None;
        model.bones[1].parent_arm = ParentArm::from_bone_flags(2);
        model.clips[0].bones[0].scales = vec![Vec3::new(2., 0.7, 1.3); 2];
        let published = publish_model_scoped(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(published.handle).unwrap();
        assert_source_skin_streams(&assets, &prefab, &model);
        let mut scene = Scene::new();
        let owner = scene.instantiate(&prefab);
        let camera = scene.add_node(Node::new());
        assert_eq!(super::super::attach(&mut scene, owner, camera).unwrap(), 1);
        scene.animation_mixers.get_mut(owner).unwrap().play("run");
        let body = scene.find_node_by_name("m2_bone_0").unwrap();
        let arm = scene.find_node_by_name("m2_bone_1").unwrap();
        let child = scene.find_node_by_name("m2_bone_2").unwrap();
        let skeleton = scene.skeleton_pool.keys().next().unwrap();
        let mut previous = None;
        for (dt, yaw) in [(0.2, 0.), (0., 1.2), (0.3, -0.6), (0., 0.4)] {
            scene.edit_node_transform(camera, |t| t.rotation = Quat::from_rotation_y(yaw));
            scene.update(&Input::default(), dt);
            let parent = scene.world_transform(body).unwrap();
            let authored = scene.node(arm).unwrap().transform;
            let local = Affine3A::from_scale_rotation_translation(
                authored.scale,
                authored.rotation,
                authored.position,
            );
            let expected = parent_arm_matrix(
                model.bones[1].parent_arm.unwrap(),
                parent,
                scene.world_transform(owner).unwrap(),
                model.bones[1].translation,
            ) * local;
            let exact_local = parent.inverse() * expected;
            let (scale, rotation, translation) = exact_local.to_scale_rotation_translation();
            let lossy = Affine3A::from_scale_rotation_translation(scale, rotation, translation);
            assert!(
                !lossy.abs_diff_eq(exact_local, 0.002),
                "fixture must require real shear"
            );
            assert!(scene
                .world_transform(arm)
                .unwrap()
                .abs_diff_eq(expected, 2e-5));
            assert!(authored
                .local_affine_override()
                .unwrap()
                .abs_diff_eq(exact_local, 2e-5));
            let child_expected = expected * scene.node(child).unwrap().transform.local_matrix;
            assert!(scene
                .world_transform(child)
                .unwrap()
                .abs_diff_eq(child_expected, 2e-5));
            let matrices = scene.skeleton_pool[skeleton].joint_matrices.read();
            assert!(matrices[1].abs_diff_eq(Mat4::from(expected), 2e-5));
            assert!(matrices[2].abs_diff_eq(Mat4::from(child_expected), 2e-5));
            if dt == 0. {
                assert!(
                    expected.abs_diff_eq(previous.unwrap(), 2e-5),
                    "nonbillboard followed camera or drifted"
                );
            }
            previous = Some(expected);
            let elapsed = scene
                .animation_mixers
                .get(owner)
                .unwrap()
                .get_action("run")
                .unwrap()
                .time;
            assert!((authored.position.y - (2. + elapsed * 2.)).abs() < 1e-5);
            assert!(scene.behavior_diagnostics().is_empty());
        }
        assert_source_skin_streams(&assets, &prefab, &model);
    }

    #[test]
    #[ignore = "requires installed read-only AzerothSurvivors MPQ Data"]
    fn installed_lasher_preserves_parent_arm_only_affine_palette() {
        let data = std::env::var_os("WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let source = myth_wow_assets::WowSource::open(&data).unwrap();
        let model = source.actor("enemy_1204").unwrap();
        assert_eq!(model.metadata["source_m2"], r"Creature\Lasher\Lasher.m2");
        assert!(model.bones.iter().all(|bone| bone.billboard.is_none()));
        assert!(model.bones.iter().any(|bone| bone.parent_arm.is_some()));
        for clip in model.metadata["validation"]["animations"]
            .as_array()
            .unwrap()
        {
            assert!(clip["max_trs_reconstruction_residual"].as_f64().unwrap() < 0.002);
        }
        let assets = AssetServer::new();
        let published = publish_model_scoped(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(published.handle).unwrap();
        assert_source_skin_streams(&assets, &prefab, &model);
        let mut scene = Scene::new();
        let owner = scene.instantiate(&prefab);
        let camera = scene.add_node(Node::new());
        assert!(super::super::attach(&mut scene, owner, camera).unwrap() > 0);
        let skeleton = scene.skeleton_pool.keys().next().unwrap();
        for clip in &model.clips {
            scene
                .animation_mixers
                .get_mut(owner)
                .unwrap()
                .play(&clip.name);
            for _ in 0..12 {
                scene.update(&Input::default(), clip.times.last().unwrap() / 13.);
                for bone in model.bones.iter().filter(|bone| bone.parent_arm.is_some()) {
                    let node = scene.find_node_by_name(&bone.name).unwrap();
                    assert!(scene
                        .node(node)
                        .unwrap()
                        .transform
                        .local_affine_override()
                        .is_some());
                    assert!(scene.world_transform(node).unwrap().is_finite());
                }
                assert!(scene.skeleton_pool[skeleton]
                    .joint_matrices
                    .read()
                    .iter()
                    .all(|m| m.is_finite()));
                assert!(scene.behavior_diagnostics().is_empty());
            }
        }
        assert_source_skin_streams(&assets, &prefab, &model);
    }

    #[test]
    #[ignore = "requires installed read-only AzerothSurvivors MPQ Data"]
    fn installed_treant_keeps_welded_skin_and_faces_the_camera_during_source_animation() {
        let data = std::env::var_os("WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let source = myth_wow_assets::WowSource::open(&data).unwrap();
        let model = source.actor("display_2078").unwrap();
        assert!(model.meshes.iter().any(|mesh| mesh.welded_billboard));
        assert!(model.bones.iter().any(|bone| bone.billboard.is_some()));
        let assets = AssetServer::new();
        let published = publish_model_scoped(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(published.handle).unwrap();
        assert_source_skin_streams(&assets, &prefab, &model);
        let mut scene = Scene::new();
        let owner = scene.instantiate(&prefab);
        let camera = scene.add_node(Node::new());
        assert!(super::super::attach(&mut scene, owner, camera).unwrap() > 0);
        let clip = model
            .clips
            .iter()
            .find(|clip| clip.name == "run")
            .unwrap_or(&model.clips[0]);
        scene
            .animation_mixers
            .get_mut(owner)
            .unwrap()
            .play(&clip.name);
        for frame in 0..24 {
            scene.edit_node_transform(camera, |t| {
                t.rotation = Quat::from_euler(EulerRot::YXZ, frame as f32 * 0.19, -0.3, 0.)
            });
            scene.update(&Input::default(), if frame < 2 { 0. } else { 1. / 30. });
            for bone in model.bones.iter().filter(|bone| bone.billboard.is_some()) {
                let node = scene.find_node_by_name(&bone.name).unwrap();
                let transform = &scene.node(node).unwrap().transform;
                assert!(transform.local_affine_override().is_some());
                let world = scene.world_transform(node).unwrap();
                assert!(world.is_finite());
                if bone.billboard == Some(BillboardKind::Spherical) {
                    let rotation = world.to_scale_rotation_translation().1;
                    let camera_rot = scene.node(camera).unwrap().transform.rotation;
                    assert!((rotation * -Vec3::Z).abs_diff_eq(camera_rot * Vec3::Z, 3e-4));
                }
            }
            assert!(scene.behavior_diagnostics().is_empty());
        }
        assert_source_skin_streams(&assets, &prefab, &model);
        eprintln!(
            "Treant source palette: {} bones, {} welded batches, clip {}",
            model.bones.len(),
            model.meshes.iter().filter(|m| m.welded_billboard).count(),
            clip.name
        );
    }
}
