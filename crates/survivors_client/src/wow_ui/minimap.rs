//! North-up outdoor grid and authored WMO interior minimaps from pinned benilla.
//! WoW +X is north/up; +Y is west/left. Myth local +X/+Z is east/south.
use survivors_core::Vec2;
mod interior;
#[cfg(test)]
mod probe;
pub(super) use interior::Interior;

pub(super) fn outdoor_key(map: &str, x: u32, y: u32) -> String {
    format!("{}\\map{x}_{y}.blp", map.to_ascii_lowercase())
}

pub const TILE_YARDS: f32 = 1600. / 3.;

pub fn wow_position(origin: [f32; 2], local: Vec2) -> [f32; 2] {
    [origin[0] - local.z, origin[1] - local.x]
}

pub fn grid(world: [f32; 2]) -> [f32; 2] {
    [32. - world[1] / TILE_YARDS, 32. - world[0] / TILE_YARDS]
}

pub fn tiles(world: [f32; 2], radius: f32) -> Vec<(u32, u32)> {
    let nw = grid([world[0] + radius, world[1] + radius]);
    let se = grid([world[0] - radius, world[1] - radius]);
    let cell = |value: f32| value.floor().clamp(0., 63.) as u32;
    let mut result = Vec::new();
    for y in cell(nw[1])..=cell(se[1]) {
        for x in cell(nw[0])..=cell(se[0]) {
            result.push((x, y));
        }
    }
    result
}

pub fn arrow_direction(myth_yaw: f32) -> [f32; 2] {
    [-myth_yaw.sin(), -myth_yaw.cos()]
}

#[cfg(test)]
mod tests {
    use super::*;
    const ORIGIN: [f32; 2] = [-9396., -633.];
    #[test]
    fn tile_namespace_includes_actual_map_and_normalizes_case() {
        assert_ne!(
            outdoor_key("Azeroth", 32, 32),
            outdoor_key("PVPZone03", 32, 32)
        );
        assert_ne!(
            outdoor_key("PVPZone03", 32, 32),
            outdoor_key("Kalimdor", 32, 32)
        );
        assert_eq!(
            outdoor_key("PVPZone03", 32, 32),
            outdoor_key("pvpzone03", 32, 32)
        );
    }
    #[test]
    fn current_spawn_loads_real_33_49_tile_at_every_original_zoom() {
        for zoom in 0..6 {
            let radius = benilla_ui::widget::minimap_radius_yd(zoom, 3, false);
            assert!(tiles(ORIGIN, radius).contains(&(33, 49)));
            for local in [
                Vec2::new(-130., 0.),
                Vec2::new(130., 0.),
                Vec2::new(0., -130.),
                Vec2::new(0., 130.),
            ] {
                let world = wow_position(ORIGIN, local);
                let at = grid(world);
                assert!(
                    tiles(world, radius).contains(&(at[0].floor() as u32, at[1].floor() as u32))
                );
            }
        }
    }
    #[test]
    fn cardinal_positions_and_heading_follow_north_up_source_axes() {
        let center = grid(ORIGIN);
        for (local, expected) in [
            (Vec2::new(100., 0.), [1., 0.]),
            (Vec2::new(-100., 0.), [-1., 0.]),
            (Vec2::new(0., 100.), [0., 1.]),
            (Vec2::new(0., -100.), [0., -1.]),
        ] {
            let at = grid(wow_position(ORIGIN, local));
            let d = [
                (at[0] - center[0]) * TILE_YARDS,
                (at[1] - center[1]) * TILE_YARDS,
            ];
            assert!((d[0] - 100. * expected[0]).abs() < 0.003);
            assert!((d[1] - 100. * expected[1]).abs() < 0.003);
        }
        for (yaw, expected) in [
            (0., [0., -1.]),
            (std::f32::consts::FRAC_PI_2, [-1., 0.]),
            (std::f32::consts::PI, [0., 1.]),
            (-std::f32::consts::FRAC_PI_2, [1., 0.]),
        ] {
            let d = arrow_direction(yaw);
            assert!((d[0] - expected[0]).abs() < 1e-6 && (d[1] - expected[1]).abs() < 1e-6);
        }
    }
    #[test]
    fn zoom_in_reduces_source_world_radius() {
        let radii: Vec<_> = (0..6)
            .map(|z| benilla_ui::widget::minimap_radius_yd(z, 3, false))
            .collect();
        assert!(radii.windows(2).all(|r| r[0] > r[1]));
        assert!((radii[3] - 133.33333).abs() < 0.001);
    }

