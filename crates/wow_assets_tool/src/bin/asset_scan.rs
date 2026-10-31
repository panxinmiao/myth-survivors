//! Build-time, read-only source resolution for a conservative standalone asset pack.
//!
//! This deliberately retains the reference installation's effective named files,
//! then adds exact audited recoveries, source literals and recursively discoverable
//! embedded paths. It is not a minimum-size, schema-complete WoW dependency graph.
use anyhow::{anyhow, bail, ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};
use survivors_client::assets::content::model::{SupplementalSource, SUPPLEMENTAL_ASSET_PATHS};

struct Options {
    reference: PathBuf,
    wow: PathBuf,
    output: PathBuf,
    staging: PathBuf,
    requests: Option<PathBuf>,
}

#[derive(Default)]
struct Request {
    required: bool,
    owners: BTreeSet<String>,
}

fn main() -> Result<()> {
    let options = options()?;
    let reference_path = std::fs::canonicalize(&options.reference)?;
    let wow_path = std::fs::canonicalize(&options.wow)?;
    let staging = canonical_destination(&options.staging)?;
    let output = canonical_destination(&options.output)?;
    ensure!(
        !staging.starts_with(&reference_path) && !staging.starts_with(&wow_path),
        "staging must be outside both read-only input installations"
    );
    ensure!(
        !output.starts_with(&reference_path) && !output.starts_with(&wow_path),
        "manifest must be outside both read-only input installations"
    );
    std::fs::create_dir_all(&staging)?;
    let mut reference = Chain::open(&reference_path)?;
    // Use the same effective source table as the shipped runtime. File names
    // embedded in this DBC are relative to DirectoryBase and need its parser.
    let sound_kits = benilla_formats::load_sound_kit_catalog(&mut reference)?;
    let wow = Chain::open(&wow_path)?;
    let recovery = SupplementalSource::from_path(&reference, Some(&wow_path))?;
    let mut requests = BTreeMap::<String, Request>::new();
    let listed = reference.list()?;
    for entry in &listed {
        if !entry.name.starts_with('(') {
            request(&mut requests, &entry.name, true, "reference:listfile");
        }
    }
    // Wow.ini controls the DBC locale even when its name is not in a listfile.
    if reference.contains("Wow.ini") {
        request(&mut requests, "Wow.ini", true, "reference:locale");
    }
    for name in SUPPLEMENTAL_ASSET_PATHS {
        // A recovery allowlist is an availability policy, not a statement that
        // every listed optional asset is used by the currently enabled content.
        request(&mut requests, name, false, "audited:supplemental");
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    collect_source_literals(
        &repository.join("crates"),
        &reference,
        &recovery,
        &mut requests,
    )?;
    if let Some(path) = &options.requests {
        for line in std::fs::read_to_string(path)?.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                let normalized = normalize(line).with_context(|| {
                    format!("invalid exact request in {}: {line}", path.display())
                })?;
                request(&mut requests, &normalized, true, "explicit:requests");
            }
        }
    }
    let seed_count = requests.len();
    let mut queue: VecDeque<String> = requests.keys().cloned().collect();
    let mut seen = BTreeSet::new();
    let mut files = BTreeMap::<String, Value>::new();
    let mut missing = BTreeMap::<String, Value>::new();
    let mut errors = Vec::new();
    let mut tombstoned = Vec::new();
    let mut model_sound_kit_gaps = Vec::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if reference.find_file_archive(&path).is_some() && !reference.contains(&path) {
            tombstoned.push(
                json!({"path":path,"archive":reference.find_file_archive(&path),
                "policy":"reference delete marker wins; never resurrect from WoW"}),
            );
            missing.insert(path, json!({"reason":"reference_tombstone"}));
            continue;
        }
        let model_sound = requests.get(&path).is_some_and(|request| {
            request
                .owners
                .iter()
                .any(|owner| owner.starts_with("m2-soundkit:"))
        });
        let result = resolve(&reference, &wow, &recovery, &path, model_sound);
        let resolved = match result {
            Ok(Some(resolved)) => resolved,
            Ok(None) => {
                missing.insert(
                    path,
                    json!({"reason":"not_available_under_audited_source_policy"}),
                );
                continue;
            }
            Err(error) => {
                errors.push(json!({"path":path,"error":format!("{error:#}")}));
                continue;
            }
        };
        let mut dependencies = embedded_paths(&path, &resolved.bytes);
        for dependency in &dependencies {
            request(
                &mut requests,
                dependency,
                false,
                &format!("embedded:{path}"),
            );
            if !seen.contains(dependency) {
                queue.push_back(dependency.clone());
            }
        }
        if path.ends_with(".m2") || path.ends_with(".mdx") {
            let ids = benilla_formats::parse_m2_animations(&resolved.bytes)
                .iter()
                .flat_map(|clip| &clip.events)
                .filter(|event| {
                    matches!(&event.ident, b"$SND" | b"$DSO" | b"$DSL") && event.data != 0
                })
                .map(|event| event.data)
                .collect::<BTreeSet<_>>();
            for id in ids {
                let Some(kit) = sound_kits.get(id) else {
                    model_sound_kit_gaps.push(json!({"model":path,"kit":id,
                        "reason":"marker has no effective reference SoundEntries row"}));
                    continue;
                };
                for (file, _) in &kit.files {
                    let dependency = normalize(file).context("invalid M2 sound-kit file path")?;
                    request(
                        &mut requests,
                        &dependency,
                        true,
                        &format!("m2-soundkit:{path}:{id}"),
                    );
                    dependencies.insert(dependency.clone());
                    // A name may have been visited earlier as an optional raw
                    // string. The exact kit edge now authorizes its WoW source.
                    if missing.remove(&dependency).is_some() {
                        seen.remove(&dependency);
                    }
                    if !seen.contains(&dependency) {
                        queue.push_back(dependency);
                    }
                }
            }
        }
        let staged_path = stage_path(&staging, &path);
        if let Err(error) = stage(&staging, &staged_path, &resolved.bytes) {
            errors.push(json!({"path":path,"error":format!("{error:#}")}));
            continue;
        }
        files.insert(
            path.clone(),
            json!({"path":path,"bytes":resolved.bytes.len(),"sha256":hash(&resolved.bytes),
                "staged_path":staged_path,"source_kind":resolved.kind,
                "source_archive":resolved.archive,"selection":resolved.selection,
                "reference_sha256":resolved.reference_hash,"wow_sha256":resolved.wow_hash,
                "dependencies":dependencies}),
        );
        if files.len().is_multiple_of(1000) {
            eprintln!(
                "asset_scan: {} files staged, {} paths visited",
                files.len(),
                seen.len()
            );
        }
    }
    let mut missing_required = Vec::new();
    let mut missing_optional = Vec::new();
    for (path, mut value) in missing {
        let request = requests.get(&path).context("missing request ownership")?;
        value["path"] = json!(path);
        value["required"] = json!(request.required);
        value["owners"] = json!(request.owners);
        if request.required {
            missing_required.push(value);
        } else {
            missing_optional.push(value);
        }
    }
    let mut selections = BTreeMap::<String, usize>::new();
    for (path, value) in &mut files {
        let request = requests.get(path).context("file request ownership")?;
        value["required"] = json!(request.required);
        value["owners"] = json!(request.owners);
        *selections
            .entry(value["selection"].as_str().unwrap_or("unknown").to_owned())
            .or_default() += 1;
    }
    let total_bytes: u64 = files.values().filter_map(|v| v["bytes"].as_u64()).sum();
    let manifest = json!({"format":"myth-asset-scan-v1","policy":"faithful",
        "sources":{"reference":reference_path,"wow":wow_path},"staging":staging,
        "coverage":{"kind":"conservative-reference-superset","listed_reference_files":listed.len(),
            "seed_paths":seed_count,"visited_paths":seen.len(),
            "required_roots":"effective reference listfile entries, existing source literals and explicit requests",
            "additional_paths":"audited supplemental allowlist, recursive embedded paths, and exact SoundEntries files referenced by bundled M2 sound markers",
            "limitations":["Not a minimal or schema-complete closure; listfiles can omit names.",
                "Embedded-path discovery cannot resolve every dynamic DBC/XML/Lua name construction.",
                "Explicit runtime read requests and isolated standalone game verification are required before release.",
                "Optional embedded references may belong to unused variants or be non-path strings; they are reported, never silently substituted."]},
        "summary":{"files":files.len(),"total_bytes":total_bytes,"selections":selections,
            "missing_required":missing_required.len(),"missing_optional":missing_optional.len(),"errors":errors.len()},
        "files":files.into_values().collect::<Vec<_>>(),"missing_required":missing_required,
        "missing_optional":missing_optional,"errors":errors,"tombstoned":tombstoned,
        "model_sound_kit_gaps":model_sound_kit_gaps});
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&output, serde_json::to_vec_pretty(&manifest)?)?;
    println!("{}", manifest["summary"]);
    ensure!(
        manifest["summary"]["errors"] == 0 && manifest["summary"]["missing_required"] == 0,
        "asset scan failed; see {}",
        options.output.display()
    );
    Ok(())
}

