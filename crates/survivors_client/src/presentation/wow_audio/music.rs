//! Area music transport adapted from pinned benilla sound/zone.rs.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Tables and scheduling are source mechanisms. Bounded background archive I/O,
//! neutral Myth voices, and the host's explicit daytime/area inputs are adapters.
use anyhow::Result;
use benilla_formats::{self as bf, AreaSoundCatalog, Chain, SoundKitCatalog, ZoneMusicEntry};
use benilla_ui::script::MusicRequest;
use myth_audio::{AudioEngine, Bus, Playback, PreparedStream, VoiceId};
use serde_json::{json, Value};
#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    time::Duration,
};

const MUSIC_FADE: Duration = Duration::from_secs(4);
const WORLD_FADE: Duration = Duration::from_millis(250);
const MAX_ENCODED: usize = 16 * 1024 * 1024;
// GlueParent.lua / AccountLogin.lua / CharacterSelect.lua in the original MPQs.
const GLUE_THEME: &str = r"Sound\Music\GlueScreenMusic\wow_main_theme.mp3";
// Pinned benilla sound/glue.rs: the theme uses MusicVolume * 0.8 and the world
// load-drained transition fades it over 3 seconds. Myth's first world snapshot
// is the equivalent handoff: its current scene has already finished loading.
const GLUE_VOLUME: f32 = 0.8;
const GLUE_FADE: Duration = Duration::from_secs(3);

fn phase(minute: u16) -> usize {
    usize::from(!(330..1260).contains(&(minute % 1440)))
}

// Original reseeded SRandom multiply-high draw, not a new random interval.
fn music_delay_ms(lo: u32, hi: u32) -> u32 {
    if hi <= lo {
        hi
    } else {
        lo + ((u64::from(hi - lo) * 0x16be_8aa9) >> 32) as u32
    }
}