    #[test]
    #[ignore = "requires the user-supplied read-only original client MPQs; writes CPU pixel evidence"]
    fn original_minimap_pixels_positions_and_stock_zoom_buttons() {
        use super::super::WowUi;
        let mut ui = WowUi::new(
            std::path::Path::new(r"Data"),
            (1440, 900),
        )
        .unwrap();
        ui.set_map_origin(ORIGIN[0], ORIGIN[1]);
        ui.script.run("Minimap:SetZoom(3)").unwrap();
        let radius = ui.script.minimap_radius_yd();
        ui.script
            .hosted(&mut ui.host, |s| s.run("MinimapZoomIn:Click()"))
            .unwrap();
        let zoomed = ui.script.minimap_radius_yd();
        assert!(zoomed < radius, "original + button must zoom in");
        ui.script
            .hosted(&mut ui.host, |s| s.run("MinimapZoomOut:Click()"))
            .unwrap();
        assert!((ui.script.minimap_radius_yd() - radius).abs() < 0.001);
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/content-restoration/minimap-fixtures");
        std::fs::create_dir_all(&directory).unwrap();
        let mut report = Vec::new();
        for (name, local, yaw) in [
            ("spawn", Vec2::ZERO, 0.),
            ("north", Vec2::new(0., -125.), 0.),
            ("south", Vec2::new(0., 125.), std::f32::consts::PI),
            ("east", Vec2::new(125., 0.), -std::f32::consts::FRAC_PI_2),
            ("west", Vec2::new(-125., 0.), std::f32::consts::FRAC_PI_2),
        ] {
            ui.player = local;
            ui.facing = yaw;
            ui.draws.clear();
            ui.minimap([0., 0., 256., 256.], [0., 0., 256., 256.], 1.);
            let mut pixels = image::RgbaImage::new(256, 256);
            // CPU rasterization of the same emitted tile/arrow quads. GPU and
            // native captures are separate evidence; this verifies source pixels,
            // tile coverage, pan axes, circular crop and original zoom handlers.
            for draw in &ui.draws {
                let texture = &ui.textures[draw.texture];
                for y in 0..256 {
                    for x in 0..256 {
                        let point = [x as f32 + 0.5, y as f32 + 0.5];
                        if let Some(circle) = draw.circle_rect {
                            let dx = (point[0] - (circle[0] + circle[2]) * 0.5)
                                / ((circle[2] - circle[0]) * 0.5);
                            let dy = (point[1] - (circle[1] + circle[3]) * 0.5)
                                / ((circle[3] - circle[1]) * 0.5);
                            if dx * dx + dy * dy > 1. {
                                continue;
                            }
                        }
                        for tri in [[0, 1, 2], [0, 2, 3]] {
                            let [a, b, c] = tri.map(|i| draw.corners[i]);
                            let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                            if det.abs() < 1e-8 {
                                continue;
                            }
                            let u = ((b[1] - c[1]) * (point[0] - c[0])
                                + (c[0] - b[0]) * (point[1] - c[1]))
                                / det;
                            let v = ((c[1] - a[1]) * (point[0] - c[0])
                                + (a[0] - c[0]) * (point[1] - c[1]))
                                / det;
                            let w = 1. - u - v;
                            if u.min(v).min(w) < 0. {
                                continue;
                            }
                            let uv = [0, 1].map(|axis| {
                                u * draw.uv[tri[0]][axis]
                                    + v * draw.uv[tri[1]][axis]
                                    + w * draw.uv[tri[2]][axis]
                            });
                            let tx = (uv[0].clamp(0., 0.99999) * texture.width as f32) as usize;
                            let ty = (uv[1].clamp(0., 0.99999) * texture.height as f32) as usize;
                            let at = (ty * texture.width as usize + tx) * 4;
                            let rgba: [u8; 4] = std::array::from_fn(|i| {
                                (texture.rgba[at + i] as f32 * draw.colors[0][i]).round() as u8
                            });
                            pixels.put_pixel(x, y, image::Rgba(rgba));
                            break;
                        }
                    }
                }
            }
            let covered = pixels.pixels().filter(|p| p[3] > 250).count();
            assert!(
                covered > 51_000,
                "{name}: circular map has holes: {covered}"
            );
            assert_eq!(
                pixels.get_pixel(0, 0)[3],
                0,
                "circle corner must stay clipped"
            );
            assert!(
                ui.minimap_tiles.values().all(Option::is_some),
                "required source minimap tile missing"
            );
            pixels.save(directory.join(format!("{name}.png"))).unwrap();
            report.push(serde_json::json!({"case":name,"local":[local.x,local.z],"map":ui.stats()["minimap"],"opaque_circle_pixels":covered}));
        }
        std::fs::write(directory.join("validation.json"),serde_json::to_vec_pretty(&serde_json::json!({"evidence":"CPU source-texture pixel fixtures using production quad extraction; not native input/GPU","stock_plus_button_radius_before":radius,"stock_plus_button_radius_after":zoomed,"passed":true,"cases":report})).unwrap()).unwrap();
    }
}
