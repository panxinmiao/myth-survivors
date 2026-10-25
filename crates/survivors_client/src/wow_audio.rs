//! Read-only WoW audio binding for the project-incubated `myth_audio` runtime.
//! Table interpretation follows pinned benilla 7a403d0506fc4958f9aedb1f358d8032e3720240.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! The simulation owns every event. Audio has an independent variation RNG and
//! never submits commands or modifies snapshots. Long music streaming, footsteps
//! and the full legacy sound-bus/EAX model are intentionally outside this slice.

use anyhow::{Context, Result};
use benilla_formats::{self as bf, sound_kit_flags, Chain, SoundKitCatalog};
use benilla_ui::script::{MusicRequest, SoundRequest};
use myth_audio::{AudioConfig, AudioEngine, Bus, ClipId, Playback, VoiceId};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use survivors_core::{Command, Event, Phase, SkillId, Snapshot, Vec2};

const HERO_OWNER: u64 = u64::MAX;
const AMBIENCE_OWNER: u64 = u64::MAX - 1;
const MAX_ENCODED_BYTES: usize = 16 * 1024 * 1024;
const SAME_KIT_VOICES: usize = 4;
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
];

#[derive(Clone, Copy, Default)]
struct SpellSounds {
    precast: Option<u32>,
    cast: Option<u32>,
    impact: Option<u32>,
    state: Option<u32>,
    channel: Option<u32>,
    missile: Option<u32>,
    area: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct CreatureSounds {
    aggro: u32,
    death: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoopKey {
    Missile(u64),
    Area(u64),
    Barrier,
    Cast(u64, u32),
    Ambience,
}

struct LoopVoice {
    voice: VoiceId,
    until: f32,
    follow: Option<u64>,
}
struct ShotVoice {
    kit: u32,
    path: String,
    voice: VoiceId,
}

/// Host-side adapter. Construct once after asset loading; call sync exactly once
/// with the drained event batch, and UI methods only after accepted interaction.
pub(crate) struct WowAudio {
    engine: AudioEngine,
    chain: Chain,
    kits: SoundKitCatalog,
    spells: HashMap<u32, SpellSounds>,
    creatures: HashMap<u32, CreatureSounds>,
    clips: HashMap<String, ClipId>,
    failures: BTreeMap<String, String>,
    pools: HashMap<u32, Vec<u32>>,
    rng: u64,
    run: Option<u64>,
    phase: Phase,
    now: f32,
    listener: [f32; 3],
    loops: HashMap<LoopKey, LoopVoice>,
    shots: Vec<ShotVoice>,
    seen_missiles: HashMap<u64, f32>,
    ambience: u32,
    plays: BTreeMap<String, u64>,
    rejected: u64,
    stopped_on_reset: u64,
}

impl WowAudio {
    pub(crate) fn new(data: &Path, manifest: &Value, audible: bool) -> Result<Self> {
        let mut chain = bf::open_chain(data)?;
        let kits = bf::load_sound_kit_catalog(&mut chain)?;
        let spell_table = bf::load_spell_catalog(&mut chain)?;
        let visuals = bf::load_spell_visual_catalog(&mut chain)?;
        let voice_table = bf::load_creature_voice_catalog(&mut chain)?;
        let zones = bf::load_area_sound_catalog(&mut chain)?;
        let mut spells = HashMap::new();
        for id in SkillId::ALL
            .into_iter()
            .map(|s| s.definition().spell_id)
            .chain(survivors_core::BOSS_VISUAL_SPELLS.iter().copied())
            .chain([6524, 15284, 20549, 20600, 15237, 12654])
        {
            if let Some(stages) = spell_table.get(id).and_then(|s| visuals.stages(s.visual)) {
                let sound = |kit| visuals.kit(kit).and_then(|k| k.sound);
                spells.insert(
                    id,
                    SpellSounds {
                        precast: sound(stages.precast),
                        cast: sound(stages.cast),
                        impact: sound(stages.impact),
                        state: sound(stages.state),
                        channel: sound(stages.channel),
                        missile: stages.missile_sound,
                        area: sound(stages.area_kit),
                    },
                );
            }
        }
        let mut creatures = HashMap::new();
        if let Some(models) = manifest["models"].as_object() {
            for entry in models.values() {
                let id = entry["original_enemy_id"]
                    .as_u64()
                    .or_else(|| entry["original_boss_id"].as_u64());
                if let Some((id, voice)) = id.zip(
                    entry["display_id"]
                        .as_u64()
                        .and_then(|display| voice_table.for_display(display as u32)),
                ) {
                    creatures.insert(
                        id as u32,
                        CreatureSounds {
                            aggro: voice.aggro,
                            death: voice.death,
                        },
                    );
                }
            }
        }
        // Current sole playable region is Elwynn Forest, AreaTable row 12.
        // This uses the shipped day ambience row; dynamic subzone/day-night
        // selection is explicitly deferred until the host exposes those inputs.
        let ambience = zones
            .resolve(12)
            .and_then(|z| z.ambience)
            .map_or(0, |a| a.kits[0]);
        let engine = if audible {
            AudioEngine::default_or_silent(AudioConfig::default())
        } else {
            AudioEngine::silent(AudioConfig::default())
        };
        let mut out = Self {
            engine,
            chain,
            kits,
            spells,
            creatures,
            clips: HashMap::new(),
            failures: BTreeMap::new(),
            pools: HashMap::new(),
            rng: 0x4d59_5448_4155_4449,
            run: None,
            phase: Phase::Menu,
            now: 0.,
            listener: [0.; 3],
            loops: HashMap::new(),
            shots: Vec::new(),
            seen_missiles: HashMap::new(),
            ambience,
            plays: BTreeMap::new(),
            rejected: 0,
            stopped_on_reset: 0,
        };
        // Decode the finite gameplay vocabulary at startup, never on a spell hit.
        let mut ids = HashSet::new();
        for s in out.spells.values() {
            ids.extend(
                [
                    s.precast, s.cast, s.impact, s.state, s.channel, s.missile, s.area,
                ]
                .into_iter()
                .flatten(),
            );
        }
        for s in out.creatures.values() {
            ids.extend([s.aggro, s.death]);
        }
        ids.insert(ambience);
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
        if let Some(&clip) = self.clips.get(path) {
            return Some(clip);
        }
        if self.failures.contains_key(path) {
            return None;
        }
        let result = (|| -> Result<ClipId> {
            let bytes = self
                .chain
                .read_file(path)
                .with_context(|| format!("reading {path}"))?;
            anyhow::ensure!(
                bytes.len() <= MAX_ENCODED_BYTES,
                "sound exceeds 16 MiB encoded budget"
            );
            self.engine.load_clip(&bytes).map_err(anyhow::Error::from)
        })();
        match result {
            Ok(clip) => {
                self.clips.insert(path.to_owned(), clip);
                Some(clip)
            }
            Err(error) => {
                self.failures.insert(path.to_owned(), format!("{error:#}"));
                None
            }
        }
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
        if id == 0 {
            return None;
        }
        self.shots.retain(|s| self.engine.is_playing(s.voice));
        let kit = self.kits.get(id)?;
        if kit.files.is_empty() {
            return None;
        }
        if let Some(p) = position {
            let distance_squared: f32 = p
                .iter()
                .zip(self.listener)
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            if kit.distance_cutoff > 0. && distance_squared >= kit.distance_cutoff.powi(2) {
                return None;
            }
        }
        let remaining = self.pools.entry(id).or_default();
        let weights: Vec<_> = kit.files.iter().map(|(_, w)| *w).collect();
        let index = choose_variation(remaining, &weights, &mut self.rng);
        let (path, _) = &kit.files[index];
        if (kit.flags & sound_kit_flags::NO_DUPLICATES != 0
            && self.shots.iter().any(|s| s.path == *path))
            || (!looped && self.shots.iter().filter(|s| s.kit == id).count() >= SAME_KIT_VOICES)
        {
            self.rejected += 1;
            return None;
        }
        let (path, mut volume, flags, min_distance, max_distance) = (
            path.clone(),
            kit.volume,
            kit.flags,
            kit.min_distance,
            kit.distance_cutoff,
        );
        let clip = self.clip(&path)?;
        if flags & sound_kit_flags::VARY_VOLUME != 0 {
            volume = (volume + (draw31(&mut self.rng) as f32 - 15.) * 0.01).clamp(0., 1.);
        }
        let playback_rate = if flags & sound_kit_flags::VARY_PITCH != 0 {
            let frequency = 22050 * (85 + draw31(&mut self.rng)) / 100;
            let rate = self.engine.clip_info(clip).map_or(22050, |c| c.sample_rate);
            (frequency as f32 / rate.max(1) as f32).clamp(0.25, 4.)
        } else {
            1.
        };
        let playback = Playback {
            bus,
            owner,
            volume,
            looped,
            position,
            min_distance: min_distance.max(1.),
            max_distance: max_distance.max(min_distance + 1.),
            playback_rate,
        };
        match self.engine.play(clip, playback) {
            Ok(voice) => {
                *self.plays.entry(id.to_string()).or_default() += 1;
                if !looped {
                    self.shots.push(ShotVoice {
                        kit: id,
                        path,
                        voice,
                    });
                }
                Some(voice)
            }
            Err(_) => {
                self.rejected += 1;
                None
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

    fn once(&mut self, kit: Option<u32>, position: [f32; 3], owner: Option<u64>) {
        if let Some(kit) = kit {
            self.play_kit(kit, Some(position), Bus::Sfx, owner, false);
        }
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
            if let Some(voice) = self.play_kit(id, position, bus, owner, looped) {
                self.loops.insert(
                    key,
                    LoopVoice {
                        voice,
                        until,
                        follow,
                    },
                );
            }
        }
    }

    fn stop_loop(&mut self, key: LoopKey) {
        if let Some(voice) = self.loops.remove(&key) {
            self.engine.stop_voice(voice.voice);
        }
    }

    pub(crate) fn accepted_command(&mut self, command: &Command) {
        match command {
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

    pub(crate) fn ui_requests(&mut self, requests: Vec<SoundRequest>) {
        for request in requests {
            match request {
                SoundRequest::KitName(name) => self.ui(&name),
                SoundRequest::File(path) => {
                    if let Some(clip) = self.clip(&path) {
                        let _ = self.engine.play(
                            clip,
                            Playback {
                                bus: Bus::Ui,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
        }
    }

    pub(crate) fn music_requests(&mut self, requests: Vec<MusicRequest>) {
        for request in requests {
            self.engine.stop_bus(Bus::Music);
            if let MusicRequest::Play(path) = request {
                if let Some(clip) = self.clip(&path) {
                    let _ = self.engine.play(
                        clip,
                        Playback {
                            bus: Bus::Music,
                            looped: true,
                            ..Default::default()
                        },
                    );
                }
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
    ) {
        if self.run != Some(snapshot.run_id) {
            self.stopped_on_reset += self.loops.len() as u64;
            self.engine.stop_all();
            self.loops.clear();
            self.shots.clear();
            self.seen_missiles.clear();
            self.run = Some(snapshot.run_id);
        }
        self.now = snapshot.elapsed;
        self.listener = listener;
        self.engine.set_listener(listener, orientation);
        let ended = matches!(snapshot.phase, Phase::Menu | Phase::Won | Phase::Lost);
        if ended && !matches!(self.phase, Phase::Menu | Phase::Won | Phase::Lost) {
            self.engine.stop_bus(Bus::Sfx);
            self.engine.stop_bus(Bus::Ambience);
            self.loops.clear();
            self.seen_missiles.clear();
        }
        self.phase = snapshot.phase;
        // A terminal batch can still contain the killing impact and a death
        // voice. Stop old held sources above, but let these final one-shots
        // finish rather than creating permanently paused voices on Won/Lost.
        self.engine.pause_world(
            !ended && (snapshot.phase != Phase::Playing || snapshot.waiting_for_movement),
        );
        self.engine.update(dt.max(0.));
        self.shots.retain(|s| self.engine.is_playing(s.voice));
        self.seen_missiles.retain(|_, until| *until > self.now);
        let y = snapshot.hero.ground_y + 1.;
        let point = |p: Vec2| [p.x, y, p.z];
        let hero = point(snapshot.hero.position);
        let mut desired = HashSet::new();
        if !ended && !snapshot.waiting_for_movement {
            desired.insert(LoopKey::Ambience);
            self.start_loop(
                LoopKey::Ambience,
                Some(self.ambience),
                None,
                f32::INFINITY,
                None,
            );
            if snapshot.hero.shield > 0. {
                desired.insert(LoopKey::Barrier);
                self.start_loop(
                    LoopKey::Barrier,
                    self.spell(SkillId::IceBarrier.definition().spell_id).state,
                    Some(hero),
                    f32::INFINITY,
                    Some(HERO_OWNER),
                );
            }
            for area in &snapshot.areas {
                let key = LoopKey::Area(area.id);
                desired.insert(key);
                self.start_loop(
                    key,
                    self.spell(area.skill.definition().spell_id).area,
                    Some(point(area.position)),
                    f32::INFINITY,
                    None,
                );
            }
            for projectile in &snapshot.projectiles {
                if !self.seen_missiles.contains_key(&projectile.id) {
                    self.seen_missiles
                        .insert(projectile.id, self.now + projectile.remaining + 3.);
                    self.start_loop(
                        LoopKey::Missile(projectile.id),
                        self.spell(projectile.skill.definition().spell_id).missile,
                        Some(point(projectile.position)),
                        self.now + projectile.remaining,
                        None,
                    );
                }
                if let Some(voice) = self.loops.get(&LoopKey::Missile(projectile.id)) {
                    self.engine
                        .set_position(voice.voice, point(projectile.position));
                }
            }
        }
        let stop: Vec<_> = self
            .loops
            .iter()
            .filter_map(|(key, voice)| {
                let stale = match key {
                    LoopKey::Area(_) | LoopKey::Barrier | LoopKey::Ambience => {
                        !desired.contains(key)
                    }
                    LoopKey::Missile(_) => voice.until <= self.now,
                    LoopKey::Cast(owner, spell) => {
                        voice.until <= self.now || !cast_active(snapshot, *owner, *spell)
                    }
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
                    self.engine.set_position(voice.voice, point(enemy.position));
                }
            }
        }
        for event in events {
            match *event {
                Event::Cast { skill, origin, .. } if !ended => {
                    let sounds = self.spell(skill.definition().spell_id);
                    // Auto-spells have already been released; don't invent a
                    // pre-cast charging loop that extends their rule timing.
                    self.once(sounds.cast, point(origin), Some(HERO_OWNER));
                }
                Event::MissileVisual {
                    id,
                    skill,
                    origin,
                    duration,
                    ..
                } if !ended => {
                    if self
                        .seen_missiles
                        .insert(id, self.now + duration + 3.)
                        .is_none()
                    {
                        self.start_loop(
                            LoopKey::Missile(id),
                            self.spell(skill.definition().spell_id).missile,
                            Some(point(origin)),
                            self.now + duration,
                            None,
                        );
                    }
                }
                Event::Hit {
                    skill, position, ..
                } if snapshot.phase != Phase::Menu => self.once(
                    self.spell(skill.definition().spell_id).impact,
                    point(position),
                    // A killing hit emits EnemyDied in the same batch. Only
                    // held sources belong to that actor; its impact one-shot
                    // must survive the actor cleanup to remain audible.
                    None,
                ),
                Event::SpellBurst {
                    skill, position, ..
                } if !ended => self.once(
                    self.spell(skill.definition().spell_id).impact,
                    point(position),
                    None,
                ),
                Event::RacialActivated {
                    spell_id, position, ..
                } if !ended => {
                    self.once(self.spell(spell_id).cast, point(position), Some(HERO_OWNER))
                }
                Event::AmuletHit {
                    spell_id, position, ..
                } if !ended => self.once(self.spell(spell_id).impact, point(position), None),
                Event::AmuletBurst {
                    spell_id, position, ..
                } if !ended => self.once(self.spell(spell_id).cast, point(position), None),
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
                    let key = LoopKey::Cast(id, spell_id);
                    self.stop_loop(key);
                    if cast_time > 0. {
                        if let Some(kit) = sounds.precast {
                            if self
                                .kits
                                .get(kit)
                                .is_some_and(|k| k.flags & sound_kit_flags::LOOPING != 0)
                            {
                                self.start_loop(
                                    key,
                                    Some(kit),
                                    Some(point(position)),
                                    self.now + cast_time,
                                    Some(id),
                                );
                            } else {
                                self.once(Some(kit), point(position), Some(id));
                            }
                        }
                    } else {
                        self.once(sounds.cast, point(position), Some(id));
                    }
                }
                Event::EnemyHazardTriggered {
                    owner,
                    spell_id,
                    position,
                    ..
                } if !ended => {
                    self.stop_loop(LoopKey::Cast(owner, spell_id));
                    self.once(
                        self.spell(spell_id).impact.or(self.spell(spell_id).cast),
                        point(position),
                        Some(owner),
                    );
                }
                Event::GuardianAwakened {
                    id, archetype_id, ..
                } if !ended => {
                    let sound = self.creatures.get(&archetype_id).map_or(0, |c| c.aggro);
                    let position = snapshot
                        .enemies
                        .iter()
                        .find(|e| e.id == id)
                        .map_or(hero, |e| point(e.position));
                    self.play_kit(sound, Some(position), Bus::Sfx, Some(id), false);
                }
                Event::BossSpawned { id, boss_id } if !ended => {
                    let sound = self
                        .creatures
                        .get(&boss_id.original_id())
                        .map_or(0, |c| c.aggro);
                    let position = snapshot
                        .enemies
                        .iter()
                        .find(|e| e.id == id)
                        .map_or(hero, |e| point(e.position));
                    self.play_kit(sound, Some(position), Bus::Sfx, Some(id), false);
                }
                Event::EnemyDied {
                    id,
                    archetype_id,
                    position,
                    ..
                } if snapshot.phase != Phase::Menu => {
                    self.engine.stop_owner(id);
                    let sound = self.creatures.get(&archetype_id).map_or(0, |c| c.death);
                    // Death's one-shot outlives the now-despawned actor.
                    self.play_kit(sound, Some(point(position)), Bus::Sfx, None, false);
                }
                Event::LevelUp { .. } => self.ui("LevelUp"),
                Event::UpgradeChosen { .. } | Event::EquipmentEquipped { .. } => {
                    self.ui("igMainMenuOptionCheckBoxOn")
                }
                Event::CacheOpened { .. } => self.ui("LOOTWINDOWCOINSOUND"),
                Event::EquipmentOffered { .. } => self.ui("igSpellBookOpen"),
                Event::RunEnded { won: true } => self.ui("QUESTCOMPLETED"),
                _ => {}
            }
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
            "loaded_clips":self.clips.len(),"failed_files":self.failures,"active_loops":self.loops.len(),
            "spell_stage_kits":bindings,"decoded_resources":clips,"ambience_kit":self.ambience,
            "queued_by_kit":self.plays,"rejected_by_adapter":self.rejected,"stopped_loops_on_reset":self.stopped_on_reset,
            "source":"SoundEntries + Spell.dbc/SpellVisualKit + CreatureSoundData + AreaTable(12 day)",
            "scope":"static decoded SFX and ambience; no automatic zone music, footsteps, EAX or full legacy bus model"})
    }
}

fn random_word(state: &mut u64) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 16) as u32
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
fn draw31(state: &mut u64) -> u32 {
    ((u64::from(random_word(state)) * 31) >> 32) as u32
}

/// Pinned reference uses a depleting weighted bag; this presentation RNG is
/// deliberately unrelated to survivors_core's random stream.
fn choose_variation(pool: &mut Vec<u32>, weights: &[u32], rng: &mut u64) -> usize {
    if pool.len() != weights.len() || pool.iter().all(|w| *w == 0) {
        *pool = weights.to_vec();
        if pool.iter().all(|w| *w == 0) {
            pool.fill(1);
        }
    }
    let total: u64 = pool.iter().map(|w| u64::from(*w)).sum();
    let mut selected = (u64::from(random_word(rng)) * total) >> 32;
    for (i, weight) in pool.iter_mut().enumerate() {
        if selected < u64::from(*weight) {
            *weight -= 1;
            return i;
        }
        selected -= u64::from(*weight);
    }
    0
}

/// A bounded real-resource probe, explicitly separate from native user input.
/// Always render offline PCM first. Device output, when requested, is reported
/// as a device exercise rather than proof that a human heard it.
pub(crate) fn verify(data: &Path, manifest: &Value, output: &Path, audible: bool) -> Result<()> {
    std::fs::create_dir_all(output)?;
    let mut audio = WowAudio::new(data, manifest, false)?;
    let mut sim = survivors_core::Simulation::new(42);
    let initial = sim.snapshot();
    audio.sync(&initial, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    audio.ui("igMainMenuOptionCheckBoxOn");
    let ui_pcm = audio.engine.render_offline_frames(48_000)?;
    let ui_peak = peak(&ui_pcm);
    write_wav(&output.join("ui-click.wav"), &ui_pcm)?;
    sim.command(Command::Start)?;
    sim.command(Command::Move(Vec2::new(1., 0.)))?;
    sim.step(survivors_core::FIXED_DT);
    let snapshot = sim.snapshot();
    let immutable = snapshot.clone();
    let ambience = audio.ambience;
    // Isolate every route: a background bed must not make a missing spell pass.
    audio.ambience = 0;
    let mut sfx_pcm = Vec::new();
    let mut routes = Vec::new();
    let mut spell_passed = true;
    for skill in [
        SkillId::Fireball,
        SkillId::Frostbolt,
        SkillId::ArcaneMissiles,
        SkillId::FrostNova,
        SkillId::Blizzard,
    ] {
        audio.engine.stop_all();
        audio.loops.clear();
        audio.shots.clear();
        audio.engine.render_offline_frames(2400)?;
        let mut fixture = snapshot.clone();
        fixture.projectiles.clear();
        fixture.areas.clear();
        fixture.hero.shield = 0.;
        if skill == SkillId::Blizzard {
            fixture.areas.push(survivors_core::AreaSnapshot {
                id: 99001,
                skill,
                position: Vec2::new(0., -3.),
                radius: 4.,
                remaining: 4.,
                duration: 4.,
            });
        }
        let events = [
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
        audio.sync(&fixture, &events, 0., [0.; 3], [0., 0., 0., 1.]);
        let pcm = audio.engine.render_offline_frames(48_000)?;
        let sounds = audio.spell(skill.definition().spell_id);
        let expected = sounds.cast.is_some()
            || sounds.impact.is_some()
            || (skill == SkillId::Blizzard && sounds.area.is_some());
        spell_passed &= !expected || peak(&pcm) > 0.0001;
        routes.push(
            json!({"spell":skill.definition().key,"source_has_sound":expected,"peak":peak(&pcm),
            "cast_kit":sounds.cast,"impact_kit":sounds.impact,"area_kit":sounds.area}),
        );
        sfx_pcm.extend(pcm);
    }
    write_wav(&output.join("mage-spells.wav"), &sfx_pcm)?;
    anyhow::ensure!(snapshot == immutable, "audio changed the supplied snapshot");
    audio.engine.stop_all();
    audio.loops.clear();
    audio.shots.clear();
    audio.engine.render_offline_frames(2400)?;
    let guardian = [609, 610, 611]
        .into_iter()
        .find(|id| audio.creatures.get(id).is_some_and(|v| v.aggro != 0));
    let guardian_aggro_kit = guardian
        .and_then(|id| audio.creatures.get(&id))
        .map(|v| v.aggro);
    let guardian_aggro_available = guardian_aggro_kit
        .and_then(|id| audio.kits.get(id))
        .is_some_and(|kit| kit.files.iter().any(|(path, _)| audio.chain.contains(path)));
    if let Some(archetype_id) = guardian {
        audio.sync(
            &snapshot,
            &[Event::GuardianAwakened {
                id: 99999,
                lair: 0,
                archetype_id,
            }],
            0.,
            [0.; 3],
            [0., 0., 0., 1.],
        );
    }
    let guardian_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("guardian-aggro.wav"), &guardian_pcm)?;
    let guardian_aggro_status = if !guardian_aggro_available {
        "unavailable_in_original_archives"
    } else if peak(&guardian_pcm) > 0.0001 {
        "pcm_verified"
    } else {
        "failed"
    };
    // A source-file absence is a restoration gap, not an excuse to substitute
    // another creature's bark. It remains explicit and outside supported PCM.
    let guardian_route_valid = guardian.is_some()
        && if guardian_aggro_available {
            peak(&guardian_pcm) > 0.0001
        } else {
            peak(&guardian_pcm) == 0.
        };

    audio.engine.stop_all();
    audio.loops.clear();
    audio.shots.clear();
    audio.engine.render_offline_frames(2400)?;
    audio.ambience = ambience;
    audio.sync(&snapshot, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    let ambience_pcm = audio.engine.render_offline_frames(48_000)?;
    write_wav(&output.join("elwynn-day.wav"), &ambience_pcm)?;
    let before_repeat = audio.engine.stats().played;
    audio.sync(&snapshot, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    let repeated_snapshot_did_not_replay = before_repeat == audio.engine.stats().played;
    let mut paused = snapshot.clone();
    paused.phase = Phase::Paused;
    audio.sync(&paused, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    audio.engine.render_offline_frames(2400)?;
    let paused_peak = peak(&audio.engine.render_offline_frames(4800)?);
    audio.ui("igMainMenuOptionCheckBoxOn");
    let paused_ui_peak = peak(&audio.engine.render_offline_frames(48_000)?);
    audio.engine.stop_bus(Bus::Ui);
    audio.engine.render_offline_frames(2400)?;
    audio.sync(&snapshot, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    let resume_peak = peak(&audio.engine.render_offline_frames(48_000)?);
    let mut restarted = snapshot.clone();
    restarted.run_id = snapshot.run_id.wrapping_add(1);
    restarted.waiting_for_movement = true;
    audio.sync(&restarted, &[], 0., [0.; 3], [0., 0., 0., 1.]);
    audio.engine.render_offline_frames(2400)?;
    let tail = audio.engine.render_offline_frames(4800)?;
    let tail_peak = peak(&tail);
    let restart_cleared = audio.loops.is_empty() && audio.engine.stats().active_voices == 0;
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
    audio.sync(&snapshot, &killing_hit, 0., [0.; 3], [0., 0., 0., 1.]);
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
        archetype_id: guardian.unwrap_or(0),
    }];
    audio.sync(&terminal, &terminal_death, 0., [0.; 3], [0., 0., 0., 1.]);
    // Discard any previous impact's 15 ms stop fade before measuring death.
    audio.engine.render_offline_frames(2400)?;
    let terminal_pcm = audio.engine.render_offline_frames(48_000 * 20)?;
    let terminal_death_peak = peak(&terminal_pcm);
    let terminal_finished = audio.engine.stats().active_voices == 0;
    write_wav(
        &output.join("terminal-death.wav"),
        &terminal_pcm[..48_000 * 4],
    )?;
    audio.ambience = ambience;
    let mut device = Value::Null;
    let mut device_passed = !audible;
    if audible {
        let mut live = WowAudio::new(data, manifest, true)?;
        live.sync(&initial, &[], 0., [0.; 3], [0., 0., 0., 1.]);
        let events = [Event::Cast {
            skill: SkillId::Fireball,
            origin: Vec2::ZERO,
            target: Vec2::new(0., -3.),
            radius: 0.,
            duration: 0.,
        }];
        live.sync(&snapshot, &events, 0.01, [0.; 3], [0., 0., 0., 1.]);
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
        .filter(|path| !audio.chain.contains(path))
        .count();
    let read_or_decode_failures = audio.failures.len() - missing_source_files;
    let full_source_coverage = audio.failures.is_empty() && guardian_aggro_available;
    let supported_routes_passed = ui_peak > 0.0001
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
        "full_source_coverage":full_source_coverage,"missing_source_files":missing_source_files,
        "read_or_decode_failures":read_or_decode_failures,
        "coverage":"read-only MPQ decode + Kira offline PCM; optional bounded device exercise",
        "ui_peak":ui_peak,"spell_routes":routes,"sfx_peak":peak(&sfx_pcm),"stopped_tail_peak":tail_peak,
        "guardian_archetype":guardian,"guardian_peak":peak(&guardian_pcm),"ambience_peak":peak(&ambience_pcm),
        "guardian_aggro_kit":guardian_aggro_kit,"guardian_aggro_status":guardian_aggro_status,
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

fn peak(frames: &[[f32; 2]]) -> f32 {
    frames.iter().flatten().map(|v| v.abs()).fold(0., f32::max)
}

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
        assert_eq!(selected.len(), 3);
    }
}
