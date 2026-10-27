//! Read-only exact-path FX closure against the shipped and original 1.12 archives.
use anyhow::{Context, Result};
use benilla_formats as bf;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::Path,
};

fn model_path(path: &str) -> String {
    let path = path.replace('/', "\\");
    if path.to_ascii_lowercase().ends_with(".mdx") {
        format!("{}.m2", &path[..path.len() - 4])
    } else {
        path
    }
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut chain = bf::Chain::open(Path::new("Data"))?;
    let supplement = bf::Chain::open(Path::new("WoW-1.12.1/Data"))?;
    let source: Value = serde_json::from_slice(&std::fs::read(
        root.join("crates/survivors_core/src/content/classes-source.json"),
    )?)?;
    let mut spells = BTreeSet::<u32>::new();
    for c in source["classes"].as_array().unwrap() {
        for s in c["spells"].as_array().unwrap() {
            spells.insert(s["spell_id"].as_u64().unwrap() as u32);
        }
    }
    for s in source["auxiliary_spells"].as_array().unwrap() {
        spells.insert(s["spell_id"].as_u64().unwrap() as u32);
    }
    for (file, constant) in [
        ("content/effects.rs", "SOURCE_VISUAL_SPELLS"),
        (
            "simulation/all_region_actions_data.rs",
            "BOSS_VISUAL_SPELLS",
        ),
    ] {
        let text = std::fs::read_to_string(root.join("crates/survivors_core/src").join(file))?;
        let array = text
            .split(constant)
            .nth(1)
            .context("constant missing")?
            .split("&[")
            .nth(2)
            .or_else(|| text.split(constant).nth(1)?.split("= &[").nth(1))
            .context("array missing")?
            .split(']')
            .next()
            .unwrap();
        for s in array.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            spells.insert(s.parse()?);
        }
    }
    spells.extend([
        15237, 11113, 116, 12654, 133, 20549, 15284, 20600, 6524, 23451, 23505, 23493, 9634, 768,
        15473,
    ]);
    let catalog = bf::load_spell_catalog(&mut chain)?;
    let visuals = bf::load_spell_visual_catalog(&mut chain)?;
    let mut owners = BTreeMap::<String, Vec<String>>::new();
    for id in &spells {
        let spell = catalog.get(*id).context("source spell missing")?;
        if spell.visual == 0 {
            continue;
        }
        let stages = visuals
            .stages(spell.visual)
            .context("source visual missing")?;
        for (stage, kit_id) in [
            ("precast", stages.precast),
            ("cast", stages.cast),
            ("impact", stages.impact),
            ("state", stages.state),
            ("channel", stages.channel),
        ] {
            if let Some(kit) = visuals.kit(kit_id) {
                for (_, effect) in kit.effects() {
                    if let Some(path) = visuals.effect_path(effect) {
                        owners
                            .entry(model_path(path))
                            .or_default()
                            .push(format!("spell:{id}:{stage}:kit:{kit_id}"));
                    }
                }
            }
        }
        for (stage, effect) in [
            ("missile", stages.missile_model),
            ("area", stages.area_effect),
        ] {
            if let Some(path) = visuals.effect_path(effect) {
                owners
                    .entry(model_path(path))
                    .or_default()
                    .push(format!("spell:{id}:{stage}"));
            }
        }
    }
    let go = bf::load_gameobject_catalog(&mut chain)?;
    for id in [4831, 5931, 5995, 5991, 6671] {
        owners
            .entry(model_path(go.model_path(id).context("GO model missing")?))
            .or_default()
            .push(format!("gameobject:{id}"));
    }
    owners
        .entry(r"WORLD\GENERIC\ACTIVEDOODADS\INSTANCEPORTAL\INSTANCEPORTAL.m2".into())
        .or_default()
        .push("SM:instance_portal".into());
    for shard in [
        "Blizzard_Impact_Base",
        "RainOfFire_Impact_Base",
        "CallLightning_Impact",
        "FlamestrikeSmall_Impact_Base",
        "DeathAndDecay_Area_Base",
        "ArcaneShot_Area",
        "StarShards_Impact_Base",
    ] {
        owners
            .entry(format!("Spells\\{shard}.m2"))
            .or_default()
            .push("area-kit:shard-char-proc:source-table".into());
    }
    let mut queue: VecDeque<_> = owners.keys().cloned().collect();
    let mut seen = BTreeSet::new();
    let mut textures = BTreeMap::<String, Vec<String>>::new();
    let mut model_errors = Vec::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.to_ascii_lowercase()) {
            continue;
        }
        let result = (|| -> Result<()> {
            let bytes = chain.read(&path)?;
            for mesh in bf::load_m2_mesh(&mut chain, &path)? {
                if let Some(texture) = mesh.texture {
                    textures.entry(texture).or_default().push(path.clone());
                }
                if let Some(texture) = mesh.stage1.and_then(|stage| stage.texture) {
                    textures
                        .entry(texture)
                        .or_default()
                        .push(format!("{path}:stage1"));
                }
            }
            for e in bf::parse_m2_particle_emitters(&bytes)? {
                if let Some(texture) = e.texture {
                    textures.entry(texture).or_default().push(path.clone());
                }
                for child in [e.geometry_model, e.recursion_model].into_iter().flatten() {
                    let child = model_path(&child);
                    owners
                        .entry(child.clone())
                        .or_default()
                        .push(format!("emitter:{path}"));
                    queue.push_back(child);
                }
            }
            for r in bf::parse_m2_ribbon_emitters(&bytes)? {
                if let Some(texture) = r.texture {
                    textures.entry(texture).or_default().push(path.clone());
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            model_errors.push(json!({"path":path,"error":format!("{e:#}")}));
        }
    }
    let mut missing = Vec::new();
    let mut invalid = Vec::new();
    let outdir = root.join("artifacts/all-content/fx-recovered");
    std::fs::create_dir_all(&outdir)?;
    for (path, model_owners) in &textures {
        match chain.read(path) {
            Ok(bytes) => {
                if let Err(e) = benilla_blp::decode(&bytes) {
                    invalid.push(json!({"path":path,"error":e.to_string()}));
                }
            }
            Err(e) => {
                let recovery = match supplement.read(path) {
                    Ok(bytes) => {
                        let image = benilla_blp::decode(&bytes)?;
                        let rel = path.replace('\\', "/");
                        let target = outdir.join(rel);
                        std::fs::create_dir_all(target.parent().unwrap())?;
                        std::fs::write(&target, &bytes)?;
                        json!({"available":true,"archive":supplement.find_file_archive(path),"bytes":bytes.len(),"extracted":target,"width":image.mips[0].width,"height":image.mips[0].height})
                    }
                    Err(error) => json!({"available":false,"error":error.to_string()}),
                };
                missing.push(json!({"path":path,"models":model_owners,"installed_error":e.to_string(),"supplemental":recovery}));
            }
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"spell_count":spells.len(),"model_count":seen.len(),"texture_count":textures.len(),"model_owners":owners,"missing":missing,"invalid":invalid,"model_errors":model_errors,"scope":"source spell stages, source auxiliary/Boss IDs, world objects, recursive emitter models; exact paths only"})
        )?
    );
    Ok(())
}
