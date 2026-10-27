//! Circular battlefield beacons recovered from original SHA0258b8a4:
//! 0x14591b715..0x14591b8a7, GO entry9013/display4831 at 0x147330008.
//! Positions only; the original M2 supplies the light, animation and particles.
use survivors_core::{Arena, Vec2};

pub const DISPLAY_ID: u32 = 4831;

pub fn positions(arena: &Arena) -> Vec<Vec2> {
    let Some(radius) = arena
        .battlefield_radius
        .filter(|r| r.is_finite() && *r > 0.)
    else {
        return Vec::new();
    };
    // Match the actual return threshold, not the nominal spawning radius.
    let radius = radius + 10.;
    let count = (std::f32::consts::TAU * radius / 12.).ceil() as usize;
    (0..count)
        .map(|i| {
            let angle = i as f32 * std::f32::consts::TAU / count as f32;
            // Source WoW XY -> Myth XZ: (-y, -x), relative to zone centre.
            Vec2::new(-angle.sin() * radius, -angle.cos() * radius)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elwynn_beacons_mark_the_real_return_threshold_without_duplicate_seam() {
        let mut arena = Arena {
            half_size: 140.,
            battlefield_radius: Some(120.),
            obstacles: vec![],
        };
        let points = positions(&arena);
        assert_eq!(points.len(), 69);
        assert_eq!(points[0], Vec2::new(0., -130.));
        for (i, p) in points.iter().enumerate() {
            assert!((p.length() - 130.).abs() < 0.0001);
            let separation = p.distance(points[(i + 1) % points.len()]);
            assert!(separation > 11. && separation <= 12.);
        }
        arena.battlefield_radius = None;
        assert!(positions(&arena).is_empty());
    }

    #[test]
    fn every_source_zone_uses_its_own_return_boundary() {
        for region in survivors_core::RegionId::ALL {
            let config = survivors_core::Config::for_content(survivors_core::ClassId::Mage, region);
            let points = positions(&Arena {
                half_size: config.arena_half_size,
                battlefield_radius: config.battlefield_radius,
                obstacles: config.obstacles,
            });
            let boundary = region.battlefield_radius() + 10.;
            assert_eq!(
                points.len(),
                (std::f32::consts::TAU * boundary / 12.).ceil() as usize
            );
            for (i, p) in points.iter().enumerate() {
                assert!((p.length() - boundary).abs() < 0.001, "{}", region.key());
                let next = points[(i + 1) % points.len()];
                assert!(p.distance(next) > 0. && p.distance(next) <= 12.001);
            }
        }
    }
}
