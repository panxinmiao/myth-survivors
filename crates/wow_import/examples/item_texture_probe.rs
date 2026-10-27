//! Read-only diagnosis of authored item texture slots.
use anyhow::{Context, Result};
use benilla_formats::{load_item_display_catalog, load_m2_mesh_skinned, Chain};
use serde_json::json;
fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let mut chain = Chain::open(std::path::Path::new(args.get(1).context("data path")?))?;
    let id = args.get(2).context("display id")?.parse::<u32>()?;
    let catalog = load_item_display_catalog(&mut chain)?;
    let item = catalog.get(id).context("item display missing")?;
    let path = format!(
        "Item\\ObjectComponents\\Weapon\\{}",
        item.model[0].as_ref().context("model missing")?
    );
    let bytes = chain.read(&path)?;
    let raw = benilla_m2::parse_m2(&mut std::io::Cursor::new(bytes.as_slice()))?;
    let meshes = load_m2_mesh_skinned(&mut chain, &path, &[None, None, None])?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"display":id,"path":path,"model_textures":item.model_texture,
        "raw_textures":raw.model().textures.iter().map(|t|json!({"kind":match t.texture_type {benilla_m2::M2TextureType::Hardcoded=>0,benilla_m2::M2TextureType::Monster1=>11,benilla_m2::M2TextureType::Monster2=>12,benilla_m2::M2TextureType::Monster3=>13,benilla_m2::M2TextureType::Other(n)=>n},"path":t.filename.string.to_string_lossy()})).collect::<Vec<_>>(),
        "meshes":meshes.iter().map(|m|json!({"texture":m.texture,"skin_slot":m.skin_slot,"char_slot":format!("{:?}",m.char_slot),"icon_slot":m.icon_slot,"env_map":m.env_map,"blend":format!("{:?}",m.blend)})).collect::<Vec<_>>() })
        )?
    );
    Ok(())
}
