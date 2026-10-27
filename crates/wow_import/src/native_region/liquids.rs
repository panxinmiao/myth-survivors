//! Exact MCLQ/MLIQ wet-cell geometry, exposed through the current static material adapter.
use super::*;
use benilla_formats::{LiquidKind, LiquidMesh, ModelBlend};

pub(super) fn append(
    chain: &mut Chain,
    identity: RegionIdentity,
    surfaces: &[(LiquidMesh, Vec3, Quat)],
    models: &mut BTreeMap<String, Arc<DecodedModel>>,
    instances: &mut Vec<Value>,
) -> Result<Value> {
    if surfaces.is_empty() {
        return Ok(json!([]));
    }
    let atmosphere = benilla_formats::LightCatalog::load(chain)?
        .sample_noon(identity.map_id(), identity.center_wow());
    let mut records = Vec::new();
    for (index, (source, translation, rotation)) in surfaces.iter().enumerate() {
        if source.indices.is_empty() {
            continue;
        }
        let (label, texture, frames) = match source.kind {
            LiquidKind::Still => ("still", r"XTextures\river\lake_a.1.blp", 30),
            LiquidKind::Rapids => ("rapids", r"XTextures\river\fast_a.1.blp", 16),
            LiquidKind::Ocean => ("ocean", r"XTextures\ocean\ocean_h.1.blp", 30),
            LiquidKind::Magma => ("magma", r"XTextures\lava\lava.1.blp", 30),
            LiquidKind::Slime => ("slime", r"XTextures\slime\slime.1.blp", 30),
        };
        // Retain only referenced vertices: source dry corners can contain FLT_MAX sentinels.
        let mut remap = BTreeMap::new();
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut colors = Vec::new();
        let mut indices = Vec::new();
        let ocean = source.kind == LiquidKind::Ocean;
        let swatch = if ocean {
            atmosphere.water_ocean
        } else {
            atmosphere.water_river
        };
        let opacity = if ocean {
            atmosphere.water_ocean_alpha
        } else {
            atmosphere.water_river_alpha
        };
        for &old in &source.indices {
            let next = remap.len() as u32;
            let new = *remap.entry(old).or_insert_with(|| {
                let i = old as usize;
                positions.push((*translation + *rotation * axis(source.positions[i])).to_array());
                uvs.push(source.uvs[i]);
                let depth = source.depths[i].clamp(0., 1.);
                colors.push(if source.kind.is_fullbright() {
                    [1.; 4]
                } else {
                    [
                        swatch[0][0] + (swatch[1][0] - swatch[0][0]) * depth,
                        swatch[0][1] + (swatch[1][1] - swatch[0][1]) * depth,
                        swatch[0][2] + (swatch[1][2] - swatch[0][2]) * depth,
                        opacity[0] + (opacity[1] - opacity[0]) * depth,
                    ]
                });
                next
            });
            indices.push(new);
        }
        let (rgba, size) = if source.kind.is_fullbright() {
            let t = benilla_formats::read_texture_mip_chain(chain, texture)?;
            (
                t.mips
                    .first()
                    .context("source liquid has no texture mip")?
                    .clone(),
                [t.width, t.height],
            )
        } else {
            // Water frames encode ripple alpha, not albedo. A white sample preserves the
            // original depth swatch rather than incorrectly multiplying it by near-black RGB.
            (vec![255; 4], [1, 1])
        };
        let key = format!("liquids/{}/{index}", identity.key());
        let mut model = DecodedModel::static_mesh(
            &key,
            positions.clone(),
            vec![(*rotation * Vec3::Y).to_array(); positions.len()],
            uvs,
            indices.clone(),
            rgba,
            size,
        )?;
        let mesh = &mut model.meshes[0];
        mesh.vertex_colors = colors;
        mesh.two_sided = true;
        mesh.wrap_x = true;
        mesh.wrap_y = true;
        mesh.emissive = true;
        if !source.kind.is_fullbright() {
            mesh.blend = ModelBlend::Blend;
            mesh.no_depth_write = true;
        }
        model.metadata["source_liquid"] = json!({"kind":label,"texture":texture,"texture_frames":frames,
            "material_id":source.material_id,"sound_nibble":source.sound_nibble});
        models.insert(key.clone(), Arc::new(model));
        instances.push(json!({"asset_key":key,"source":texture,"kind":"liquid","position":[0.,0.,0.],"rotation":[0.,0.,0.,1.],"scale":1.}));
        records.push(json!({"asset_key":key,"kind":label,"source_texture":texture,"source_frame_count":frames,
            "vertices":positions.len(),"triangles":indices.len()/3,"sound_nibble":source.sound_nibble,"material_id":source.material_id,
            "qualification":"Original wet-cell geometry and source depth swatch; static first-frame lava/slime. Animated water ripples, WMO material tint and swim/damage interaction await a dedicated liquid renderer/controller."}));
    }
    Ok(json!(records))
}
