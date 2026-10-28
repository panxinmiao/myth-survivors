//! Dedicated-worker CPU decoding. Each worker has its own WASM memory; only
//! bounded binary payloads cross postMessage through an item/byte credit window.
use super::{
    map_loading::{Message, PreparedMap},
    wow_assets::{PackagePart, PackageReceiver, RegionLoadProgress, WowPackage},
};
use crate::presentation::{
    benilla_effects::{BenillaEffects, EffectWorkerPart, EffectWorkerReceiver},
    wow_audio::{PreparedRegionAudio, WowAudio},
};
use anyhow::{anyhow, Context, Result};
use myth_wow_assets::{wire, DecodedModel, NativeAppearance, WowSource};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    path::Path,
    rc::Rc,
    sync::{mpsc::Sender, Arc},
};
use wasm_bindgen::{prelude::*, JsCast};

enum Payload {
    Identity(String),
    RawBatch(Vec<(String, Vec<u8>)>),
    Model(String, Arc<DecodedModel>),
    Package(PackagePart),
    Effects(EffectWorkerPart),
    Audio(Vec<u8>),
    Appearance(Value),
}
thread_local! { static OUTPUT: RefCell<VecDeque<Payload>> = const {RefCell::new(VecDeque::new())}; }

fn emit_progress(p: RegionLoadProgress) {
    if let Ok(callback) = js_sys::Reflect::get(&js_sys::global(), &"__myth_asset_progress".into()) {
        if let Some(callback) = callback.dyn_ref::<js_sys::Function>() {
            let _ = callback.call1(
                &JsValue::NULL,
                &json!({"stage":p.stage,"completed":p.completed,"total":p.total})
                    .to_string()
                    .into(),
            );
        }
    }
}

fn emit_stage(stage: &str, started: &mut web_time::Instant) {
    if let Ok(callback) = js_sys::Reflect::get(&js_sys::global(), &"__myth_asset_stage".into()) {
        if let Some(callback) = callback.dyn_ref::<js_sys::Function>() {
            let _ = callback.call2(
                &JsValue::NULL,
                &stage.into(),
                &(started.elapsed().as_secs_f64() * 1000.).into(),
            );
        }
    }
    *started = web_time::Instant::now();
}

