//! Game sound/event routing over Menilla source selectors and its incubating audio runtime.
//! Table interpretation follows pinned benilla 03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! The simulation owns every event. Audio has an independent variation RNG and
//! never submits commands or modifies snapshots. Source audio tables, M2 step
//! events and area music scheduling stay separate from the neutral mixer.

#[cfg(target_arch = "wasm32")]
mod browser;
mod footsteps;
mod hazards;
mod melee;
mod model_sounds;
#[cfg(not(target_arch = "wasm32"))]
mod model_sounds_probe;
mod music;
mod spells;
use menilla_world::effects::missile::SoundEvent;
use menilla_world::sound::combat;
use menilla_world::sound::rooms;
use menilla_world::sound::space::SoundSpace;
#[cfg(test)]
use menilla_world::sound::variation::choose_variation;

use crate::assets::content::WowSource;
#[cfg(any(not(target_arch = "wasm32"), test))]
use anyhow::Context;
use anyhow::Result;
use benilla_formats::{self as bf, sound_kit_flags, Chain, SoundKitCatalog};
use benilla_ui::script::{MusicRequest, SoundRequest};
use myth_audio::{AudioConfig, AudioEngine, Bus, ClipId, Playback, VoiceId};
use serde_json::{json, Value};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
#[cfg(any(test, not(target_arch = "wasm32")))]
use survivors_core::ProjectileCaster;
use survivors_core::{Command, Event, Phase, SkillId, Snapshot, Vec2};

/// Explicit flat-world fixture for offline observers, never a runtime fallback.
#[cfg(any(test, not(target_arch = "wasm32")))]
#[derive(Default)]
struct ProbeSpace {
    hero: Option<[f32; 3]>,
    pet: Option<[f32; 3]>,
    actors: HashMap<u64, [f32; 3]>,
}
#[cfg(any(test, not(target_arch = "wasm32")))]
impl SoundSpace for ProbeSpace {
    fn unit_origin(&self, owner: Option<u64>) -> Option<[f32; 3]> {
        match owner {
            None => self.hero,
            Some(crate::presentation::wow_actor_pose::TALENT_PET_OWNER) => self.pet,
            Some(owner) => self.actors.get(&owner).copied(),
        }
    }
    fn ground_origin(&self, point: [f32; 2]) -> [f32; 3] {
        [point[0], 0., point[1]]
    }
}

const HERO_OWNER: u64 = u64::MAX;
const AMBIENCE_OWNER: u64 = u64::MAX - 1;
const MAX_ENCODED_BYTES: usize = 16 * 1024 * 1024;
// Pinned kit.rs's bus 3 (PlaySoundFile), distinct from the uncapped default
// lane. Do not import its extra SAME_KIT_MAX=2: that is a documented benilla
// deviation, not a SoundEntries rule. Myth's 64-voice ceiling stays explicit.
const SOUND_FILE_VOICES: usize = 2;
const FOOTSTEP_VOICES: usize = 6;
const UI_NAMES: &[&str] = &[
    "igMainMenuOptionCheckBoxOn",
    "igMainMenuOpen",
    "igMainMenuClose",
    "igCharacterInfoOpen",
    "igCharacterInfoClose",
    "LevelUp",
    "LOOTWINDOWCOINSOUND",
    "QUESTCOMPLETED",
    "igSpellBookOpen",
    "igSpellBookClose",
    "gsCharacterSelectionEnterWorld",
];

#[derive(Clone, Copy, Default)]
struct SpellSounds {
    channeled: bool,
    precast: Option<u32>,
    cast: Option<u32>,
    impact: Option<u32>,
    state: Option<u32>,
    channel: Option<u32>,
    missile: Option<u32>,
    area: Option<u32>,
}

impl SpellSounds {
    fn from_definition(definition: &menilla_assets::spell_visual::SpellVisualDefinition) -> Self {
        let s = definition.sounds;
        Self {
            channeled: definition.channeled,
            precast: s.precast,
            cast: s.cast,
            impact: s.impact,
            state: s.state,
            channel: s.channel,
            missile: s.missile,
            area: s.area,
        }
    }
}
type CreatureSounds = combat::CreatureSounds;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoopKey {
    Missile(u64),
    Area(u64),
    Hazard(u64, u8),
    Ambience,
}

struct LoopVoice {
    voice: VoiceId,
    until: f32,
    follow: Option<u64>,
    looped: bool,
}
struct ChannelVoice {
    kit: u32,
    source: Option<u64>,
    tracked: bool,
    path: String,
    voice: VoiceId,
    lane: VoiceLane,
    base_volume: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceLane {
    Default,
    File,
    Footstep,
    ModelPool,
    Combat(u8),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChoiceAck {
    run: u64,
    revision: u64,
    equipment: bool,
}

/// Map query data prepared by the loading worker. This contains no output
/// device or music transport: installing a map must not restart the login song.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct PreparedRegionAudio {
    footsteps: footsteps::Footsteps,
    creatures: HashMap<u32, CreatureSounds>,
    area_id: u32,
    ambience: u32,
}

#[cfg(target_arch = "wasm32")]
impl PreparedRegionAudio {
    pub(crate) fn bind_surface_ground(
        &mut self,
        ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) {
        self.footsteps.bind_surface_ground(ground);
    }

    pub(crate) fn encode_worker(&self) -> Result<Vec<u8>> {
        menilla_assets::wire::encode(self)
    }

    pub(crate) fn decode_worker(bytes: &[u8]) -> Result<Self> {
        menilla_assets::wire::decode(bytes)
    }
}

fn creature_bindings(
    manifest: &Value,
    voices: &bf::CreatureVoiceCatalog,
) -> HashMap<u32, CreatureSounds> {
    manifest["models"]
        .as_object()
        .into_iter()
        .flat_map(|models| models.values())
        .filter_map(|entry| {
            let id = entry["original_enemy_id"]
                .as_u64()
                .or_else(|| entry["original_boss_id"].as_u64())?;
            let voice = voices.for_display(entry["display_id"].as_u64()? as u32)?;
            Some((id as u32, CreatureSounds::from_voice(voice)))
        })
        .collect()
}

fn manifest_area(manifest: &Value) -> u32 {
    // Old single-region validation fixtures did not carry AreaTable identity.
    // Newly prepared packages always supply the source zone record's area_id.
    manifest["region"]["area_id"].as_u64().unwrap_or(12) as u32
}

/// Host-side adapter. Construct once with the menu package; call sync exactly once
/// with the drained event batch, and UI methods only after accepted interaction.
pub(crate) struct WowAudio {
    engine: AudioEngine,
    source_config: menilla_world::sound::host::SourceSoundConfig,
    product_gains: menilla_world::sound::host::SoundGains,
    applied_gains: Option<menilla_world::sound::host::SoundGains>,
    focused: bool,
    area_owners: menilla_world::effects::dynamic_object::Owners<u64>,
    model_sounds: menilla_world::sound::ModelSoundRuntime,
    model_emitters: model_sounds::ModelEmitters,
    model_dt: f32,
    music: music::MusicController,
    footsteps: footsteps::Footsteps,
    source: Arc<WowSource>,
    // Original-only chain retained for existing source diagnostics/music tests.
    chain: Chain,
    melee: melee::Melee,
    voice_catalog: bf::CreatureVoiceCatalog,
    player_display: u32,
    barks: BTreeMap<u64, menilla_world::sound::bark::BarkSlot<VoiceId>>,
    hero_death: menilla_world::sound::bark::DeathEdge,
    kits: SoundKitCatalog,
    areas: bf::AreaSoundCatalog,
    spells: HashMap<u32, SpellSounds>,
    auto_shot_weapons: HashMap<u32, SpellSounds>,
    creatures: HashMap<u32, CreatureSounds>,
    clips: HashMap<String, ClipId>,
    #[cfg(target_arch = "wasm32")]
    browser_clips: browser::PendingClips,
    failures: BTreeMap<String, String>,
    pools: HashMap<u32, Vec<u32>>,
    rng: u32,
    run: Option<u64>,
    phase: Phase,
    world_running: bool,
    world_entry_pending: bool,
    world_entry_cue_pending: bool,
    world_entry_voice: Option<VoiceId>,
    now: f32,
    listener: [f32; 3],
    listener_orientation: [f32; 4],
    loops: HashMap<LoopKey, LoopVoice>,
    spell_audio: menilla_world::sound::spell::SpellSoundRouter,
    aura_audio: menilla_world::sound::spell::AuraSounds,
    casting_sounds: HashMap<u64, u32>,
    channels: Vec<ChannelVoice>,
    summon_flights: HashMap<(u64, u32, u64), Vec<f32>>,
    hazard_lifecycle: crate::presentation::benilla_effects::hazards::Lifecycle,
    choice_ack: Option<ChoiceAck>,
    choice_sound_pending: bool,
    ambience: u32,
    area_id: u32,
    plays: BTreeMap<String, u64>,
    rejected: u64,
    stopped_on_reset: u64,
    region_installs: u64,
}

impl WowAudio {
    /// Installs source event/bone data already decoded by the appearance worker.
    /// Call again after a region template is installed or restored.
    pub(crate) fn install_appearance_rig(
        &mut self,
        rig: &crate::presentation::wow_actor_pose::PreparedAppearanceRig,
    ) {
        self.melee
            .set_player_chest_material(rig.footsteps().chest_material);
        self.footsteps.install_body(rig.footsteps());
        self.player_display = rig.footsteps().display_id;
        if let Some(voice) = self.voice_catalog.for_display(self.player_display) {
            let voice = CreatureSounds::from_voice(voice);
            self.melee.set_player_voice(voice);
            for kit in voice.kit_ids() {
                self.preload_kit(kit);
            }
        }
        self.preload_model_sounds(rig.sound_kit_ids());
        for kit in self.footsteps.kit_ids() {
            self.preload_kit(kit);
        }
    }

    /// Same-frame source room/area result sampled from the actual installed body.
    /// No camera-room substitution or independent manifest floor query.
    pub(crate) fn source_audio_environment(
        &mut self,
        frame: Option<menilla_assets::source_wmo_portal::AudioEnvironmentFrame>,
    ) {
        self.footsteps.set_source_environment(frame);
    }

    /// The same source flight runtime drives pixels and these sounds. Audio
    /// never integrates another trajectory or infers an Impact from distance.
    pub(crate) fn source_missile_events(&mut self, events: &[SoundEvent]) {
        for &event in events {
            match event {
                SoundEvent::Start { id, kit, position } => self.start_loop(
                    LoopKey::Missile(id),
                    Some(kit),
                    Some(position),
                    f32::INFINITY,
                    None,
                ),
                SoundEvent::Move { id, position } => {
                    if let Some(voice) = self.loops.get(&LoopKey::Missile(id)) {
                        self.engine.set_position(voice.voice, position);
                    }
                }
                SoundEvent::Stop { id } => self.stop_loop(LoopKey::Missile(id)),
                SoundEvent::Impact { kit, position } => self.spell_at(Some(kit), position),
            }
        }
    }

    /// CPU/archive work only. The host runs this on its map-loading worker and
    /// keeps the core in Menu until both the visual scene and this data are ready.
    pub(crate) fn prepare_region(
        source: &WowSource,
        manifest: &Value,
        ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) -> Result<PreparedRegionAudio> {
        anyhow::ensure!(
            manifest["region"]["loaded"].as_bool() != Some(false),
            "cannot prepare map audio from an unloaded menu region"
        );
        let data = source.data.as_path();
        let mut chain = bf::open_chain(data)?;
        let creatures = source.creatures()?;
        let voices = bf::load_creature_voice_catalog(&mut chain)?;
        let areas = bf::load_area_sound_catalog(&mut chain)?;
        let area_id = manifest_area(manifest);
        let ambience = areas
            .resolve(area_id)
            .and_then(|area| area.ambience)
            .map_or(0, |row| row.kits[0]);
        Ok(PreparedRegionAudio {
            footsteps: footsteps::Footsteps::new(data, manifest, ground, &creatures)?,
            creatures: creature_bindings(manifest, &voices),
            area_id,
            ambience,
        })
    }

    /// Preserve the existing device, bus settings, login stream and UI voices.
    /// Region installation itself is silent; the committed Menu -> Playing
    /// snapshot remains the sole trigger for the enter-world cue and music fade.
    pub(crate) fn install_region(&mut self, prepared: PreparedRegionAudio) -> PreparedRegionAudio {
        // Shared transport survives; a previous map's owner IDs must not keep
        // looping after switching regions. UI/music are owned by menu state.
        self.model_sounds.release_all();
        self.engine.stop_bus(Bus::Sfx);
        self.engine.stop_bus(Bus::Ambience);
        self.stopped_on_reset += self.loops.len() as u64;
        self.loops.clear();
        self.reset_spell_sounds();
        self.area_owners.clear();
        self.channels
            .retain(|channel| self.engine.is_playing(channel.voice));
        self.summon_flights.clear();
        self.hazard_lifecycle.clear();
        self.melee.reset();
        self.barks.clear();
        self.hero_death = Default::default();
        let mut kits: HashSet<_> = prepared
            .creatures
            .values()
            .flat_map(|voice| voice.kit_ids())
            .collect();
        kits.insert(prepared.ambience);
        kits.extend(prepared.footsteps.kit_ids());
        for kit in kits.into_iter().filter(|kit| *kit != 0) {
            self.preload_kit(kit);
        }
        let previous = PreparedRegionAudio {
            footsteps: std::mem::replace(&mut self.footsteps, prepared.footsteps),
            creatures: std::mem::replace(&mut self.creatures, prepared.creatures),
            area_id: std::mem::replace(&mut self.area_id, prepared.area_id),
            ambience: std::mem::replace(&mut self.ambience, prepared.ambience),
        };
        self.region_installs += 1;
        previous
    }

    pub(crate) fn apply_settings(&mut self, settings: &crate::settings::AudioSettings) {
        self.product_gains = menilla_world::sound::host::SoundGains {
            master: settings.master,
            sfx: settings.sfx,
            music: settings.music,
            ambience: settings.ambience,
            ui: settings.ui,
        };
        self.apply_source_gains();
    }

    /// Shared read-only source CVars remain available to graphics/camera hosts.
    pub(crate) fn sync_source_cvars(
        &mut self,
        script: &benilla_ui::script::UiScript,
        focused: bool,
    ) {
        self.source_config = menilla_world::sound::host::SourceSoundConfig::read(script);
        self.focused = focused;
        self.music
            .set_zone_music_no_delay(self.source_config.zone_music_no_delay);
        self.apply_source_gains();
    }

