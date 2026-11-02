//! Offline delivery objects over the exact production Host snapshot.
//!
//! This changes no asset format or runtime parser. The object manifest keeps
//! canonical URL keys separate from local blob paths: Windows cannot store a
//! literal backslash inside a filename, while R2 keys and encoded URLs can.
use crate::{cache_control, routing, Host, INVENTORY};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Assets,
    Web,
    All,
}

fn index_entries(host: &Host) -> Result<Vec<Value>> {
    Ok(serde_json::from_slice::<Value>(&host.index)?
        .as_array()
        .context("invalid production asset index")?
        .clone())
}

fn asset_name(entry: &Value) -> Result<&str> {
    entry["name"].as_str().context("asset index name missing")
}

fn uri_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(encoded, "%{byte:02X}").expect("writing a String cannot fail");
        }
    }
    encoded
}

fn asset_key(version: &str, name: &str) -> Result<(String, String)> {
    let url_path = format!("/packs/{version}/data/{}", uri_component(name));
    ensure!(
        routing::route(&url_path)
            == Ok(routing::Route::VersionedAsset(
                version.to_owned(),
                name.to_owned()
            )),
        "noncanonical asset URL: {name}"
    );
    Ok((format!("packs/{version}/data/{name}"), url_path))
}

fn summary(host: &Host, entries: &[Value]) -> Result<Value> {
    let mut bytes = 0u64;
    for entry in entries {
        bytes += entry["size"].as_u64().context("asset size missing")?;
    }
    let web_bytes = host
        .release
        .contents()
        .map(|(_, b)| b.len() as u64)
        .sum::<u64>();
    Ok(json!({
        "schema_version": 1,
        "release": host.release.id,
        "asset_version": host.asset_version,
        "asset_files": entries.len(),
        "asset_uncompressed_bytes": bytes,
        "asset_index_bytes": host.index.len(),
        "web_files": host.release.files.as_object().context("release files missing")?.len(),
        "web_uncompressed_bytes": web_bytes,
        "asset_object_count": entries.len() + 1,
        "web_object_count": host.release.contents().count() * 2,
        "reader": "production benilla_formats::Chain and verified StaticRelease",
        "object_key_contract": "canonical MPQ name with literal backslashes; URL component percent-encoded",
    }))
}

/// Read the verified marker/index and Web snapshot without decoding all assets.
pub fn inspect(data: &Path, www: &Path) -> Result<Value> {
    let host = Host::open(data, www)?;
    summary(&host, &index_entries(&host)?)
}

struct Writer {
    root: PathBuf,
    objects: Vec<Value>,
    keys: BTreeSet<String>,
    blobs: BTreeSet<String>,
    bytes: u64,
    new_blob_bytes: u64,
}

impl Writer {
    fn new(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self {
            root: root.canonicalize()?,
            objects: Vec::new(),
            keys: BTreeSet::new(),
            blobs: BTreeSet::new(),
            bytes: 0,
            new_blob_bytes: 0,
        })
    }

    fn object(
        &mut self,
        key: String,
        url_path: String,
        bytes: &[u8],
        content_type: &str,
        immutable: bool,
    ) -> Result<String> {
        ensure!(
            self.keys.insert(key.clone()),
            "duplicate delivery key: {key}"
        );
        let hash = format!("{:x}", Sha256::digest(bytes));
        let local_file = format!("objects/{}/{}", &hash[..2], hash);
        if self.blobs.insert(hash.clone()) {
            let destination = self.root.join(&local_file);
            ensure!(
                destination.starts_with(&self.root),
                "blob path escaped output root"
            );
            fs::create_dir_all(destination.parent().context("blob parent missing")?)?;
            if write_new_or_same(&destination, bytes)? {
                self.new_blob_bytes += bytes.len() as u64;
            }
        }
        self.bytes += bytes.len() as u64;
        self.objects.push(json!({
            "key": key,
            "url_path": url_path,
            "local_file": local_file,
            "sha256": hash,
            "size": bytes.len(),
            "content_type": content_type,
            "cache_control": cache_control(immutable),
        }));
        Ok(hash)
    }
}

