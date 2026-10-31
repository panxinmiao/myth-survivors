//! Standalone diagnostic export adapter. The game's native runtime never calls
//! this module. Scene decoding, clipping, collision and placement all use the
//! same CPU implementation as the native Myth loader.
use anyhow::{Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};
use survivors_client::assets::content::native_region::decode_region;
use wow_assets_tool::export_decoded_static_model;

pub fn export_region(chain: &mut Chain, out: &Path, render_half: f32) -> Result<Value> {
    let region = decode_region(chain, render_half)?;
    fs::create_dir_all(out)?;
    let mut filenames = BTreeMap::new();
    for (key, model) in &region.models {
        let file = match key.as_str() {
            "terrain/elwynn" => "elwynn-terrain.glb".to_owned(),
            "terrain/elwynn-surroundings" => "elwynn-surroundings.glb".to_owned(),
            _ => format!("elwynn-{}.glb", key.replace('/', "-")),
        };
        export_decoded_static_model(chain, model, &out.join(&file))?;
        filenames.insert(key.clone(), file);
    }
    fs::write(
        out.join("elwynn-collision.json"),
        serde_json::to_vec(&region.collision)?,
    )?;
    let mut metadata = region.metadata;
    export_paths(&mut metadata, &filenames)?;
    metadata["heightfield"] = json!("elwynn-collision.json");
    metadata["collision"] = json!("elwynn-collision.json");
    metadata["diagnostic_export"] = json!(
        "The runtime decodes the same source region directly; these GLBs are optional diagnostics"
    );
    Ok(metadata)
}

fn export_paths(value: &mut Value, filenames: &BTreeMap<String, String>) -> Result<()> {
    match value {
        Value::Object(map) => {
            if let Some(key) = map.remove("asset_key") {
                let filename = filenames
                    .get(key.as_str().context("asset key must be text")?)
                    .context("region export references an unknown native model")?;
                map.insert("glb".into(), json!(filename));
            }
            for child in map.values_mut() {
                export_paths(child, filenames)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                export_paths(child, filenames)?;
            }
        }
        _ => {}
    }
    Ok(())
}