struct Resolved {
    bytes: Vec<u8>,
    kind: &'static str,
    selection: &'static str,
    archive: PathBuf,
    reference_hash: Option<String>,
    wow_hash: Option<String>,
}

fn resolve(
    reference: &Chain,
    wow: &Chain,
    recovery: &SupplementalSource,
    path: &str,
    model_sound: bool,
) -> Result<Option<Resolved>> {
    if reference.contains(path) {
        let reference_bytes = reference.read(path)?;
        let reference_hash = hash(&reference_bytes);
        let wow_bytes = wow.read(path).ok();
        let wow_hash = wow_bytes.as_deref().map(hash);
        if wow_hash.as_deref() == Some(reference_hash.as_str()) {
            return Ok(Some(Resolved {
                bytes: wow_bytes.context("matching WoW bytes absent")?,
                kind: "wow",
                selection: "wow_same_sha256",
                archive: wow
                    .find_file_archive(path)
                    .context("WoW provenance absent")?
                    .to_owned(),
                reference_hash: Some(reference_hash),
                wow_hash,
            }));
        }
        return Ok(Some(Resolved {
            bytes: reference_bytes,
            kind: "reference",
            selection: if wow_hash.is_some() {
                "reference_override"
            } else {
                "reference_only"
            },
            archive: reference
                .find_file_archive(path)
                .context("reference provenance absent")?
                .to_owned(),
            reference_hash: Some(reference_hash),
            wow_hash,
        }));
    }
    // A present delete marker is deliberately not considered a missing file.
    if reference.find_file_archive(path).is_some() {
        return Ok(None);
    }
    if recovery.contains(reference, path) {
        let bytes = recovery.read(reference, path)?;
        return Ok(Some(Resolved {
            wow_hash: Some(hash(&bytes)),
            bytes,
            kind: "audited_wow_recovery",
            selection: "audited_exact_addition",
            archive: recovery
                .archive(reference, path)
                .context("recovery provenance absent")?,
            reference_hash: None,
        }));
    }
    // This is a build-time exact dependency of an already selected source M2,
    // not a runtime fallback or permission to copy the source sound archive.
    // Reference content and delete markers have already won above.
    if model_sound && wow.contains(path) {
        let bytes = wow.read(path)?;
        return Ok(Some(Resolved {
            wow_hash: Some(hash(&bytes)),
            bytes,
            kind: "wow_model_sound_dependency",
            selection: "source_m2_soundkit_exact_addition",
            archive: wow
                .find_file_archive(path)
                .context("model sound dependency provenance absent")?
                .to_owned(),
            reference_hash: None,
        }));
    }
    Ok(None)
}

