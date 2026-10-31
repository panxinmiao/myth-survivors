//! CPU source-pixel diagnostics. The production GPU path is validated separately.
use super::super::{Draw, TexturePixels, WowUi, MINIMAP_COMPOSITE_TEXTURE};
use myth::prelude::Vec3;
use serde_json::json;
use std::path::Path;

fn uv(draw: &Draw, point: [f32; 2]) -> Option<[f32; 2]> {
    for triangle in [[0, 1, 2], [0, 2, 3]] {
        let [a, b, c] = triangle.map(|i| draw.corners[i]);
        let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if det.abs() < 1e-7 {
            continue;
        }
        let u = ((b[1] - c[1]) * (point[0] - c[0]) + (c[0] - b[0]) * (point[1] - c[1])) / det;
        let v = ((c[1] - a[1]) * (point[0] - c[0]) + (a[0] - c[0]) * (point[1] - c[1])) / det;
        let w = 1. - u - v;
        if u.min(v).min(w) >= 0. {
            return Some([0, 1].map(|axis| {
                u * draw.uv[triangle[0]][axis]
                    + v * draw.uv[triangle[1]][axis]
                    + w * draw.uv[triangle[2]][axis]
            }));
        }
    }
    None
}
fn sample(width: u32, height: u32, uv: [f32; 2], get: impl Fn(u32, u32) -> [f32; 4]) -> [f32; 4] {
    let x = uv[0] * width as f32 - 0.5;
    let y = uv[1] * height as f32 - 0.5;
    let a = x.floor();
    let b = y.floor();
    let fx = x - a;
    let fy = y - b;
    let mut result = [0.; 4];
    for (dx, dy, weight) in [
        (0., 0., (1. - fx) * (1. - fy)),
        (1., 0., fx * (1. - fy)),
        (0., 1., (1. - fx) * fy),
        (1., 1., fx * fy),
    ] {
        let pixel = get(
            (a + dx).clamp(0., (width - 1) as f32) as u32,
            (b + dy).clamp(0., (height - 1) as f32) as u32,
        );
        for c in 0..4 {
            result[c] += pixel[c] * weight;
        }
    }
    result
}
fn texture(tex: &TexturePixels, uv: [f32; 2]) -> [f32; 4] {
    sample(tex.width, tex.height, uv, |x, y| {
        let at = ((y * tex.width + x) * 4) as usize;
        std::array::from_fn(|i| tex.rgba[at + i] as f32 / 255.)
    })
}
fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn gamma(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.max(0.).powf(1. / 2.4) - 0.055
    }
}
fn raster(ui: &WowUi) -> image::RgbaImage {
    let mut composite = vec![[0., 0., 0., 1.]; 256 * 256];
    for draw in &ui.backend.minimap_draws {
        for y in 0..256 {
            for x in 0..256 {
                let Some(uv) = uv(draw, [x as f32 + 0.5, y as f32 + 0.5]) else {
                    continue;
                };
                let rgba = texture(&ui.backend.textures[draw.texture], uv);
                if rgba[3] >= f32::from_bits(0x3f60_e0e2) {
                    composite[y * 256 + x] =
                        [linear(rgba[0]), linear(rgba[1]), linear(rgba[2]), 1.];
                }
            }
        }
    }
    let mut result = image::RgbaImage::new(256, 256);
    for draw in &ui.backend.draws {
        for y in 0..256 {
            for x in 0..256 {
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                if let Some(r) = draw.circle_rect {
                    let dx = (point[0] - (r[0] + r[2]) * 0.5) / ((r[2] - r[0]) * 0.5);
                    let dy = (point[1] - (r[1] + r[3]) * 0.5) / ((r[3] - r[1]) * 0.5);
                    if dx * dx + dy * dy > 1. {
                        continue;
                    }
                }
                let Some(uv) = uv(draw, point) else {
                    continue;
                };
                let rgba = if draw.texture == MINIMAP_COMPOSITE_TEXTURE {
                    let p = sample(256, 256, uv, |x, y| composite[(y * 256 + x) as usize]);
                    [gamma(p[0]), gamma(p[1]), gamma(p[2]), p[3]]
                } else {
                    texture(&ui.backend.textures[draw.texture], uv)
                };
                if rgba[3] < 1. / 255. {
                    continue;
                }
                let old = result.get_pixel(x, y).0;
                result.put_pixel(
                    x,
                    y,
                    image::Rgba(std::array::from_fn(|c| {
                        (if c == 3 {
                            rgba[3] + old[c] as f32 / 255. * (1. - rgba[3])
                        } else {
                            rgba[c] * rgba[3] + old[c] as f32 / 255. * (1. - rgba[3])
                        } * 255.)
                            .round() as u8
                    })),
                );
            }
        }
    }
    result
}

