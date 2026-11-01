//! Read-only independent-bundle audit. Does not open profiles, publish assets or use a GPU.
use anyhow::{ensure, Context, Result};
use benilla_formats::{Chain, CharCreateCatalog};
use menilla_assets::CharacterAppearanceRequest;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .context("truncated DBC integer")?
            .try_into()?,
    ))
}

/// Exact names from all creatable CharSections rows. Audits every available
/// customization texture, not only the zero-choice model rendered below.
fn section_textures(chain: &Chain) -> Result<BTreeMap<(u8, u8), BTreeSet<String>>> {
    let bytes = chain.read(r"DBFilesClient\CharSections.dbc")?;
    ensure!(bytes.get(..4) == Some(b"WDBC"), "CharSections is not WDBC");
    let count = u32_at(&bytes, 4)? as usize;
    let fields = u32_at(&bytes, 8)?;
    let stride = u32_at(&bytes, 12)? as usize;
    ensure!(
        fields == 10 && stride == 40,
        "CharSections layout differs from pinned parser"
    );
    let strings = bytes
        .get(20 + count * stride..)
        .context("truncated CharSections records")?;
    let mut result = BTreeMap::<_, BTreeSet<String>>::new();
    for i in 0..count {
        let row = 20 + i * stride;
        let race = u32_at(&bytes, row + 4)?;
        let sex = u32_at(&bytes, row + 8)?;
        if !(1..=8).contains(&race) || sex > 1 || u32_at(&bytes, row + 36)? & 1 != 0 {
            continue;
        }
        let names = result.entry((race as u8, sex as u8)).or_default();
        for col in 6..=8 {
            let offset = u32_at(&bytes, row + col * 4)? as usize;
            let tail = strings
                .get(offset..)
                .context("CharSections texture offset outside string table")?;
            let end = tail
                .iter()
                .position(|&b| b == 0)
                .context("unterminated DBC texture")?;
            let name = std::str::from_utf8(&tail[..end])?;
            if !name.is_empty() {
                names.insert(name.to_owned());
            }
        }
    }
    Ok(result)
}

fn decode(chain: &mut Chain, class: u8, request: CharacterAppearanceRequest) -> Value {
    let started = std::time::Instant::now();
    match survivors_client::assets::content::model::decode_character_appearance_with_identity(
        chain, class, request,
    ) {
        Ok(model) => json!({
            "passed":true,"request":request,"seconds":started.elapsed().as_secs_f64(),
            "source_m2":model.metadata["source_m2"],"source_archive":model.metadata["source_archive"],
            "bones":model.bones.len(),"clips":model.clips.iter().map(|c|json!({"name":c.name,"samples":c.times.len(),"tracks":c.bones.len()})).collect::<Vec<_>>(),
            "textures":model.textures.keys().collect::<BTreeSet<_>>(),"validation":model.metadata["validation"],
            "appearance":model.metadata["appearance"],
        }),
        Err(error) => {
            json!({"passed":false,"request":request,"seconds":started.elapsed().as_secs_f64(),"error":format!("{error:#}")})
        }
    }
}

fn main() -> Result<()> {
    let mut data = PathBuf::from("assets/packs/myth-survivors.mpq");
    let mut output = PathBuf::from("artifacts/race-contract/appearance-audit.json");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("missing value for {arg}"))?;
        match arg.as_str() {
            "--data" => data = value.into(),
            "--output" => output = value.into(),
            _ => anyhow::bail!("unknown argument {arg}"),
        }
    }
    let mut chain = Chain::open(&data)?;
    let bundle = survivors_client::assets::content::asset_bundle::descriptor(&chain)?
        .context("Audit requires independent bundle; external fallback forbidden")?;
    let catalog = CharCreateCatalog::load(&mut chain)?;
    let creatures = benilla_formats::load_creature_catalog(&mut chain)?;
    let all_textures = section_textures(&chain)?;
    let mut decoded_textures = BTreeMap::<String, Option<String>>::new();
    let mut rows = Vec::new();
    for race_id in 1..=8 {
        for sex in 0..=1 {
            let ranges = catalog.ranges(race_id, sex).context("DBC ranges missing")?;
            let display = catalog
                .body_display(race_id, sex)
                .context("DBC body display missing")?;
            let source = &creatures
                .model(display)
                .context("Creature display missing")?
                .model_path;
            let names = all_textures
                .get(&(race_id, sex))
                .cloned()
                .unwrap_or_default();
            let mut missing = Vec::new();
            for name in &names {
                let error = decoded_textures.entry(name.to_owned()).or_insert_with(|| {
                    benilla_formats::read_texture_mip_chain(&mut chain, name)
                        .err()
                        .map(|e| format!("{e:#}"))
                });
                if let Some(error) = error {
                    missing.push(json!({"path":name,"error":error}));
                }
            }
            let mut request = menilla_assets::CharacterAppearanceRequest {
                race_id: 1,
                sex: 1,
                skin: 0,
                face: 0,
                hair_style: 0,
                hair_color: 0,
                facial_hair: 0,
                display_ids: [0; 10],
                weapon_sheathed: false,
                show_helmet: true,
            };
            request.race_id = race_id;
            request.sex = sex;
            let baseline = decode(&mut chain, 1, request);
            request.skin = ranges.skin - 1;
            request.face = ranges.face - 1;
            request.hair_style = ranges.hair_style - 1;
            request.hair_color = catalog.hair_colors(race_id, sex, request.hair_style) - 1;
            request.facial_hair = ranges.facial_hair - 1;
            // Known source hood display exercises per-race helmet geometry and masks.
            request.display_ids[0] = 8415;
            let customized_helmet = decode(&mut chain, 1, request);
            eprintln!("race {race_id} sex {sex}: body={} customized_helmet={} CharSections textures={}/{}", baseline["passed"],customized_helmet["passed"],names.len()-missing.len(),names.len());
            rows.push(json!({"race_id":race_id,"sex":sex,"race_file":catalog.race_file(race_id),"body_display":display,"dbc_model_path":source,
                "ranges":{"skin":ranges.skin,"face":ranges.face,"hair_style":ranges.hair_style,"hair_color":ranges.hair_color,"facial_hair":ranges.facial_hair},
                "creatable_section_textures":names.len(),"missing_section_textures":missing,
                "baseline":baseline,"customized_helmet":customized_helmet}));
        }
    }
    let passed = rows.iter().all(|r| {
        r["baseline"]["passed"] == true
            && r["customized_helmet"]["passed"] == true
            && r["missing_section_textures"]
                .as_array()
                .is_some_and(Vec::is_empty)
    });
    let report = json!({"passed":passed,"bundle":bundle,"data":std::fs::canonicalize(data)?,"external_fallback":false,
        "coverage":"16 bodies: zero customizations + maximum DBC customizations with hood8415; every creatable CharSections texture decoded; no GPU, gameplay, every outfit or every customization combination acceptance", "rows":rows});
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&output, serde_json::to_vec_pretty(&report)?)?;
    eprintln!("Report: {}", output.display());
    ensure!(
        passed,
        "Some identity/texture probes failed; see written report"
    );
    Ok(())
}
