//! Read-only standalone closure, with optional exact missing-file staging.
//! Never opens an output MPQ or changes the accepted bundle/installations.
use anyhow::{bail, ensure, Context, Result};
use benilla_formats::Chain;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use wow_assets_tool::asset_source::{
    canonical_destination, hash, resolve_asset, stage, stage_path, DeclaredChainTextureSources,
    DeclaredSoundSources,
};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() >= 3,
        "usage: combat_audio_scan BUNDLE.mpq REPORT.json REQUIRED_PATHS.txt [--stage-missing DIR --reference DATA --wow DATA] [--unit-behaviors] [--final-feedback]"
    );
    let mut staging = None;
    let mut reference = None;
    let mut wow = None;
    let mut unit_behaviors = false;
    let mut final_feedback = false;
    let mut index = 3;
    while index < args.len() {
        let flag = args[index].to_string_lossy();
        if flag == "--unit-behaviors" {
            unit_behaviors = true;
            index += 1;
            continue;
        }
        if flag == "--final-feedback" {
            final_feedback = true;
            index += 1;
            continue;
        }
        let value = PathBuf::from(args.get(index + 1).context("option needs a path")?);
        match flag.as_ref() {
            "--stage-missing" => staging = Some(value),
            "--reference" => reference = Some(value),
            "--wow" => wow = Some(value),
            _ => bail!("unknown option: {flag}"),
        }
        index += 2;
    }
    ensure!(
        staging.is_some() == reference.is_some() && staging.is_some() == wow.is_some(),
        "staging requires --stage-missing, --reference and --wow together"
    );
    ensure!(
        !(unit_behaviors || final_feedback) || reference.is_some(),
        "extra migration closures require the declared staging/reference/wow inputs"
    );
    let bundle_path = std::fs::canonicalize(&args[0])?;
    for output in [&args[1], &args[2]] {
        ensure!(
            canonical_destination(Path::new(output))? != bundle_path,
            "report would overwrite accepted bundle"
        );
    }
    let mut bundle = Chain::open(&bundle_path)?;
    let marker_bytes = bundle.read(r"Myth\AssetBundle.json")?;
    let marker: Value = serde_json::from_slice(&marker_bytes)?;
    ensure!(
        marker["format"] == "myth-survivors-mpq-v1"
            && marker["schema_version"] == 1
            && marker["external_fallback"] == false,
        "unsupported bundle marker or external fallback enabled"
    );
    let inventory_bytes = bundle.read(r"Myth\AssetInventory.json")?;
    let inventory_hash = hash(&inventory_bytes);
    ensure!(
        marker["inventory_sha256"].as_str() == Some(inventory_hash.as_str()),
        "accepted bundle inventory SHA mismatch"
    );
    let inventory: Value = serde_json::from_slice(&inventory_bytes)?;
    let members = inventory["files"]
        .as_array()
        .context("bundle inventory lacks files")?;
    ensure!(
        marker["files"].as_u64() == Some(members.len() as u64),
        "accepted bundle inventory count mismatch"
    );
    let mut closure = wow_assets_tool::combat_audio::collect(&mut bundle)?;
    let behavior_inputs = if unit_behaviors {
        let mut original = Chain::open(reference.as_ref().context("reference absent")?)?;
        let inputs = wow_assets_tool::unit_behaviors::collect(&mut original)?;
        for (path, owners) in &inputs.files {
            closure
                .files
                .entry(path.clone())
                .or_default()
                .extend(owners.iter().cloned());
        }
        Some(inputs)
    } else {
        None
    };
    let feedback_inputs = if final_feedback {
        let mut original = Chain::open(reference.as_ref().context("reference absent")?)?;
        let stock_path = wow.as_ref().context("wow absent")?;
        let stock = Chain::open(stock_path)?;
        let recovery = survivors_client::assets::content::SupplementalSource::from_path(
            &original,
            Some(stock_path),
        )?;
        let inputs = wow_assets_tool::final_feedback::collect(&mut original, &stock, &recovery)?;
        for (path, owners) in &inputs.files {
            closure
                .files
                .entry(path.clone())
                .or_default()
                .extend(owners.iter().cloned());
        }
        Some(inputs)
    } else {
        None
    };
    let mut missing = Vec::new();
    let mut present = 0;
    for (path, owners) in &closure.files {
        match bundle.read(path) {
            Ok(bytes) if !bytes.is_empty() => present += 1,
            result => missing.push(json!({"path":path,"owners":owners,
                "error":result.err().map(|error| error.to_string()).unwrap_or_else(|| "empty member".into())})),
        }
    }
    let mut report = json!({"bundle":bundle_path,"reader":"production benilla_formats::Chain (single MPQ)",
        "external_fallback":false,"kit_count":closure.kits.len(),"kits":closure.kits,
        "required_files":closure.files.len(),"present":present,"missing_files":missing,
        "source_kit_rows_absent":closure.missing_kit_rows,
        "base_inventory":inventory,"base_marker":marker,"base_inventory_sha256":inventory_hash,
        "files":[],"errors":[],"missing_required":[],
        "qualification":"Game actors, supported player bodies/forms and primary weapon combat routes; source kit-row holes remain silent, never substituted"});
    if let Some(inputs) = behavior_inputs {
        report["unit_behaviors"] = json!({"chain_bindings":inputs.chain_bindings,"phase_items":inputs.phase_items,
            "model_sound_kit_gaps":inputs.model_sound_kit_gaps,"required_paths":inputs.files});
    }
    if let Some(inputs) = feedback_inputs {
        report["errors"]
            .as_array_mut()
            .unwrap()
            .extend(inputs.errors.iter().cloned());
        report["final_feedback"] = json!({"blood_models":inputs.blood_models,"footprint_inks":inputs.footprint_inks,
            "model_sound_kit_gaps":inputs.model_sound_kit_gaps,"required_paths":inputs.files});
    }
    if let (Some(staging), Some(reference), Some(wow)) = (staging, reference, wow) {
        let reference_path = std::fs::canonicalize(reference)?;
        let wow_path = std::fs::canonicalize(wow)?;
        let staging = canonical_destination(&staging)?;
        for source in [&reference_path, &wow_path] {
            ensure!(
                !staging.starts_with(source),
                "staging must be outside source installations"
            );
            for output in [&args[1], &args[2]] {
                ensure!(
                    !canonical_destination(Path::new(output))?.starts_with(source),
                    "report must be outside source installations"
                );
            }
        }
        std::fs::create_dir_all(&staging)?;
        stage(
            &staging,
            &staging.join("base-inventory.json"),
            &inventory_bytes,
        )?;
        stage(&staging, &staging.join("base-marker.json"), &marker_bytes)?;
        let original = Chain::open(&reference_path)?;
        let sounds = DeclaredSoundSources::open(&wow_path)?;
        let chain_textures = closure
            .files
            .keys()
            .any(|path| DeclaredChainTextureSources::handles(path))
            .then(|| DeclaredChainTextureSources::open(&wow_path))
            .transpose()?;
        let wow = Chain::open(&wow_path)?;
        let recovery = survivors_client::assets::content::SupplementalSource::from_path(
            &original,
            Some(&wow_path),
        )?;
        for row in &missing {
            let path = row["path"].as_str().context("missing exact sound path")?;
            let declared_sound = path.starts_with("sound\\")
                && closure.files[path].iter().any(|owner| {
                    owner.starts_with("combat-soundkit:") || owner.starts_with("m2-soundkit:")
                });
            let resolved = if declared_sound {
                sounds.resolve(&original, path)
            } else if let Some(textures) = chain_textures
                .as_ref()
                .filter(|_| DeclaredChainTextureSources::handles(path))
            {
                textures.resolve(&original, path)
            } else {
                resolve_asset(&original, &wow, &recovery, path)
            };
            match resolved {
                Ok(Some(resolved)) => {
                    let destination = stage_path(&staging.join("files"), path);
                    match stage(&staging, &destination, &resolved.bytes) {
                        Ok(()) => report["files"].as_array_mut().unwrap().push(json!({
                            "path":path,"bytes":resolved.bytes.len(),"sha256":hash(&resolved.bytes),
                            "staged_path":destination,"owners":row["owners"],"dependencies":[],
                            "source":{"kind":resolved.kind,"archive":resolved.archive,"selection":resolved.selection,
                                "reference_sha256":resolved.reference_hash,"wow_sha256":resolved.wow_hash}})),
                        Err(error) => report["errors"].as_array_mut().unwrap().push(json!({"path":path,"error":format!("{error:#}")})),
                    }
                }
                Ok(None) => report["missing_required"].as_array_mut().unwrap().push(json!({
                    "path":path,"owners":row["owners"],"reason":if original.find_file_archive(path).is_some() {
                        "reference_delete_marker_or_unreadable_reference_entry"
                    } else if declared_sound { "exact_path_absent_from_reference_and_named_sound_MPQ_patch_MPQ" }
                    else { "not_available_under_audited_source_policy" }})),
                Err(error) => report["errors"].as_array_mut().unwrap().push(json!({"path":path,"error":format!("{error:#}")})),
            }
        }
        report["staging"] = json!(staging);
        report["sources"] = json!({"reference":reference_path,"wow":wow_path});
        report["policy"] = json!(
            "Same asset_scan policy: Reference/delete first; existing exact supplemental allowlist; declared SoundEntries from named sound.MPQ then patch.MPQ; only two SHA-qualified chain textures from named texture.MPQ then patch.MPQ. No patch-2+, MPQ write or runtime fallback."
        );
    }
    for output in [&args[1], &args[2]] {
        if let Some(parent) = Path::new(output)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&args[1], serde_json::to_vec_pretty(&report)?)?;
    let required = missing
        .iter()
        .map(|row| row["path"].as_str().context("missing exact path"))
        .collect::<Result<Vec<_>>>()?;
    std::fs::write(
        &args[2],
        required.join("\n") + if required.is_empty() { "" } else { "\n" },
    )?;
    println!(
        "{}",
        json!({"required_files":closure.files.len(),"present":present,"missing_files":missing.len(),
        "staged":report["files"].as_array().unwrap().len(),"errors":report["errors"].as_array().unwrap().len(),
        "missing_required":report["missing_required"].as_array().unwrap().len(),"source_kit_rows_absent":closure.missing_kit_rows})
    );
    ensure!(
        report["errors"].as_array().unwrap().is_empty()
            && report["missing_required"].as_array().unwrap().is_empty(),
        "exact sound staging has missing/invalid inputs; inspect report"
    );
    Ok(())
}
