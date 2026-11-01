//! Offline exact sound closure for the Game's declared rune GameObject displays.
//! The runtime's pinned formats catalogs own DBC parsing and variation path joining.
use anyhow::{Context, Result};
use benilla_formats as bf;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use survivors_core::RuneKind;

#[derive(Default)]
pub struct Closure {
    pub files: BTreeMap<String, BTreeSet<String>>,
    pub displays: Vec<Value>,
    pub kits: BTreeSet<u32>,
}
impl Closure {
    fn add(&mut self, path: &str, owner: String) -> Result<()> {
        let path = crate::asset_source::normalize(path)
            .context("invalid GameObject sound dependency path")?;
        self.files.entry(path).or_default().insert(owner);
        Ok(())
    }
}
pub fn collect_with_sound_kits(
    chain: &mut bf::Chain,
    kits: &bf::SoundKitCatalog,
) -> Result<Closure> {
    let models = bf::load_gameobject_catalog(chain)?;
    let sounds = bf::load_gameobject_sounds(chain)?;
    let mut out = Closure::default();
    for table in [
        r"DBFilesClient\GameObjectDisplayInfo.dbc",
        r"DBFilesClient\SoundEntries.dbc",
    ] {
        out.add(table, "gameobject:tables".into())?;
    }
    for rune in RuneKind::ALL {
        let definition = rune.definition();
        let display = definition.display_id;
        let model = models.model_path(display).with_context(|| {
            format!("declared rune {rune:?} has no GameObjectDisplayInfo row {display}")
        })?;
        let slots = sounds.slots(display).copied().unwrap_or([0; 10]);
        out.displays.push(json!({"rune":format!("{rune:?}"),"entry":definition.object_entry,"display":display,"model":model,"sound_slots":slots}));
        for (slot, id) in slots.into_iter().enumerate().filter(|(_, id)| *id != 0) {
            let kit = kits.get(id).with_context(|| {
                format!("GameObject display {display} slot {slot} has no SoundEntries row {id}")
            })?;
            out.kits.insert(id);
            for (file, _) in &kit.files {
                out.add(
                    file,
                    format!("gameobject-soundkit:{id}:display:{display}:slot:{slot}"),
                )?;
            }
        }
    }
    Ok(out)
}