/// Called only in asset-worker.js. It intentionally uses the exact native
/// region/actor/effect decoders, but never creates a window, GPU or audio device.
#[wasm_bindgen]
pub fn asset_worker_prepare(request_json: &str) -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    prepare(request_json).map_err(|e| JsValue::from_str(&format!("{e:#}")))
}
fn prepare(request_json: &str) -> Result<()> {
    let request: Value = serde_json::from_str(request_json)?;
    let data = Path::new(
        request["data"]
            .as_str()
            .context("worker data URL missing")?,
    );
    let mut output = VecDeque::new();
    let mut stage_started = web_time::Instant::now();
    match request["kind"].as_str() {
        Some("map") => {
            let region = survivors_core::RegionId::from_raw(
                request["region"]
                    .as_u64()
                    .context("worker region missing")? as u8,
            )
            .context("invalid worker region")?;
            let menu = WowPackage::load_menu(data)?;
            emit_stage("menu_source", &mut stage_started);
            output.push_back(Payload::Identity(menu.source.fingerprint.clone()));
            let package = menu.load_region_for(region, emit_progress)?;
            emit_stage("region_decode_and_validate", &mut stage_started);
            emit_progress(RegionLoadProgress {
                stage: "region_audio",
                completed: 0,
                total: 1,
            });
            let audio = if request["audio"].as_bool() == Some(true) {
                Some(WowAudio::prepare_region(data, &package.manifest)?.encode_worker()?)
            } else {
                None
            };
            emit_stage("region_audio", &mut stage_started);
            emit_progress(RegionLoadProgress {
                stage: "region_audio",
                completed: 1,
                total: 1,
            });
            emit_progress(RegionLoadProgress {
                stage: "region_fx",
                completed: 0,
                total: 1,
            });
            let mut effects = BenillaEffects::load_with_source(data, &package.source)?;
            effects.load_region_doodads(&package.source, &package.manifest)?;
            let effects = effects.into_worker_parts()?;
            emit_stage("region_effects", &mut stage_started);
            // Refresh the exact actor source dependencies needed by native
            // attachment/portrait publication, after the broad effect catalog.
            for model in package.manifest["models"]
                .as_object()
                .into_iter()
                .flat_map(|v| v.values())
            {
                if model["source_missing"].as_bool() != Some(true) {
                    if let Some(path) = model["source_m2"].as_str() {
                        let _ = package.source.read_actor_source_bytes(path)?;
                    }
                }
            }
            emit_progress(RegionLoadProgress {
                stage: "region_fx",
                completed: 1,
                total: 1,
            });
            let (package, models) = package.into_worker_parts()?;
            // Transfer source cache first so subsequent publication never races it.
            append_raw_batches(&mut output);
            output.extend(
                models
                    .into_iter()
                    .map(|(key, model)| Payload::Model(key, model)),
            );
            output.extend(package.into_iter().map(Payload::Package));
            if let Some(audio) = audio {
                output.push_back(Payload::Audio(audio));
            }
            output.extend(effects.into_iter().map(Payload::Effects));
            emit_stage("source_cache_and_payloads", &mut stage_started);
        }
        Some("appearance") => {
            let source = WowSource::open(data)?;
            output.push_back(Payload::Identity(source.fingerprint.clone()));
            let class = request["class"]
                .as_u64()
                .context("appearance class missing")? as u8;
            let display_ids: [u32; 10] = serde_json::from_value(request["display_ids"].clone())?;
            let show_helmet = request["show_helmet"]
                .as_bool()
                .context("appearance helmet setting missing")?;
            let class_id =
                survivors_core::ClassId::from_raw(class).context("invalid appearance class")?;
            let world = source.character_appearance(
                class,
                myth_wow_assets::MageAppearanceRequest {
                    display_ids,
                    show_helmet,
                    weapon_sheathed: crate::presentation::class_presentation::weapon_sheathed(
                        class_id,
                    ),
                },
            )?;
            let preview = source.character_appearance(
                class,
                myth_wow_assets::MageAppearanceRequest {
                    display_ids,
                    show_helmet,
                    weapon_sheathed: false,
                },
            )?;
            append_raw_batches(&mut output);
            output.push_back(Payload::Model("world".into(), world.decoded));
            output.push_back(Payload::Model("preview".into(), preview.decoded));
            output.push_back(Payload::Appearance(json!({"world_key":world.key,"preview_key":preview.key,"world":world.model,"preview":preview.model})));
        }
        _ => return Err(anyhow!("Unknown asset worker request")),
    }
    OUTPUT.with(|state| *state.borrow_mut() = output);
    Ok(())
}

// Coalesce tiny source files while bounding each receiver-frame copy. A single
// large file is transferred on its own rather than copied into another batch.
fn append_raw_batches(output: &mut VecDeque<Payload>) {
    let mut batch = Vec::new();
    let mut size = 0usize;
    for (key, bytes) in benilla_formats::take_cached_files() {
        if size + bytes.len() > 2 * 1024 * 1024 && !batch.is_empty() {
            output.push_back(Payload::RawBatch(std::mem::take(&mut batch)));
            size = 0;
        }
        size += bytes.len();
        batch.push((key, bytes));
    }
    if !batch.is_empty() {
        output.push_back(Payload::RawBatch(batch));
    }
}
fn install_raw_batch(bytes: &[u8]) -> Result<()> {
    let files: Vec<(String, Vec<u8>)> = wire::decode(bytes)?;
    for (url, bytes) in files {
        benilla_formats::install_cached_file(url, bytes);
    }
    Ok(())
}