#[derive(Default)]
struct Schedule {
    row: u32,
    next_at: Option<f64>,
}
impl Schedule {
    fn enter(&mut self, row: u32, now: f64) -> bool {
        if row == self.row {
            return false;
        }
        self.row = row;
        self.next_at = (row != 0).then_some(now);
        true
    }
    fn natural_end(&mut self, row: Option<&ZoneMusicEntry>, phase: usize, now: f64) {
        self.next_at = if self.row == 0 {
            None
        } else {
            Some(
                now + row.map_or(6.0, |r| {
                    f64::from(music_delay_ms(r.silence_min[phase], r.silence_max[phase])) / 1000.0
                }),
            )
        };
    }
    fn lua_verb(&mut self, now: f64) {
        self.next_at = Some(now + 6.0);
    }
    fn due(&self, now: f64, slot_busy: bool) -> bool {
        !slot_busy && self.next_at.is_some_and(|t| now >= t)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Zone,
    Lua,
    Glue,
}
struct Opening {
    serial: u64,
    slot: Slot,
    path: String,
    volume: f32,
    kit: u32,
    intro: Option<u32>,
}
struct OpenRequest {
    serial: u64,
    path: String,
}
struct OpenResult {
    serial: u64,
    stream: std::result::Result<PreparedStream, String>,
}

/// One worker with one queued request/result. An invalidated request may finish,
/// but never lands in a new area/run or starts a stale Lua song.
struct OpenWorker {
    send: SyncSender<OpenRequest>,
    receive: Receiver<OpenResult>,
    #[cfg(target_arch = "wasm32")]
    browser: BrowserOpenWorker,
}

#[cfg(target_arch = "wasm32")]
struct BrowserOpenWorker {
    chain: Arc<Chain>,
    requests: Rc<RefCell<Receiver<OpenRequest>>>,
    results: SyncSender<OpenResult>,
    busy: Rc<Cell<bool>>,
}

#[cfg(not(target_arch = "wasm32"))]
fn prepare_stream(
    chain: &Chain,
    supplemental: &crate::assets::content::SupplementalSource,
    request: OpenRequest,
) -> OpenResult {
    let stream = supplemental
        .read(chain, &request.path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            if bytes.len() > MAX_ENCODED {
                return Err("encoded music exceeds 16 MiB adapter budget".into());
            }
            PreparedStream::from_bytes(Arc::from(bytes)).map_err(|e| e.to_string())
        });
    OpenResult {
        serial: request.serial,
        stream,
    }
}
impl OpenWorker {
    fn new(
        chain: Arc<Chain>,
        supplemental: crate::assets::content::SupplementalSource,
    ) -> Result<Self> {
        #[cfg(target_arch = "wasm32")]
        let _ = supplemental;
        let (send, requests) = mpsc::sync_channel::<OpenRequest>(1);
        let (results, receive) = mpsc::sync_channel(1);
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("myth-music-open".into())
            .spawn(move || {
                while let Ok(request) = requests.recv() {
                    if results
                        .send(prepare_stream(&chain, &supplemental, request))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            receive,
            #[cfg(target_arch = "wasm32")]
            browser: BrowserOpenWorker {
                chain,
                requests: Rc::new(RefCell::new(requests)),
                results,
                busy: Rc::new(Cell::new(false)),
            },
        })
    }

    fn try_send(&mut self, request: OpenRequest) -> Result<(), ()> {
        self.send.try_send(request).map_err(|_| ())?;
        #[cfg(target_arch = "wasm32")]
        self.dispatch_browser()?;
        Ok(())
    }

    fn try_recv(&mut self) -> Result<OpenResult, mpsc::TryRecvError> {
        let result = self.receive.try_recv();
        #[cfg(target_arch = "wasm32")]
        if result.is_ok() {
            // Keep busy through result consumption, so the bounded response
            // channel can never block the browser's single main thread.
            self.browser.busy.set(false);
            let _ = self.dispatch_browser();
        }
        result
    }

    #[cfg(target_arch = "wasm32")]
    fn dispatch_browser(&mut self) -> Result<(), ()> {
        if self.browser.busy.replace(true) {
            return Ok(());
        }
        let request = match self.browser.requests.borrow().try_recv() {
            Ok(request) => request,
            Err(_) => {
                self.browser.busy.set(false);
                return Ok(());
            }
        };
        let url = self.browser.chain.url_for_name(&request.path);
        let results = self.browser.results.clone();
        let busy = self.browser.busy.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let stream = match url {
                Some(url) => fetch_browser_audio(&url, MAX_ENCODED)
                    .await
                    .and_then(|bytes| {
                        PreparedStream::from_bytes(Arc::from(bytes)).map_err(|e| e.to_string())
                    }),
                None => Err(format!(
                    "music is not in the independent asset index: {}",
                    request.path
                )),
            };
            // Serial validation in land() still rejects stale area/run/Lua results.
            if results
                .try_send(OpenResult {
                    serial: request.serial,
                    stream,
                })
                .is_err()
            {
                busy.set(false);
            }
        });
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) async fn fetch_browser_audio(
    url: &str,
    max_bytes: usize,
) -> std::result::Result<Vec<u8>, String> {
    use wasm_bindgen::{JsCast, JsValue};
    let window = web_sys::window().ok_or("browser audio needs Window")?;
    let fetch = js_sys::Reflect::get(&window, &JsValue::from_str("__myth_audio_fetch"))
        .map_err(|e| format!("audio fetch bridge: {e:?}"))?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "audio fetch bridge is unavailable")?;
    let request = fetch
        .call2(
            &JsValue::NULL,
            &JsValue::from_str(url),
            &JsValue::from_f64(max_bytes as f64),
        )
        .map_err(|e| format!("audio fetch: {e:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| "audio fetch did not return a Promise")?;
    let result = wasm_bindgen_futures::JsFuture::from(request)
        .await
        .map_err(|e| format!("audio fetch: {e:?}"))?;
    let bytes = result
        .dyn_into::<js_sys::Uint8Array>()
        .map_err(|_| "audio response is not binary")?;
    if bytes.length() as usize > max_bytes {
        return Err("audio response exceeds encoded budget".into());
    }
    Ok(bytes.to_vec())
}

pub(super) struct MusicController {
    areas: AreaSoundCatalog,
    kits: SoundKitCatalog,
    chain: Arc<Chain>,
    supplemental: crate::assets::content::SupplementalSource,
    worker: OpenWorker,
    schedule: Schedule,
    now: f64,
    run: Option<u64>,
    in_world: bool,
    area: Option<u32>,
    interior: Option<super::rooms::InteriorAudio>,
    minute: u16,
    zone: Option<VoiceId>,
    lua: Option<VoiceId>,
    lua_path: Option<String>,
    lua_waiting: Option<String>,
    glue: Option<VoiceId>,
    glue_requested: bool,
    glue_retry_at: f64,
    automatic_enabled: bool,
    opening: Vec<Opening>,
    serial: u64,
    intro_last: HashMap<u32, f64>,
    pools: HashMap<u32, Vec<u32>>,
    rng: u64,
    failures: BTreeMap<String, String>,
    played: BTreeMap<String, u64>,
    current_path: String,
    current_kit: u32,
    stale_opens: u64,
}
impl MusicController {
    #[cfg(test)]
    pub(super) fn new(data: &Path) -> Result<Self> {
        let chain = bf::open_chain(data)?;
        Self::new_with_source(
            data,
            crate::assets::content::SupplementalSource::from_environment(&chain)?,
        )
    }
    pub(super) fn new_with_source(
        data: &Path,
        supplemental: crate::assets::content::SupplementalSource,
    ) -> Result<Self> {
        let mut chain = bf::open_chain(data)?;
        let areas = bf::load_area_sound_catalog(&mut chain)?;
        let kits = bf::load_sound_kit_catalog(&mut chain)?;
        let chain = Arc::new(chain);
        let worker = OpenWorker::new(Arc::clone(&chain), supplemental.clone())?;
        Ok(Self {
            areas,
            kits,
            chain,
            supplemental,
            worker,
            schedule: Schedule::default(),
            now: 0.0,
            run: None,
            in_world: false,
            area: None,
            interior: None,
            minute: 720,
            zone: None,
            lua: None,
            lua_path: None,
            lua_waiting: None,
            glue: None,
            glue_requested: false,
            glue_retry_at: 0.,
            automatic_enabled: true,
            opening: vec![],
            serial: 0,
            intro_last: HashMap::new(),
            pools: HashMap::new(),
            rng: 0x6d75_7369_635f_3032,
            failures: BTreeMap::new(),
            played: BTreeMap::new(),
            current_path: String::new(),
            current_kit: 0,
            stale_opens: 0,
        })
    }

    /// `dt` is presentation time, including pause/choice overlays. The host
    /// supplies area and game-clock minute; this adapter never reads OS time.
    #[allow(clippy::too_many_arguments)] // Source location, clock and lifecycle are independent inputs.
    pub(super) fn update(
        &mut self,
        engine: &mut AudioEngine,
        run: u64,
        area: Option<u32>,
        interior: Option<super::rooms::InteriorAudio>,
        minute: u16,
        in_world: bool,
        dt: f32,
    ) {
        if dt.is_finite() && dt > 0.0 {
            self.now += f64::from(dt);
        }
        if self.run.is_some_and(|old| old != run) || (self.in_world && !in_world) {
            self.leave_world(engine);
        }
        if !self.in_world && in_world {
            self.leave_glue(engine);
        }
        self.run = Some(run);
        self.in_world = in_world;
        self.minute = minute;
        // This cold-entry check is intentional: WowAudio starts in Phase::Menu,
        // so relying on a phase-change event would silence the first screen.
        if !in_world
            && self.automatic_enabled
            && !self.glue_requested
            && self.now >= self.glue_retry_at
        {
            self.glue_requested = self.request(Slot::Glue, GLUE_THEME.into(), GLUE_VOLUME, 0, None)
                || self.failures.contains_key(GLUE_THEME);
        }
        if in_world && self.automatic_enabled && (area != self.area || interior != self.interior) {
            self.area = area;
            self.interior = interior;
            let resolved = super::rooms::resolve(
                &self.areas,
                super::rooms::AudioLocation { area, interior },
                phase(minute),
            );
            let row = resolved.music;
            let intro = resolved.intro;
            if self.schedule.enter(row, self.now) {
                self.opening.retain(|p| p.slot != Slot::Zone);
                if let Some(old) = self.zone.take() {
                    engine.stop_voice_fade(old, MUSIC_FADE);
                }
                self.current_path.clear();
                self.current_kit = 0;
                if !self.lua_live() {
                    if let Some((id, kit, delay)) = intro {
                        if self
                            .intro_last
                            .get(&id)
                            .is_none_or(|last| self.now >= last + f64::from(delay) * 60.0)
                        {
                            self.open_kit(kit, Some(id));
                        }
                    }
                }
            }
        }
        self.land(engine);
        if self.lua.is_some_and(|voice| !engine.is_playing(voice)) {
            self.lua = None;
            // The Lua slot is an endless stream. A stopped decoder must not
            // leave a silent override permanently holding the zone scheduler.
            self.lua_waiting = self.lua_path.take();
        }
        self.try_lua_open();
        if !in_world || !self.automatic_enabled {
            return;
        }
        // Actual decoder EOF, not guessed duration, starts the authored silence.
        if self.zone.is_some_and(|voice| !engine.is_playing(voice)) {
            self.zone = None;
            self.schedule.natural_end(
                self.areas.zone_music(self.schedule.row),
                phase(minute),
                self.now,
            );
        }
        let busy = self.zone.is_some()
            || self.lua_live()
            || self.opening.iter().any(|p| p.slot == Slot::Zone);
        if self.schedule.due(self.now, busy) {
            match self.areas.zone_music(self.schedule.row) {
                Some(row) => {
                    self.open_kit(row.sounds[phase(minute)], None);
                }
                None => self.schedule.next_at = None,
            }
        }
    }

    fn lua_live(&self) -> bool {
        self.lua_path.is_some()
            || self.lua_waiting.is_some()
            || self.opening.iter().any(|p| p.slot == Slot::Lua)
    }

    /// Diagnostic isolation: explicit Lua music remains usable while zone music
    /// is disabled. Re-enabling takes the normal cold-entry path.
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub(super) fn set_automatic_enabled(&mut self, engine: &mut AudioEngine, enabled: bool) {
        if self.automatic_enabled == enabled {
            return;
        }
        self.automatic_enabled = enabled;
        if !enabled {
            self.leave_glue(engine);
        }
        self.opening.retain(|p| p.slot != Slot::Zone);
        if let Some(old) = self.zone.take() {
            engine.stop_voice(old);
        }
        self.schedule = Schedule::default();
        self.area = None;
        self.interior = None;
    }

    pub(super) fn lua_request(&mut self, engine: &mut AudioEngine, request: MusicRequest) {
        self.opening.retain(|p| p.slot != Slot::Lua);
        if let Some(old) = self.lua.take() {
            engine.stop_voice_fade(old, MUSIC_FADE);
        }
        self.lua_path = None;
        self.lua_waiting = None;
        self.schedule.lua_verb(self.now);
        if let MusicRequest::Play(path) = request {
            // A failed Lua open leaves existing zone music alone, as the source.
            self.lua_waiting = Some(path);
            self.try_lua_open();
        }
    }

    fn try_lua_open(&mut self) {
        let Some(path) = self.lua_waiting.clone() else {
            return;
        };
        if self.request(Slot::Lua, path.clone(), 1.0, 0, None) || self.failures.contains_key(&path)
        {
            self.lua_waiting = None;
        }
    }

    fn open_kit(&mut self, kit_id: u32, intro: Option<u32>) -> bool {
        let Some(kit) = self.kits.get(kit_id) else {
            return false;
        };
        if kit.files.is_empty() {
            return false;
        }
        let weights: Vec<_> = kit.files.iter().map(|(_, weight)| *weight).collect();
        let index = super::choose_variation(
            self.pools.entry(kit_id).or_default(),
            &weights,
            &mut self.rng,
        );
        let path = kit.files[index].0.clone();
        let volume = kit.volume;
        self.request(Slot::Zone, path, volume, kit_id, intro)
    }

    fn request(
        &mut self,
        slot: Slot,
        path: String,
        volume: f32,
        kit: u32,
        intro: Option<u32>,
    ) -> bool {
        if self.failures.contains_key(&path) {
            return false;
        }
        if !self.supplemental.contains(&self.chain, &path) {
            self.failures.insert(
                path,
                "not present in original MPQ or audited immutable supplement".into(),
            );
            return false;
        }
        self.serial += 1;
        if self
            .worker
            .try_send(OpenRequest {
                serial: self.serial,
                path: path.clone(),
            })
            .is_err()
        {
            return false;
        }
        self.opening.push(Opening {
            serial: self.serial,
            slot,
            path,
            volume,
            kit,
            intro,
        });
        true
    }

    fn land(&mut self, engine: &mut AudioEngine) {
        while let Ok(result) = self.worker.try_recv() {
            let Some(index) = self.opening.iter().position(|p| p.serial == result.serial) else {
                self.stale_opens += 1;
                continue;
            };
            let opening = self.opening.remove(index);
            if opening.slot == Slot::Zone && (!self.in_world || self.lua_live()) {
                continue;
            }
            if opening.slot == Slot::Glue && (self.in_world || !self.automatic_enabled) {
                continue;
            }
            let stream = match result.stream {
                Ok(stream) => stream,
                Err(error) => {
                    self.failures.insert(opening.path, error);
                    continue;
                }
            };
            let voice = match engine.play_stream(
                stream,
                Playback {
                    bus: Bus::Music,
                    volume: opening.volume,
                    looped: opening.slot == Slot::Lua,
                    ..Default::default()
                },
            ) {
                Ok(voice) => voice,
                // Capacity is transient; do not permanently blacklist this path.
                Err(_) => {
                    if opening.slot == Slot::Glue {
                        // A short-lived voice/stream budget limit must not
                        // silence this menu forever. Bound archive retries
                        // while old world-entry streams finish their fades.
                        self.glue_requested = false;
                        self.glue_retry_at = self.now + 0.25;
                    }
                    continue;
                }
            };
            *self.played.entry(opening.path.clone()).or_default() += 1;
            if opening.slot == Slot::Glue {
                self.glue = Some(voice);
            } else if opening.slot == Slot::Lua {
                if let Some(old) = self.zone.take() {
                    engine.stop_voice_fade(old, MUSIC_FADE);
                }
                self.opening.retain(|p| p.slot != Slot::Zone);
                self.lua = Some(voice);
                self.lua_path = Some(opening.path);
            } else {
                if let Some(old) = self.zone.replace(voice) {
                    engine.stop_voice_fade(old, MUSIC_FADE);
                }
                if let Some(id) = opening.intro {
                    self.intro_last.insert(id, self.now);
                }
                self.current_path = opening.path;
                self.current_kit = opening.kit;
                self.schedule.next_at = None;
            }
        }
    }

    fn leave_world(&mut self, engine: &mut AudioEngine) {
        if let Some(voice) = self.zone.take() {
            engine.stop_voice_fade(voice, WORLD_FADE);
        }
        if let Some(voice) = self.lua.take() {
            engine.stop_voice_fade(voice, MUSIC_FADE);
        }
        self.lua_path = None;
        self.lua_waiting = None;
        self.opening.retain(|p| p.slot == Slot::Glue);
        self.schedule = Schedule::default();
        self.area = None;
        self.interior = None;
        self.current_path.clear();
        self.current_kit = 0;
        // Intro throttle is process-global in the source and survives a restart.
    }

    fn leave_glue(&mut self, engine: &mut AudioEngine) {
        if let Some(voice) = self.glue.take() {
            engine.stop_voice_fade(voice, GLUE_FADE);
        }
        self.opening.retain(|p| p.slot != Slot::Glue);
        self.glue_requested = false;
        self.glue_retry_at = 0.;
    }

    pub(super) fn evidence(&self) -> Value {
        let row = self.areas.zone_music(self.schedule.row);
        json!({
            "source": "benilla 7a403d0506fc4958f9aedb1f358d8032e3720240 sound/zone.rs",
            "area": self.area, "minute_of_day": self.minute, "phase": phase(self.minute),
            "wmo_audio_row": self.interior.map(|i| i.row_id),
            "wmo_provider": self.interior.map(|i| i.sound_provider),
            "zone_music_row": self.schedule.row, "set_name": row.map(|r| &r.set_name),
            "sound_kits": row.map(|r| r.sounds),
            "silence_min_ms": row.map(|r| r.silence_min), "silence_max_ms": row.map(|r| r.silence_max),
            "now_seconds": self.now, "next_track_at": self.schedule.next_at,
            "zone_path": self.current_path, "zone_kit": self.current_kit, "lua_path": self.lua_path,
            "opening": self.opening.len(), "stale_opens_discarded": self.stale_opens,
            "automatic_enabled": self.automatic_enabled, "lua_waiting": self.lua_waiting,
            "glue_theme": GLUE_THEME, "glue_requested": self.glue_requested,
            "glue_retry_at": self.glue_retry_at,
            "glue_volume": GLUE_VOLUME, "glue_fade_out_ms": GLUE_FADE.as_millis(),
            "played": self.played, "failures": self.failures,
            "streaming": cfg!(not(target_arch = "wasm32")),
            "browser_worker_decode": cfg!(target_arch = "wasm32"),
            "browser_async_fetch": cfg!(target_arch = "wasm32"),
            "fade_out_ms": 4000, "fade_in_ms": 0,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn day_night_edges_and_original_reseeded_gap_are_exact() {
        assert_eq!(
            [phase(329), phase(330), phase(1259), phase(1260)],
            [1, 0, 0, 1]
        );
        assert_eq!(music_delay_ms(30_000, 60_000), 32_665);
        assert_eq!(music_delay_ms(180_000, 300_000), 190_661);
        assert_eq!(music_delay_ms(9000, 4000), 4000);
    }
    #[test]
    fn cold_entry_is_immediate_same_row_does_not_restart_and_eof_uses_current_phase() {
        let rows = AreaSoundCatalog::zone_music_for_tests(7, [180_000, 10_000], [300_000, 10_000]);
        let mut s = Schedule::default();
        assert!(s.enter(7, 2.0));
        assert!(s.due(2.0, false));
        s.next_at = None; // successful open consumes deadline
        assert!(!s.enter(7, 3.0)); // parent-inherited same zone does not cut music
        s.natural_end(rows.zone_music(7), 1, 42.0);
        assert_eq!(s.next_at, Some(52.0));
        assert!(!s.due(51.999, false));
        assert!(s.due(52.0, false));
        assert!(!s.due(52.0, true));
    }
    #[test]
    fn lua_rearms_even_cold_and_failed_or_held_open_does_not_spend_deadline() {
        let mut s = Schedule::default();
        s.lua_verb(10.0);
        assert_eq!(s.next_at, Some(16.0));
        assert!(!s.due(16.0, true));
        assert!(s.due(16.0, false));
        assert!(s.due(16.001, false)); // failed file leaves retry armed
        s.enter(7, 20.0);
        assert_eq!(s.next_at, Some(20.0));
        s.enter(0, 21.0);
        assert_eq!(s.next_at, None);
    }

    /// Explicit installed-asset acceptance; never required by asset-free CI.
    #[test]
    #[ignore = "requires original local MPQ assets; set MYTH_WOW_DATA"]
    fn installed_elwynn_music_streams_real_pcm_without_static_decode_cache() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .expect("set MYTH_WOW_DATA to original Data directory");
        let mut music = MusicController::new(Path::new(&data)).unwrap();
        let mut engine = AudioEngine::silent(myth_audio::AudioConfig {
            master_volume: 1.0,
            ..Default::default()
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while music.zone.is_none() && std::time::Instant::now() < deadline {
            music.update(&mut engine, 1, Some(12), None, 720, true, 0.01);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            music.zone.is_some(),
            "zone did not open: {}",
            music.evidence()
        );
        engine.pause_world(true);
        let mut energy = 0.0f64;
        let mut peak = 0.0f32;
        for _ in 0..563 {
            std::thread::sleep(Duration::from_millis(2));
            for f in engine.render_offline_frames(256).unwrap() {
                for sample in f {
                    energy += f64::from(sample).powi(2);
                    peak = peak.max(sample.abs());
                }
            }
        }
        assert!(
            energy > 0.01 && peak > 0.0001,
            "stream opened but no music PCM was produced"
        );
        assert_eq!(engine.stats().decoded_bytes, 0);
        assert_eq!(engine.stats().stream_decode_errors, 0);
        let report = json!({ "music": music.evidence(), "pcm_energy": energy, "peak": peak,
            "frames": 563 * 256, "sample_rate": 48000, "world_paused": true,
            "static_decoded_bytes": engine.stats().decoded_bytes,
            "stream_encoded_bytes": engine.stats().stream_encoded_bytes });
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/source-behavior-stage2");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("music-pcm.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
        engine.stop_all();
        engine.render_offline_frames(4800).unwrap();
        assert_eq!(engine.stats().active_streams, 0);
    }

    /// Real archive/decode acceptance including the host's run-ID cleanup. No
    /// audio device, profile writes, gameplay mutation by audio, or UI injection.
    #[test]
    #[ignore = "requires original local MPQ assets; set MYTH_WOW_DATA"]
    fn installed_login_theme_and_enter_world_follow_real_menu_lifecycle() {
        use super::super::WowAudio;
        use survivors_core::{Command, Simulation};

        fn sync(audio: &mut WowAudio, sim: &Simulation) {
            let hash = sim.state_hash();
            audio.sync(&sim.snapshot(), &[], 0.01, [0.; 3], [0., 0., 0., 1.]);
            assert_eq!(sim.state_hash(), hash, "audio must not mutate the core");
        }
        fn render(engine: &mut AudioEngine, frames: usize) -> Vec<[f32; 2]> {
            let mut pcm = Vec::with_capacity(frames);
            while pcm.len() < frames {
                // Let Kira's streaming decoder keep up with the offline sink.
                std::thread::sleep(Duration::from_millis(2));
                pcm.extend(
                    engine
                        .render_offline_frames((frames - pcm.len()).min(256))
                        .unwrap(),
                );
            }
            pcm
        }
        fn wait_theme(audio: &mut WowAudio, sim: &Simulation) {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while audio.music.glue.is_none() && std::time::Instant::now() < deadline {
                sync(audio, sim);
                render(&mut audio.engine, 256);
            }
            assert!(audio.music.glue.is_some(), "{}", audio.music.evidence());
        }

        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = crate::assets::content::WowSource::open(Path::new(&data)).unwrap();
        let mage = source.actor("mage").unwrap();
        let manifest = serde_json::json!({
            "models":{"mage":mage.metadata},
            "region":crate::assets::content::native_region::region_source_metadata(512.).unwrap(),
        });
        let output = root.join("artifacts/login-audio");
        std::fs::create_dir_all(&output).unwrap();
        let mut audio = WowAudio::new(Path::new(&data), &manifest, false).unwrap();
        let glue_lua = String::from_utf8(
            audio
                .chain
                .read(r"Interface\GlueXML\GlueParent.lua")
                .unwrap(),
        )
        .unwrap();
        let select_lua = String::from_utf8(
            audio
                .chain
                .read(r"Interface\GlueXML\CharacterSelect.lua")
                .unwrap(),
        )
        .unwrap();
        assert!(glue_lua.contains(&GLUE_THEME.replace('\\', "\\\\")));
        assert!(select_lua.contains("PlaySound(\"gsCharacterSelectionEnterWorld\")"));
        let cue = audio
            .kits
            .interface_sound("gsCharacterSelectionEnterWorld")
            .unwrap();
        let cue_id = cue.id;
        let cue_path = cue.files[0].0.clone();
        let cue_volume = cue.volume;
        assert_eq!(cue_id, 809);
        assert_eq!(cue_volume, 0.4);

        // Capture the actual original enter-world clip separately from music.
        let mut cue_engine = AudioEngine::silent(myth_audio::AudioConfig {
            master_volume: 1.,
            ..Default::default()
        });
        let clip = cue_engine
            .load_clip(&audio.chain.read(&cue_path).unwrap())
            .unwrap();
        cue_engine
            .play(
                clip,
                Playback {
                    bus: Bus::Ui,
                    volume: cue_volume,
                    ..Default::default()
                },
            )
            .unwrap();
        let cue_pcm = render(&mut cue_engine, 48_000);
        let cue_peak = super::super::peak(&cue_pcm);
        assert!(cue_peak > 0.001);
        super::super::write_wav(&output.join("enter-world.wav"), &cue_pcm).unwrap();

        let mut settings = crate::settings::AudioSettings {
            master: 1.,
            music: 1.,
            ui: 0.,
            sfx: 0.,
            ambience: 0.,
        };
        audio.apply_settings(&settings);
        let mut sim = Simulation::new(6026);
        assert_eq!(sim.snapshot().phase, survivors_core::Phase::Menu);
        assert_eq!(audio.phase, survivors_core::Phase::Menu);
        wait_theme(&mut audio, &sim);
        let voice = audio.music.glue.unwrap();
        audio.engine.pause_world(true);
        let theme_pcm = render(&mut audio.engine, 144_000);
        let theme_peak = super::super::peak(&theme_pcm);
        assert!(theme_peak > 0.001, "login stream opened without music PCM");
        super::super::write_wav(&output.join("login-theme.wav"), &theme_pcm).unwrap();
        for _ in 0..40 {
            sync(&mut audio, &sim);
        }
        assert_eq!(
            audio.music.glue,
            Some(voice),
            "same menu must not restart theme"
        );
        assert_eq!(audio.music.played[GLUE_THEME], 1);

        settings.music = 0.;
        audio.apply_settings(&settings);
        render(&mut audio.engine, 4800);
        let muted = render(&mut audio.engine, 4800);
        assert!(super::super::peak(&muted) < 0.00001);
        settings.music = 1.;
        audio.apply_settings(&settings);
        render(&mut audio.engine, 4800);
        assert_eq!(
            audio.music.glue,
            Some(voice),
            "volume changes must not restart music"
        );
        assert_eq!(audio.music.played[GLUE_THEME], 1);

        let menu_run = sim.snapshot().run_id;
        sim.command(Command::Start).unwrap();
        assert_ne!(sim.snapshot().run_id, menu_run);
        let before_cue = audio.plays.get(&cue_id.to_string()).copied().unwrap_or(0);
        sync(&mut audio, &sim);
        assert!(audio.music.glue.is_none());
        assert_eq!(audio.plays[&cue_id.to_string()] - before_cue, 1);
        sync(&mut audio, &sim);
        assert_eq!(audio.plays[&cue_id.to_string()] - before_cue, 1);
        // Isolate the already-armed glue fade from a possible area music open.
        // This does not stop the fading glue voice (its handle was released).
        audio.music.set_automatic_enabled(&mut audio.engine, false);
        let fade_pcm = render(&mut audio.engine, 4800);
        assert_eq!(
            audio.engine.stats().active_streams,
            1,
            "run reset must preserve the 3-second glue fade"
        );
        assert!(
            super::super::peak(&fade_pcm) > 0.001,
            "theme was hard-cut on Start"
        );
        render(&mut audio.engine, 148_800);
        assert_eq!(audio.engine.stats().active_streams, 0);

        audio.music.set_automatic_enabled(&mut audio.engine, true);
        sim.command(Command::ReturnToMenu).unwrap();
        wait_theme(&mut audio, &sim);
        assert_eq!(audio.music.played[GLUE_THEME], 2);
        sim.command(Command::Start).unwrap();
        sync(&mut audio, &sim);
        // Control worker delivery so this is a deterministic late-open test,
        // independent of MPQ cache/disk speed and worker scheduling.
        let (request_send, request_receive) = mpsc::sync_channel(1);
        let (result_send, result_receive) = mpsc::sync_channel(1);
        audio.music.worker = OpenWorker {
            send: request_send,
            receive: result_receive,
        };
        sim.command(Command::ReturnToMenu).unwrap();
        sync(&mut audio, &sim); // queued archive request
        let delayed = request_receive.try_recv().unwrap();
        sim.command(Command::Start).unwrap();
        sync(&mut audio, &sim); // invalidate before the result can land
        result_send
            .send(OpenResult {
                serial: delayed.serial,
                stream: Ok(PreparedStream::from_bytes(Arc::from(
                    audio.chain.read(GLUE_THEME).unwrap(),
                ))
                .unwrap()),
            })
            .unwrap();
        for _ in 0..50 {
            render(&mut audio.engine, 256);
            sync(&mut audio, &sim);
        }
        assert!(audio.music.glue.is_none());
        assert!(!audio.music.glue_requested);
        assert_eq!(
            audio.music.played[GLUE_THEME], 2,
            "stale menu open landed in world"
        );
        audio.engine.stop_all();
        render(&mut audio.engine, 4800);
        assert_eq!(audio.engine.stats().active_streams, 0);
        // A transient capacity failure must recover in the SAME menu, without
        // requiring the user to start a run or change audio settings.
        let mut retry_music = MusicController::new(Path::new(&data)).unwrap();
        let mut limited = AudioEngine::silent(myth_audio::AudioConfig {
            max_voices: 1,
            ..Default::default()
        });
        let blocker_clip = limited.load_pcm(&[[0.01; 2]; 4800], 48_000).unwrap();
        let blocker = limited
            .play(
                blocker_clip,
                Playback {
                    bus: Bus::Ui,
                    looped: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while retry_music.glue_retry_at == 0. && std::time::Instant::now() < deadline {
            retry_music.update(&mut limited, 0, None, None, 720, false, 0.01);
            render(&mut limited, 256);
        }
        assert!(retry_music.glue_retry_at > retry_music.now);
        assert!(retry_music.glue.is_none());
        assert!(!retry_music.glue_requested);
        limited.stop_voice(blocker);
        render(&mut limited, 4800);
        while retry_music.glue.is_none() && std::time::Instant::now() < deadline {
            retry_music.update(&mut limited, 0, None, None, 720, false, 0.01);
            render(&mut limited, 256);
        }
        assert!(
            retry_music.glue.is_some(),
            "same-menu retry did not recover"
        );
        assert_eq!(retry_music.played[GLUE_THEME], 1);
        limited.stop_all();
        render(&mut limited, 4800);
        assert_eq!(limited.stats().active_streams, 0);
        let report = json!({"passed":true,"source":"original MPQ GlueXML + pinned benilla sound/glue.rs",
            "theme_peak":theme_peak,"enter_world_peak":cue_peak,"enter_world_kit":cue_id,
            "enter_world_file":cue_path,"enter_world_volume":cue_volume,
            "initial_menu":true,"same_menu_does_not_restart":true,"music_mute_and_resume":true,
            "world_pause_keeps_music":true,"real_start_run_id_handoff":true,"world_entry_cue_once":true,
            "return_to_menu_restarts":true,"stale_menu_request_discarded":true,
            "temporary_stream_capacity_retries_same_menu":true,
            "stop_releases_streams":true,"music":audio.music.evidence(),"human_listening_verified":false});
        std::fs::write(
            output.join("login-audio.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
}
