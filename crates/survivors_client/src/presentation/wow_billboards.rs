//! Source M2 cards and welded skin palettes face the current camera.
//! Facing law adapted from pinned benilla-world/src/billboard.rs::billboard_basis.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Cards are detached from skinning by the native builder and keep a source bone
//! handle. This does not rotate the actor body or introduce another animation clock.
use anyhow::{Context, Result};
use benilla_formats::BillboardKind;
use myth::prelude::*;
use myth::scene::{
    BehaviorContext, BehaviorMetadata, BehaviorOwner, BehaviorPhase, BehaviorResult,
};
mod palette;

#[derive(Clone, Copy)]
pub(crate) enum CameraFrame {
    Node(NodeHandle),
    Fixed(Affine3A),
}

impl CameraFrame {
    pub(crate) fn world(self, scene: &Scene) -> Option<Affine3A> {
        match self {
            Self::Node(node) => scene.world_transform(node),
            Self::Fixed(frame) => Some(frame),
        }
    }
}

pub(crate) fn installed_camera(scene: &Scene, root: NodeHandle) -> Option<CameraFrame> {
    palette::installed_camera(scene, root).or_else(|| {
        scene
            .behavior_instances()
            .find(|b| b.metadata().id == format!("wow-billboards-{root:?}"))
            .and_then(|b| (b.logic() as &dyn std::any::Any).downcast_ref::<FaceCards>())
            .map(|face| face.camera)
    })
}

struct Card {
    node: NodeHandle,
    parent: NodeHandle,
    bone: NodeHandle,
    kind: BillboardKind,
}

/// Call once after instantiating an actor prefab. Models without cards are a no-op.
pub(crate) fn attach(scene: &mut Scene, root: NodeHandle, camera: NodeHandle) -> Result<usize> {
    attach_inner(scene, root, CameraFrame::Node(camera))
}

/// Portrait cameras do not own a scene node; pass the same world frame used by
/// Camera::update_view_projection so offscreen cards use the portrait's camera.
pub(crate) fn attach_fixed(
    scene: &mut Scene,
    root: NodeHandle,
    camera_world: Affine3A,
) -> Result<usize> {
    attach_inner(scene, root, CameraFrame::Fixed(camera_world))
}

/// A source pose mixer already evaluates parent-frame flags after torso
/// blending. Transfer this rig's palette ownership instead of applying the
/// same flags twice. Camera-facing cards remain independently installed.
pub(crate) fn claim_source_pose_palette(scene: &mut Scene, root: NodeHandle) -> Result<()> {
    let camera = installed_camera(scene, root);
    scene.remove_behavior(&format!("wow-palette-source-{root:?}"));
    scene.remove_behavior(&format!("wow-palette-facing-{root:?}"));
    // If installed before the torso mixer, reinstall surviving equipment/card
    // writers after it. Otherwise a camera-facing item uses last frame's hand.
    if let Some(camera) = camera {
        scene.remove_behavior(&format!("wow-billboards-{root:?}"));
        attach_inner(scene, root, camera)?;
    }
    Ok(())
}

fn attach_inner(scene: &mut Scene, root: NodeHandle, camera: CameraFrame) -> Result<usize> {
    // The torso mixer owns body palette writes, including facing. Pass it the
    // same live camera instead of installing a second writer for those bones.
    crate::presentation::wow_actor_pose::bind_billboard_camera(scene, root, camera);
    let mut pending = vec![root];
    let mut nodes = Vec::new();
    while let Some(node) = pending.pop() {
        if let Some(view) = scene.node(node) {
            pending.extend_from_slice(view.children());
            nodes.push(node);
        }
    }
    let mut cards = Vec::new();
    for &node in &nodes {
        let Some(name) = scene
            .name(node)
            .and_then(|name| name.strip_prefix("wow_billboard_"))
        else {
            continue;
        };
        let mut parts = name.split('_');
        let kind = match parts.next() {
            Some("Spherical") => BillboardKind::Spherical,
            Some("LockX") => BillboardKind::LockX,
            Some("LockY") => BillboardKind::LockY,
            Some("LockZ") => BillboardKind::LockZ,
            _ => anyhow::bail!("unknown source billboard kind in {name}"),
        };
        let index: usize = parts
            .next()
            .context("billboard source bone missing")?
            .parse()?;
        let bone_name = format!("m2_bone_{index}");
        let bone = nodes
            .iter()
            .copied()
            .find(|&node| scene.name(node) == Some(bone_name.as_str()))
            .context("billboard source bone not instantiated")?;
        let parent = scene
            .node(node)
            .and_then(|node| node.parent())
            .context("billboard model root missing")?;
        cards.push(Card {
            node,
            parent,
            bone,
            kind,
        });
    }
    let palette_count = palette::attach(scene, root, camera, &nodes)?;
    let count = cards.len();
    if count != 0 {
        let mut metadata = BehaviorMetadata::new(format!("wow-billboards-{root:?}"));
        metadata.owner = BehaviorOwner::Node(root);
        metadata.phase = BehaviorPhase::AfterAnimation;
        scene.add_behavior(metadata, FaceCards { camera, cards })?;
    }
    Ok(count + palette_count)
}

