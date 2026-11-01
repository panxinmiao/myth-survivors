//! Game-selected body/form facts over Menilla source footfall/audio queries.
//! Source animation event crossing and room/surface laws are owned by Menilla.
use anyhow::Result;
use benilla_formats::{self as bf, Chain};
use menilla_assets::source_wmo_portal::AudioEnvironmentFrame;
use menilla_world::runtime::actor_pose::PreparedFootsteps;
use menilla_world::{
    runtime::source_footfall::{Display, FootfallFrame},
    sound::footsteps::FootstepData,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::Arc};

pub(super) use menilla_world::sound::footsteps::Cue as StepCue;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Footsteps {
    #[serde(skip)]
    data: Option<Arc<FootstepData>>,
    displays: BTreeMap<u32, Display>,
    body_display: u32,
    body_source: String,
    loaded: bool,
    #[serde(skip)]
    environment: Option<AudioEnvironmentFrame>,
    emitted: u64,
    unknown_surface: u64,
    #[serde(skip)]
    by_display: BTreeMap<u32, u64>,
}
impl Footsteps {
    pub(super) fn install_body(&mut self, body: &PreparedFootsteps) {
        self.body_source = body.source_m2.clone();
        self.body_display = body.display_id;
        self.displays.insert(body.display_id, body.source_body);
    }

    pub(super) fn set_source_environment(&mut self, frame: Option<AudioEnvironmentFrame>) {
        self.environment = frame;
    }

    pub(super) fn new(
        data: &Path,
        manifest: &Value,
        ground: Option<Arc<FootstepData>>,
        creatures: &bf::CreatureCatalog,
    ) -> Result<Self> {
        let mut chain = Chain::open(data)?;
        let voices = bf::load_creature_voice_catalog(&mut chain)?;
        let model = &manifest["models"]["mage"];
        let body_display = model["display_id"].as_u64().unwrap_or(0) as u32;
        let mut displays = BTreeMap::new();
        displays.insert(
            body_display,
            Display::read(body_display, &creatures, &voices),
        );
        // The source tables are prepared once for every body the package may
        // publish: ordinary NPCs, summons, pets and the local player's forms.
        for model in manifest["models"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            if let Some(display) = model["display_id"].as_u64().map(|v| v as u32) {
                displays
                    .entry(display)
                    .or_insert_with(|| Display::read(display, &creatures, &voices));
            }
        }
        let loaded = manifest["region"]["loaded"].as_bool() != Some(false);
        anyhow::ensure!(
            !loaded || ground.is_some(),
            "loaded region audio requires shared source surface data"
        );
        Ok(Self {
            data: ground,
            displays,
            body_display,
            body_source: model["source_m2"].as_str().unwrap_or_default().into(),
            loaded,
            environment: None,
            emitted: 0,
            unknown_surface: 0,
            by_display: Default::default(),
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn bind_surface_ground(&mut self, data: Option<Arc<FootstepData>>) {
        self.data = data;
    }
    pub(super) fn audio_location(&self) -> menilla_world::sound::rooms::AudioLocation {
        self.data.as_ref().map_or_else(Default::default, |data| {
            data.audio_location(self.environment)
        })
    }

    pub(super) fn kit_ids(&self) -> Vec<u32> {
        if !self.loaded {
            return Vec::new();
        }
        self.data.as_ref().map_or_else(Vec::new, |data| {
            data.kit_ids_for_displays(self.displays.values().copied())
        })
    }

    pub(super) fn sample_frame(&mut self, frame: FootfallFrame) -> Vec<StepCue> {
        let display = self
            .displays
            .get(&frame.display_id)
            .copied()
            .unwrap_or_default();
        let native = self
            .displays
            .get(&frame.native_display_id)
            .copied()
            .unwrap_or_default();
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let cues = data.sample(frame, display, native);
        if !frame.gated() && !cues.iter().any(|cue| cue.footstep_lane) {
            self.unknown_surface += 1;
        }
        let count = cues.iter().filter(|cue| cue.footstep_lane).count() as u64;
        self.emitted += count;
        *self.by_display.entry(frame.display_id).or_default() += count;
        cues
    }

    pub(super) fn evidence(&self) -> Value {
        let source = self
            .data
            .as_ref()
            .map_or(Value::Null, |data| data.evidence());
        json!({"source":"Menilla source $FSD crossings / surface / FootstepTerrainLookup",
            "clock":"canonical source event queue; no Game cadence or cursor",
            "body_display":self.body_display,"body_source":self.body_source,
            "footstep_class":self.displays.get(&self.body_display).map(|d|d.class),
            "chunks":self.data.as_ref().map_or(0,|data|data.chunk_count()),"preloaded_kits":self.kit_ids(),
            "emitted":self.emitted,"emitted_by_display":self.by_display,"unknown_surface":self.unknown_surface,
            "missing_tiles":source["missing_tiles"],"wmo_rooms":source["rooms"],
            "surface":source["surface"],"water":source["water"],"foley":source["foley"]})
    }
}
