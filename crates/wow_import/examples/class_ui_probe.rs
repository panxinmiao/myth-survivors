//! Source-only UI closure: decode the actual class/skill/talent/gear images from MPQ.
use anyhow::{Context, Result};
use benilla_formats::{load_item_display_catalog, Chain};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let data = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("Data");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source: Value = serde_json::from_slice(&std::fs::read(
        root.join("crates/survivors_core/src/content/classes-source.json"),
    )?)?;
    let mut chain = Chain::open(Path::new(data))?;
    let displays = load_item_display_catalog(&mut chain)?;
    let mut paths = BTreeMap::<String, Vec<String>>::new();
    let mut invalid_catalog = Vec::new();
    let mut record_counts = BTreeMap::<&str, usize>::new();
    let mut icon = |name: &str, owner: String| {
        let path = if name.contains('\\') {
            format!("{name}.blp")
        } else {
            format!(r"Interface\Icons\{name}.blp")
        };
        paths.entry(path).or_default().push(owner);
    };
    for class in source["classes"].as_array().context("classes missing")? {
        *record_counts.entry("classes").or_default() += 1;
        let key = class["key"].as_str().unwrap();
        icon(class["icon"].as_str().unwrap(), format!("class:{key}"));
        for collection in ["spells", "talents"] {
            for row in class[collection].as_array().unwrap() {
                *record_counts.entry(collection).or_default() += 1;
                icon(
                    row["icon"].as_str().unwrap(),
                    format!("{collection}:{key}:{}", row["key"].as_str().unwrap()),
                );
            }
        }
        let gear = class["gear"].as_array().unwrap();
        for row in gear {
            *record_counts.entry("gear").or_default() += 1;
            let mut display = row["display_id"].as_u64().unwrap_or(0) as u32;
            if display == 0 {
                display = gear
                    .iter()
                    .find(|g| g["slot_index"] == row["slot_index"] && g["quality"] == json!(1))
                    .and_then(|g| g["display_id"].as_u64())
                    .unwrap_or(0) as u32;
            }
            if let Some(name) = displays.get(display).and_then(|d| d.icon.as_deref()) {
                icon(name, format!("gear:{key}:{}", row["id"]));
            } else {
                invalid_catalog.push(json!({"owner":format!("gear:{key}:{}", row["id"]),
                    "display_id":display,"error":"ItemDisplayInfo has no icon for resolved display"}));
            }
        }
    }
    for row in source["spell_amulets"]
        .as_array()
        .context("amulets missing")?
    {
        *record_counts.entry("spell_amulets").or_default() += 1;
        icon(
            row["icon"].as_str().unwrap(),
            format!("amulet:{}", row["skill_key"].as_str().unwrap()),
        );
    }
    // Read the *current client's* tree list instead of maintaining a second test catalog.
    let presentation = std::fs::read_to_string(
        root.join("crates/survivors_client/src/presentation/class_presentation.rs"),
    )?;
    let section = presentation
        .split("pub fn trees(")
        .nth(1)
        .context("tree function missing")?
        .split("pub fn melee_class")
        .next()
        .unwrap();
    let tokens: Vec<_> = section
        .split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, s)| s)
        .collect();
    let trees: Vec<_> = tokens
        .into_iter()
        .filter(|s| s.chars().all(|c| c.is_ascii_alphabetic()) && !s.contains(' '))
        .collect();
    anyhow::ensure!(
        trees.len() == 27,
        "expected 27 current tree backgrounds, got {}",
        trees.len()
    );
    for tree in &trees {
        for corner in ["TopLeft", "TopRight", "BottomLeft", "BottomRight"] {
            paths
                .entry(format!(r"Interface\TalentFrame\{tree}-{corner}.blp"))
                .or_default()
                .push(format!("talent_background:{tree}"));
        }
    }
    let mut present = Vec::new();
    let mut missing = Vec::new();
    let mut invalid = Vec::new();
    for (path, owners) in &paths {
        match chain.read(path) {
            Ok(bytes) => match benilla_blp::decode(&bytes) {
                Ok(texture) => {
                    if let Some(mip) = texture.mips.first() {
                        present.push(json!({"path":path,"owners":owners,"size":[mip.width,mip.height],"bytes":bytes.len()}));
                    } else {
                        invalid.push(json!({"path":path,"owners":owners,"error":"no mip"}));
                    }
                }
                Err(e) => {
                    invalid.push(json!({"path":path,"owners":owners,"error":format!("{e:#}")}))
                }
            },
            Err(e) => missing.push(json!({"path":path,"owners":owners,"error":format!("{e:#}")})),
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"data":data,"source_modified":false,"source_sha256":source["source_sha256"],
        "record_counts":record_counts,"invalid_catalog":invalid_catalog,
        "background_trees":trees,"requested":paths.len(),"decoded":present.len(),"missing":missing,"invalid":invalid,"present":present})
        )?
    );
    Ok(())
}