#[test]
#[ignore = "decodes all twelve native regions and original minimap BLPs; writes CPU source pixel evidence"]
fn installed_twelve_maps_use_authored_outdoor_and_wmo_minimap_tiles() {
    use crate::assets::content::native_region::{decode_region_for, RegionIdentity};
    let data = std::env::var_os("MYTH_WOW_DATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| r"Data".into());
    let mut chain = benilla_formats::Chain::open(&data).unwrap();
    let mut ui = WowUi::new(&data, (1440, 900)).unwrap();
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/all-content/minimap");
    std::fs::create_dir_all(&directory).unwrap();
    let mut reports = Vec::new();
    for identity in RegionIdentity::ALL {
        eprintln!("minimap source probe: {}", identity.key());
        let decoded = decode_region_for(&mut chain, identity, 512.).unwrap();
        let region = &decoded.metadata;
        ui.set_map_region(region);
        let start: [f32; 2] = serde_json::from_value(region["start_local"].clone()).unwrap();
        let y = region["spawn_ground_wow_z"].as_f64().unwrap() as f32
            - region["center_wow"][2].as_f64().unwrap() as f32;
        ui.backend.player = myth::math::Vec2::new(start[0], start[1]);
        ui.backend.minimap_feet = Vec3::new(start[0], y, start[1]);
        let inside = ui
            .backend
            .minimap_interior
            .update(ui.backend.minimap_feet, y);
        ui.backend.script.set_minimap_inside(inside);
        ui.backend.script.run("Minimap:SetZoom(3)").unwrap();
        ui.backend.draws.clear();
        ui.backend.minimap_draws.clear();
        ui.backend
            .minimap([0., 0., 256., 256.], [0., 0., 256., 256.], 1.);
        let pixels = raster(&ui);
        let colored = pixels
            .pixels()
            .filter(|p| p[0].max(p[1]).max(p[2]) > 12 && p[3] > 250)
            .count();
        pixels
            .save(directory.join(format!("{}.png", identity.key())))
            .unwrap();
        let tiles = ui
            .backend
            .minimap_tiles
            .iter()
            .map(|(key, id)| {
                json!({"key":key,"loaded":id.is_some(),
            "source":ui.backend.minimap_catalog.get(key)})
            })
            .collect::<Vec<_>>();
        let source_count = ui
            .backend
            .minimap_tiles
            .values()
            .filter(|id| id.is_some())
            .count();
        let expected_interior = !matches!(
            identity,
            RegionIdentity::ScarletMonastery | RegionIdentity::Naxxramas
        ) || inside;
        reports.push(json!({"region":identity.key(),"map_directory":ui.backend.minimap_directory,"inside":inside,
            "source_tiles":tiles,"room":ui.backend.minimap_interior.evidence(),"colored_pixels":colored,
            "passed":source_count>0&&colored>1000&&expected_interior,
            "evidence":"actual native region and source BLP, CPU equivalent of source 256-square composite; not GPU or native input"}));
    }
    std::fs::write(
        directory.join("validation.json"),
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    assert!(
        reports.iter().all(|r| r["passed"] == true),
        "inspect artifacts/all-content/minimap/validation.json"
    );
}
