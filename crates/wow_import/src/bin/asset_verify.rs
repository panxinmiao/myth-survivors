//! Verify every bundle member with the same MPQ reader used by the game.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

fn identity(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

fn verify(bundle: &Path, scan: &Value) -> Result<Value> {
    ensure!(
        scan["errors"].as_array().is_none_or(Vec::is_empty),
        "scan contains errors"
    );
    ensure!(
        scan["missing_required"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "scan has required missing files"
    );
    let chain = Chain::open(bundle)?;
    let marker: Value = serde_json::from_slice(&chain.read(r"Myth\AssetBundle.json")?)?;
    ensure!(
        marker["format"] == "myth-survivors-mpq-v1" && marker["schema_version"] == 1,
        "unsupported bundle marker"
    );
    ensure!(
        marker["external_fallback"] == false,
        "bundle permits external fallback"
    );
    let inventory_bytes = chain.read(r"Myth\AssetInventory.json")?;
    ensure!(
        marker["inventory_sha256"] == format!("{:x}", Sha256::digest(&inventory_bytes)),
        "inventory SHA mismatch"
    );
    let inventory: Value = serde_json::from_slice(&inventory_bytes)?;
    let declared = inventory["files"]
        .as_array()
        .context("inventory lacks files")?;
    let expected = scan["files"].as_array().context("scan lacks files")?;
    ensure!(!expected.is_empty(), "empty bundle inventory");
    ensure!(
        declared.len() == expected.len(),
        "marker inventory length differs"
    );
    ensure!(
        marker["files"].as_u64() == Some(expected.len() as u64),
        "marker count differs"
    );
    let listed: std::collections::BTreeSet<_> = chain
        .list()?
        .iter()
        .map(|entry| identity(&entry.name))
        .collect();
    ensure!(
        expected.iter().all(|row| row["path"]
            .as_str()
            .is_some_and(|p| listed.contains(&identity(p)))),
        "production reader cannot enumerate the bundle listfile"
    );
    let mut inventory = BTreeMap::new();
    for row in declared {
        let path = row["path"].as_str().context("member lacks path")?;
        ensure!(
            inventory.insert(identity(path), row).is_none(),
            "duplicate member {path}"
        );
    }
    let mut total = 0u64;
    for row in expected {
        let path = row["path"].as_str().context("scan member lacks path")?;
        let recorded = inventory
            .get(&identity(path))
            .with_context(|| format!("undeclared member {path}"))?;
        ensure!(
            recorded["sha256"] == row["sha256"] && recorded["bytes"] == row["bytes"],
            "marker differs for {path}"
        );
        let bytes = chain
            .read(path)
            .with_context(|| format!("production reader opening {path}"))?;
        ensure!(
            Some(bytes.len() as u64) == row["bytes"].as_u64(),
            "size mismatch for {path}"
        );
        let sha = format!("{:x}", Sha256::digest(&bytes));
        ensure!(
            Some(sha.as_str()) == row["sha256"].as_str(),
            "SHA mismatch for {path}"
        );
        total += bytes.len() as u64;
    }
    Ok(
        json!({"passed":true,"reader":"production benilla_formats::Chain", "files":expected.len(), "uncompressed_bytes":total, "external_fallback":false}),
    )
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() == 3,
        "usage: asset_verify BUNDLE.mpq SCAN.json REPORT.json"
    );
    let scan: Value = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let result = verify(Path::new(&args[0]), &scan)?;
    std::fs::write(&args[2], serde_json::to_vec_pretty(&result)?)?;
    println!("{result}");
    Ok(())
}