/// Drain one binary object. JS transfers ownership and waits for a main-frame
/// acknowledgement before invoking this again, bounding duplicated memory.
#[wasm_bindgen]
pub fn asset_worker_next() -> Result<JsValue, JsValue> {
    let result = (|| -> Result<JsValue> {
        let payload = OUTPUT.with(|state| state.borrow_mut().pop_front());
        let Some(payload) = payload else {
            return Ok(JsValue::NULL);
        };
        let (kind, key, bytes) = match payload {
            Payload::Identity(fingerprint) => ("identity", fingerprint, Vec::new()),
            Payload::RawBatch(files) => ("raw_batch", String::new(), wire::encode(&files)?),
            Payload::Model(key, model) => ("model", key, wire::encode(model.as_ref())?),
            Payload::Package(part) => part.encode()?,
            Payload::Effects(part) => part.encode()?,
            Payload::Audio(bytes) => ("audio", String::new(), bytes),
            Payload::Appearance(value) => {
                ("appearance", String::new(), serde_json::to_vec(&value)?)
            }
        };
        let result = js_sys::Object::new();
        js_sys::Reflect::set(&result, &"kind".into(), &kind.into()).map_err(js_error)?;
        js_sys::Reflect::set(&result, &"key".into(), &key.into()).map_err(js_error)?;
        let data = js_sys::Uint8Array::from(bytes.as_slice());
        js_sys::Reflect::set(&result, &"buffer".into(), &data.buffer()).map_err(js_error)?;
        Ok(result.into())
    })();
    result.map_err(|e| JsValue::from_str(&format!("{e:#}")))
}
fn js_error(error: JsValue) -> anyhow::Error {
    anyhow!("asset worker browser operation: {error:?}")
}

pub(super) struct Job {
    handle: JsValue,
    _callback: Closure<dyn FnMut(JsValue)>,
    pending: Rc<RefCell<VecDeque<JsValue>>>,
    progress: Rc<RefCell<Option<RegionLoadProgress>>>,
}
impl Job {
    fn start(request: Value) -> Result<Self> {
        let pending = Rc::new(RefCell::new(VecDeque::new()));
        let progress = Rc::new(RefCell::new(None));
        let q = pending.clone();
        let p = progress.clone();
        let callback = Closure::wrap(Box::new(move |event: JsValue| {
            if field(&event, "kind").as_deref() == Some("progress") {
                if let Some(text) = field(&event, "detail") {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        // Stage names are a closed enum; no leaked dynamic strings.
                        if let Some(stage) = stage(v["stage"].as_str().unwrap_or("")) {
                            *p.borrow_mut() = Some(RegionLoadProgress {
                                stage,
                                completed: v["completed"].as_u64().unwrap_or(0) as usize,
                                total: v["total"].as_u64().unwrap_or(0) as usize,
                            });
                        }
                    }
                }
            } else {
                q.borrow_mut().push_back(event);
            }
        }) as Box<dyn FnMut(JsValue)>);
        let start = js_sys::Reflect::get(&js_sys::global(), &"__myth_asset_start".into())
            .map_err(js_error)?
            .dyn_into::<js_sys::Function>()
            .map_err(js_error)?;
        let handle = start
            .call2(
                &JsValue::NULL,
                &request.to_string().into(),
                callback.as_ref(),
            )
            .map_err(js_error)?;
        Ok(Self {
            handle,
            _callback: callback,
            pending,
            progress,
        })
    }
    fn next(&self) -> Option<JsValue> {
        self.pending.borrow_mut().pop_front()
    }
    fn advance(&self, event: &JsValue) {
        if let (Ok(method), Ok(sequence)) = (
            js_sys::Reflect::get(&self.handle, &"advance".into()),
            js_sys::Reflect::get(event, &"sequence".into()),
        ) {
            if let Some(method) = method.dyn_ref::<js_sys::Function>() {
                let _ = method.call1(&self.handle, &sequence);
            }
        }
    }
    fn record_receive(&self, event: &JsValue, elapsed: f64) {
        if let Ok(method) = js_sys::Reflect::get(&self.handle, &"recordReceive".into()) {
            if let Some(method) = method.dyn_ref::<js_sys::Function>() {
                let _ = method.call3(
                    &self.handle,
                    &field(event, "kind").unwrap_or_default().into(),
                    &field(event, "key").unwrap_or_default().into(),
                    &elapsed.into(),
                );
            }
        }
    }
    fn call(&self, name: &str) {
        if let Ok(method) = js_sys::Reflect::get(&self.handle, &name.into()) {
            if let Some(method) = method.dyn_ref::<js_sys::Function>() {
                let _ = method.call0(&self.handle);
            }
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.call("cancel");
    }
}
fn field(v: &JsValue, key: &str) -> Option<String> {
    js_sys::Reflect::get(v, &key.into()).ok()?.as_string()
}
fn bytes(v: &JsValue) -> Result<Vec<u8>> {
    let buffer = js_sys::Reflect::get(v, &"buffer".into()).map_err(js_error)?;
    let array = js_sys::Uint8Array::new(&buffer);
    anyhow::ensure!(
        array.length() as usize <= wire::MAX_PAYLOAD,
        "oversized worker payload"
    );
    Ok(array.to_vec())
}
fn stage(v: &str) -> Option<&'static str> {
    [
        "terrain_tiles",
        "terrain_mesh",
        "terrain_textures",
        "terrain_near_atlas",
        "terrain_far_atlas",
        "terrain_ground",
        "terrain_props",
        "terrain_buildings",
        "terrain_metadata",
        "region_validation",
        "region_audio",
        "region_fx",
        "wmo_geometry",
        "wmo_doodads",
        "region_publish",
    ]
    .into_iter()
    .find(|stage| *stage == v)
}

