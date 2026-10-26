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
    pub(crate) fn hover_object(
        &self,
        engine: &Engine,
        snapshot: &Snapshot,
        pixel: [f32; 2],
        size: (u32, u32),
    ) -> Option<WorldHover> {
        if size.0 == 0 || size.1 == 0 || !pixel.iter().all(|v| v.is_finite()) {
            return None;
        }
        let (eye, _, vp) = self.view_frame(engine);
        let h = vp.inverse()
            * Vec4::new(
                pixel[0] / size.0 as f32 * 2. - 1.,
                1. - pixel[1] / size.1 as f32 * 2.,
                0.5,
                1.,
            );
        let direction = (h.truncate() / h.w - eye).normalize_or_zero();
        if !direction.is_finite() || direction.length_squared() == 0. {
            return None;
        }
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
            let visible = (1..distance.ceil() as usize).all(|step| {
                let p = eye + direction * step as f32;
                p.y + 0.1 >= self.ground(CoreVec2::new(p.x, p.z))
            });
            if visible {
                hit = Some((WorldHover::Loot(loot.id), distance));
            }
        }
        hit.map(|h| h.0)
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
