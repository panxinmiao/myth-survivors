//! Read-only MPQ UI inspection; writes only explicitly selected reference artifacts.
use anyhow::{Context, Result};
use benilla_formats::Chain;
use serde_json::json;
use std::path::PathBuf;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source = PathBuf::from(
        args.next()
            .unwrap_or_else(|| r"Data".into()),
    );
    let output = PathBuf::from(
        args.next()
            .unwrap_or_else(|| "artifacts/progression-restoration/ui-source".into()),
    );
    std::fs::create_dir_all(&output)?;
    let chain = Chain::open(&source)?;
    let mut files = Vec::new();
    for name in [
        "PaperDollFrame",
        "CharacterFrame",
        "TalentFrame",
        "Fonts",
        "GlobalStrings",
    ] {
        for ext in ["xml", "lua"] {
            let path = format!(r"Interface\FrameXML\{name}.{ext}");
            match chain.read(&path) {
                Ok(bytes) => {
                    let destination = format!("{name}.{ext}");
                    std::fs::write(output.join(&destination), &bytes)?;
                    files.push(json!({"source":path,"output":destination,"bytes":bytes.len()}));
                }
                Err(error) => files.push(json!({"source":path,"not_found":error.to_string()})),
            }
        }
    }
    for ext in ["xml", "lua", "toc"] {
        let path = format!(r"Interface\AddOns\Blizzard_TalentUI\Blizzard_TalentUI.{ext}");
        match chain.read(&path) {
            Ok(bytes) => {
                let destination = format!("Blizzard_TalentUI.{ext}");
                std::fs::write(output.join(&destination), &bytes)?;
                files.push(json!({"source":path,"output":destination,"bytes":bytes.len()}));
            }
            Err(error) => files.push(json!({"source":path,"not_found":error.to_string()})),
        }
    }
    let mut textures = Vec::new();
    for tree in ["MageArcane", "MageFire", "MageFrost"] {
        for corner in ["TopLeft", "TopRight", "BottomLeft", "BottomRight"] {
            let name = format!("{tree}-{corner}");
            let path = format!(r"Interface\TalentFrame\{name}.blp");
            let bytes = chain.read(&path).with_context(|| path.clone())?;
            let texture = benilla_blp::decode(&bytes)?;
            let mip = texture.mips.first().context("empty BLP")?;
            let png = format!("{name}.png");
            image::save_buffer(
                output.join(&png),
                &mip.rgba,
                mip.width,
                mip.height,
                image::ColorType::Rgba8,
            )?;
            let mut bounds = [mip.width, mip.height, 0, 0];
            let mut nontransparent = 0;
            for (i, rgba) in mip.rgba.as_chunks::<4>().0.iter().enumerate() {
                if rgba[3] == 0 {
                    continue;
                }
                nontransparent += 1;
                let x = i as u32 % mip.width;
                let y = i as u32 / mip.width;
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x + 1);
                bounds[3] = bounds[3].max(y + 1);
            }
            textures.push(
                json!({"source":path,"output":png,"width":mip.width,"height":mip.height,
                "nontransparent_pixels":nontransparent,"alpha_bounds_xyxy":bounds}),
            );
        }
    }
    std::fs::write(
        output.join("manifest.json"),
        serde_json::to_vec_pretty(&json!({
            "source_directory":source,"source_modified":false,"files":files,"textures":textures
        }))?,
    )?;
    println!("UI source exported to {}", output.display());
    Ok(())
}
