//! Deterministic character cache. A request carries display IDs, never private saves.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// Pinned benilla creature_anim/select.rs swing_anim_main, applied to the
/// original Survivors weapon subclass for the requested visible display.
pub fn class_attack_animation(class_id: u8, display_id: u32) -> u16 {
    let weapon = (0..6)
        .filter_map(|q| crate::class_weapon(class_id, 0, q))
        .find(|weapon| weapon.display_id == display_id)
        .or_else(|| crate::class_weapon(class_id, 0, 0));
    match weapon
        .filter(|weapon| weapon.item_class == 2)
        .map(|weapon| weapon.subclass)
    {
        Some(0 | 4 | 7 | 11 | 14) => 17,
        Some(1 | 5 | 8 | 12) => 18,
        Some(6 | 10 | 17 | 20) => 19,
        Some(15) => 85,
        _ => 16,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MageAppearanceRequest {
    /// Head, shoulder, chest, waist, legs, feet, wrist, hands, mainhand, offhand.
    /// Zero remains unequipped in core; source tier-zero art supplies the
    /// character's cosmetic starting outfit without granting gameplay items.
    pub display_ids: [u32; 10],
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
