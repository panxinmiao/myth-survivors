mod effects_source;
mod region;
use wow_assets_tool as model;

use anyhow::{bail, Context, Result};
use benilla_formats::Chain;
use serde_json::json;
use std::{path::PathBuf, time::Instant};

fn main() -> Result<()> {
    let mut data = PathBuf::from(r"Data");
    let mut output = PathBuf::from("cache/original-client");
    let mut region_half = 512.0;
    let mut progression_only = false;
    let mut args = std::env::args().skip(1);
    while let Some(key) = args.next() {
        if key == "--help" {
            println!(
                "wow_assets_tool --data CLIENT_MPQ_DATA --out CACHE_DIRECTORY --region-half 512..768 (visual; playable stays 140)"
            );
            return Ok(());
        }
        if key == "--progression-only" {
            progression_only = true;
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("Missing value for {key}"))?;
        match key.as_str() {
            "--data" => data = value.into(),
            "--out" => output = value.into(),
            "--region-half" => region_half = value.parse()?,
            _ => bail!("Unknown argument {key}"),
        }
    }
    std::fs::create_dir_all(&output)?;
    let start = Instant::now();
    let mut chain = Chain::open(&data).context("Opening the read-only source client MPQ chain")?;
    if progression_only {
        let path = output.join("manifest.json");
        let mut manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(&path).context("Incremental export requires an existing manifest")?,
        )?;
        let actors =
            model::export_selected_models(&mut chain, &output, Some(&["water_elemental"]))?;
        for (key, value) in actors.as_object().unwrap() {
            manifest["models"][key] = value.clone();
        }
        manifest["pickups"] = model::export_pickup_models(&mut chain, &output)?;
        std::fs::write(
            output.join("manifest.pending.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        std::fs::rename(output.join("manifest.pending.json"), path)?;
        println!(
            "Exported source chest and water elemental in {:.2}s; terrain retained",
            start.elapsed().as_secs_f32()
        );
        return Ok(());
    }
    println!("Exporting mage, five bosses and twelve Elwynn enemy appearances...");
    let models = model::export_models(&mut chain, &output)?;
    println!("Exporting terrain, static models and collision...");
    let pickups = model::export_pickup_models(&mut chain, &output)?;
    let region = region::export_region(&mut chain, &output, region_half)?;
    println!("Recording spell DBC source identities...");
    let effects_source = effects_source::describe(&mut chain)?;
    let manifest = json!({
        "schema_version":1,
        "source":{"data":data,"client":"User-supplied Azeroth Survivors MPQ data; Vanilla-format parsers","community_sha":"dd5e330d7dbdcd25e0989535d71c49198a31819b","parser_sha":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3"},
        "coordinates":"WoW(x,y,z) -> Myth(-y,z,-x), region center subtracted",
        "models":models,"pickups":pickups,"region":region,"effects_source":effects_source,
        "generated_assets":"local cache from user-supplied Data; not part of the source distribution"
    });
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    let pending = output.join("manifest.pending.json");
    std::fs::write(&pending, bytes)?;
    std::fs::rename(&pending, output.join("manifest.json"))?;
    println!(
        "Exported {} in {:.2}s",
        output.join("manifest.json").display(),
        start.elapsed().as_secs_f32()
    );
    Ok(())
}
