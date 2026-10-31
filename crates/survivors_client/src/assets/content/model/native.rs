//! Explicit presentation fallback for a known unavailable summon asset.
use super::*;
use glam::Vec3;

pub(super) fn missing_egg(
    requested: &str,
    role: &str,
    entry: u32,
    display: u32,
    scale: f32,
) -> Result<DecodedModel> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for row in 0..=16 {
        let lat = row as f32 / 16. * std::f32::consts::PI;
        for col in 0..=24 {
            let lon = col as f32 / 24. * std::f32::consts::TAU;
            let n = Vec3::new(lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin());
            positions.push([n.x * 0.8, n.y * 1.2 + 1.2, n.z * 0.8]);
            normals.push(
                Vec3::new(n.x / 0.8, n.y / 1.2, n.z / 0.8)
                    .normalize()
                    .to_array(),
            );
            uvs.push([col as f32 / 24., row as f32 / 16.]);
        }
    }
    for row in 0..16 {
        for col in 0..24 {
            let a = row * 25 + col;
            indices.extend([a, a + 1, a + 25, a + 1, a + 26, a + 25]);
        }
    }
    let mut m = DecodedModel::static_mesh(
        role,
        positions,
        normals,
        uvs,
        indices,
        vec![184, 166, 97, 255],
        [1, 1],
    )?;
    m.metadata["source_m2"] = json!(requested);
    m.metadata["source_missing"] = json!(true);
    m.metadata["presentation_fallback"] =
        json!("Untextured egg ellipsoid; original source file absent from user MPQ chain");
    m.metadata["original_enemy_id"] = json!(entry);
    m.metadata["display_id"] = json!(display);
    m.metadata["world_scale"] = json!(scale);
    Ok(m)
}