struct FaceCards {
    camera: CameraFrame,
    cards: Vec<Card>,
}

impl SceneLogic for FaceCards {
    fn update_context(&mut self, context: &mut BehaviorContext<'_>) -> BehaviorResult {
        let camera = match self.camera {
            CameraFrame::Node(node) => match context.world_transform(node) {
                Some(frame) => frame,
                None => return Ok(()),
            },
            CameraFrame::Fixed(frame) => frame,
        };
        // Read via BehaviorContext: these matrices include this frame's animation
        // and camera edits, so moving actors never use a stale pivot or facing.
        for card in &self.cards {
            let Some(parent) = context.world_transform(card.parent) else {
                continue;
            };
            let Some(bone) = context.world_transform(card.bone) else {
                continue;
            };
            let Some((position, rotation, scale)) = local_card(parent, bone, camera, card.kind)
            else {
                continue;
            };
            context.edit_transform(card.node, |transform| {
                transform.position = position;
                transform.rotation = rotation;
                transform.scale = scale;
            });
        }
        Ok(())
    }
}

fn local_card(
    parent: Affine3A,
    bone: Affine3A,
    camera: Affine3A,
    kind: BillboardKind,
) -> Option<(Vec3, Quat, Vec3)> {
    let (scale, kept, position) = bone.to_scale_rotation_translation();
    if scale.min_element() <= 1e-8
        || !scale.is_finite()
        || parent.matrix3.determinant().abs() <= 1e-12
    {
        return None;
    }
    let (_, view, _) = camera.to_scale_rotation_translation();
    let facing = billboard_basis(kind, kept, view * -Vec3::Z, view * Vec3::X, view * Vec3::Y);
    let local =
        parent.inverse() * Affine3A::from_scale_rotation_translation(scale, facing, position);
    let (scale, rotation, position) = local.to_scale_rotation_translation();
    (scale.is_finite() && rotation.is_finite() && position.is_finite()).then_some((
        position,
        rotation.normalize(),
        scale,
    ))
}

pub(crate) fn billboard_basis(
    kind: BillboardKind,
    kept: Quat,
    fwd: Vec3,
    right: Vec3,
    up: Vec3,
) -> Quat {
    let (bx, by, bz) = match kind {
        BillboardKind::Spherical => (-fwd, right, up),
        BillboardKind::LockZ => {
            let bz = (kept * Vec3::Y).normalize_or(Vec3::Y);
            let by = fwd.cross(bz).try_normalize().unwrap_or(right);
            (by.cross(bz), by, bz)
        }
        BillboardKind::LockX => {
            let bx = (kept * -Vec3::Z).normalize_or(-fwd);
            let bz = fwd.cross(bx).try_normalize().unwrap_or(up);
            (bx, bz.cross(bx), bz)
        }
        BillboardKind::LockY => {
            let by = (kept * -Vec3::X).normalize_or(right);
            let bx = fwd.cross(by).try_normalize().unwrap_or(-fwd);
            (bx, by, bx.cross(by))
        }
    };
    Quat::from_mat3(&Mat3::from_cols(-by, bz, -bx)).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_animated_pivot_keeps_source_scale_and_camera_facing() {
        for t in [0.0, 0.3, 1.7, 3.1] {
            let parent = Affine3A::from_scale_rotation_translation(
                Vec3::splat(2.1),
                Quat::from_rotation_y(t),
                Vec3::new(10., 3., -7.),
            );
            let bone = parent
                * Affine3A::from_scale_rotation_translation(
                    Vec3::new(0.7, 0.8, 0.9),
                    Quat::from_rotation_z(0.2),
                    Vec3::new(0.1, 1.8 + t, 0.2),
                );
            let camera = Affine3A::from_rotation_translation(
                Quat::from_euler(EulerRot::YXZ, t + 0.6, -0.3, 0.),
                Vec3::new(3., 9., 6.),
            );
            let (p, r, s) = local_card(parent, bone, camera, BillboardKind::Spherical).unwrap();
            let world = parent * Affine3A::from_scale_rotation_translation(s, r, p);
            assert!(Vec3::from(world.translation).abs_diff_eq(Vec3::from(bone.translation), 1e-5));
            let (actual_scale, rot, _) = world.to_scale_rotation_translation();
            assert!(actual_scale.abs_diff_eq(bone.to_scale_rotation_translation().0, 1e-5));
            let camera_rot = camera.to_scale_rotation_translation().1;
            assert!((rot * -Vec3::Z).abs_diff_eq(camera_rot * Vec3::Z, 1e-5));
        }
    }

    #[test]
    fn cylindrical_card_keeps_authored_vertical() {
        let kept = Quat::from_rotation_z(0.25);
        let basis = billboard_basis(
            BillboardKind::LockZ,
            kept,
            Vec3::new(0.3, -0.4, -0.8).normalize(),
            Vec3::X,
            Vec3::Y,
        );
        assert!((basis * Vec3::Y).abs_diff_eq(kept * Vec3::Y, 1e-5));
    }
}
