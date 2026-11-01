//! Small real-MPQ wardrobe probe; never opens or alters a player profile.
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use wow_assets_tool::export_mage_appearance;

fn main() -> Result<()> {
    let mut data = PathBuf::from(r"Data");
    let mut out = PathBuf::from("artifacts/progression-restoration/wardrobe");
    let mut displays = [0; 10];
    let mut sheathed = true;
    let mut show_helmet = true;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--drawn" {
            sheathed = false;
            continue;
        }
        if arg == "--hide-helmet" {
            show_helmet = false;
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("Missing value for {arg}"))?;
        match arg.as_str() {
            "--data" => data = value.into(),
            "--out" => out = value.into(),
            "--displays" => {
                let ids = value
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<Vec<u32>, _>>()?;
                displays = ids
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("Expected exactly ten display IDs"))?;
            }
            _ => bail!("Unknown argument {arg}"),
        }
    }
    let started = std::time::Instant::now();
    let result = export_mage_appearance(
        &data,
        &out,
        menilla_assets::CharacterAppearanceRequest {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: displays,
            weapon_sheathed: sheathed,
            show_helmet,
        },
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "key":result.key,"glb":result.glb,"seconds":started.elapsed().as_secs_f32(),
            "appearance":result.model["appearance"],"clips":result.model["clips"],
            "idle_bounds":result.model["idle_bounds"],"vertices":result.model["vertices"]
        }))?
    );
    Ok(())
}