    fn apply_source_gains(&mut self) {
        let gains = self.source_config.gains(self.product_gains, self.focused);
        if self.applied_gains == Some(gains) {
            return;
        }
        crate::settings::runtime::apply_audio(
            &mut self.engine,
            &crate::settings::AudioSettings {
                master: gains.master,
                sfx: gains.sfx,
                music: gains.music,
                ambience: gains.ambience,
                ui: gains.ui,
            },
        );
        self.applied_gains = Some(gains);
    }

    pub(crate) fn source_listener(
        &self,
        character: Option<menilla_world::sound::host::CharacterListener>,
        camera: menilla_world::sound::host::ListenerPose,
    ) -> menilla_world::sound::host::ListenerPose {
        self.source_config.listener(character, camera, false)
    }
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub(crate) fn new(
        data: &Path,
        manifest: &Value,
        audible: bool,
        ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) -> Result<Self> {
        Self::new_with_source(Arc::new(WowSource::open(data)?), manifest, audible, ground)
    }
    pub(crate) fn new_with_source(
        source: Arc<WowSource>,
        manifest: &Value,
        audible: bool,
        ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    ) -> Result<Self> {
        let data = source.data.as_path();
        let mut chain = bf::open_chain(data)?;
        let kits = bf::load_sound_kit_catalog(&mut chain)?;
        let definitions = source.spell_visuals()?;
        let voice_table = bf::load_creature_voice_catalog(&mut chain)?;
        let zones = bf::load_area_sound_catalog(&mut chain)?;
        let creature_catalog = source.creatures()?;
        let mut spells = HashMap::new();
        for id in SkillId::RUNTIME
            .into_iter()
            .map(|s| s.definition().spell_id)
            .chain(
                survivors_core::RaceId::ALL
                    .into_iter()
                    .map(|race| race.racial().spell_id),
            )
            .chain(survivors_core::BOSS_VISUAL_SPELLS.iter().copied())
            .chain(survivors_core::SOURCE_VISUAL_SPELLS.iter().copied())
            .chain([6524, 15284, 20549, 20600, 15237, 12654, 9634, 768, 15473])
            .chain(survivors_core::RuneKind::ALL.map(|kind| kind.definition().spell_id))
        {
            let definition = definitions.resolve(id, None)?;
            spells.insert(id, SpellSounds::from_definition(&definition));
        }
        let items = bf::load_item_display_catalog(&mut chain)?;
        let mut auto_shot_weapons = HashMap::new();
        for quality in 0..6 {
            let Some(weapon) = crate::assets::content::class_weapon(3, 0, quality) else {
                continue;
            };
            let Some(item) = items.get(weapon.display_id) else {
                continue;
            };
            let definition = definitions.resolve(75, Some(item.spell_visual))?;
            auto_shot_weapons.insert(weapon.display_id, SpellSounds::from_definition(&definition));
        }
        let creatures = creature_bindings(manifest, &voice_table);
        let area_id = manifest_area(manifest);
        // Source area inheritance, matching the currently fixed daytime scene.
        let ambience = zones
            .resolve(area_id)
            .and_then(|z| z.ambience)
            .map_or(0, |a| a.kits[0]);
        let engine = if audible {
            AudioEngine::default_or_silent(AudioConfig::default())
        } else {
            AudioEngine::silent(AudioConfig::default())
        };
        let mut melee = melee::Melee::new(&mut chain)?;
        let player_display = manifest["models"]["mage"]["display_id"]
            .as_u64()
            .unwrap_or(0) as u32;
        if let Some(voice) = voice_table.for_display(player_display) {
            melee.set_player_voice(CreatureSounds::from_voice(voice));
        }
        let mut out = Self {
            engine,
            source_config: Default::default(),
            product_gains: menilla_world::sound::host::SoundGains {
                master: AudioConfig::default().master_volume,
                ..Default::default()
            },
            applied_gains: None,
            focused: true,
            area_owners: Default::default(),
            model_sounds: Default::default(),
            model_emitters: Default::default(),
            model_dt: 0.,
            music: music::new_with_source(data, source.supplemental_snapshot())?,
            footsteps: footsteps::Footsteps::new(data, manifest, ground, &creature_catalog)?,
            source,
            chain,
            melee,
            voice_catalog: voice_table,
            player_display,
            barks: Default::default(),
            hero_death: Default::default(),
            kits,
            areas: zones,
            spells,
            auto_shot_weapons,
            creatures,
            clips: HashMap::new(),
            #[cfg(target_arch = "wasm32")]
            browser_clips: browser::PendingClips::default(),
            failures: BTreeMap::new(),
            pools: HashMap::new(),
            rng: 0x4155_4449,
            run: None,
            phase: Phase::Menu,
            world_running: false,
            world_entry_pending: false,
            world_entry_cue_pending: false,
            world_entry_voice: None,
            now: 0.,
            listener: [0.; 3],
            listener_orientation: [0., 0., 0., 1.],
            loops: HashMap::new(),
            spell_audio: Default::default(),
            aura_audio: Default::default(),
            casting_sounds: HashMap::new(),
            channels: Vec::new(),
            summon_flights: HashMap::new(),
            hazard_lifecycle: Default::default(),
            choice_ack: None,
            choice_sound_pending: false,
            ambience,
            area_id,
            plays: BTreeMap::new(),
            rejected: 0,
            stopped_on_reset: 0,
            region_installs: 0,
        };
        out.apply_source_gains();
        #[cfg(target_arch = "wasm32")]
        for name in UI_NAMES {
            if let Some(kit) = out.kits.interface_sound(name) {
                out.preload_kit(kit.id);
            }
        }
        // Prepare the finite gameplay vocabulary at startup, never on a spell hit.
        // Web uses asynchronous file reads and a dedicated decoder Worker.
        let mut ids = HashSet::new();
        for s in out.spells.values().chain(out.auto_shot_weapons.values()) {
            ids.extend(
                [
                    s.precast, s.cast, s.impact, s.state, s.channel, s.missile, s.area,
                ]
                .into_iter()
                .flatten(),
            );
        }
        for s in out.creatures.values() {
            ids.extend(s.kit_ids());
        }
        ids.insert(ambience);
        ids.extend(out.footsteps.kit_ids());
        ids.extend(out.melee.kit_ids());
        if let Some(voice) = out.voice_catalog.for_display(out.player_display) {
            ids.extend(CreatureSounds::from_voice(voice).kit_ids());
        }
        for name in UI_NAMES {
            if let Some(kit) = out.kits.interface_sound(name) {
                ids.insert(kit.id);
            }
        }
        let mut ids: Vec<_> = ids.into_iter().filter(|id| *id != 0).collect();
        ids.sort_unstable();
        for id in ids {
            out.preload_kit(id);
        }
        Ok(out)
    }