pub(super) struct MapJob {
    job: Job,
    source: Arc<WowSource>,
    send: Sender<Message>,
    models: BTreeMap<String, Arc<DecodedModel>>,
    package: PackageReceiver,
    effects: EffectWorkerReceiver,
    audio: Option<PreparedRegionAudio>,
    done: bool,
    verified_source: bool,
}
impl MapJob {
    pub fn start(
        source: Arc<WowSource>,
        audio: bool,
        region: survivors_core::RegionId,
        send: Sender<Message>,
    ) -> Result<Self> {
        let data = benilla_formats::web::data_base(&source.data)?;
        Ok(Self {
            job: Job::start(json!({"kind":"map","data":data,"region":region.raw(),"audio":audio}))?,
            source,
            send,
            models: BTreeMap::new(),
            package: PackageReceiver::default(),
            effects: EffectWorkerReceiver::default(),
            audio: None,
            done: false,
            verified_source: false,
        })
    }
    pub fn poll(&mut self) {
        if self.done {
            return;
        }
        if let Some(progress) = self.job.progress.borrow_mut().take() {
            let _ = self.send.send(Message::Progress(progress));
        }
        let frame_started = web_time::Instant::now();
        for _ in 0..8 {
            let Some(event) = self.job.next() else {
                break;
            };
            let started = web_time::Instant::now();
            let result = self.receive(event.clone());
            self.job
                .record_receive(&event, started.elapsed().as_secs_f64() * 1000.);
            if let Err(error) = result {
                self.done = true;
                let _ = self
                    .send
                    .send(Message::Ready(Box::new(Err(format!("{error:#}")))));
            }
            if self.done || frame_started.elapsed().as_secs_f64() >= 0.004 {
                break;
            }
        }
    }
    fn receive(&mut self, event: JsValue) -> Result<()> {
        let kind = field(&event, "kind");
        if kind.as_deref() == Some("identity") {
            anyhow::ensure!(
                field(&event, "key").as_deref() == Some(self.source.fingerprint.as_str()),
                "Resource bundle changed while loading; reload the page before retrying"
            );
            self.verified_source = true;
            self.job.advance(&event);
            return Ok(());
        }
        anyhow::ensure!(
            self.verified_source || kind.as_deref() == Some("error"),
            "Worker source identity was not verified"
        );
        match field(&event, "kind").as_deref() {
            Some("raw_batch") => install_raw_batch(&bytes(&event)?)?,
            Some("model") => {
                self.models.insert(
                    field(&event, "key").context("model key missing")?,
                    Arc::new(wire::decode(&bytes(&event)?)?),
                );
            }
            Some(
                kind @ ("package_header" | "package_ground" | "package_bins" | "package_gameplay"
                | "package_camera"),
            ) => self.package.receive(kind, &bytes(&event)?)?,
            Some(kind @ ("effects_header" | "effects_texture" | "effects_model")) => {
                self.effects.receive(kind, &bytes(&event)?)?
            }
            Some("audio") => {
                self.audio = Some(PreparedRegionAudio::decode_worker(&bytes(&event)?)?)
            }
            Some("done") => {
                let package = std::mem::take(&mut self.package)
                    .finish(std::mem::take(&mut self.models), self.source.clone())?;
                let effects = std::mem::take(&mut self.effects).finish()?;
                let prepared = PreparedMap {
                    package: Arc::new(package),
                    audio: self.audio.take(),
                    effects: Some(effects),
                };
                let _ = self.send.send(Message::Ready(Box::new(Ok(prepared))));
                self.done = true;
                return Ok(());
            }
            Some("error") => {
                return Err(anyhow!(
                    field(&event, "detail").unwrap_or_else(|| "Asset worker failed".into())
                ));
            }
            _ => return Err(anyhow!("Unexpected asset worker message")),
        }
        self.job.advance(&event);
        Ok(())
    }
}