fn canonical_destination(path: &Path) -> Result<PathBuf> {
    let mut ancestor = std::path::absolute(path)?;
    let mut names = Vec::new();
    while !ancestor.exists() {
        names.push(
            ancestor
                .file_name()
                .context("output has no existing ancestor")?
                .to_owned(),
        );
        ensure!(ancestor.pop(), "output has no existing ancestor");
    }
    let mut destination = std::fs::canonicalize(ancestor)?;
    for name in names.into_iter().rev() {
        ensure!(
            name != "." && name != "..",
            "output must not contain parent traversal"
        );
        destination.push(name);
    }
    Ok(destination)
}

fn stage(root: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        canonical_destination(path)?.starts_with(root),
        "stage path escapes output root: {}",
        path.display()
    );
    if path.exists() {
        ensure!(
            std::fs::read(path)? == bytes,
            "staging has different bytes: {}; use a fresh staging directory",
            path.display()
        );
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().context("stage parent absent")?)?;
    std::fs::write(path, bytes).with_context(|| format!("staging {}", path.display()))
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn normalize(path: &str) -> Option<String> {
    let path = path.trim().replace('/', "\\");
    let parts: Vec<_> = path.split('\\').filter(|part| !part.is_empty()).collect();
    if parts.is_empty()
        || path.starts_with('\\')
        || parts.iter().any(|part| {
            matches!(*part, "." | "..")
                || part
                    .chars()
                    .any(|c| c.is_control() || ":*?{}<>|\"".contains(c))
        })
    {
        return None;
    }
    Some(parts.join("\\").to_ascii_lowercase())
}

fn stage_path(root: &Path, path: &str) -> PathBuf {
    path.split('\\')
        .fold(root.to_owned(), |path, part| path.join(part))
}

fn request(requests: &mut BTreeMap<String, Request>, name: &str, required: bool, owner: &str) {
    if let Some(name) = normalize(name) {
        let value = requests.entry(name).or_default();
        value.required |= required;
        value.owners.insert(owner.to_owned());
    }
}

