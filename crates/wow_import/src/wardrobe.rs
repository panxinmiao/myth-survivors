//! Deterministic character cache. A request carries display IDs, never private saves.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MageAppearanceRequest {
    /// Head, shoulder, chest, waist, legs, feet, wrist, hands, mainhand.
    /// Zero remains genuinely unequipped in core. Mage keeps its existing bare
    /// slot presentation; the new Warrior renderer supplies source starter art.
    pub display_ids: [u32; 9],
    /// A mage casts with the staff stowed at source attachment30. A character
    /// preview may explicitly request the drawn staff at attachment1.
    pub weapon_sheathed: bool,
    /// Cosmetic visibility only. Hidden head gear neither attaches its model nor
    /// applies HelmetGeosetVisData masks; the equipped display remains recorded.
    pub show_helmet: bool,
}

#[derive(Clone, Debug)]
pub struct MageAppearanceExport {
    pub key: String,
    pub glb: PathBuf,
    /// The same schema as manifest.models.mage, including clips and skeleton.
    pub model: Value,
}

/// Blocking CPU/MPQ work: call on a worker, then load the resulting GLB on the
/// application thread. The old actor should remain until the new asset is ready.
pub fn export_mage_appearance(
    data: &Path,
    cache: &Path,
    request: MageAppearanceRequest,
) -> Result<MageAppearanceExport> {
    ensure!(
        data.is_dir(),
        "Source MPQ directory does not exist: {}",
        data.display()
    );
    let identity = source_identity(data)?;
    let mut hash = 0xcbf29ce484222325u64;
    for byte in b"myth-mage-wardrobe-v4-hood8415"
        .iter()
        .copied()
        .chain(identity.bytes())
        .chain(request.display_ids.into_iter().flat_map(u32::to_le_bytes))
        .chain([u8::from(request.weapon_sheathed)])
        .chain([u8::from(request.show_helmet)])
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let key = format!("mage-{hash:016x}");
    let directory = std::path::absolute(cache)?.join(&key);
    let glb = directory.join("mage.glb");
    let record = directory.join("appearance.json");
    if glb.is_file() && record.is_file() {
        if let Ok(model) = serde_json::from_slice::<Value>(&fs::read(&record)?) {
            if model["wardrobe_cache_key"].as_str() == Some(key.as_str())
                && fs::metadata(&glb)?.len() > 20
            {
                return Ok(MageAppearanceExport { key, glb, model });
            }
        }
    }
    fs::create_dir_all(&directory)?;
    let mut chain = Chain::open(data).context("Opening source MPQs for character wardrobe")?;
    let mut model = super::model::export_mage_loadout(
        &mut chain,
        &directory,
        request.display_ids,
        request.weapon_sheathed,
        request.show_helmet,
    )?;
    model["wardrobe_cache_key"] = json!(key);
    model["wardrobe_source_identity"] = json!(identity);
    fs::write(
        directory.join("appearance.pending.json"),
        serde_json::to_vec_pretty(&model)?,
    )?;
    fs::rename(directory.join("appearance.pending.json"), &record)?;
    Ok(MageAppearanceExport { key, glb, model })
}

fn source_identity(data: &Path) -> Result<String> {
    let mut entries = vec![];
    for entry in fs::read_dir(data)? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("mpq"))
        {
            continue;
        }
        let m = entry.metadata()?;
        let modified = m
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        entries.push(format!(
            "{}:{}:{modified}",
            entry.file_name().to_string_lossy().to_lowercase(),
            m.len()
        ));
    }
    entries.sort();
    ensure!(!entries.is_empty(), "No source MPQs in {}", data.display());
    Ok(format!(
        "{}|{}",
        data.canonicalize()?.display(),
        entries.join("|")
    ))
}
