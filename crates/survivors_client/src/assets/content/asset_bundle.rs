//! Small runtime descriptor for independently built, strict source bundles.
use anyhow::{ensure, Result};
use benilla_formats::Chain;
use serde_json::Value;

pub const MARKER: &str = r"Myth\AssetBundle.json";

pub fn descriptor(chain: &Chain) -> Result<Option<Value>> {
    if chain.find_file_archive(MARKER).is_none() {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&chain.read(MARKER)?)?;
    validate_descriptor(&value)?;
    Ok(Some(value))
}

fn validate_descriptor(value: &Value) -> Result<()> {
    ensure!(
        value["format"] == "myth-survivors-mpq-v1" && value["schema_version"] == 1,
        "unsupported independent asset bundle"
    );
    ensure!(
        value["external_fallback"] == false,
        "independent bundle must disable external fallback"
    );
    ensure!(
        value["files"].as_u64().is_some_and(|n| n > 0),
        "asset bundle has no inventory"
    );
    ensure!(
        value["inventory"] == r"Myth\AssetInventory.json",
        "unsupported bundle inventory path"
    );
    ensure!(
        value["inventory_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())),
        "invalid bundle inventory SHA"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_bundle_is_strict_and_versioned() {
        let mut meta = serde_json::json!({"format":"myth-survivors-mpq-v1","schema_version":1,"external_fallback":false,"files":4,"inventory":r"Myth\AssetInventory.json","inventory_sha256":"a".repeat(64)});
        validate_descriptor(&meta).unwrap();
        meta["external_fallback"] = true.into();
        assert!(validate_descriptor(&meta).is_err());
        meta["external_fallback"] = false.into();
        meta["schema_version"] = 2.into();
        assert!(validate_descriptor(&meta).is_err());
        meta["schema_version"] = 1.into();
        meta["inventory"] = "../outside.json".into();
        assert!(validate_descriptor(&meta).is_err());
    }
}
