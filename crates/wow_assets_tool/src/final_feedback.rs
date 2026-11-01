//! Bounded offline blood/footprint/foam closure using production provider definitions.
//! Resolution policy is injected from the existing asset_source module, never runtime recovery.
use crate::asset_source::{embedded_paths, normalize, resolve_asset};
use anyhow::{Context, Result};
use benilla_formats as bf;
use menilla_assets::source_blood::BloodCatalog;
use menilla_world::{
    effects::kernel::prepare::{self, TextureTable},
    runtime::source_surface_feedback::{PreparedSurfaceFeedback, RING_TEXTURE, WAKE_TEXTURE},
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
};
use survivors_client::assets::content::SupplementalSource;
#[derive(Default)]
pub struct Closure {
    pub files: BTreeMap<String, BTreeSet<String>>,
    pub blood_models: Vec<Value>,
    pub footprint_inks: Vec<Value>,
    pub model_sound_kit_gaps: Vec<Value>,
    pub errors: Vec<Value>,
}
impl Closure {
    fn add(&mut self, path: &str, owner: &str) -> Result<()> {
        let path = normalize(path).context("invalid final-feedback dependency")?;
        self.files.entry(path).or_default().insert(owner.into());
        Ok(())
    }
}
pub fn collect(
    reference: &mut bf::Chain,
    wow: &bf::Chain,
    recovery: &SupplementalSource,
) -> Result<Closure> {
    let mut out = Closure::default();
    for path in [
        r"DBFilesClient\UnitBlood.dbc",
        r"DBFilesClient\UnitBloodLevels.dbc",
        r"DBFilesClient\FootprintTextures.dbc",
        r"DBFilesClient\CreatureDisplayInfo.dbc",
        r"DBFilesClient\CreatureModelData.dbc",
        r"DBFilesClient\CreatureSoundData.dbc",
        r"DBFilesClient\CreatureDisplayInfoExtra.dbc",
        r"DBFilesClient\SpellVisual.dbc",
        r"DBFilesClient\SpellVisualKit.dbc",
        r"DBFilesClient\SpellVisualEffectName.dbc",
    ] {
        out.add(path, "final-feedback:production-tables")?;
    }
    let blood = BloodCatalog::load(reference)?;
    for model in blood.models() {
        let path = bf::m2_file_name(&model.path).context("blood effect path is not M2")?;
        out.add(&path, &format!("blood-effect:{}", model.effect_id))?;
        out.blood_models
            .push(json!({"effect_id":model.effect_id,"path":path}));
    }
    out.blood_models.sort_by_key(|v| {
        (
            v["effect_id"].as_u64().unwrap_or(0),
            v["path"].as_str().unwrap_or("").to_owned(),
        )
    });
    out.blood_models.dedup();
    let surfaces = PreparedSurfaceFeedback::read(reference)?;
    for (id, path) in surfaces.texture_paths() {
        out.add(path, &format!("footprint-ink:{id}"))?;
        out.footprint_inks.push(json!({"id":id,"path":path}));
    }
    for path in [RING_TEXTURE, WAKE_TEXTURE] {
        out.add(path, "water-foam:raw-stencil")?;
    }
    // Source Rust widgets load these paths directly, independently of FrameXML references.
    for path in [
        r"Interface\Tooltips\Nameplate-Border.blp",
        r"Interface\Tooltips\Nameplate-Glow.blp",
        r"Interface\TargetingFrame\UI-TargetingFrame-Skull.blp",
        r"Interface\TargetingFrame\UI-RaidTargetingIcons.blp",
        r"Interface\TargetingFrame\UI-TargetingFrame-BarFill.blp",
    ] {
        out.add(path, "nameplates:source-widget-texture")?;
    }
    let sounds = bf::load_sound_kit_catalog(reference)?;
    let mut queue: VecDeque<_> = out
        .files
        .keys()
        .filter(|p| p.ends_with(".m2"))
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(resolved) = resolve_asset(reference, wow, recovery, &path)? else {
            continue;
        };
        // The production preparation discovers material stages, emitter textures,
        // geometry children and accepted recursive emitters. Capture its exact reads.
        let reads = RefCell::new(BTreeSet::new());
        let read = |requested: &str| -> Result<Vec<u8>> {
            let key = normalize(requested).context("invalid prepared effect dependency")?;
            reads.borrow_mut().insert(key.clone());
            resolve_asset(reference, wow, recovery, &key)?
                .map(|r| r.bytes)
                .with_context(|| format!("exact source dependency unavailable: {key}"))
        };
        let mut textures = Vec::new();
        let mut texture_paths = Vec::new();
        let mut table = TextureTable {
            textures: &mut textures,
            paths: &mut texture_paths,
        };
        if let Err(error) = prepare::model(&read, &read, &mut table, &path, None) {
            out.errors.push(json!({"path":path,"phase":"production-effect-prepare","error":format!("{error:#}")}));
        }
        let mut dependencies = embedded_paths(&path, &resolved.bytes);
        dependencies.extend(reads.into_inner());
        dependencies.extend(texture_paths.into_iter().filter_map(|p| normalize(&p)));
        dependencies.remove(&path);
        for dependency in dependencies {
            out.add(&dependency, &format!("final-feedback-model:{path}"))?;
            if dependency.ends_with(".m2") && !seen.contains(&dependency) {
                queue.push_back(dependency);
            }
        }
        let kits: BTreeSet<_> = bf::parse_m2_animations(&resolved.bytes)
            .iter()
            .flat_map(|clip| &clip.events)
            .filter(|event| matches!(&event.ident, b"$SND" | b"$DSO" | b"$DSL") && event.data != 0)
            .map(|event| event.data)
            .collect();
        for id in kits {
            if let Some(kit) = sounds.get(id) {
                for (file, _) in &kit.files {
                    out.add(file, &format!("m2-soundkit:{path}:{id}"))?;
                }
            } else {
                out.model_sound_kit_gaps
                    .push(json!({"model":path,"kit":id,"reason":"source SoundEntries row absent"}));
            }
        }
    }
    Ok(out)
}
