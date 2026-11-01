//! Read-only MPQ audit for omitted summon and routed audio source files.
//!
//! `cargo run -p wow_assets_tool --bin missing_asset_audit -- DATA REPORT.json [AUDIO_ACCEPTANCE.json]`
//! An MPQ listfile is not exhaustive: exact-path hash lookup is reported separately.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use menilla_assets::model_prepare::decode_static_model;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};
use survivors_client::assets::content::model::SUPPLEMENTAL_ASSET_PATHS;

const MODEL_DBC: &str = r"DBFilesClient\CreatureModelData.dbc";
const DISPLAY_DBC: &str = r"DBFilesClient\CreatureDisplayInfo.dbc";

fn interesting(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    ["egg", "cocoon", "webwrap", "web_wrap"]
        .iter()
        .any(|term| path.contains(term))
}

fn m2_path(path: &str) -> String {
    match path.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("mdx") => format!("{stem}.m2"),
        _ => path.to_owned(),
    }
}

fn lookup(chain: &Chain, path: &str) -> Value {
    let archive = chain
        .find_file_archive(path)
        .map(|p| p.display().to_string());
    match chain.read(path) {
        Ok(bytes) => json!({"path":path,"present":true,"archive":archive,
            "bytes":bytes.len(),"magic":String::from_utf8_lossy(&bytes[..bytes.len().min(4)])}),
        Err(error) => json!({"path":path,"present":false,"archive":archive,
            "error":error.to_string()}),
    }
}

/// Only the two fixed-width vanilla DBCs used by this audit. Bounds are checked
/// before exposing rows, so a different client format is an error, not guessed.
fn dbc(bytes: &[u8], fields: usize) -> Result<(Vec<&[u8]>, &[u8])> {
    ensure!(bytes.get(..4) == Some(b"WDBC"), "expected WDBC");
    let word = |offset: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(
            bytes
                .get(offset..offset + 4)
                .context("truncated DBC header")?
                .try_into()?,
        ) as usize)
    };
    let count = word(4)?;
    let record_size = word(12)?;
    ensure!(
        word(8)? == fields && record_size == fields * 4,
        "unexpected DBC schema"
    );
    let end = count
        .checked_mul(record_size)
        .and_then(|n| n.checked_add(20))
        .context("DBC overflow")?;
    let strings_end = end.checked_add(word(16)?).context("DBC overflow")?;
    let records = bytes.get(20..end).context("truncated DBC records")?;
    let strings = bytes
        .get(end..strings_end)
        .context("truncated DBC strings")?;
    Ok((records.chunks_exact(record_size).collect(), strings))
}

fn word(row: &[u8], column: usize) -> u32 {
    u32::from_le_bytes(row[column * 4..column * 4 + 4].try_into().unwrap())
}

