//! Hover picking shares the existing creature pick bounds and terrain visibility.
//! Chest bounds/pose are the exact imported ones used by WorldMarkers.
use super::*;
use survivors_core::LootKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldHover {
    Enemy(u64),
    Loot(u64),
}

impl WowWorld {
    fn pick_ray(&self, engine: &Engine, pixel: [f32; 2], size: (u32, u32)) -> Option<(Vec3, Vec3)> {
        let (eye, _, vp) = self.view_frame(engine);
        screen_ray(eye, vp, pixel, size)
    }

    pub(super) fn pick_enemy_hit(
        &self,
        engine: &Engine,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<(u64, f32)> {
        let (eye, direction) = self.pick_ray(engine, pixel, size)?;
        let mut hits = Vec::new();
        for (&id, actor) in &self.enemies {
            let model = &self.package.manifest["models"][&actor.role];
            let Some((min, max)) = model_pick_bounds(model) else {
                continue;
            };
            let inverse = Mat4::from_scale_rotation_translation(
                Vec3::splat(actor.scale),
                Quat::from_rotation_y(actor.facing),
                actor.position,
            )
            .inverse();
            if let Some(distance) = ray_box(
                inverse.transform_point3(eye),
                inverse.transform_vector3(direction),
                min,
                max,
            ) {
                hits.push((id, distance));
            }
        }
        hits.sort_by(|a, b| a.1.total_cmp(&b.1));
        hits.into_iter()
            .find(|(_, distance)| self.pick_visible(eye, direction, *distance))
    }

    fn pick_visible(&self, eye: Vec3, direction: Vec3, distance: f32) -> bool {
        terrain_visible(eye, direction, distance, |p| self.package.ground.sample(p))
    }

    pub(crate) fn hover_object(
        &self,
        engine: &Engine,
        snapshot: &Snapshot,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<WorldHover> {
        let (eye, direction) = self.pick_ray(engine, pixel, size)?;
        let mut hit = self
            .pick_enemy_hit(engine, pixel, size)
            .filter(|(id, _)| snapshot.enemies.iter().any(|e| e.id == *id && e.hp > 0.))
            .map(|(id, distance)| (WorldHover::Enemy(id), distance));
        let chest = &self.package.manifest["pickups"]["cache"];
        let xyz = |key: &str| -> Option<Vec3> {
            let bounds = &chest["bounds"][key];
            Some(Vec3::new(
                bounds[0].as_f64()? as f32,
                bounds[1].as_f64()? as f32,
                bounds[2].as_f64()? as f32,
            ))
        };
        let (Some(min), Some(max)) = (xyz("min"), xyz("max")) else {
            return hit.map(|h| h.0);
        };
        for loot in &snapshot.loot.pickups {
            if loot.kind == LootKind::Gold {
                continue;
            }
            let position = Vec3::new(
                loot.position.x,
                self.ground(loot.position) - min.y,
                loot.position.z,
            );
            let Some(distance) = ray_box(eye - position, direction, min, max) else {
                continue;
            };
            if hit.is_some_and(|h| h.1 <= distance) {
                continue;
            }
            let visible = self.pick_visible(eye, direction, distance);
            if visible {
                hit = Some((WorldHover::Loot(loot.id), distance));
            }
        }
        hit.map(|h| h.0)
    }
}

fn terrain_visible(
    eye: Vec3,
    direction: Vec3,
    distance: f32,
    ground: impl Fn(CoreVec2) -> Option<f32>,
) -> bool {
    (1..(distance * 2.).ceil() as usize).all(|step| {
        let p = eye + direction * (step as f32 * 0.5);
        // A real ADT hole is empty space. The visual-placement fallback fills
        // absent samples for props; it must not invent a picking occluder.
        ground(CoreVec2::new(p.x, p.z)).is_none_or(|height| p.y + 0.1 >= height)
    })
}

/// The camera pose and projection must belong to the same frame. Both native
/// click and continuously evaluated hover use this one physical-pixel ray.
fn screen_ray(eye: Vec3, vp: Mat4, pixel: [f32; 2], size: (u32, u32)) -> Option<(Vec3, Vec3)> {
    if size.0 == 0
        || size.1 == 0
        || !eye.is_finite()
        || !vp.is_finite()
        || !pixel.iter().all(|v| v.is_finite())
        || pixel[0] < 0.
        || pixel[1] < 0.
        || pixel[0] > size.0 as f32
        || pixel[1] > size.1 as f32
    {
        return None;
    }
    let h = vp.inverse()
        * Vec4::new(
            pixel[0] / size.0 as f32 * 2. - 1.,
            1. - pixel[1] / size.1 as f32 * 2.,
            0.5,
            1.,
        );
    if !h.is_finite() || h.w.abs() < 1e-8 {
        return None;
    }
    Some((eye, (h.truncate() / h.w - eye).try_normalize()?))
}

/// The import's idle box alone omits limbs that extend during the running and
/// attacking poses. Keep its grounded bounds, union the exported geometry box.
/// This is a conservative box adapter, not benilla's CPU-skinned triangle pick.
fn model_pick_bounds(model: &Value) -> Option<(Vec3, Vec3)> {
    let read = |key: &str| -> Option<(Vec3, Vec3)> {
        Some((
            Vec3::from(array3(&model[key]["min"])?),
            Vec3::from(array3(&model[key]["max"])?),
        ))
    };
    match (read("idle_bounds"), read("bounds")) {
        (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
        (a, b) => a.or(b),
    }
}

fn ray_box(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    if !origin.is_finite()
        || !direction.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || min.cmpgt(max).any()
    {
        return None;
    }
    let mut near: f32 = 0.;
    let mut far = f32::INFINITY;
    for i in 0..3 {
        if direction[i].abs() < 1e-6 {
            if origin[i] < min[i] || origin[i] > max[i] {
                return None;
            }
        } else {
            let a = (min[i] - origin[i]) / direction[i];
            let b = (max[i] - origin[i]) / direction[i];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    (far >= near && near.is_finite()).then_some(near)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_terrain_blocks_but_missing_adt_does_not_invent_an_occluder() {
        let eye = Vec3::new(0., 2., 0.);
        assert!(terrain_visible(eye, Vec3::Z, 5., |_| None));
        assert!(terrain_visible(eye, Vec3::Z, 5., |_| Some(0.)));
        assert!(!terrain_visible(eye, Vec3::Z, 5., |p| if p.z > 2. {
            Some(3.)
        } else {
            None
        }));
    }
    #[test]
    fn moving_camera_ray_uses_the_same_pose_as_unprojection() {
        let mut camera = Camera::new_perspective(55., 16. / 9., 0.05);
        let previous_eye = Vec3::new(0., 4., 12.);
        let previous_target = Vec3::ZERO;
        let previous =
            Affine3A::from_mat4(Mat4::look_at_rh(previous_eye, previous_target, Vec3::Y).inverse());
        camera.update_view_projection(&previous);
        let old_vp = camera.unjittered_view_projection_matrix();
        let size = (1920, 1080);
        // A held movement key advances the follow camera every frame; orbit
        // auto-recentering also changes yaw while the pointer can stay still.
        for i in 1..=120 {
            let offset = i as f32 / 120.;
            let eye = previous_eye + Vec3::new(offset * 1.2, 0., -offset * 2.);
            let target = previous_target + Vec3::new(offset * 0.4, 0., -offset * 2.);
            let world = Affine3A::from_mat4(Mat4::look_at_rh(eye, target, Vec3::Y).inverse());
            let vp = camera.unjittered_view_projection_for_world(&world).unwrap();
            let hit = target + Vec3::new(1., 1., -5.);
            let projected = vp * hit.extend(1.);
            let ndc = projected.truncate() / projected.w;
            let pixel = [
                (ndc.x + 1.) * size.0 as f32 * 0.5,
                (1. - ndc.y) * size.1 as f32 * 0.5,
            ];
            let (origin, direction) = screen_ray(eye, vp, pixel, size).unwrap();
            assert!(
                (hit - origin).cross(direction).length() < 0.002,
                "frame {i}"
            );
            assert!(ray_box(
                origin,
                direction,
                hit - Vec3::splat(0.3),
                hit + Vec3::splat(0.3)
            )
            .is_some());
            if i == 120 {
                let (_, wrong) = screen_ray(eye, old_vp, pixel, size).unwrap();
                assert!(
                    ray_box(eye, wrong, hit - Vec3::splat(0.3), hit + Vec3::splat(0.3)).is_none(),
                    "negative control must reproduce the stale-VP moving-camera miss"
                );
            }
        }
    }

    #[test]
    fn posed_and_exported_bounds_are_both_admitted() {
        let model = json!({"idle_bounds":{"min":[-0.5,0.,-0.3],"max":[0.5,2.,0.3]},"bounds":{"min":[-1.,-0.1,-0.8],"max":[1.,1.9,0.8]}});
        let (min, max) = model_pick_bounds(&model).unwrap();
        assert_eq!(min, Vec3::new(-1., -0.1, -0.8));
        assert_eq!(max, Vec3::new(1., 2., 0.8));
        assert!(screen_ray(Vec3::ZERO, Mat4::IDENTITY, [-1., 4.], (100, 100)).is_none());
    }
    #[test]
    fn chest_bounds_reject_parallel_miss_and_behind_camera() {
        let min = Vec3::splat(-1.);
        let max = Vec3::splat(1.);
        assert_eq!(ray_box(Vec3::new(0., 0., 5.), -Vec3::Z, min, max), Some(4.));
        assert_eq!(ray_box(Vec3::new(2., 0., 5.), -Vec3::Z, min, max), None);
        assert_eq!(ray_box(Vec3::new(0., 0., 5.), Vec3::Z, min, max), None);
        assert_eq!(ray_box(Vec3::splat(f32::NAN), -Vec3::Z, min, max), None);
        assert_eq!(ray_box(Vec3::ZERO, -Vec3::Z, max, min), None);
    }
}