    fn clip(&mut self, path: &str) -> Option<ClipId> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.clip_native(path)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let key = sound_path_key(path);
            if let Some(&clip) = self.clips.get(&key) {
                return Some(clip);
            }
            if self.failures.contains_key(&key) {
                return None;
            }
            if let Some(url) = self.chain.url_for_name(path) {
                self.browser_clips.request(key, url);
            } else {
                self.failures.insert(
                    key,
                    format!("sound is not in the independent asset index: {path}"),
                );
            }
            None
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn admit_browser_clips(&mut self) {
        for (key, result) in self.browser_clips.drain() {
            let result =
                result.and_then(|bytes| self.engine.load_clip(&bytes).map_err(|e| e.to_string()));
            match result {
                Ok(clip) => {
                    self.clips.insert(key, clip);
                }
                Err(error) => {
                    self.failures.insert(key, error);
                }
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn clip_native(&mut self, path: &str) -> Option<ClipId> {
        let key = sound_path_key(path);
        if let Some(&clip) = self.clips.get(&key) {
            return Some(clip);
        }
        if self.failures.contains_key(&key) {
            return None;
        }
        let result = (|| -> Result<ClipId> {
            let bytes = self
                .source
                .read_supplemental_bytes(path)
                .with_context(|| format!("reading {path}"))?;
            anyhow::ensure!(
                bytes.len() <= MAX_ENCODED_BYTES,
                "sound exceeds 16 MiB encoded budget"
            );
            self.engine.load_clip(&bytes).map_err(anyhow::Error::from)
        })();
        match result {
            Ok(clip) => {
                self.clips.insert(key, clip);
                Some(clip)
            }
            Err(error) => {
                self.failures.insert(key, format!("{error:#}"));
                None
            }
        }
    }

    /// Diagnostics must account for the same pinned recovery source as clip().
    /// An original archive entry that fails to read remains a read failure,
    /// rather than being mislabeled as a missing asset.
    #[cfg(not(target_arch = "wasm32"))]
    fn source_file_available(&self, path: &str) -> bool {
        self.chain.contains(path) || self.source.read_supplemental_bytes(path).is_ok()
    }

    fn preload_kit(&mut self, id: u32) {
        if let Some(kit) = self.kits.get(id) {
            let paths: Vec<_> = kit.files.iter().map(|(p, _)| p.clone()).collect();
            for path in paths {
                self.clip(&path);
            }
        }
    }

    fn play_kit(
        &mut self,
        id: u32,
        position: Option<[f32; 3]>,
        bus: Bus,
        owner: Option<u64>,
        looped: bool,
    ) -> Option<VoiceId> {
        self.play_kit_in_lane(id, position, bus, owner, looped, VoiceLane::Default)
    }

    #[allow(clippy::too_many_arguments)]
    fn play_kit_in_lane(
        &mut self,
        id: u32,
        position: Option<[f32; 3]>,
        bus: Bus,
        owner: Option<u64>,
        looped: bool,
        lane: VoiceLane,
    ) -> Option<VoiceId> {
        self.play_kit_scaled(id, position, bus, owner, looped, lane, 1.)
    }
    #[allow(clippy::too_many_arguments)]
    fn play_kit_scaled(
        &mut self,
        id: u32,
        position: Option<[f32; 3]>,
        bus: Bus,
        owner: Option<u64>,
        looped: bool,
        lane: VoiceLane,
        volume_mult: f32,
    ) -> Option<VoiceId> {
        self.try_play_kit_scaled(id, position, bus, owner, looped, lane, volume_mult)
            .ok()
            .flatten()
    }
    #[allow(clippy::too_many_arguments)]
    fn try_play_kit_scaled(
        &mut self,
        id: u32,
        position: Option<[f32; 3]>,
        bus: Bus,
        owner: Option<u64>,
        looped: bool,
        lane: VoiceLane,
        volume_mult: f32,
    ) -> Result<Option<VoiceId>> {
        if id == 0 {
            return Ok(None);
        }
        self.channels.retain(|s| self.engine.is_playing(s.voice));
        let Some(selected) = menilla_world::sound::kit::select(
            self.kits
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("unknown sound kit {id}"))?,
            self.pools.entry(id).or_default(),
            &mut self.rng,
            menilla_world::sound::kit::PlayRequest {
                position,
                listener: self.listener,
                force_loop: looped,
                dedupe_exempt: lane == VoiceLane::ModelPool,
                volume_mult,
                ..Default::default()
            },
        ) else {
            return Ok(None);
        };
        if (lane == VoiceLane::Footstep
            && self.channels.iter().filter(|s| s.lane == lane).count() >= FOOTSTEP_VOICES)
            || (matches!(lane,VoiceLane::Combat(bus) if self.channels.iter().filter(|s|s.lane==lane).count()>=combat::bus_cap(bus)))
            || selected.duplicate_blocked(self.channels.iter().map(|s| s.path.as_str()))
        {
            self.rejected += 1;
            return Ok(None);
        }
        let path = selected.path.clone();
        let Some(clip) = self.clip(&path) else {
            if let Some(error) = self.failures.get(&sound_path_key(&path)) {
                return Err(anyhow::anyhow!("{error}"));
            }
            return Ok(None); // Browser clip/decoder transport is still pending.
        };
        let parameters = selected.playback(
            self.engine
                .clip_info(clip)
                .ok_or_else(|| anyhow::anyhow!("missing decoded sound clip"))?
                .sample_rate,
            &mut self.rng,
        );
        let volume = parameters.volume;
        let playback = Playback {
            bus,
            owner,
            volume,
            position: parameters.position,
            min_distance: parameters.min_distance,
            max_distance: parameters.max_distance,
            playback_rate: parameters.playback_rate,
            looped: parameters.looped,
            spatial_attenuation: true,
        };
        match self.engine.play(clip, playback) {
            Ok(voice) => {
                *self.plays.entry(id.to_string()).or_default() += 1;
                // NO_DUPLICATES walks every live file channel, including
                // looping missiles and PlaySoundFile, not only one-shots.
                self.channels.push(ChannelVoice {
                    kit: id,
                    source: owner,
                    tracked: parameters.looped && owner.is_some(),
                    path: sound_path_key(&path),
                    voice,
                    lane,
                    base_volume: volume,
                });
                Ok(Some(voice))
            }
            Err(error) => {
                self.rejected += 1;
                Err(anyhow::Error::from(error))
            }
        }
    }

    fn ui(&mut self, name: &str) {
        if let Some(id) = self.kits.interface_sound(name).map(|k| k.id) {
            self.play_kit(id, None, Bus::Ui, None, false);
        }
    }

    fn spell(&self, id: u32) -> SpellSounds {
        self.spells.get(&id).copied().unwrap_or_default()
    }

    fn start_loop(
        &mut self,
        key: LoopKey,
        kit: Option<u32>,
        position: Option<[f32; 3]>,
        until: f32,
        follow: Option<u64>,
    ) {
        if self.loops.contains_key(&key) {
            return;
        }
        if let Some(id) = kit {
            let bus = if key == LoopKey::Ambience {
                Bus::Ambience
            } else {
                Bus::Sfx
            };
            let owner = if key == LoopKey::Ambience {
                Some(AMBIENCE_OWNER)
            } else {
                follow
            };
            // Missile and ambient beds have a lifetime supplied by their host.
            // Aura/area kits retain SoundEntries' own looping bit. Keep their
            // entry until that source disappears even when a one-shot finishes.
            let looped = matches!(key, LoopKey::Missile(_) | LoopKey::Ambience)
                || self
                    .kits
                    .get(id)
                    .is_some_and(|k| k.flags & sound_kit_flags::LOOPING != 0);
            let owner = looped.then_some(owner).flatten();
            if let Some(voice) = self.play_kit(id, position, bus, owner, looped) {
                self.loops.insert(
                    key,
                    LoopVoice {
                        voice,
                        until,
                        follow: looped.then_some(follow).flatten(),
                        looped,
                    },
                );
            }
        }
    }

    fn stop_loop(&mut self, key: LoopKey) {
        if let Some(voice) = self.loops.remove(&key) {
            if voice.looped {
                self.engine.stop_voice(voice.voice);
            }
        }
    }

    /// Accepted pointer press feedback precedes the card's exit animation.
    /// Stable stamps also suppress repeated egui sizing/layout passes.
    pub(crate) fn choice_pressed(&mut self, run: u64, revision: u64, equipment: bool) {
        let ack = ChoiceAck {
            run,
            revision,
            equipment,
        };
        if self.choice_ack != Some(ack) {
            self.ui("igMainMenuOptionCheckBoxOn");
            self.choice_ack = Some(ack);
            self.choice_sound_pending = true;
        }
    }

    pub(crate) fn cancel_choice_ack(&mut self) {
        self.choice_sound_pending = false;
    }

    fn choice_committed(&mut self, equipment: bool) {
        if self.choice_sound_pending
            && self
                .choice_ack
                .is_some_and(|a| Some(a.run) == self.run && a.equipment == equipment)
        {
            self.choice_sound_pending = false;
        } else {
            self.ui("igMainMenuOptionCheckBoxOn");
        }
    }

    fn play_file(&mut self, path: &str) {
        self.channels.retain(|s| self.engine.is_playing(s.voice));
        if self
            .channels
            .iter()
            .filter(|s| s.lane == VoiceLane::File)
            .count()
            >= SOUND_FILE_VOICES
        {
            self.rejected += 1;
            return;
        }
        if let Some(clip) = self.clip(path) {
            match self.engine.play(
                clip,
                Playback {
                    bus: Bus::Ui,
                    ..Default::default()
                },
            ) {
                Ok(voice) => self.channels.push(ChannelVoice {
                    kit: 0,
                    source: None,
                    tracked: false,
                    path: sound_path_key(path),
                    voice,
                    lane: VoiceLane::File,
                    base_volume: 1.,
                }),
                Err(_) => self.rejected += 1,
            }
        }
    }

    pub(crate) fn accepted_command(&mut self, command: &Command) {
        match command {
            Command::Start => self.begin_world_entry(),
            // Choices themselves have core events; don't sound twice here.
            Command::RerollUpgrade { .. }
            | Command::RerollEquipment { .. }
            | Command::SkipUpgrade { .. }
            | Command::SkipEquipment { .. }
            | Command::LearnTalent { .. }
            | Command::UnlearnTalent { .. }
            | Command::ResetTalents
            | Command::SelectTalentLoadout { .. } => self.ui("igMainMenuOptionCheckBoxOn"),
            Command::TogglePause => self.ui(if self.phase == Phase::Paused {
                "igMainMenuClose"
            } else {
                "igMainMenuOpen"
            }),
            _ => {}
        }
    }

    /// Accepted character-select entry precedes map loading while Core stays Menu.
    pub(crate) fn begin_world_entry(&mut self) {
        if self.phase != Phase::Menu || self.world_entry_pending {
            return;
        }
        self.world_entry_pending = true;
        self.world_entry_cue_pending = true;
        self.world_entry_voice = None;
        // Keep the shared source-authored glue fade, but start it at the click.
        // No zone music is eligible until the real scene commits Core Start.
        self.music.set_automatic_enabled(&mut self.engine, false);
        self.try_world_entry_cue();
    }

    pub(crate) fn cancel_world_entry(&mut self) {
        if !self.world_entry_pending {
            return;
        }
        self.world_entry_pending = false;
        self.world_entry_cue_pending = false;
        if let Some(voice) = self.world_entry_voice.take() {
            self.engine.stop_voice(voice);
        }
        self.music.set_automatic_enabled(&mut self.engine, true);
    }

    fn try_world_entry_cue(&mut self) {
        if !self.world_entry_cue_pending {
            return;
        }
        let Some((id, paths)) = self
            .kits
            .interface_sound("gsCharacterSelectionEnterWorld")
            .map(|kit| {
                (
                    kit.id,
                    kit.files
                        .iter()
                        .map(|(path, _)| path.clone())
                        .collect::<Vec<_>>(),
                )
            })
        else {
            self.world_entry_cue_pending = false;
            return;
        };
        // This one accepted UI request may await the existing Web decoder.
        // Do not replay generic hits or advance variation RNG on every poll.
        let mut waiting = false;
        for path in paths {
            if self.clip(&path).is_none() {
                if self.failures.contains_key(&sound_path_key(&path)) {
                    self.world_entry_cue_pending = false;
                    return;
                }
                waiting = true;
            }
        }
        if !waiting {
            self.world_entry_cue_pending = false;
            self.world_entry_voice = self.play_kit(id, None, Bus::Ui, None, false);
        }
    }

    pub(crate) fn ui_requests(&mut self, requests: Vec<SoundRequest>) {
        for request in requests {
            match request {
                SoundRequest::KitName(name) => self.ui(&name),
                SoundRequest::File(path) => self.play_file(&path),
            }
        }
    }

    pub(crate) fn music_requests(&mut self, requests: Vec<MusicRequest>) {
        for request in requests {
            self.music.lua_request(&mut self.engine, request);
        }
    }

    /// Drain the canonical source $FSD queue after animation, once per actual frame.
    pub(crate) fn source_footfall_events(
        &mut self,
        snapshot: &Snapshot,
        frames: Vec<menilla_world::runtime::source_footfall::FootfallFrame>,
    ) {
        // Accepted UI commands can pause/restart after the sync pass.
        if self.run != Some(snapshot.run_id)
            || !self.world_running
            || snapshot.phase != Phase::Playing
            || snapshot.waiting_for_movement
            || snapshot.hero.hp <= 0.
        {
            return;
        }
        for frame in frames {
            for cue in self.footsteps.sample_frame(frame) {
                self.play_kit_in_lane(
                    cue.kit,
                    Some(cue.position),
                    Bus::Sfx,
                    Some(HERO_OWNER),
                    false,
                    if cue.footstep_lane {
                        VoiceLane::Footstep
                    } else {
                        VoiceLane::Default
                    },
                );
            }
        }
    }

    /// Actual source keys emitted by the accepted custom upper-body evaluator.
    /// Confirmed core outcomes were retained by sync, even if actors despawned.
    pub(crate) fn animation_event(
        &mut self,
        snapshot: &Snapshot,
        attack_id: u64,
        instance: u64,
        ident: [u8; 4],
        position: [f32; 3],
        space: &dyn SoundSpace,
    ) {
        if self.run != Some(snapshot.run_id) {
            return;
        }
        for cue in self.melee.event(
            snapshot,
            attack_id,
            instance,
            ident,
            position,
            &mut self.rng,
            space,
        ) {
            // Impact one-shots must survive EnemyDied owner cleanup.
            self.play_combat_cue(cue);
        }
    }

    fn play_combat_cue(&mut self, cue: combat::Cue) {
        let lane = if cue.bus == 0 {
            VoiceLane::Default
        } else {
            VoiceLane::Combat(cue.bus)
        };
        self.play_kit_scaled(
            cue.kit,
            Some(cue.position),
            Bus::Sfx,
            None,
            false,
            lane,
            cue.volume_mult,
        );
    }
    fn source_bark(
        &mut self,
        owner: u64,
        voice: Option<menilla_world::sound::bark::BarkSounds>,
        state: u8,
        position: [f32; 3],
    ) {
        let engine = &self.engine;
        // This offline host has no server-pushed object-sound route. Do not
        // confuse authored $DSO one-shots or model DSL pools with that latch.
        let transition = self
            .barks
            .entry(owner)
            .or_default()
            .request(voice, state, false, |id| engine.is_playing(id));
        let Some(transition) = transition else { return };
        if let Some(old) = transition.stop {
            self.engine.stop_voice(old);
        }
        if let Some(played) = self.play_kit(transition.kit, Some(position), Bus::Sfx, None, false) {
            self.barks
                .entry(owner)
                .or_default()
                .latch(played, transition.state);
        }
    }
    pub(crate) fn source_contact_receipts(
        &mut self,
        snapshot: &Snapshot,
        receipts: &[menilla_world::sound::contact::ContactReceipt],
        space: &dyn SoundSpace,
    ) {
        for &receipt in receipts {
            for cue in self.melee.contact(snapshot, receipt, &mut self.rng, space) {
                self.play_combat_cue(cue);
            }
        }
    }
    pub(crate) fn npc_animation_events(
        &mut self,
        snapshot: &Snapshot,
        events: impl IntoIterator<Item = combat::CombatAnimationEvent>,
        space: &dyn SoundSpace,
    ) {
        for event in events {
            let cues = self.melee.npc_event(snapshot, event, space);
            for cue in cues {
                self.play_combat_cue(cue);
            }
        }
    }

    pub(crate) fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        listener: [f32; 3],
        orientation: [f32; 4],
        space: &dyn SoundSpace,
        minute: u32,
    ) {
        if snapshot.class_id == survivors_core::ClassId::Hunter {
            if let Some(sound) = crate::presentation::class_presentation::primary_weapon(snapshot)
                .and_then(|weapon| self.auto_shot_weapons.get(&weapon.display_id))
                .copied()
            {
                self.spells.insert(75, sound);
            }
        }
        self.model_dt = dt.max(0.);
        let entry_committed = self.world_entry_pending && snapshot.phase != Phase::Menu;
        if self.run != Some(snapshot.run_id) {
            self.model_sounds.release_all();
            self.stopped_on_reset += self.loops.len() as u64;
            // A cached scene can commit in the same frame as the entry click.
            // Keep that accepted cue alive while removing other old UI voices.
            if entry_committed {
                for channel in &self.channels {
                    if Some(channel.voice) != self.world_entry_voice {
                        self.engine.stop_voice(channel.voice);
                    }
                }
            } else {
                self.engine.stop_bus(Bus::Ui);
            }
            for bus in [Bus::Sfx, Bus::Ambience] {
                self.engine.stop_bus(bus);
            }
            self.loops.clear();
            self.reset_spell_sounds();
            self.area_owners.clear();
            self.channels
                .retain(|channel| entry_committed && Some(channel.voice) == self.world_entry_voice);
            self.barks.clear();
            self.hero_death = Default::default();
            self.summon_flights.clear();
            self.hazard_lifecycle.clear();
            self.choice_ack = None;
            self.choice_sound_pending = false;
            self.run = Some(snapshot.run_id);
        }
        if entry_committed {
            self.world_entry_pending = false;
            self.music.set_automatic_enabled(&mut self.engine, true);
        }
        self.now = snapshot.elapsed;
        self.hazard_lifecycle.retain(snapshot);
        let display =
            crate::presentation::class_presentation::form_display(snapshot.hero.form_spell_id)
                .unwrap_or(self.player_display);
        self.melee.set_player_voice(
            self.voice_catalog
                .for_display(display)
                .map(CreatureSounds::from_voice)
                .unwrap_or_default(),
        );
        self.melee
            .ingest(snapshot, events, &self.creatures, &mut self.rng, space);
        for cue in self.melee.take_start_cues() {
            self.play_combat_cue(cue);
        }
        self.listener = listener;
        self.listener_orientation = orientation;
        self.engine.set_listener(listener, orientation);
        let ended = matches!(snapshot.phase, Phase::Menu | Phase::Won | Phase::Lost);
        if ended && !matches!(self.phase, Phase::Menu | Phase::Won | Phase::Lost) {
            self.engine.stop_bus(Bus::Sfx);
            self.engine.stop_bus(Bus::Ambience);
            self.loops.clear();
            self.reset_spell_sounds();
            self.area_owners.clear();
            self.summon_flights.clear();
            self.hazard_lifecycle.clear();
        }
        self.phase = snapshot.phase;
        self.world_running = snapshot.phase == Phase::Playing && !snapshot.waiting_for_movement;
        // A terminal batch can still contain the killing impact and a death
        // voice. Stop old held sources above, but let these final one-shots
        // finish rather than creating permanently paused voices on Won/Lost.
        self.engine.pause_world(
            !ended && (snapshot.phase != Phase::Playing || snapshot.waiting_for_movement),
        );
        #[cfg(target_arch = "wasm32")]
        self.admit_browser_clips();
        self.engine.update(dt.max(0.));
        self.try_world_entry_cue();
        self.barks
            .retain(|_, slot| slot.live(|voice| self.engine.is_playing(voice)));
        self.summon_flights.retain(|_, times| {
            times.retain(|time| *time > self.now);
            !times.is_empty()
        });
        let location = self.footsteps.audio_location();
        {
            let ambience = rooms::resolve(
                &self.areas,
                location,
                menilla_world::sound::music_schedule::phase((minute % 1440) as u16),
            )
            .ambience;
            if let Some(area) = location.area {
                self.area_id = area;
            }
            if ambience != self.ambience {
                if let Some(voice) = self.loops.remove(&LoopKey::Ambience) {
                    self.engine.stop_voice(voice.voice);
                }
                self.ambience = ambience;
                if ambience != 0 {
                    self.preload_kit(ambience);
                }
            }
        }
        // The same configured source minute drives rendering, ambience and music.
        self.music.update(
            &mut self.engine,
            snapshot.run_id,
            location.area,
            location.interior,
            (minute % 1440) as u16,
            snapshot.phase != Phase::Menu,
            dt,
        );
        self.channels.retain(|s| self.engine.is_playing(s.voice));
        let point = |p: Vec2| space.ground_origin([p.x, p.z]);
        let unit = |owner, p: Vec2| space.at(owner, [p.x, p.z]);
        let hero = unit(None, snapshot.hero.position);
        self.sync_spell_facts(snapshot, ended, space);
        let mut desired = HashSet::new();
        let area_changes = self.area_owners.sync(
            snapshot
                .areas
                .iter()
                .filter(|_| !ended && !snapshot.waiting_for_movement)
                .map(|area| area.id),
        );
        for id in area_changes.ended {
            self.stop_loop(LoopKey::Area(id));
        }
        if !ended && !snapshot.waiting_for_movement {
            desired.insert(LoopKey::Ambience);
            self.start_loop(
                LoopKey::Ambience,
                Some(self.ambience),
                None,
                f32::INFINITY,
                None,
            );
            for area in &snapshot.areas {
                let key = LoopKey::Area(area.id);
                self.start_loop(
                    key,
                    self.spell(area.skill.definition().spell_id).area,
                    Some(point(area.position)),
                    f32::INFINITY,
                    None,
                );
            }
        }
        if !ended && !snapshot.waiting_for_movement {
            self.sync_hazard_audio(snapshot, &mut desired, space);
        }
        let stop: Vec<_> = self
            .loops
            .iter()
            .filter_map(|(key, voice)| {
                let stale = match key {
                    LoopKey::Area(_) => false,
                    LoopKey::Hazard(_, _) | LoopKey::Ambience => !desired.contains(key),
                    LoopKey::Missile(_) => voice.until <= self.now,
                };
                (stale
                    || voice.follow.is_some_and(|id| {
                        id != HERO_OWNER && !snapshot.enemies.iter().any(|e| e.id == id)
                    }))
                .then_some(*key)
            })
            .collect();
        for key in stop {
            self.stop_loop(key);
        }
        for voice in self.loops.values() {
            if let Some(owner) = voice.follow {
                if owner == HERO_OWNER {
                    self.engine.set_position(voice.voice, hero);
                } else if let Some(enemy) = snapshot.enemies.iter().find(|e| e.id == owner) {
                    self.engine
                        .set_position(voice.voice, unit(Some(owner), enemy.position));
                }
            }
        }
        let melee_hurts = crate::presentation::source_contact::direct_melee_hurts(events);
        for (event_index, event) in events.iter().enumerate() {
            // Actual non-melee damage facts own their injury vocal. Direct melee's
            // same-tick Hit is already associated with its source contact marker.
            if snapshot.phase != Phase::Menu {
                let injury=match *event {
                    Event::Hit{target,position,damage,critical,skill} if !events.iter().any(|e|
                        matches!(e,Event::MeleeAttackResolved{skill:melee,hits,..} if *melee==skill && hits.iter().any(|h|h.target==target)))=>Some((target,position,damage,critical)),
                    Event::RacialHit{target,position,damage,critical,..} | Event::SummonHit{target,position,damage,critical,..}=>Some((target,position,damage,critical)),
                    _=>None,
                };
                if let Some((target, position, damage, critical)) = injury {
                    if let Some(cue) = self.melee.npc_injury(
                        snapshot,
                        events,
                        &self.creatures,
                        target,
                        unit(Some(target), position),
                        damage,
                        critical,
                        &mut self.rng,
                    ) {
                        self.play_combat_cue(cue);
                    }
                }
            }
            match *event {
                Event::TalentPetCast { skill, .. } if !ended => {
                    if let Some(origin) = space
                        .unit_origin(Some(crate::presentation::wow_actor_pose::TALENT_PET_OWNER))
                    {
                        let sounds = self.spell(skill.definition().spell_id);
                        self.spell_on(
                            crate::presentation::wow_actor_pose::TALENT_PET_OWNER,
                            skill.definition().spell_id,
                            sounds.cast,
                            origin,
                        );
                    }
                    // The actual projectile ID owns the snapshot missile lane;
                    // the actual Hit owns Impact. GO does not replay either stage.
                }
                Event::SummonMissile {
                    summon,
                    spell_id,
                    origin,
                    target,
                    duration,
                    ..
                } if !ended => {
                    self.summon_flights
                        .entry((summon, spell_id, target))
                        .or_default()
                        .push(self.now + duration + 3.);
                    self.spell_on(
                        summon,
                        spell_id,
                        self.spell(spell_id).cast,
                        unit(Some(summon), origin),
                    );
                }
                Event::SummonHit {
                    summon,
                    spell_id,
                    target,
                    position,
                    ..
                } if spell_id > 0 && snapshot.phase != Phase::Menu => {
                    if self
                        .summon_flights
                        .get_mut(&(summon, spell_id, target))
                        .is_some_and(|times| times.pop().is_some())
                    {
                        self.spell_on(
                            target,
                            spell_id,
                            self.spell(spell_id).impact,
                            unit(Some(target), position),
                        );
                    }
                }
                Event::SourceSpellVisual {
                    spell_id,
                    origin,
                    target,
                    ..
                } if !ended => {
                    let sounds = self.spell(spell_id);
                    self.spell_at(sounds.cast, point(origin));
                    self.spell_at(sounds.impact, point(target));
                }
                Event::DotApplied {
                    skill,
                    target,
                    position,
                    ..
                } if snapshot.phase != Phase::Menu => {
                    self.spell_on(
                        target,
                        skill.definition().spell_id,
                        self.spell(skill.definition().spell_id).impact,
                        unit(Some(target), position),
                    );
                }
                Event::Cast { skill, origin, .. } if !ended => {
                    let sounds = self.spell(skill.definition().spell_id);
                    // Auto-spells have already been released; don't invent a
                    // pre-cast charging loop that extends their rule timing.
                    self.stop_spell_hold(HERO_OWNER, Some(skill.definition().spell_id));
                    self.spell_on(
                        HERO_OWNER,
                        skill.definition().spell_id,
                        sounds.cast,
                        unit(None, origin),
                    );
                }
                Event::SpellApplied {
                    skill,
                    target,
                    position,
                    ..
                } if !ended => {
                    self.spell_on(
                        target,
                        skill.definition().spell_id,
                        self.spell(skill.definition().spell_id).impact,
                        unit(Some(target), position),
                    );
                }
                Event::Hit {
                    skill,
                    target,
                    position,
                    ..
                } if snapshot.phase != Phase::Menu
                    && !matches!(skill, SkillId::ArcaneMissiles | SkillId::FaerieFire) =>
                {
                    self.spell_on(
                        target,
                        skill.definition().spell_id,
                        self.spell(skill.definition().spell_id).impact,
                        unit(Some(target), position),
                    )
                }
                Event::SpellBurst {
                    skill, position, ..
                } if !ended => self.spell_at(
                    self.spell(skill.definition().spell_id).impact,
                    point(position),
                ),
                Event::RacialActivated {
                    spell_id, position, ..
                } if !ended => self.spell_on(
                    HERO_OWNER,
                    spell_id,
                    self.spell(spell_id).cast,
                    unit(None, position),
                ),
                Event::RacialHit {
                    spell_id,
                    target,
                    position,
                    ..
                } if !ended => self.spell_on(
                    target,
                    spell_id,
                    self.spell(spell_id).impact,
                    unit(Some(target), position),
                ),
                Event::RuneCollected { kind, .. } if !ended => {
                    // The original collector emits an immediate self-spell. Resolve
                    // its actual Cast/Impact sound kits; no generic pickup substitute.
                    // The three original rune spells have no looping sound stage.
                    let sounds = self.spell(kind.definition().spell_id);
                    self.spell_on(HERO_OWNER, kind.definition().spell_id, sounds.cast, hero);
                    self.spell_on(HERO_OWNER, kind.definition().spell_id, sounds.impact, hero);
                }
                Event::AmuletHit {
                    spell_id,
                    target,
                    position,
                    ..
                } if !ended => self.spell_on(
                    target,
                    spell_id,
                    self.spell(spell_id).impact,
                    unit(Some(target), position),
                ),
                Event::EnemyHazardHit {
                    spell_id,
                    target,
                    position,
                    ..
                } if snapshot.phase != Phase::Menu => {
                    // Resolved environmental damage uses its source spell kit.
                    // Keep the one-shot alive if the same batch kills its owner/target.
                    self.spell_on(
                        target,
                        spell_id,
                        self.spell(spell_id).impact,
                        unit(Some(target), position),
                    );
                }
                Event::AmuletBurst {
                    spell_id, position, ..
                } if !ended => self.spell_at(self.spell(spell_id).cast, point(position)),
                Event::BossAction {
                    id,
                    spell_id,
                    position,
                    cast_time,
                    ..
                }
                | Event::EnemyCastStarted {
                    id,
                    spell_id,
                    position,
                    cast_time,
                    ..
                } if !ended => {
                    let sounds = self.spell(spell_id);
                    self.hazard_lifecycle.begin(id, spell_id, cast_time);
                    self.stop_spell_hold(id, None);
                    if cast_time > 0. {
                        self.casting_sounds.insert(id, spell_id);
                        self.spell_on(id, spell_id, sounds.precast, unit(Some(id), position));
                    } else {
                        self.spell_on(id, spell_id, sounds.cast, unit(Some(id), position));
                    }
                }
                Event::EnemyHazardTriggered {
                    id,
                    owner,
                    spell_id,
                    position,
                    shape,
                    active_remaining,
                    ..
                } if !ended => {
                    self.hazard_trigger_audio(
                        snapshot,
                        id,
                        owner,
                        spell_id,
                        position,
                        shape,
                        active_remaining,
                        space,
                    );
                }
                Event::GuardianAwakened {
                    id, archetype_id, ..
                } if !ended => {
                    let voice = self.creatures.get(&archetype_id).map(|c| {
                        menilla_world::sound::bark::BarkSounds {
                            aggro: c.aggro,
                            death: c.death,
                            ..Default::default()
                        }
                    });
                    let position = snapshot.enemies.iter().find(|e| e.id == id).map_or_else(
                        || space.unit_origin(Some(id)),
                        |e| Some(unit(Some(id), e.position)),
                    );
                    if let Some(position) = position {
                        self.source_bark(id, voice, menilla_world::sound::bark::AGGRO, position);
                    }
                }
                Event::BossSpawned { id, boss_id } if !ended => {
                    let voice = self.creatures.get(&boss_id.original_id()).map(|c| {
                        menilla_world::sound::bark::BarkSounds {
                            aggro: c.aggro,
                            death: c.death,
                            ..Default::default()
                        }
                    });
                    let position = snapshot.enemies.iter().find(|e| e.id == id).map_or_else(
                        || space.unit_origin(Some(id)),
                        |e| Some(unit(Some(id), e.position)),
                    );
                    if let Some(position) = position {
                        self.source_bark(id, voice, menilla_world::sound::bark::AGGRO, position);
                    }
                }
                Event::HeroHurt { damage, .. } if !ended && !melee_hurts.contains(&event_index) => {
                    if let Some(cue) =
                        self.melee
                            .hero_injury(snapshot, damage, &mut self.rng, space)
                    {
                        self.play_combat_cue(cue);
                    }
                }
                Event::EnemyDied {
                    id,
                    archetype_id,
                    position,
                    ..
                } if snapshot.phase != Phase::Menu => {
                    self.engine.stop_owner(id);
                    let voice = self.creatures.get(&archetype_id).map(|c| {
                        menilla_world::sound::bark::BarkSounds {
                            aggro: c.aggro,
                            death: c.death,
                            ..Default::default()
                        }
                    });
                    // The bark's own voice slot survives the despawned actor.
                    self.source_bark(
                        id,
                        voice,
                        menilla_world::sound::bark::DEATH,
                        unit(Some(id), position),
                    );
                }
                Event::LevelUp { .. } => self.ui("LevelUp"),
                Event::UpgradeChosen { .. } => self.choice_committed(false),
                Event::EquipmentEquipped { .. } => self.choice_committed(true),
                Event::CacheOpened { .. } => self.ui("LOOTWINDOWCOINSOUND"),
                Event::EquipmentOffered { .. } => self.ui("igSpellBookOpen"),
                Event::RunEnded { won: true } => self.ui("QUESTCOMPLETED"),
                _ => {}
            }
        }
        self.sync_aura_sound_facts(snapshot, ended, space);
        if self.hero_death.observe(snapshot.hero.hp > 0.) && snapshot.phase != Phase::Menu {
            let voice = self
                .voice_catalog
                .for_display(display)
                .map(menilla_world::sound::bark::BarkSounds::from_voice);
            self.source_bark(HERO_OWNER, voice, menilla_world::sound::bark::DEATH, hero);
        }
    }

    pub(crate) fn evidence(&self) -> Value {
        let bindings: BTreeMap<_, _> = self
            .spells
            .iter()
            .map(|(id, s)| {
                (
                    id.to_string(),
                    json!({
            "precast":s.precast,"cast":s.cast,"impact":s.impact,"state":s.state,
            "channel":s.channel,"missile":s.missile,"area":s.area}),
                )
            })
            .collect();
        let clips: BTreeMap<_, _> = self
            .clips
            .iter()
            .map(|(path, id)| {
                let info = self.engine.clip_info(*id);
                (
                    path.clone(),
                    json!({"sample_rate":info.map(|c|c.sample_rate),
                "seconds":info.map(|c|c.duration_seconds)}),
                )
            })
            .collect();
        json!({"backend":format!("{:?}",self.engine.status()),"stats":format!("{:?}",self.engine.stats()),
            "source_cvars":self.source_config,"source_effective_gains":self.applied_gains,
            "source_window_focused":self.focused,"source_listener_position":self.listener,
            "source_listener_orientation":self.listener_orientation,
            "source_sound_space":"actual actor/root/attachment frame; confirmed ground fallback",
            "source_model_events":self.model_sounds.stats(),"source_model_output":self.model_emitters.stats(),
            "source_snapshot":self.source.fingerprint,
            "supplemental_dependencies":self.source.provenance["supplemental_dependencies"],
            "loaded_clips":self.clips.len(),"failed_files":self.failures,"active_loops":self.loops.len(),
            "music":self.music.evidence(),"footsteps":self.footsteps.evidence(),"melee":self.melee.evidence(),"region_installs":self.region_installs,
            "world_entry_pending":self.world_entry_pending,"world_entry_cue_pending":self.world_entry_cue_pending,
            "active_missile_voices":self.loops.keys().filter(|key| matches!(key, LoopKey::Missile(_))).count(),
            "spell_stage_kits":bindings,"decoded_resources":clips,"ambience_kit":self.ambience,"area_id":self.area_id,
            "creature_voice_ids":self.creatures.keys().copied().collect::<std::collections::BTreeSet<_>>(),
            "queued_by_kit":self.plays,"rejected_by_adapter":self.rejected,"stopped_loops_on_reset":self.stopped_on_reset,
            "spell_router":self.spell_audio.stats(),
            "source":"SoundEntries + Spell.dbc/SpellVisualKit + CreatureSoundData + AreaTable + M2 $FSD",
            "concurrency":{"no_duplicates":"all live file channels, ASCII case/slash folded", "same_kit_cap":null,
                "play_sound_file_cap":SOUND_FILE_VOICES,"footstep_cap":FOOTSTEP_VOICES,
                "global_voice_cap":64,"global_cap_provenance":"Myth adapter budget; not asserted as the original executable setting"},
            "scope":"static SFX; original area music schedules with streaming; outdoor dry authored footsteps; no EAX or full legacy bus model"})
    }
}

fn sound_path_key(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

fn cast_active(snapshot: &Snapshot, owner: u64, spell: u32) -> bool {
    snapshot.enemies.iter().any(|enemy| {
        enemy.id == owner
            && enemy
                .casting
                .is_some_and(|cast| cast.spell_id == spell && cast.remaining > 0.)
    }) || snapshot
        .boss_combat
        .iter()
        .any(|boss| boss.id == owner && boss.casting_remaining > 0.)
        || snapshot.guardians.lairs.iter().any(|lair| {
            lair.entity_id == Some(owner)
                && lair.status == survivors_core::GuardianStatus::Awake
                && lair.casting_remaining > 0.
        })
        || snapshot.enemy_hazards.iter().any(|hazard| {
            hazard.owner == owner
                && hazard.spell_id == spell
                && !hazard.active
                && hazard.remaining > 0.
        })
}
/// A bounded real-resource probe, explicitly separate from native user input.
/// Always render offline PCM first. Device output, when requested, is reported
/// as a device exercise rather than proof that a human heard it.
#[cfg(any(not(target_arch = "wasm32"), test))]
fn verification_region(manifest: &Value) -> Result<survivors_core::RegionId> {
    let key = manifest["region"]["region_id"]
        .as_str()
        .context("audio verification requires an explicit selected region_id")?;
    survivors_core::RegionId::ALL
        .into_iter()
        .find(|region| region.key() == key)
        .with_context(|| format!("audio verification region is unsupported: {key}"))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn verify(
    data: &Path,
    package: &crate::assets::wow_assets::WowPackage,
    output: &Path,
    audible: bool,
) -> Result<()> {
    let manifest = &package.manifest;
    let region = verification_region(manifest)?;
    std::fs::create_dir_all(output)?;
    let mut audio = WowAudio::new(data, manifest, false, package.surface_ground.clone())?;
    // Background music must never make a missing SFX route appear audible.
    audio.music.set_automatic_enabled(&mut audio.engine, false);
    // sync resolves ADT zone changes on every call. Setting only the current
    // ambience kit to zero is insufficient: the next sync restores the real
    // zone's bed. Isolate the offline SFX fixture's entire area lookup, then
    // restore it below for the separate ambience/pause/resume acceptance.
    let ambience = audio.ambience;
    let mut area_catalog = std::mem::replace(
        &mut audio.areas,
        bf::AreaSoundCatalog::zone_music_for_tests(0, [0; 2], [0; 2]),
    );
    audio.ambience = 0;
    // Use the same imported start, floors and blockers as the selected runtime
    // package; a default flat-region Config cannot supply a source listener.
    let mut sim = survivors_core::Simulation::with_config(42, package.config.clone());
    let initial = sim.snapshot();
    audio.sync(
        &initial,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    audio.ui("igMainMenuOptionCheckBoxOn");
    let ui_pcm = audio.engine.render_offline_frames(48_000)?;
    let ui_peak = peak(&ui_pcm);
    write_wav(&output.join("ui-click.wav"), &ui_pcm)?;
    sim.command(Command::Start)?;
    sim.command(Command::Move(Vec2::new(1., 0.)))?;
    sim.step(survivors_core::FIXED_DT);
    let snapshot = sim.snapshot();
    let immutable = snapshot.clone();
    let source_behavior = verify_source_behavior(&mut audio, &snapshot, output)?;
    let combat_behavior = verify_combat_behavior(&mut audio, package, output)?;
    let model_source_events =
        model_sounds_probe::verify(data, manifest, package.surface_ground.clone(), output)?;
    let rune_audio = verify_rune_audio(&mut audio, region, output)?;
    // Isolate every route: a background bed must not make a missing spell pass.
    audio.ambience = 0;
    let mut sfx_pcm = Vec::new();
    let mut routes = Vec::new();
    let mut spell_passed = true;
    // Exercise the shared source route for every selectable spell and internal
    // Penance, with its actual owning class (including the Hunter weapon fallback).
    // These are explicitly synthetic audio events, not gameplay damage tests.
    for skill in SkillId::RUNTIME {
        audio.engine.stop_all();
        audio.loops.clear();
        audio.channels.clear();
        audio.engine.render_offline_frames(2400)?;
        let mut fixture = snapshot.clone();
        fixture.class_id = skill.class_id();
        fixture.projectiles.clear();
        fixture.areas.clear();
        fixture.hero.shield = 0.;
        fixture.hero.absorb_aura_spell_id = None;
        if skill.definition().behavior == survivors_core::SpellBehavior::GroundArea {
            fixture.areas.push(survivors_core::AreaSnapshot {
                id: 99001,
                skill,
                position: Vec2::new(0., -3.),
                radius: 4.,
                remaining: 4.,
                duration: 4.,
            });
        }
        let mut events = vec![
            Event::Cast {
                skill,
                origin: Vec2::ZERO,
                target: Vec2::new(0., -3.),
                radius: 0.,
                duration: 0.,
            },
            Event::Hit {
                skill,
                target: 9001,
                position: Vec2::new(0., -3.),
                damage: 0.,
                critical: false,
            },
        ];
        if skill == SkillId::ArcaneMissiles {
            events.push(Event::MissileVisual {
                id: 99011,
                skill,
                origin: Vec2::ZERO,
                target: 9001,
                target_position: Vec2::new(0., -3.),
                duration: 0.,
            });
        }
        audio.sync(
            &fixture,
            &events,
            0.,
            [0.; 3],
            [0., 0., 0., 1.],
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        let pcm = audio.engine.render_offline_frames(48_000)?;
        let sounds = audio.spell(skill.definition().spell_id);
        let expected = sounds.cast.is_some()
            || sounds.impact.is_some()
            || (!fixture.areas.is_empty() && sounds.area.is_some());
        spell_passed &= !expected || peak(&pcm) > 0.0001;
        routes.push(
            json!({"spell":skill.definition().key,"class":skill.class_id().key(),"source_has_sound":expected,"peak":peak(&pcm),
            "cast_kit":sounds.cast,"impact_kit":sounds.impact,"area_kit":sounds.area}),
        );
        sfx_pcm.extend(pcm);
    }
    write_wav(&output.join("class-spells.wav"), &sfx_pcm)?;
    anyhow::ensure!(snapshot == immutable, "audio changed the supplied snapshot");
    audio.engine.stop_all();
    audio.loops.clear();
    audio.channels.clear();
    audio.engine.render_offline_frames(2400)?;
    // The selected region's actual simulation creates its lairs. Do not reuse
    // Elwynn IDs or select an unrelated creature merely because it has sound.
    let guardian = snapshot
        .guardians
        .lairs
        .iter()
        .map(|lair| lair.archetype_id)
        .find(|id| audio.creatures.get(id).is_some_and(|v| v.aggro != 0))
        .with_context(|| {
            format!(
                "{} has no rule-defined guardian with a source aggro binding",
                region.key()
            )
        })?;
    let guardian_aggro_kit = audio.creatures.get(&guardian).map(|v| v.aggro);
    let guardian_aggro_available = guardian_aggro_kit
        .and_then(|id| audio.kits.get(id))
        .is_some_and(|kit| {
            kit.files
                .iter()
                .any(|(path, _)| audio.source_file_available(path))
        });
    let guardian_aggro_original_available = guardian_aggro_kit
        .and_then(|id| audio.kits.get(id))
        .is_some_and(|kit| kit.files.iter().any(|(path, _)| audio.chain.contains(path)));
    audio.sync(
        &snapshot,
        &[Event::GuardianAwakened {
            id: 99999,
            lair: 0,
            archetype_id: guardian,
        }],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &ProbeSpace {
            actors: HashMap::from([(99999, [0.; 3])]),
            ..Default::default()
        },
        720,
    );
    let guardian_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("guardian-aggro.wav"), &guardian_pcm)?;
    let guardian_aggro_status = if !guardian_aggro_available {
        "unavailable_in_source_snapshot"
    } else if peak(&guardian_pcm) > 0.0001 {
        if guardian_aggro_original_available {
            "pcm_verified"
        } else {
            "pcm_verified_from_supplemental"
        }
    } else {
        "failed"
    };
    // A source-file absence is a restoration gap, not an excuse to substitute
    // another creature's bark. It remains explicit and outside supported PCM.
    let guardian_route_valid = if guardian_aggro_available {
        peak(&guardian_pcm) > 0.0001
    } else {
        peak(&guardian_pcm) == 0.
    };

    audio.engine.stop_all();
    audio.loops.clear();
    audio.channels.clear();
    audio.engine.render_offline_frames(2400)?;
    std::mem::swap(&mut audio.areas, &mut area_catalog);
    audio.ambience = ambience;
    // Production supplies the installed body's source room/area query every
    // frame. This offline fixture has no renderer, so explicitly query the same
    // prepared region and actual imported ground, with the decoded body's bound.
    let (source_environment, source_environment_fixture) =
        verification_audio_environment(package, &snapshot)?;
    audio.source_audio_environment(Some(source_environment));
    audio.sync(
        &snapshot,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let ambience_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(
        &output.join(format!("{}-day.wav", region.key())),
        &ambience_pcm,
    )?;
    let before_repeat = audio.engine.stats().played;
    audio.sync(
        &snapshot,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let repeated_snapshot_did_not_replay = before_repeat == audio.engine.stats().played;
    let mut paused = snapshot.clone();
    paused.phase = Phase::Paused;
    audio.sync(
        &paused,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    audio.engine.render_offline_frames(2400)?;
    let paused_peak = peak(&audio.engine.render_offline_frames(4800)?);
    audio.ui("igMainMenuOptionCheckBoxOn");
    let paused_ui_peak = peak(&audio.engine.render_offline_frames(48_000)?);
    audio.engine.stop_bus(Bus::Ui);
    audio.engine.render_offline_frames(2400)?;
    audio.sync(
        &snapshot,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let resume_peak = peak(&audio.engine.render_offline_frames(48_000)?);
    let mut restarted = snapshot.clone();
    restarted.run_id = snapshot.run_id.wrapping_add(1);
    restarted.waiting_for_movement = true;
    audio.sync(
        &restarted,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    audio.engine.render_offline_frames(2400)?;
    let tail = audio.engine.render_offline_frames(4800)?;
    let tail_peak = peak(&tail);
    let restart_cleared = audio.loops.is_empty() && audio.engine.stats().active_voices == 0;
    std::mem::swap(&mut audio.areas, &mut area_catalog);
    audio.ambience = 0;
    let killing_hit = [
        Event::Hit {
            skill: SkillId::Fireball,
            target: 99002,
            position: Vec2::new(0., -3.),
            damage: 100.,
            critical: false,
        },
        Event::EnemyDied {
            id: 99002,
            position: Vec2::new(0., -3.),
            boss: false,
            boss_id: None,
            archetype_id: 0,
        },
    ];
    audio.sync(
        &snapshot,
        &killing_hit,
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let killing_pcm = audio.engine.render_offline_frames(48_000)?;
    let killing_hit_after_stop_fade_peak = peak(&killing_pcm[2400..]);
    write_wav(&output.join("killing-hit.wav"), &killing_pcm)?;
    let mut terminal = snapshot.clone();
    terminal.phase = Phase::Won;
    let terminal_death = [Event::EnemyDied {
        id: 99003,
        position: Vec2::new(0., -3.),
        boss: false,
        boss_id: None,
        archetype_id: guardian,
    }];
    audio.sync(
        &terminal,
        &terminal_death,
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    // Discard any previous impact's 15 ms stop fade before measuring death.
    audio.engine.render_offline_frames(2400)?;
    let terminal_pcm = audio.engine.render_offline_frames(48_000 * 20)?;
    let terminal_death_peak = peak(&terminal_pcm);
    let terminal_finished = audio.engine.stats().active_voices == 0;
    write_wav(
        &output.join("terminal-death.wav"),
        &terminal_pcm[..48_000 * 4],
    )?;
    std::mem::swap(&mut audio.areas, &mut area_catalog);
    audio.ambience = ambience;
    let mut device = Value::Null;
    let mut device_passed = !audible;
    if audible {
        let mut live = WowAudio::new(data, manifest, true, package.surface_ground.clone())?;
        live.sync(
            &initial,
            &[],
            0.,
            [0.; 3],
            [0., 0., 0., 1.],
            &ProbeSpace::default(),
            720,
        );
        let events = [Event::Cast {
            skill: SkillId::Fireball,
            origin: Vec2::ZERO,
            target: Vec2::new(0., -3.),
            radius: 0.,
            duration: 0.,
        }];
        live.sync(
            &snapshot,
            &events,
            0.01,
            [0.; 3],
            [0., 0., 0., 1.],
            &ProbeSpace::default(),
            720,
        );
        live.ui("igMainMenuOptionCheckBoxOn");
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            live.engine.update(0.05);
        }
        let status = live.engine.status();
        device_passed =
            status.device_active && status.output_frames > 0 && status.stream_errors == 0;
        device = live.evidence();
        live.engine.stop_all();
    }
    let missing_source_files = audio
        .failures
        .keys()
        .filter(|path| !audio.source_file_available(path))
        .count();
    let read_or_decode_failures = audio.failures.len() - missing_source_files;
    let source_file_audit: Vec<_> = audio
        .failures
        .keys()
        .map(|path| {
            let stem = path
                .rsplit_once('.')
                .map_or(path.as_str(), |(stem, _)| stem);
            let alternate_extensions: BTreeMap<_, _> = ["wav", "mp3", "ogg"]
                .into_iter()
                .map(|ext| {
                    let name = format!("{stem}.{ext}");
                    (
                        name.clone(),
                        json!({"original_exists":audio.chain.contains(&name),
                        "available":audio.source_file_available(&name)}),
                    )
                })
                .collect();
            json!({"path":path,"original_exists":audio.chain.contains(path),
            "available":audio.source_file_available(path),"error":audio.failures[path],
            "uppercase_available":audio.source_file_available(&path.to_ascii_uppercase()),
            "alternate_extensions":alternate_extensions})
        })
        .collect();
    let full_source_coverage = audio.failures.is_empty() && guardian_aggro_available;
    let supported_routes_passed = model_source_events["passed"] == true
        && ui_peak > 0.0001
        && spell_passed
        && peak(&sfx_pcm) > 0.0001
        && guardian_route_valid
        && read_or_decode_failures == 0
        && peak(&ambience_pcm) > 0.0001
        && repeated_snapshot_did_not_replay
        && paused_peak < 0.0001
        && paused_ui_peak > 0.0001
        && resume_peak > 0.0001
        && tail_peak < 0.0001
        && restart_cleared
        && killing_hit_after_stop_fade_peak > 0.0001
        && terminal_death_peak > 0.0001
        && terminal_finished;
    let report = json!({"supported_routes_passed":supported_routes_passed,
        "region_id":region.key(),"fixture_class":"per-spell source owning class",
        "spell_route_scope":"104 synthetic Cast/Hit routes plus ground-area audio; not every talent proc, actual rule execution or human listening",
        "source_behavior":source_behavior,"combat_behavior":combat_behavior,"model_source_events":model_source_events,"rune_audio":rune_audio,"missing_path_audit":source_file_audit,
        "source_audio_environment_fixture":source_environment_fixture,
        "full_source_coverage":full_source_coverage,"source_coverage_scope":"original archives plus exact pinned supplemental dependencies","missing_source_files":missing_source_files,
        "read_or_decode_failures":read_or_decode_failures,
        "coverage":"read-only MPQ decode + Kira offline PCM; optional bounded device exercise",
        "ui_peak":ui_peak,"spell_routes":routes,"sfx_peak":peak(&sfx_pcm),"stopped_tail_peak":tail_peak,
        "guardian_archetype":guardian,"guardian_peak":peak(&guardian_pcm),"ambience_peak":peak(&ambience_pcm),
        "guardian_aggro_kit":guardian_aggro_kit,"guardian_aggro_status":guardian_aggro_status,
        "guardian_aggro_original_available":guardian_aggro_original_available,"guardian_aggro_effective_available":guardian_aggro_available,
        "repeated_snapshot_did_not_replay":repeated_snapshot_did_not_replay,
        "paused_world_peak":paused_peak,"paused_ui_peak":paused_ui_peak,"resumed_world_peak":resume_peak,
        "restart_cleared_all_voices":restart_cleared,"snapshot_unchanged":snapshot == immutable,
        "killing_hit_after_stop_fade_peak":killing_hit_after_stop_fade_peak,
        "terminal_death_peak":terminal_death_peak,"terminal_death_finished":terminal_finished,
        "audio":audio.evidence(),"device":device,"device_requested":audible,
        "device_exercise_passed":device_passed,"human_listening_verified":false});
    std::fs::write(
        output.join("audio-acceptance.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!("audio_acceptance={report}");
    anyhow::ensure!(
        supported_routes_passed && device_passed,
        "supported audio routes or requested device failed; inspect audio-acceptance.json"
    );
    Ok(())
}

/// Source query input for the independent, stationary ambience listener fixture.
/// There is no viewport/camera surrogate and no hand-authored outdoor/area claim.
#[cfg(not(target_arch = "wasm32"))]
fn verification_audio_environment(
    package: &crate::assets::wow_assets::WowPackage,
    snapshot: &Snapshot,
) -> Result<(
    menilla_assets::source_wmo_portal::AudioEnvironmentFrame,
    Value,
)> {
    use glam::{Affine3A, Vec3};
    use menilla_assets::source_wmo_portal::{Aabb, PreparedEnvironment};

    let environment = PreparedEnvironment::new(
        package
            .environment
            .clone()
            .context("audio fixture source region unavailable")?,
    )?;
    let center: [f32; 3] =
        serde_json::from_value(package.manifest["region"]["center_wow"].clone())?;
    let ground = package
        .ground
        .sample(snapshot.hero.position)
        .context("audio fixture body lies outside the exact imported ground")?;
    let local = Vec3::new(snapshot.hero.position.x, ground, snapshot.hero.position.z);
    let absolute = menilla_assets::wow_to_myth(center) + local;
    let model = package
        .models
        .get(
            package.manifest["models"]["mage"]["asset_key"]
                .as_str()
                .context("audio fixture body asset key missing")?,
        )
        .context("audio fixture source body unavailable")?;
    let bounds = &model.metadata["source_election_bounds"];
    let bound = if bounds.is_null() {
        None
    } else {
        let min: [f32; 3] = serde_json::from_value(bounds["min"].clone())?;
        let max: [f32; 3] = serde_json::from_value(bounds["max"].clone())?;
        Some(Aabb::from_min_max(Vec3::from(min), Vec3::from(max)))
    };
    // The fixture is an explicitly unscaled source body at the real region
    // ground. This input stays independent of simulation or viewer state.
    let unit = environment.sample_body_room(
        &Affine3A::from_translation(absolute),
        bound.as_ref(),
        None,
        1,
    )?;
    let frame = environment.sample_audio_environment(absolute, Some(unit))?;
    let keys = |keys: Option<menilla_assets::source_wmo_portal::WmoInteriorKeys>| {
        keys.map(|keys| {
            json!({"wmo_id":keys.wmo_id,"name_set":keys.name_set,
            "group_area_id":keys.group_area_id})
        })
    };
    let report = json!({"source":"existing package source environment + exact imported ground + decoded body bound",
        "local_feet":local.to_array(),"absolute_render_feet":absolute.to_array(),
        "body_scale":1.0,"body_bound":bounds,
        "unit_surface":format!("{:?}",frame.unit_surface),
        "area_interior":keys(frame.area_interior),"listener_interior":keys(frame.listener_interior),
        "unit_water_depth":frame.unit_water_depth,
        "claim":"canonical sample_body_room then sample_audio_environment; no asserted outdoors/area fallback"});
    Ok((frame, report))
}

/// Real MPQ assets and real core pickup events, with a silent mixer. This is a
/// rule-driven diagnostic fixture, not human hearing or native input acceptance.
#[cfg(not(target_arch = "wasm32"))]
fn verify_rune_audio(
    audio: &mut WowAudio,
    region: survivors_core::RegionId,
    output: &Path,
) -> Result<Value> {
    use survivors_core::{Config, RuneKind, Simulation, FIXED_DT};
    let ambience = audio.ambience;
    audio.ambience = 0;
    let mut seen = HashSet::new();
    let mut routes = Vec::new();
    // Deterministic independent test runs; never read/write a player's profile.
    for seed in 1..=64 {
        let mut sim = Simulation::with_config(
            seed,
            Config {
                max_enemies: 0,
                bosses: vec![],
                obstacles: vec![],
                ..Config::for_content(survivors_core::ClassId::Mage, region)
            },
        );
        sim.command(Command::Start)?;
        sim.command(Command::Move(Vec2::new(1., 0.)))?;
        sim.command(Command::Move(Vec2::ZERO))?;
        for _ in 0..2400 {
            sim.step(FIXED_DT);
        }
        sim.drain_events();
        let initial = sim.snapshot();
        let pickup = initial
            .runes
            .pickups
            .first()
            .context("rune fixture did not spawn at 40s")?;
        let kind = pickup.kind;
        if seen.contains(&(kind as u8)) {
            continue;
        }
        let destination = pickup.position;
        let id = pickup.id;
        let mut collected = None;
        for _ in 0..600 {
            sim.command(Command::Move(
                (destination - sim.snapshot().hero.position).normalized(),
            ))?;
            sim.step(FIXED_DT);
            if let Some(event) = sim
                .drain_events()
                .into_iter()
                .find(|e| matches!(e, Event::RuneCollected { id: found, .. } if *found == id))
            {
                collected = Some(event);
                break;
            }
        }
        let event = collected.context("rune fixture failed to collect its spawned rune")?;
        let state_hash = sim.state_hash();
        let mut snapshot = sim.snapshot();
        // Isolate sound from unrelated persistent visual areas/missiles, without
        // feeding the diagnostic snapshot back into the simulation.
        snapshot.projectiles.clear();
        snapshot.areas.clear();
        snapshot.hero.shield = 0.;
        snapshot.hero.absorb_aura_spell_id = None;
        audio.engine.stop_all();
        audio.loops.clear();
        audio.channels.clear();
        audio.engine.render_offline_frames(2400)?;
        // Explicit probe listener height; emitter positions use ProbeSpace below.
        let listener = [
            snapshot.hero.position.x,
            snapshot.hero.ground_y + 1.,
            snapshot.hero.position.z,
        ];
        audio.sync(
            &snapshot,
            &[],
            0.,
            listener,
            [0., 0., 0., 1.],
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        anyhow::ensure!(
            !audio.loops.contains_key(&LoopKey::Ambience),
            "rune fixture contaminated by automatic zone ambience"
        );
        let before = audio.engine.stats().played;
        let sounds = audio.spell(kind.definition().spell_id);
        let mut stages = Vec::new();
        let mut expected_voices = 0;
        for (stage, sound) in [
            ("cast", sounds.cast),
            ("impact", sounds.impact),
            ("state", sounds.state),
        ] {
            if let Some(kit) = sound.and_then(|id| audio.kits.get(id)) {
                let files: Vec<_> = kit
                    .files
                    .iter()
                    .map(|(path, _)| {
                        json!({
                            "path":path,"original_exists":audio.chain.contains(path),
                            "available":audio.source_file_available(path),
                            "decoded":audio.clips.contains_key(&sound_path_key(path))
                        })
                    })
                    .collect();
                anyhow::ensure!(
                    kit.flags & sound_kit_flags::LOOPING == 0,
                    "Rune sound stage is looping in these archives; add authoritative aura lifetime before accepting it"
                );
                if stage != "state"
                    && kit
                        .files
                        .iter()
                        .any(|(p, _)| audio.clips.contains_key(&sound_path_key(p)))
                {
                    expected_voices += 1;
                }
                stages.push(json!({"stage":stage,"kit":kit.id,"flags":kit.flags,"files":files}));
            }
        }
        audio.sync(
            &snapshot,
            &[event],
            0.,
            listener,
            [0., 0., 0., 1.],
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        let played = audio.engine.stats().played - before;
        let pcm = audio.engine.render_offline_frames(48_000)?;
        let pcm_peak = peak(&pcm);
        let after = audio.engine.stats().played;
        for _ in 0..3 {
            audio.sync(
                &snapshot,
                &[],
                0.,
                listener,
                [0., 0., 0., 1.],
                &crate::presentation::wow_audio::ProbeSpace::default(),
                720,
            );
        }
        let no_replay = after == audio.engine.stats().played;
        let no_held_voice = audio.loops.is_empty();
        let passed = played == expected_voices
            && no_replay
            && no_held_voice
            && sim.state_hash() == state_hash
            && if expected_voices == 0 {
                pcm_peak == 0.
            } else {
                pcm_peak > 0.0001
            };
        let status = if sounds.cast.is_none() && sounds.impact.is_none() {
            "no_sound_authored_for_cast_or_impact"
        } else if expected_voices == 0 {
            "authored_files_missing_from_original_archives"
        } else {
            "offline_pcm_verified"
        };
        write_wav(
            &output.join(format!("rune-{}.wav", kind.definition().spell_id)),
            &pcm,
        )?;
        routes.push(json!({"kind":format!("{kind:?}"),"spell":kind.definition().spell_id,
            "status":status,"stages":stages,"played":played,"expected_available_voices":expected_voices,
            "peak":pcm_peak,"repeated_snapshot_did_not_replay":no_replay,
            "no_looping_stage_or_held_voice":no_held_voice,"core_unchanged":sim.state_hash()==state_hash,
            "passed":passed}));
        anyhow::ensure!(
            passed,
            "Rune audio route failed: {}",
            routes.last().unwrap()
        );
        seen.insert(kind as u8);
        if seen.len() == RuneKind::ALL.len() {
            break;
        }
    }
    audio.engine.stop_all();
    audio.loops.clear();
    audio.channels.clear();
    audio.engine.render_offline_frames(2400)?;
    audio.ambience = ambience;
    anyhow::ensure!(
        seen.len() == RuneKind::ALL.len(),
        "Did not exercise all three original runes"
    );
    let report = json!({"passed":true,"routes":routes,"region_id":region.key(),
        "coverage":"real MPQ + real core RuneCollected events from deterministic isolated runs + silent offline PCM",
        "human_listening_verified":false});
    std::fs::write(
        output.join("rune-audio.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(report)
}

#[cfg(not(target_arch = "wasm32"))]
fn verify_source_behavior(
    audio: &mut WowAudio,
    snapshot: &Snapshot,
    output: &Path,
) -> Result<Value> {
    let ambience = audio.ambience;
    audio.ambience = 0;
    let mut fixture = snapshot.clone();
    fixture.projectiles.clear();
    fixture.areas.clear();
    fixture.enemies.clear();
    fixture.hero.shield = 0.;
    fixture.hero.absorb_aura_spell_id = None;
    fixture.run_id = fixture.run_id.wrapping_add(20);
    let reset = |audio: &mut WowAudio, fixture: &mut Snapshot| -> Result<()> {
        fixture.run_id = fixture.run_id.wrapping_add(1);
        audio.sync(
            fixture,
            &[],
            0.,
            [0.; 3],
            [0., 0., 0., 1.],
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        audio.engine.render_offline_frames(2400)?;
        Ok(())
    };
    reset(audio, &mut fixture)?;
    let ui = audio
        .kits
        .interface_sound("igMainMenuOptionCheckBoxOn")
        .context("original confirmation kit missing")?;
    let ui_id = ui.id;
    let path = ui
        .files
        .first()
        .context("confirmation file missing")?
        .0
        .clone();
    let original = audio
        .clip(&path)
        .context("original confirmation PCM missing")?;
    let alternate = path.to_ascii_uppercase().replace('\\', "/");
    let normalized_cache = audio.clip(&alternate) == Some(original);
    let before_file = audio.engine.stats().played;
    for _ in 0..3 {
        audio.play_file(&path);
    }
    let file_two_slot_gate = audio.engine.stats().played - before_file == 2;
    let before_file_duplicate = audio.engine.stats().played;
    audio.ui("igMainMenuOptionCheckBoxOn");
    let file_blocks_flagged_kit = audio.engine.stats().played == before_file_duplicate;
    reset(audio, &mut fixture)?;
    // Force a held voice solely to exercise the all-live-channels duplicate
    // gate with a real original file; this is not an in-game looping UI cue.
    let loop_voice = audio.play_kit(ui_id, None, Bus::Ui, None, true);
    let before_loop_duplicate = audio.engine.stats().played;
    audio.ui("igMainMenuOptionCheckBoxOn");
    let loop_blocks_flagged_kit =
        loop_voice.is_some() && audio.engine.stats().played == before_loop_duplicate;
    reset(audio, &mut fixture)?;
    // Source flags decide duplicate suppression; there is no extra per-kit 4 cap.
    let ordinary_kit = audio
        .spell(SkillId::ArcaneMissiles.definition().spell_id)
        .impact
        .context("original ordinary impact kit missing")?;
    anyhow::ensure!(
        audio
            .kits
            .get(ordinary_kit)
            .is_some_and(|k| k.flags & sound_kit_flags::NO_DUPLICATES == 0),
        "ordinary-kit fixture must allow duplicates"
    );
    let before_same = audio.engine.stats().played;
    for _ in 0..5 {
        audio.play_kit(ordinary_kit, None, Bus::Sfx, None, false);
    }
    let ordinary_kit_voices = audio.engine.stats().played - before_same;
    let expected_same = 5;
    let ordinary_kit_gate = ordinary_kit_voices == expected_same;
    reset(audio, &mut fixture)?;
    let before_choice = audio.engine.stats().played;
    audio.choice_pressed(fixture.run_id, 17, false);
    audio.choice_pressed(fixture.run_id, 17, false);
    audio.choice_committed(false);
    let choice_exactly_once = audio.engine.stats().played - before_choice == 1;
    reset(audio, &mut fixture)?;

    let skill = SkillId::ArcaneMissiles;
    let sounds = audio.spell(skill.definition().spell_id);
    let impact_key = sounds
        .impact
        .context("Arcane impact sound missing")?
        .to_string();
    let before_impact = audio.plays.get(&impact_key).copied().unwrap_or(0);
    let mut flights = menilla_world::effects::missile::Runtime::<()>::default();
    for i in 0..4 {
        let target = myth::prelude::Vec3::new(i as f32, 0., -3.);
        flights.start_visual(
            99100 + i,
            menilla_world::effects::missile::Flight {
                launch: myth::prelude::Vec3::ZERO,
                origin: [0., 0.],
                initial_remaining: 0.3,
                target_actor: Some(99200 + i),
                target_tag: None,
                last_target: target,
            },
            [i as f32, -3.],
            0.3,
            false,
            sounds.missile,
            None,
            sounds.impact,
        );
    }
    audio.sync(
        &fixture,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    audio.source_missile_events(&flights.take_sounds());
    let simultaneous_launch = (99100..99104).all(|id| flights.get(&id).is_some());
    fixture.phase = Phase::Paused;
    audio.sync(
        &fixture,
        &[],
        0.1,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    flights.advance(0., &|_| None, &|_| None, &|_, _| None);
    audio.source_missile_events(&flights.take_sounds());
    let paused_flight =
        (99100..99104).all(|id| flights.get(&id).is_some_and(|f| f.remaining == 0.3));
    fixture.phase = Phase::Playing;
    for _ in 0..4 {
        fixture.elapsed += 0.1;
        audio.sync(
            &fixture,
            &[],
            0.1,
            [0.; 3],
            [0., 0., 0., 1.],
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        flights.advance(0.1, &|_| None, &|_| None, &|_, _| None);
        audio.source_missile_events(&flights.take_sounds());
    }
    // Source keeps a finished endpoint frame for this frame's FX; sound has
    // already stopped. Judge the exact launched IDs before their later cleanup.
    let arrived_frames =
        (99100..99104).all(|id| flights.get(&id).is_none_or(|frame| frame.remaining <= 0.));
    let stopped_voices = !(99100..99104).any(|id| audio.loops.contains_key(&LoopKey::Missile(id)));
    let impact_count = audio.plays.get(&impact_key).copied().unwrap_or(0) - before_impact;
    flights.advance(0.1, &|_| None, &|_| None, &|_, _| None);
    let cleanup_sounds = flights.take_sounds();
    let no_cleanup_impact = !cleanup_sounds
        .iter()
        .any(|event| matches!(event, SoundEvent::Impact { .. }));
    audio.source_missile_events(&cleanup_sounds);
    let visual_arrival = arrived_frames
        && stopped_voices
        && impact_count == 4
        && flights.is_empty()
        && no_cleanup_impact
        && audio.plays.get(&impact_key).copied().unwrap_or(0) - before_impact == impact_count;
    let impact_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("arcane-visual-arrival.wav"), &impact_pcm)?;
    // A late released core projectile and delayed Hit must not restart/re-hit.
    fixture
        .projectiles
        .push(survivors_core::ProjectileSnapshot {
            caster: ProjectileCaster::Hero,
            id: 99103,
            skill,
            target: 99203,
            origin: Vec2::ZERO,
            total: 0.3,
            position: Vec2::ZERO,
            target_position: Vec2::new(3., -3.),
            remaining: 0.3,
        });
    let before_late = audio.engine.stats().played;
    audio.sync(
        &fixture,
        &[Event::Hit {
            skill,
            target: 99203,
            position: Vec2::new(3., -3.),
            damage: 1.,
            critical: false,
        }],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let no_late_replay = before_late == audio.engine.stats().played
        && !audio.loops.contains_key(&LoopKey::Missile(99103));
    fixture.projectiles.clear();
    reset(audio, &mut fixture)?;
    // A resolved environmental hit is emitted even if its victim and caster
    // are gone by the presentation snapshot, including the final winning hit.
    // The source SpellVisual impact kit must survive owner cleanup as a one-shot.
    let hazard_impact_kit = audio
        .spell(133)
        .impact
        .context("original boss Fireball impact kit missing")?;
    let hazard_impact_key = hazard_impact_kit.to_string();
    let before_hazard_impact = audio.plays.get(&hazard_impact_key).copied().unwrap_or(0);
    fixture.phase = Phase::Won;
    audio.sync(
        &fixture,
        &[Event::EnemyHazardHit {
            owner: 99300,
            target: 99301,
            spell_id: 133,
            position: fixture.hero.position,
            damage: 17.,
        }],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    let hazard_impact_count =
        audio.plays.get(&hazard_impact_key).copied().unwrap_or(0) - before_hazard_impact;
    let hazard_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("environment-resolved-impact.wav"), &hazard_pcm)?;
    fixture.phase = Phase::Playing;
    reset(audio, &mut fixture)?;
    // Exercise the real pet receipt and snapshot lane without a hero Cast or
    // synthetic arrival. Missing installed pet facts must not borrow hero Y.
    let pet_spell = audio.spell(SkillId::Frostbolt.definition().spell_id);
    let pet_cast_key = pet_spell.cast.context("Frostbolt cast kit")?.to_string();
    let pet_missile_key = pet_spell
        .missile
        .context("Frostbolt missile kit")?
        .to_string();
    let pet_impact_key = pet_spell
        .impact
        .context("Frostbolt impact kit")?
        .to_string();
    let pet_before = [&pet_cast_key, &pet_missile_key, &pet_impact_key]
        .map(|key| audio.plays.get(key).copied().unwrap_or(0));
    fixture
        .projectiles
        .push(survivors_core::ProjectileSnapshot {
            caster: ProjectileCaster::TalentPet,
            id: 99301,
            skill: SkillId::Frostbolt,
            target: 99302,
            origin: Vec2::ZERO,
            total: 0.3,
            position: Vec2::ZERO,
            target_position: Vec2::new(0., -3.),
            remaining: 0.3,
        });
    let missing_pet_space = ProbeSpace {
        hero: Some([0., 15., 0.]),
        pet: None,
        ..Default::default()
    };
    audio.sync(
        &fixture,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &missing_pet_space,
        720,
    );
    let missing_pet_does_not_borrow_hero = missing_pet_space
        .unit_origin(Some(crate::presentation::wow_actor_pose::TALENT_PET_OWNER))
        .is_none()
        && !audio.loops.contains_key(&LoopKey::Missile(99301));
    let pet_space = ProbeSpace {
        hero: Some([0., 15., 0.]),
        pet: Some([0.; 3]),
        ..Default::default()
    };
    audio.sync(
        &fixture,
        &[Event::TalentPetCast {
            skill: SkillId::Frostbolt,
            projectile: 99301,
            target_id: 99302,
            origin: Vec2::ZERO,
            target: Vec2::new(0., -3.),
        }],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &pet_space,
        720,
    );
    let mut pet_flight = menilla_world::effects::missile::Runtime::<()>::default();
    let launch = myth::prelude::Vec3::from(pet_space.pet.unwrap());
    pet_flight.start_core(
        99301,
        menilla_world::effects::missile::Flight {
            launch,
            origin: [0., 0.],
            initial_remaining: 0.3,
            target_actor: Some(99302),
            target_tag: None,
            last_target: myth::prelude::Vec3::new(0., 0., -3.),
        },
        menilla_world::effects::missile::CoreFrame {
            position: [0., 0.],
            target_position: [0., -3.],
            remaining: 0.3,
        },
        pet_spell.missile,
    );
    audio.source_missile_events(&pet_flight.take_sounds());
    audio.sync(
        &fixture,
        &[],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &pet_space,
        720,
    );
    fixture.projectiles.clear();
    audio.sync(
        &fixture,
        &[Event::Hit {
            skill: SkillId::Frostbolt,
            target: 99302,
            position: Vec2::new(0., -3.),
            damage: 1.,
            critical: false,
        }],
        0.,
        [0.; 3],
        [0., 0., 0., 1.],
        &pet_space,
        720,
    );
    let pet_stage_counts = [&pet_cast_key, &pet_missile_key, &pet_impact_key]
        .map(|key| audio.plays.get(key).copied().unwrap_or(0))
        .into_iter()
        .zip(pet_before)
        .map(|(after, before)| after - before)
        .collect::<Vec<_>>();
    let pet_pcm = audio.engine.render_offline_frames(48_000)?;
    let pet_receipt_once = pet_stage_counts == [1, 1, 1] && peak(&pet_pcm) > 0.0001;
    pet_flight.clear();
    audio.source_missile_events(&pet_flight.take_sounds());
    reset(audio, &mut fixture)?;
    let step_kit = audio.footsteps.kit_ids().into_iter().find(|id| {
        audio.kits.get(*id).is_some_and(|kit| {
            kit.files
                .iter()
                .any(|(p, _)| audio.source_file_available(p))
        })
    });
    anyhow::ensure!(step_kit.is_some(), "original outdoor footstep kit missing");
    audio.play_kit_in_lane(
        step_kit.unwrap(),
        Some([0.; 3]),
        Bus::Sfx,
        Some(HERO_OWNER),
        false,
        VoiceLane::Footstep,
    );
    let step_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("authored-footstep-kit.wav"), &step_pcm)?;
    let passed = normalized_cache
        && file_two_slot_gate
        && file_blocks_flagged_kit
        && loop_blocks_flagged_kit
        && ordinary_kit_gate
        && choice_exactly_once
        && simultaneous_launch
        && paused_flight
        && visual_arrival
        && impact_count == 4
        && peak(&impact_pcm) > 0.0001
        && no_late_replay
        && hazard_impact_count == 1
        && peak(&hazard_pcm) > 0.0001
        && missing_pet_does_not_borrow_hero
        && pet_receipt_once
        && peak(&step_pcm) > 0.0001;
    let report = json!({"passed":passed,"cache_case_slash_normalized":normalized_cache,
        "play_sound_file_two_slots":file_two_slot_gate,"ordinary_kit_voices":ordinary_kit_voices,
        "no_duplicates_includes_file_lane":file_blocks_flagged_kit,
        "no_duplicates_includes_loops":loop_blocks_flagged_kit,"ordinary_kit":ordinary_kit,
        "ordinary_kit_expected_by_flags":expected_same,"choice_press_commit_one_sound":choice_exactly_once,
        "arcane_simultaneous_visual_launch":simultaneous_launch,"arcane_pause_holds_flight":paused_flight,
        "arcane_visual_arrival_clears_flight":visual_arrival,"arcane_arrival_impact_count":impact_count,
        "arcane_arrival_pcm_peak":peak(&impact_pcm),"arcane_late_damage_no_replay":no_late_replay,
        "arcane_full_scale_samples":impact_pcm.iter().flatten().filter(|s| s.abs() >= 1.).count(),
        "arcane_total_channel_samples":impact_pcm.len() * 2,
        "environment_resolved_impact_kit":hazard_impact_kit,
        "environment_resolved_impact_count":hazard_impact_count,
        "environment_resolved_impact_pcm_peak":peak(&hazard_pcm),
        "pet_missing_root_does_not_borrow_hero":missing_pet_does_not_borrow_hero,
        "pet_cast_missile_actual_hit_once":pet_receipt_once,
        "pet_cast_missile_impact_counts":pet_stage_counts,"pet_pcm_peak":peak(&pet_pcm),
        "footstep_kit":step_kit,"footstep_pcm_peak":peak(&step_pcm)});
    std::fs::write(
        output.join("sfx-source-behavior.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    anyhow::ensure!(passed, "source SFX behavior failed: {report}");
    reset(audio, &mut fixture)?;
    audio.ambience = ambience;
    Ok(report)
}

#[cfg(not(target_arch = "wasm32"))]
fn verify_combat_behavior(
    audio: &mut WowAudio,
    package: &crate::assets::wow_assets::WowPackage,
    output: &Path,
) -> Result<Value> {
    // Extend the existing offline sound observer: obtain a real core contact, then
    // inject only identifiers actually authored on that NPC's original attack track.
    let mut config = package.config.clone();
    config.class_id = survivors_core::ClassId::Warrior;
    let mut sim = survivors_core::Simulation::with_config(73, config);
    sim.command(Command::Start)?;
    sim.command(Command::Move(Vec2::new(1., 0.)))?;
    let mut accepted = None;
    for tick in 0..3600 {
        sim.step(survivors_core::FIXED_DT);
        if tick == 0 {
            sim.command(Command::Move(Vec2::ZERO))?;
        }
        let events = sim.drain_events();
        let snapshot = sim.snapshot();
        if let Some(id) = events.iter().find_map(|e| match e {
            Event::EnemyAttack { id, damage, .. } if *damage > 0. => Some(*id),
            _ => None,
        }) {
            if snapshot.phase == Phase::Playing && snapshot.enemies.iter().any(|e| e.id == id) {
                accepted = Some((snapshot, events, id));
                break;
            }
        }
        if sim.snapshot().phase != Phase::Playing {
            break;
        }
    }
    let (snapshot, events, attacker) =
        accepted.context("combat observer needs a real surviving NPC attack")?;
    let hash = sim.state_hash();
    let enemy = snapshot.enemies.iter().find(|e| e.id == attacker).unwrap();
    let role = enemy.boss_id.map_or_else(
        || format!("enemy_{}", enemy.archetype_id),
        |b| b.key().to_owned(),
    );
    let row = &package.manifest["models"][&role];
    let key = row["asset_key"]
        .as_str()
        .context("NPC combat source model key")?;
    let model = package
        .models
        .get(key)
        .context("NPC combat prepared source model")?;
    let canonical = row["clips"]["attack"].as_str().unwrap_or("attack");
    let rig = model.source_rig.as_ref().context("NPC source combat rig")?;
    let sequence = rig
        .names
        .iter()
        .find(|(_, name)| name.as_str() == canonical)
        .map(|(s, _)| *s);
    let clip = rig
        .animations
        .iter()
        .find(|c| Some(c.seq_index) == sequence)
        .or_else(|| rig.animations.iter().find(|c| c.anim_id == 16))
        .context("NPC authored attack sequence")?;
    let mut ids = clip
        .events
        .iter()
        .map(|e| e.ident)
        .filter(|e| matches!(e, b"$CSS" | b"$AH0" | b"$AH1" | b"$AH2" | b"$AH3" | b"$CAH"))
        .collect::<Vec<_>>();
    ids.dedup();
    anyhow::ensure!(
        !ids.is_empty(),
        "NPC attack has no authored combat sound markers"
    );
    // This asset-only observer has an explicit flat stage, not installed actors.
    // Runtime marker positions and actor roots are supplied by WorldSoundSpace.
    let at = ProbeSpace::default().ground_origin([enemy.position.x, enemy.position.z]);
    audio.sync(
        &snapshot,
        &events,
        0.,
        at,
        [0., 0., 0., 1.],
        &crate::presentation::wow_audio::ProbeSpace::default(),
        720,
    );
    audio.engine.stop_all();
    audio.channels.clear();
    audio.engine.render_offline_frames(2400)?;
    let markers = ids
        .iter()
        .map(|&ident| combat::CombatAnimationEvent {
            attacker,
            instance: 1,
            ident,
            position: at,
        })
        .collect::<Vec<_>>();
    let mut contacts = crate::presentation::source_contact::ContactHost::default();
    contacts.sync(&snapshot, &events);
    let before = audio.engine.stats().played;
    audio.npc_animation_events(
        &snapshot,
        markers.clone(),
        &crate::presentation::wow_audio::ProbeSpace::default(),
    );
    let receipts = markers
        .iter()
        .cloned()
        .flat_map(|marker| contacts.npc_marker(marker))
        .collect::<Vec<_>>();
    audio.source_contact_receipts(
        &snapshot,
        &receipts,
        &crate::presentation::wow_audio::ProbeSpace::default(),
    );
    let played = audio.engine.stats().played - before;
    let pcm = audio.engine.render_offline_frames(48000)?;
    let after = audio.engine.stats().played;
    audio.npc_animation_events(
        &snapshot,
        markers.clone(),
        &crate::presentation::wow_audio::ProbeSpace::default(),
    );
    let repeated = markers
        .into_iter()
        .flat_map(|marker| contacts.npc_marker(marker))
        .collect::<Vec<_>>();
    audio.source_contact_receipts(
        &snapshot,
        &repeated,
        &crate::presentation::wow_audio::ProbeSpace::default(),
    );
    let no_replay = audio.engine.stats().played == after;
    write_wav(&output.join("npc-combat-markers.wav"), &pcm)?;
    let report = json!({"passed":played>0&&peak(&pcm)>0.0001&&no_replay&&sim.state_hash()==hash,
        "attacker":attacker,"role":role,"source_m2":row["source_m2"],"sequence":clip.seq_index,
        "authored_markers":ids.iter().map(|id|String::from_utf8_lossy(id).to_string()).collect::<Vec<_>>(),
        "real_core_events":format!("{events:?}"),"marker_voices":played,"pcm_peak":peak(&pcm),
        "independent_contact_receipts":receipts.len(),"duplicate_receipts":repeated.len(),
        "duplicate_marker_did_not_replay":no_replay,"core_unchanged":sim.state_hash()==hash,
        "coverage":"real Core EnemyAttack/result + original attack marker identifiers injected into shared cue binding + Kira offline PCM; live M2 crossings/bone points are separate native runtime coverage",
        "human_listening_verified":false});
    std::fs::write(
        output.join("combat-audio.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    anyhow::ensure!(
        report["passed"] == true,
        "source combat audio observer failed: {report}"
    );
    Ok(report)
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn peak(frames: &[[f32; 2]]) -> f32 {
    frames.iter().flatten().map(|v| v.abs()).fold(0., f32::max)
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn write_wav(path: &Path, frames: &[[f32; 2]]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    let length = (frames.len() * 4) as u32;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + length).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&48_000u32.to_le_bytes())?;
    file.write_all(&192_000u32.to_le_bytes())?;
    file.write_all(&4u16.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&length.to_le_bytes())?;
    for sample in frames.iter().flatten() {
        file.write_all(&((sample.clamp(-1., 1.) * 32767.) as i16).to_le_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_surface_ground(
        source: &WowSource,
        manifest: &Value,
    ) -> Arc<menilla_world::sound::footsteps::FootstepData> {
        let adts = manifest["region"]["adts"]
            .as_array()
            .expect("fixture region ADTs")
            .iter()
            .map(|path| path.as_str().expect("fixture ADT path").to_owned())
            .collect::<Vec<_>>();
        Arc::new(
            source
                .with_chain(|chain| {
                    menilla_world::sound::footsteps::FootstepData::read(chain, &adts)
                })
                .unwrap(),
        )
    }

    #[test]
    fn audio_verification_uses_explicit_selected_region_rules() {
        use survivors_core::{ClassId, Config, RegionId, Simulation, FIXED_DT};
        for region in RegionId::ALL {
            let manifest = json!({"region":{"region_id":region.key()}});
            let selected = verification_region(&manifest).unwrap();
            assert_eq!(selected, region);
            let mut sim = Simulation::with_config(42, Config::for_content(ClassId::Mage, selected));
            sim.command(Command::Start).unwrap();
            sim.command(Command::Move(Vec2::new(1., 0.))).unwrap();
            sim.step(FIXED_DT);
            let snapshot = sim.snapshot();
            assert_eq!(snapshot.region_id, region);
            assert!(!snapshot.guardians.lairs.is_empty());
            let entries = region.guardian_entries();
            assert!(snapshot
                .guardians
                .lairs
                .iter()
                .all(|lair| entries.contains(&lair.archetype_id)));
        }
        assert!(verification_region(&json!({"region":{"region_id":"unavailable"}})).is_err());
        assert!(verification_region(&json!({"region":{}})).is_err());
    }

    #[test]
    #[ignore = "requires original local MPQs; validates two-map creature/ambience replacement without restarting transport"]
    fn installed_region_switch_replaces_creatures_and_ambience() {
        use crate::assets::content::native_region::{region_source_metadata_for, RegionIdentity};
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"Data"));
        let source = crate::assets::content::WowSource::open(&data).unwrap();
        let mage = source.actor("mage").unwrap();
        let make_manifest = |identity: RegionIdentity, roster: &[(&str, u32, u32, f32)]| {
            let mut models = serde_json::Map::new();
            models.insert("mage".into(), mage.metadata.clone());
            for &(name, id, display, _) in roster {
                models.insert(
                    name.into(),
                    json!({"original_enemy_id":id,"display_id":display}),
                );
            }
            json!({"models":models,"region":region_source_metadata_for(identity,512.).unwrap()})
        };
        let elwynn = make_manifest(
            RegionIdentity::Elwynn,
            &[("enemy_600", 600, 26, 0.9), ("enemy_601", 601, 165, 0.7)],
        );
        let duskwood = make_manifest(
            RegionIdentity::Duskwood,
            &[("enemy_700", 700, 158, 1.0), ("enemy_709", 709, 523, 1.2)],
        );
        let mut menu = elwynn.clone();
        menu["region"]["loaded"] = json!(false);
        let mut audio = WowAudio::new(&data, &menu, false, None).unwrap();
        let engine_before = format!("{:?}", audio.engine.status());
        let music_before = audio.music.evidence();
        let original_ambience = audio.ambience;
        let prepared = WowAudio::prepare_region(
            &source,
            &duskwood,
            Some(fixture_surface_ground(&source, &duskwood)),
        )
        .unwrap();
        assert_eq!(prepared.area_id, 10);
        assert!(!prepared.creatures.is_empty());
        assert!(prepared.creatures.keys().all(|id| (700..712).contains(id)));
        let duskwood_ambience = prepared.ambience;
        assert_ne!(
            original_ambience, duskwood_ambience,
            "actual source area ambience must differ"
        );
        audio.install_region(prepared);
        assert_eq!(audio.area_id, 10);
        assert_eq!(audio.ambience, duskwood_ambience);
        assert!(audio.creatures.keys().all(|id| (700..712).contains(id)));
        assert!(audio.loops.is_empty());
        assert_eq!(audio.music.evidence(), music_before);
        assert_eq!(format!("{:?}", audio.engine.status()), engine_before);
        let duskwood_report = audio.evidence();
        audio.install_region(
            WowAudio::prepare_region(
                &source,
                &elwynn,
                Some(fixture_surface_ground(&source, &elwynn)),
            )
            .unwrap(),
        );
        assert_eq!(audio.area_id, 12);
        assert_eq!(audio.ambience, original_ambience);
        assert!(audio.creatures.keys().all(|id| (600..612).contains(id)));
        assert_eq!(audio.region_installs, 2);
        if let Some(path) = std::env::var_os("MYTH_REGION_EVIDENCE") {
            let path = std::path::PathBuf::from(path);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("audio-regions.json"),serde_json::to_vec_pretty(&json!({"duskwood":duskwood_report,"return_elwynn":audio.evidence(),"qualification":"Silent engine + actual MPQ DBC/clip decoding; no claim a human heard audio"})).unwrap()).unwrap();
        }
    }

    /// A menu package has unloaded ADTs. Preparing/installing its map
    /// must not start gameplay audio, replace the mixer or restart login music.
    #[test]
    #[ignore = "requires original local MPQ assets; set MYTH_WOW_DATA"]
    fn installed_deferred_region_keeps_menu_audio_until_committed_start() {
        use std::time::{Duration, Instant};
        use survivors_core::Simulation;

        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let data = std::path::PathBuf::from(data);
        let source = crate::assets::content::WowSource::open(&data).unwrap();
        let mage = source.actor("mage").unwrap();
        let full = json!({
            "models":{"mage":mage.metadata},
            "region":crate::assets::content::native_region::region_source_metadata(512.).unwrap(),
        });
        let mut menu = full.clone();
        menu["region"]["loaded"] = json!(false);
        let mut audio = WowAudio::new(&data, &menu, false, None).unwrap();
        assert_eq!(audio.footsteps.evidence()["chunks"], 0);
        assert!(audio.footsteps.kit_ids().is_empty());
        let mut simulation = Simulation::new(6027);
        let listener = [0.; 3];
        let orientation = [0., 0., 0., 1.];
        let deadline = Instant::now() + Duration::from_secs(10);
        while audio.music.evidence()["played"]
            .as_object()
            .is_none_or(|p| p.is_empty())
            && Instant::now() < deadline
        {
            audio.sync(
                &simulation.snapshot(),
                &[],
                0.01,
                listener,
                orientation,
                &crate::presentation::wow_audio::ProbeSpace::default(),
                720,
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let music = audio.music.evidence();
        assert!(!music["played"].as_object().unwrap().is_empty());
        let run = audio.run;
        let played = audio.engine.stats().played;
        let hash = simulation.state_hash();
        let worker = std::thread::spawn(move || {
            let ground = fixture_surface_ground(&source, &full);
            WowAudio::prepare_region(&source, &full, Some(ground))
        });
        let prepared = worker.join().unwrap().unwrap();
        audio.install_region(prepared);
        assert!(audio.footsteps.evidence()["chunks"].as_u64().unwrap() > 0);
        assert!(!audio.footsteps.kit_ids().is_empty());
        assert_eq!(audio.region_installs, 1);
        assert_eq!(
            audio.music.evidence(),
            music,
            "map install changed music transport"
        );
        assert_eq!(
            audio.engine.stats().played,
            played,
            "map install emitted a sound"
        );
        assert_eq!(audio.run, run);
        assert_eq!(audio.phase, Phase::Menu);
        assert_eq!(simulation.state_hash(), hash);
        let cue = audio
            .kits
            .interface_sound("gsCharacterSelectionEnterWorld")
            .unwrap()
            .id
            .to_string();
        for _ in 0..3 {
            audio.sync(
                &simulation.snapshot(),
                &[],
                0.,
                listener,
                orientation,
                &crate::presentation::wow_audio::ProbeSpace::default(),
                720,
            );
        }
        assert_eq!(audio.plays.get(&cue), None);
        simulation.command(Command::Start).unwrap();
        audio.accepted_command(&Command::Start);
        audio.sync(
            &simulation.snapshot(),
            &[],
            0.,
            listener,
            orientation,
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        assert_eq!(audio.plays.get(&cue), Some(&1));
        audio.sync(
            &simulation.snapshot(),
            &[],
            0.,
            listener,
            orientation,
            &crate::presentation::wow_audio::ProbeSpace::default(),
            720,
        );
        assert_eq!(audio.plays.get(&cue), Some(&1));
        println!(
            "deferred_audio_install={}",
            json!({
                "region_installs":audio.region_installs,
                "footstep_chunks":audio.footsteps.evidence()["chunks"],
                "menu_state_unchanged":true,
                "login_transport_preserved":true,
                "enter_world_cue_count":audio.plays.get(&cue),
            })
        );
    }

    #[test]
    fn sound_file_identity_folds_case_and_slashes_without_changing_extensions() {
        assert_eq!(
            sound_path_key("Sound/Spells/Arcane.wav"),
            sound_path_key("SOUND\\SPELLS\\ARCANE.WAV")
        );
        assert_ne!(
            sound_path_key("Sound/Spells/Arcane.wav"),
            sound_path_key("Sound/Spells/Arcane.mp3")
        );
    }

    #[test]
    fn independent_weighted_bag_depletes_and_refills_without_early_repeats() {
        let mut rng = 12345;
        let mut pool = vec![];
        for _ in 0..5 {
            let mut counts = [0; 3];
            for _ in 0..6 {
                counts[choose_variation(&mut pool, &[1, 2, 3], &mut rng)] += 1;
            }
            assert_eq!(counts, [1, 2, 3]);
        }
        let mut zero_pool = vec![];
        let selected: HashSet<_> = (0..3)
            .map(|_| choose_variation(&mut zero_pool, &[0, 0, 0], &mut rng))
            .collect();
        assert_eq!(selected, HashSet::from([0]));
    }
}