fn string_at(strings: &[u8], offset: u32) -> Result<String> {
    let tail = strings
        .get(offset as usize..)
        .context("DBC string offset out of bounds")?;
    let len = tail
        .iter()
        .position(|v| *v == 0)
        .context("unterminated DBC string")?;
    Ok(std::str::from_utf8(&tail[..len])?.to_owned())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        (2..=3).contains(&args.len()),
        "missing_asset_audit DATA REPORT.json [AUDIO_ACCEPTANCE.json]"
    );
    let observed_audio: Vec<String> = if let Some(path) = args.get(2) {
        let report: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        report["audio"]["failed_files"]
            .as_object()
            .context("audio acceptance report lacks audio.failed_files object")?
            .keys()
            .map(|path| {
                ensure!(
                    path.to_ascii_lowercase().starts_with("sound\\"),
                    "unexpected non-audio failed path: {path}"
                );
                Ok(path.clone())
            })
            .collect::<Result<_>>()?
    } else {
        Vec::new()
    };
    let data = Path::new(&args[0]);
    let mut chain = Chain::open(data)?;
    let catalog = benilla_formats::load_creature_catalog(&mut chain)?;
    let model_bytes = chain.read(MODEL_DBC)?;
    let display_bytes = chain.read(DISPLAY_DBC)?;
    let (models, strings) = dbc(&model_bytes, 16)?;
    let (displays, _) = dbc(&display_bytes, 12)?;
    let mut candidates = BTreeSet::new();
    candidates.extend(SUPPLEMENTAL_ASSET_PATHS.iter().map(|p| p.to_string()));
    candidates.extend(observed_audio.iter().cloned());
    let mut dbc_candidates = Vec::new();
    for row in models {
        let path = string_at(strings, word(row, 2))?;
        if interesting(&path) {
            let model_id = word(row, 0);
            let display_ids: Vec<_> = displays
                .iter()
                .filter(|r| word(r, 1) == model_id)
                .map(|r| word(r, 0))
                .collect();
            candidates.insert(path.clone());
            candidates.insert(m2_path(&path));
            dbc_candidates.push(json!({"model_id":model_id,"path":path,"display_ids":display_ids}));
        }
    }
    let targets: Vec<_> = [10056, 16213, 1825]
        .into_iter()
        .map(|display| -> Result<Value> {
            let model = catalog
                .model(display)
                .context("missing display DBC record")?;
            let path = m2_path(&model.model_path);
            candidates.insert(model.model_path.clone());
            candidates.insert(path.clone());
            let variants = [
                model.model_path.clone(),
                path.clone(),
                path.to_ascii_lowercase(),
                path.replace('\\', "/"),
            ];
            Ok(
                json!({"display":display,"dbc_path":model.model_path,"textures":model.textures,
            "lookups":variants.iter().map(|p|lookup(&chain,p)).collect::<Vec<_>>()}),
            )
        })
        .collect::<Result<_>>()?;
    let listed = chain.list()?;
    let listed_candidates: Vec<_> = listed.iter().filter(|e| interesting(&e.name)).map(|e| {
        candidates.insert(e.name.clone());
        json!({"path":e.name,"bytes":e.size,"archive":chain.find_file_archive(&e.name).map(|p|p.display().to_string())})
    }).collect();
    let mut paths: Vec<_> = std::fs::read_dir(data)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("mpq")))
        .collect();
    paths.sort();
    let mut archives = Vec::new();
    for path in paths {
        let archive = Chain::open(&path)?;
        let listfile = archive.read("(listfile)");
        let entries = archive.list()?;
        archives.push(json!({"path":path,"bytes":std::fs::metadata(&path)?.len(),
            "listfile_readable":listfile.is_ok(),"listfile_error":listfile.err().map(|e|e.to_string()),
            "listed_count":entries.len(),
            "supplemental_exact_lookups":SUPPLEMENTAL_ASSET_PATHS.iter()
                .map(|name|lookup(&archive,name)).collect::<Vec<_>>(),
            "observed_audio_lookups":observed_audio.iter()
                .map(|name|lookup(&archive,name)).collect::<Vec<_>>(),
            "exact_target_lookups":targets.iter().map(|t| {
                let path=t["dbc_path"].as_str().unwrap();
                json!({"display":t["display"],"mdx":lookup(&archive,path),"m2":lookup(&archive,&m2_path(path))})
            }).collect::<Vec<_>>() }));
    }
    let mut alternatives = Vec::new();
    for path in [
        r"World\Goober\G_EggSpider.m2",
        r"World\Goober\G_EggAlien.m2",
    ] {
        let result = decode_static_model(&mut chain, path);
        alternatives.push(match result {
            Ok(m)=>json!({"path":path,"decoded":true,"meshes":m.meshes.len(),"note":"Different source model; not an alias for either missing display."}),
            Err(e)=>json!({"path":path,"decoded":false,"error":format!("{e:#}")}),
        });
    }
    let report = json!({"data":std::fs::canonicalize(data)?,"audit":"missing-assets-v3-exact-supplemental-and-observed-audio",
        "scope":"Read-only exact hash lookup in every archive plus DBC and unioned listfiles. Listfiles need not enumerate unnamed files.",
        "targets":targets,"dbc_candidates":dbc_candidates,"listed_count":listed.len(),
        "listed_candidates":listed_candidates,"candidate_lookups":candidates.iter().map(|p|lookup(&chain,p)).collect::<Vec<_>>(),
        "audio_acceptance_report":args.get(2),
        "observed_audio_lookups":observed_audio.iter().map(|p|lookup(&chain,p)).collect::<Vec<_>>(),
        "archives":archives,"native_alternatives":alternatives});
    let output = Path::new(&args[1]);
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "Audited {} archives / {} named entries: {}",
        report["archives"].as_array().unwrap().len(),
        listed.len(),
        output.display()
    );
    Ok(())
}
