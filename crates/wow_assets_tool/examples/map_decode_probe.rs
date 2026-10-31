//! Read-only native-map decode, without a window, GLB conversion or save changes.
use anyhow::{Context, Result};
use benilla_formats::Chain;
use serde_json::json;
use std::path::Path;
use survivors_client::assets::content::native_region::{
    decode_region_for_with_progress, RegionIdentity,
};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let data = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("Data");
    let keys = args.get(2).map(String::as_str).unwrap_or("sm,naxx");
    let mut chain = Chain::open(Path::new(data))?;
    let mut rows = Vec::new();
    for key in keys.split(',') {
        let id = RegionIdentity::from_key(key).context("unknown region key")?;
        eprintln!("decoding {key}");
        let result = decode_region_for_with_progress(&mut chain, id, 512., &mut |p| {
            if p.completed == p.total {
                eprintln!("{key}: {} {}/{}", p.stage, p.completed, p.total);
            }
        });
        match result {
            Ok(region)=>rows.push(json!({"region":key,"ok":true,"terrain_source":region.metadata["terrain_source"],
                "models":region.models.len(),"validation":region.metadata["validation"],"liquids":region.metadata["liquids"],
                "effect_doodads":region.metadata["effect_doodads"],
                "wmo_audio_rooms":region.metadata["wmo_rooms"].as_array().map(|rooms| rooms.iter().map(|r|json!({
                    "source":r["source"],"unique_id":r["unique_id"],"wmo_id":r["wmo_id"],"name_set":r["name_set"],
                    "group_id":r["group_id"],"group_index":r["group_index"],"flags":r["flags"],"bounds":r["bounds"],
                    "floor_triangles":r["floor_triangles"].as_array().map_or(0,Vec::len)
                })).collect::<Vec<_>>()),
                "start_local":region.metadata["start_local"],"spawn_adapter":region.metadata["spawn_adapter"],
                "decode_timings_ms":region.metadata["decode_timings_ms"],"limits":region.metadata["limitations"]})),
            Err(e)=>rows.push(json!({"region":key,"ok":false,"error":format!("{e:#}")})),
        }
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}