pub(super) struct AppearanceJob {
    job: Job,
    models: BTreeMap<String, Arc<DecodedModel>>,
    header: Option<Value>,
    done: bool,
    fingerprint: String,
    verified_source: bool,
}
impl AppearanceJob {
    pub fn start(
        source: &WowSource,
        class: survivors_core::ClassId,
        display_ids: [u32; 10],
        show_helmet: bool,
    ) -> Result<Self> {
        let data = benilla_formats::web::data_base(&source.data)?;
        Ok(Self {
            job: Job::start(
                json!({"kind":"appearance","data":data,"class":class.raw(),"display_ids":display_ids,"show_helmet":show_helmet}),
            )?,
            models: BTreeMap::new(),
            header: None,
            done: false,
            fingerprint: source.fingerprint.clone(),
            verified_source: false,
        })
    }
    pub fn poll(&mut self) -> Option<Result<(NativeAppearance, NativeAppearance)>> {
        if self.done {
            return None;
        }
        let frame_started = web_time::Instant::now();
        for _ in 0..8 {
            let event = self.job.next()?;
            let started = web_time::Instant::now();
            let result = self.receive(event.clone());
            self.job
                .record_receive(&event, started.elapsed().as_secs_f64() * 1000.);
            match result {
                Ok(Some(value)) => {
                    self.done = true;
                    return Some(Ok(value));
                }
                Err(error) => {
                    self.done = true;
                    return Some(Err(error));
                }
                Ok(None) => {}
            }
            if frame_started.elapsed().as_secs_f64() >= 0.004 {
                break;
            }
        }
        None
    }
    fn receive(&mut self, event: JsValue) -> Result<Option<(NativeAppearance, NativeAppearance)>> {
        let kind = field(&event, "kind");
        if kind.as_deref() == Some("identity") {
            anyhow::ensure!(
                field(&event, "key").as_deref() == Some(self.fingerprint.as_str()),
                "Resource bundle changed while loading appearance; reload the page"
            );
            self.verified_source = true;
            self.job.advance(&event);
            return Ok(None);
        }
        anyhow::ensure!(
            self.verified_source || kind.as_deref() == Some("error"),
            "Worker source identity was not verified"
        );
        match field(&event, "kind").as_deref() {
            Some("raw_batch") => install_raw_batch(&bytes(&event)?)?,
            Some("model") => {
                self.models.insert(
                    field(&event, "key").context("model key missing")?,
                    Arc::new(wire::decode(&bytes(&event)?)?),
                );
            }
            Some("appearance") => self.header = Some(serde_json::from_slice(&bytes(&event)?)?),
            Some("done") => {
                let h = self.header.take().context("appearance header missing")?;
                let mut take = |kind: &str| -> Result<NativeAppearance> {
                    Ok(NativeAppearance {
                        key: h[format!("{kind}_key")]
                            .as_str()
                            .context("appearance key missing")?
                            .into(),
                        model: h[kind].clone(),
                        decoded: self
                            .models
                            .remove(kind)
                            .context("appearance model missing")?,
                    })
                };
                return Ok(Some((take("world")?, take("preview")?)));
            }
            Some("error") => {
                return Err(anyhow!(
                    field(&event, "detail").unwrap_or_else(|| "Appearance worker failed".into())
                ));
            }
            _ => return Err(anyhow!("Unexpected appearance worker message")),
        }
        self.job.advance(&event);
        Ok(None)
    }
}
