//! Finite migration inputs resolved through the production Menilla catalogs.
//! This is an offline closure, not a runtime recovery or a second asset decoder.
use anyhow::{Context, Result};
use benilla_formats as bf;
use menilla_assets::{
    appearance::virtual_items::{self, VirtualItem},
    spell_visual::{SourceSpellCatalog, SpellVisualStage},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use survivors_client::assets::content::REGION_ACTOR_DISPLAYS;
use survivors_core::{BOSS_VISUAL_SPELLS, BossId, RaceId, SOURCE_VISUAL_SPELLS, SkillId};

#[derive(Default)]
pub struct Closure {
    pub files: BTreeMap<String, BTreeSet<String>>,
    pub chain_bindings: Vec<Value>,
    pub phase_items: Vec<Value>,
    pub model_sound_kit_gaps: Vec<Value>,
}
impl Closure {
    fn add(&mut self, path: &str, owner: &str) {
        self.files
            .entry(path.replace('/', "\\").to_ascii_lowercase())
            .or_default()
            .insert(owner.into());
    }
}

pub fn collect(chain: &mut bf::Chain) -> Result<Closure> {
    let mut out = Closure::default();
    for path in [
        r"DBFilesClient\CameraShakes.dbc",
        r"DBFilesClient\SpellEffectCameraShakes.dbc",
        r"DBFilesClient\SpellChainEffects.dbc",
        r"DBFilesClient\ItemDisplayInfo.dbc",
    ] {
        out.add(path, "unit-behaviors:tables");
    }
    let catalog = SourceSpellCatalog::load(chain)?;
    // Same finite selection as BenillaEffects::load_snapshot. The extra source
    // IDs are its explicit guardian/revival/form visuals, not inferred spells.
    let ids: BTreeSet<_> = SkillId::RUNTIME
        .into_iter()
        .map(|skill| skill.definition().spell_id)
        .chain(RaceId::ALL.into_iter().map(|race| race.racial().spell_id))
        .chain(SOURCE_VISUAL_SPELLS.iter().copied())
        .chain(BOSS_VISUAL_SPELLS.iter().copied())
        .chain([
            15237, 11113, 116, 12654, 133, 20549, 15284, 20600, 6524, 23451, 23505, 23493, 9634,
            768, 15473,
        ])
        .collect();
    for spell_id in ids {
        let definition = catalog.resolve(spell_id, None)?;
        for stage in [
            SpellVisualStage::Precast,
            SpellVisualStage::Cast,
            SpellVisualStage::Impact,
            SpellVisualStage::State,
            SpellVisualStage::Channel,
        ] {
            let Some(kit) = definition.kit(stage) else {
                continue;
            };
            for proc in kit.char_procs().filter_map(|proc| proc.as_chain()) {
                let Some(effect) = catalog.visuals().chain_effect(proc.effect_id) else {
                    continue;
                };
                if effect.texture.is_empty() {
                    continue;
                }
                let owner = format!("chain:{spell_id}:{}:{}", kit.id, proc.effect_id);
                out.add(&effect.texture, &owner);
                out.chain_bindings.push(json!({"spell_id":spell_id,"visual_id":definition.visual_id,
                    "stage":format!("{stage:?}"),"kit":kit.id,"effect":proc.effect_id,"texture":effect.texture}));
            }
        }
    }
    let creatures = bf::load_creature_catalog(chain)?;
    for &(role, original, display, _) in REGION_ACTOR_DISPLAYS {
        let Some(boss) = BossId::ALL
            .into_iter()
            .find(|boss| boss.original_id() == original)
        else {
            continue;
        };
        let phases = boss.equipment_displays();
        if phases.iter().flatten().all(|&id| id == 0) {
            continue;
        }
        let creature = creatures
            .model(display)
            .context("phase-equipped creature display absent")?;
        let body_path =
            bf::m2_file_name(&creature.model_path).context("phase body has no M2 path")?;
        let body = chain.read(&body_path)?;
        let mut meshes = Vec::new();
        let prepared = virtual_items::append(
            chain,
            &body,
            &phases
                .iter()
                .map(|phase| phase.map(VirtualItem::display))
                .collect::<Vec<_>>(),
            &mut meshes,
        )?;
        for row in prepared {
            let id = row["display_id"]
                .as_u64()
                .context("prepared virtual item lacks display id")?;
            let owner = format!("phase-equipment:{role}:{id}");
            out.add(
                row["source_m2"]
                    .as_str()
                    .context("prepared virtual item lacks source")?,
                &owner,
            );
            if let Some(texture) = row["object_texture"].as_str() {
                out.add(texture, &owner);
            }
            out.phase_items
                .push(json!({"role":role,"body_display":display,"item":row}));
        }
        for mesh in meshes {
            if let Some(texture) = mesh.texture {
                out.add(&texture, &format!("phase-equipment:{role}:prepared-mesh"));
            }
        }
    }
    let sounds = bf::load_sound_kit_catalog(chain)?;
    let mut queue: VecDeque<_> = out
        .files
        .keys()
        .filter(|path| path.ends_with(".m2") || path.ends_with(".mdx"))
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let bytes = chain.read(&path)?;
        for dependency in crate::asset_source::embedded_paths(&path, &bytes) {
            out.add(&dependency, &format!("phase-equipment:embedded:{path}"));
            if dependency.ends_with(".m2") && !seen.contains(&dependency) {
                queue.push_back(dependency);
            }
        }
        let kits: BTreeSet<_> = bf::parse_m2_animations(&bytes)
            .iter()
            .flat_map(|clip| &clip.events)
            .filter(|event| matches!(&event.ident, b"$SND" | b"$DSO" | b"$DSL") && event.data != 0)
            .map(|event| event.data)
            .collect();
        for id in kits {
            if let Some(kit) = sounds.get(id) {
                for (file, _) in &kit.files {
                    out.add(file, &format!("m2-soundkit:{path}:{id}"));
                }
            } else {
                out.model_sound_kit_gaps
                    .push(json!({"model":path,"kit":id,"reason":"source SoundEntries row absent"}));
            }
        }
    }
    Ok(out)
}