fn embedded_paths(owner: &str, bytes: &[u8]) -> BTreeSet<String> {
    const EXTENSIONS: [&str; 14] = [
        ".blp", ".m2", ".mdx", ".wmo", ".wav", ".mp3", ".ogg", ".xml", ".lua", ".ttf", ".tga",
        ".adt", ".wdt", ".toc",
    ];
    const ROOTS: [&str; 11] = [
        "interface\\",
        "textures\\",
        "creature\\",
        "world\\",
        "character\\",
        "item\\",
        "spells\\",
        "sound\\",
        "fonts\\",
        "dbfilesclient\\",
        "environments\\",
    ];
    let mut paths = BTreeSet::new();
    for token in bytes.split(|b| !b.is_ascii_graphic() && *b != b' ' || b"\"'<>".contains(b)) {
        if token.len() < 5 || token.len() > 1024 {
            continue;
        }
        let token = String::from_utf8_lossy(token).trim().replace('/', "\\");
        let lower = token.to_ascii_lowercase();
        if !EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
            continue;
        }
        let start = ROOTS.iter().filter_map(|root| lower.find(root)).min();
        let candidate = if let Some(start) = start {
            token[start..].to_owned()
        } else if !owner.is_empty() && !token.contains('=') && !token.contains(':') {
            let parent = owner.rsplit_once('\\').map_or("", |(parent, _)| parent);
            format!("{parent}\\{token}")
        } else {
            continue;
        };
        if let Some(mut path) = normalize(&candidate) {
            if path.ends_with(".mdx") {
                path.truncate(path.len() - 4);
                path.push_str(".m2");
            }
            if path != owner {
                paths.insert(path);
            }
        }
    }
    paths
}

fn collect_source_literals(
    root: &Path,
    reference: &Chain,
    recovery: &SupplementalSource,
    requests: &mut BTreeMap<String, Request>,
) -> Result<()> {
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                dirs.push(entry.path());
            } else if entry
                .path()
                .extension()
                .is_some_and(|ext| matches!(ext.to_str(), Some("rs" | "xml" | "lua" | "toc")))
            {
                let bytes = std::fs::read(entry.path())?;
                for path in embedded_paths("", &bytes) {
                    if reference.contains(&path) || recovery.contains(reference, &path) {
                        request(
                            requests,
                            &path,
                            true,
                            &format!("source:{}", entry.path().display()),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn options() -> Result<Options> {
    let mut values = BTreeMap::<String, PathBuf>::new();
    let mut args = std::env::args().skip(1);
    while let Some(key) = args.next() {
        if key == "--help" {
            println!("asset_scan --reference <Data> --wow <Data> --output <scan.json> --staging <directory> [--requests <newline-paths.txt>]\nRead-only source resolution; faithful bytes, conservative reference superset, no implicit unreviewed WoW fallback.");
            std::process::exit(0);
        }
        if !matches!(
            key.as_str(),
            "--reference" | "--wow" | "--output" | "--staging" | "--requests"
        ) {
            bail!("unknown option {key}");
        }
        let value = args
            .next()
            .ok_or_else(|| anyhow!("missing value for {key}"))?;
        ensure!(
            values.insert(key.clone(), value.into()).is_none(),
            "duplicate option {key}"
        );
    }
    let mut required = |key: &str| {
        values
            .remove(key)
            .ok_or_else(|| anyhow!("required option {key}"))
    };
    Ok(Options {
        reference: required("--reference")?,
        wow: required("--wow")?,
        output: required("--output")?,
        staging: required("--staging")?,
        requests: values.remove("--requests"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_paths_cannot_escape_staging_and_hash_aliases_deduplicate() {
        for invalid in [
            "../x.blp",
            "A/../../x.blp",
            "C:/x.blp",
            "\\\\host\\x.blp",
            "A/{x}.blp",
        ] {
            assert!(normalize(invalid).is_none(), "{invalid}");
        }
        let mut requests = BTreeMap::new();
        request(&mut requests, r"Interface/Icons/Thing.blp", false, "model");
        request(
            &mut requests,
            r"INTERFACE\\ICONS\\THING.BLP",
            true,
            "runtime",
        );
        assert_eq!(requests.len(), 1);
        assert!(requests.values().next().unwrap().required);
        assert_eq!(requests.values().next().unwrap().owners.len(), 2);
    }

    #[test]
    fn embedded_references_preserve_spaces_and_normalize_models() {
        let refs = embedded_paths(r"world\a\root.wmo", b"\0Textures\\a.blp\0World\\B\\thing.mdx\0Sound\\Music\\Musical Moments\\battle.mp3\0local.blp\0");
        assert!(refs.contains(r"textures\a.blp"));
        assert!(refs.contains(r"world\b\thing.m2"));
        assert!(refs.contains(r"sound\music\musical moments\battle.mp3"));
        assert!(refs.contains(r"world\a\local.blp"));
        assert_eq!(refs.len(), 4);
    }

    #[test]
    fn source_scan_uses_full_paths_without_inventing_dynamic_assets() {
        let refs = embedded_paths("", br#"r"Interface\Icons\Skill.blp"; "World\\thing.m2"; "Interface\Icons\{icon}.blp"; "partial.blp""#);
        assert_eq!(
            refs,
            BTreeSet::from([
                r"interface\icons\skill.blp".into(),
                r"world\thing.m2".into()
            ])
        );
    }
}