// Content objects and version manifests are append-only. An interrupted write
// cannot be accepted by length alone on a later invocation.
fn write_new_or_same(path: &Path, bytes: &[u8]) -> Result<bool> {
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            ensure!(
                fs::read(path)? == bytes,
                "existing immutable output differs: {}",
                path.display()
            );
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

fn expected_members(host: &Host) -> Result<BTreeMap<String, (String, u64)>> {
    let inventory: Value = serde_json::from_slice(&host.chain.read(INVENTORY)?)?;
    let mut expected = BTreeMap::new();
    for row in inventory["files"]
        .as_array()
        .context("inventory files missing")?
    {
        let name = row["path"].as_str().context("inventory path missing")?;
        let hash = row["sha256"].as_str().context("inventory SHA missing")?;
        let size = row["bytes"].as_u64().context("inventory size missing")?;
        ensure!(
            expected
                .insert(
                    name.replace('/', "\\").to_ascii_lowercase(),
                    (hash.to_owned(), size)
                )
                .is_none(),
            "duplicate inventory path: {name}"
        );
    }
    Ok(expected)
}

/// Export one independently verified delivery scope. Asset and Web scopes can
/// be published separately, so rebuilding JS never requires decoding the MPQ again.
pub fn export(data: &Path, www: &Path, out: &Path, scope: Scope) -> Result<Value> {
    let host = Host::open(data, www)?;
    let entries = index_entries(&host)?;
    let mut report = summary(&host, &entries)?;
    let mut writer = Writer::new(out)?;
    if scope != Scope::Web {
        let mut expected = expected_members(&host)?;
        for (index, entry) in entries.iter().enumerate() {
            let name = asset_name(entry)?;
            let bytes = host
                .chain
                .read(name)
                .with_context(|| format!("exporting {name}"))?;
            ensure!(
                entry["size"].as_u64() == Some(bytes.len() as u64),
                "index size differs: {name}"
            );
            let expected_member = expected.remove(&name.to_ascii_lowercase());
            let (key, url) = asset_key(&host.asset_version, name)?;
            let hash = writer.object(key, url, &bytes, "application/octet-stream", true)?;
            if let Some((expected_hash, size)) = expected_member {
                ensure!(
                    size == bytes.len() as u64 && hash == expected_hash,
                    "production-reader inventory SHA differs: {name}"
                );
            }
            if (index + 1) % 500 == 0 {
                eprintln!("Exported {} / {} MPQ entries", index + 1, entries.len());
            }
        }
        ensure!(expected.is_empty(), "inventory has unexported files");
        let key = format!("packs/{}/data/__index", host.asset_version);
        writer.object(
            key.clone(),
            format!("/{key}"),
            &host.index,
            "application/json; charset=utf-8",
            true,
        )?;
    }
    if scope != Scope::Assets {
        for (relative, bytes) in host.release.contents() {
            let name = relative.to_string_lossy().replace('\\', "/");
            let url = format!(
                "/{}",
                name.split('/')
                    .map(uri_component)
                    .collect::<Vec<_>>()
                    .join("/")
            );
            writer.object(
                name.clone(),
                url.clone(),
                bytes,
                routing::mime(relative),
                false,
            )?;
            if name != "index.html" {
                let prefix = format!("releases/{}", host.release.id);
                writer.object(
                    format!("{prefix}/{name}"),
                    format!("/{prefix}{url}"),
                    bytes,
                    routing::mime(relative),
                    true,
                )?;
            }
        }
        writer.object(
            "release.json".into(),
            "/release.json".into(),
            &host.release_json,
            "application/json; charset=utf-8",
            false,
        )?;
    }
    writer
        .objects
        .sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));
    let (scope_name, id) = match scope {
        Scope::Assets => ("assets", format!("packs-{}", host.asset_version)),
        Scope::Web => (
            "web",
            format!("web-{}-{}", host.release.id, host.asset_version),
        ),
        Scope::All => ("all", format!("{}-{}", host.release.id, host.asset_version)),
    };
    let manifest = json!({
        "schema_version": 1,
        "scope": scope_name,
        "release": (scope != Scope::Assets).then_some(&host.release.id),
        "asset_version": host.asset_version,
        "objects": writer.objects,
    });
    let manifest_dir = writer.root.join("manifests");
    fs::create_dir_all(&manifest_dir)?;
    let manifest_path = manifest_dir.join(format!("{id}.json"));
    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    manifest_bytes.push(b'\n');
    write_new_or_same(&manifest_path, &manifest_bytes)?;
    report["scope"] = json!(scope_name);
    report["exported_objects"] = json!(writer.objects.len());
    report["exported_bytes"] = json!(writer.bytes);
    report["new_blob_bytes"] = json!(writer.new_blob_bytes);
    report["output_root"] = json!(writer.root.to_string_lossy());
    report["manifest"] = json!(manifest_path.to_string_lossy());
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_r2_key_preserves_encoded_backslash_percent_utf8_and_query_characters() {
        let version = "1".repeat(64);
        for name in [
            r"Interface\Icons\spell.blp",
            r"World\percent%file.blp",
            r"World\问号?.blp",
        ] {
            let (key, url) = asset_key(&version, name).unwrap();
            assert!(key.ends_with(name));
            assert!(!url.contains('\\'));
            assert!(!url.contains('?'));
            assert_eq!(
                routing::route(&url),
                Ok(routing::Route::VersionedAsset(version.clone(), name.into()))
            );
        }
        assert!(asset_key(&version, r"World\..\escape").is_err());
    }
}
