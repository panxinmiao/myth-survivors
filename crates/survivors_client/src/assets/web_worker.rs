//! Dedicated-worker CPU decoding. Each worker has its own WASM memory; only
//! bounded binary payloads cross postMessage through an item/byte credit window.
use super::{
    appearance_runtime::{self, worker_contract as appearance_contract},
    map_loading::{worker_contract, Message, PreparedMap},
    wow_assets::{PackagePart, PackageReceiver, RegionLoadProgress, WowPackage},
};
use crate::assets::content::WowSource;
use crate::presentation::{
    benilla_effects::{BenillaEffects, EffectWorkerPart, EffectWorkerReceiver},
    wow_actor_pose::PreparedAppearanceRig,
    wow_audio::{PreparedRegionAudio, WowAudio},
};
use anyhow::{anyhow, Context, Result};
use menilla_assets::wire;
use menilla_assets::{CharacterAppearanceRequest, DecodedModel, NativeAppearance};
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
    Model(String, Arc<DecodedModel>, bool),
    Package(PackagePart),
    Effects(EffectWorkerPart),
    Audio(Vec<u8>),
    Appearance(Value),
    AppearanceRig(Arc<PreparedAppearanceRig>),
    NativeEffects(super::native_effect_assets::Part),
}
/// Same canonical model layout, borrowed so excluding shared source data never
/// clones the mesh/texture buffers. World owns the rig on appearance transport.
#[derive(serde::Serialize)]
struct ModelWire<'a> {
    meshes: &'a [benilla_formats::RenderSubmesh],
    textures: &'a std::collections::HashMap<String, menilla_assets::DecodedTexture>,
    bones: &'a [menilla_assets::DecodedBone],
    clips: &'a [menilla_assets::DecodedClip],
    source_rig: Option<&'a menilla_assets::PreparedRig>,
    source_info: Option<&'a menilla_assets::ModelSourceInfo>,
    #[serde(with = "menilla_assets::wire::json")]
    metadata: &'a Value,
}
fn encode_model(model: &DecodedModel, include_source: bool) -> Result<Vec<u8>> {
    wire::encode(&ModelWire {
        meshes: &model.meshes,
        textures: &model.textures,
        bones: &model.bones,
        clips: &model.clips,
        source_rig: include_source
            .then(|| model.source_rig.as_deref())
            .flatten(),
        source_info: include_source
            .then(|| model.source_info.as_deref())
            .flatten(),
        metadata: &model.metadata,
    })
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
            let (source, package) = if request.get("cached_manifest").is_some() {
                let source = Arc::new(WowSource::open(data)?);
                worker_contract::cached_manifest(&request, &source.fingerprint, region)?;
                emit_stage("cached_region_source", &mut stage_started);
                (source, None)
            } else {
                let menu = WowPackage::load_menu(data)?;
                worker_contract::cached_manifest(&request, &menu.source.fingerprint, region)?;
                emit_stage("menu_source", &mut stage_started);
                let package = menu.load_region_for(region, emit_progress)?;
                emit_stage("region_decode_and_validate", &mut stage_started);
                (package.source.clone(), Some(package))
            };
            output.push_back(Payload::Identity(source.fingerprint.clone()));
            let manifest = match &package {
                Some(package) => &package.manifest,
                None => worker_contract::cached_manifest(&request, &source.fingerprint, region)?
                    .context("Cached region metadata missing")?,
            };
            // A cache-hit Worker only prewarms source sound tables. The Window
            // owns the real resident surface Arc and rebinds both consumers at
            // publication; no ADT is read and no second surface payload returns.
            let surface_ground = match &package {
                Some(package) => package.surface_ground.clone(),
                None => Some(Arc::new(source.with_chain(|chain| {
                    menilla_world::sound::footsteps::FootstepData::from_chunks(
                        chain,
                        std::iter::empty::<&benilla_formats::ChunkMesh>(),
                    )
                })?)),
            };
            emit_progress(RegionLoadProgress {
                stage: "region_audio",
                completed: 0,
                total: 1,
            });
            let audio = if request["audio"].as_bool() == Some(true) {
                Some(
                    WowAudio::prepare_region(&source, manifest, surface_ground.clone())?
                        .encode_worker()?,
                )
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
            let mut effects = BenillaEffects::load_with_source(data, &source)?;
            effects.load_region_doodads(&source, manifest, surface_ground)?;
            let effects = effects.into_worker_parts()?;
            emit_stage("region_effects", &mut stage_started);
            // Refresh the exact actor source dependencies needed by native
            // attachment/portrait publication, after the broad effect catalog.
            for model in manifest["models"]
                .as_object()
                .into_iter()
                .flat_map(|v| v.values())
            {
                if model["source_missing"].as_bool() != Some(true) {
                    if let Some(path) = model["source_m2"].as_str() {
                        let _ = source.read_actor_source_bytes(path)?;
                    }
                }
            }
            emit_progress(RegionLoadProgress {
                stage: "region_fx",
                completed: 1,
                total: 1,
            });
            // Cache hits own the already published package on the Window side.
            // Only fresh effect/audio state and raw actor dependencies return.
            append_raw_batches(&mut output);
            if let Some(package) = package {
                let (package, models) = package.into_worker_parts()?;
                output.extend(
                    models
                        .into_iter()
                        .map(|(key, model)| Payload::Model(key, model, true)),
                );
                output.extend(package.into_iter().map(Payload::Package));
            }
            if let Some(audio) = audio {
                output.push_back(Payload::Audio(audio));
            }
            output.extend(effects.into_iter().map(Payload::Effects));
            emit_stage("source_cache_and_payloads", &mut stage_started);
        }
        Some("appearance") => {
            let source = WowSource::open(data)?;
            let (class_id, appearance) =
                appearance_contract::parse_request(&request, &source.fingerprint)?;
            output.push_back(Payload::Identity(source.fingerprint.clone()));
            let ready = appearance_runtime::decode_appearance(&source, class_id, appearance)?;
            anyhow::ensure!(
                ready.world.model == ready.world.decoded.metadata
                    && ready.preview.model == ready.preview.decoded.metadata,
                "Appearance producer model metadata differs from decoded source"
            );
            let header = appearance_contract::header(
                &source.fingerprint,
                class_id,
                appearance,
                &ready.world,
                &ready.preview,
            );
            append_raw_batches(&mut output);
            anyhow::ensure!(
                ready
                    .world
                    .decoded
                    .source_rig
                    .as_ref()
                    .zip(ready.preview.decoded.source_rig.as_ref())
                    .is_some_and(|(world, preview)| Arc::ptr_eq(world, preview)),
                "Appearance world/preview must share one source rig"
            );
            output.push_back(Payload::Model("world".into(), ready.world.decoded, true));
            output.push_back(Payload::Model(
                "preview".into(),
                ready.preview.decoded,
                false,
            ));
            output.push_back(Payload::AppearanceRig(ready.rig));
            output.extend(
                super::native_effect_assets::parts(&ready.native_effects)?
                    .into_iter()
                    .map(Payload::NativeEffects),
            );
            output.push_back(Payload::Appearance(header));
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
            Payload::Model(key, model, include_source) => {
                ("model", key, encode_model(&model, include_source)?)
            }
            Payload::Package(part) => part.encode()?,
            Payload::Effects(part) => part.encode()?,
            Payload::Audio(bytes) => ("audio", String::new(), bytes),
            Payload::Appearance(value) => ("appearance", String::new(), wire::encode_json(&value)?),
            Payload::AppearanceRig(rig) => ("appearance_rig", String::new(), rig.encode_worker()?),
            Payload::NativeEffects(part) => part.encode("appearance_native_effects")?,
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
    _callback: Closure<dyn FnMut(JsValue) -> bool>,
    progress: Rc<RefCell<Option<RegionLoadProgress>>>,
}
impl Job {
    /// JS invokes this CPU-only receiver from a bounded MessageChannel task,
    /// independently of rendering. The closure owns its assembler, not a Game,
    /// renderer or Job; it cannot re-enter scene installation or form a cycle.
    fn start(request: Value, mut receive: impl FnMut(JsValue) -> bool + 'static) -> Result<Self> {
        let progress = Rc::new(RefCell::new(None));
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
                true
            } else {
                receive(event)
            }
        }) as Box<dyn FnMut(JsValue) -> bool>);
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
            progress,
        })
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
        "region_prefetch",
        "terrain_tiles",
        "terrain_mesh",
        "terrain_textures",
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
    send: Sender<Message>,
}
struct MapReceiver {
    source: Arc<WowSource>,
    send: Sender<Message>,
    models: BTreeMap<String, Arc<DecodedModel>>,
    package: PackageReceiver,
    cached_package: Option<Arc<WowPackage>>,
    effects: EffectWorkerReceiver,
    audio: Option<PreparedRegionAudio>,
    audio_required: bool,
    done: bool,
    verified_source: bool,
}
impl MapJob {
    pub fn start(
        source: Arc<WowSource>,
        audio: bool,
        region: survivors_core::RegionId,
        cached_package: Option<Arc<WowPackage>>,
        send: Sender<Message>,
    ) -> Result<Self> {
        let data = benilla_formats::web::data_base(&source.data)?;
        if let Some(cached) = &cached_package {
            anyhow::ensure!(
                cached.region_ready()
                    && cached.config.region_id == region
                    && cached.source.fingerprint == source.fingerprint
                    && cached.source.data == source.data,
                "Cached map source or region is invalid"
            );
        }
        let request = worker_contract::request(
            &data,
            &source.fingerprint,
            region,
            audio,
            cached_package.as_ref().map(|p| &p.manifest),
        );
        let mut receiver = MapReceiver {
            source,
            send: send.clone(),
            models: BTreeMap::new(),
            package: PackageReceiver::default(),
            cached_package,
            effects: EffectWorkerReceiver::default(),
            audio: None,
            audio_required: audio,
            done: false,
            verified_source: false,
        };
        let job = Job::start(request, move |event| {
            if receiver.done {
                return false;
            }
            if let Err(error) = receiver.receive(event) {
                receiver.done = true;
                let _ = receiver
                    .send
                    .send(Message::Ready(Box::new(Err(format!("{error:#}")))));
                return false;
            }
            true
        })?;
        Ok(Self { job, send })
    }
    pub fn poll(&mut self) {
        // Only publish presentation progress here. CPU assembly/ACK continues
        // even when WebGPU redraw is slow; Ready is applied by MapLoading::poll.
        if let Some(progress) = self.job.progress.borrow_mut().take() {
            let _ = self.send.send(Message::Progress(progress));
        }
    }
}
impl MapReceiver {
    fn receive(&mut self, event: JsValue) -> Result<()> {
        let kind = field(&event, "kind");
        if kind.as_deref() == Some("identity") {
            anyhow::ensure!(
                field(&event, "key").as_deref() == Some(self.source.fingerprint.as_str()),
                "Resource bundle changed while loading; reload the page before retrying"
            );
            self.verified_source = true;
            return Ok(());
        }
        anyhow::ensure!(
            self.verified_source || kind.as_deref() == Some("error"),
            "Worker source identity was not verified"
        );
        anyhow::ensure!(
            worker_contract::accepts_payload(
                self.cached_package.is_some(),
                kind.as_deref().unwrap_or("")
            ),
            "Cached map worker unexpectedly returned region geometry"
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
                kind @ ("package_header"
                | "package_ground"
                | "package_surface"
                | "package_body_geometry"
                | "package_bins"
                | "package_gameplay"
                | "package_camera"
                | "package_environment"
                | "package_lighting"
                | "package_terrain"
                | "package_atmosphere"
                | "package_native_effects"),
            ) => self.package.receive(kind, &bytes(&event)?)?,
            Some(kind @ ("effects_header" | "effects_texture" | "effects_model")) => {
                self.effects.receive(kind, &bytes(&event)?)?
            }
            Some("audio") => {
                self.audio = Some(PreparedRegionAudio::decode_worker(&bytes(&event)?)?)
            }
            Some("done") => {
                anyhow::ensure!(
                    !self.audio_required || self.audio.is_some(),
                    "Worker map audio is incomplete"
                );
                let package = match self.cached_package.take() {
                    Some(package) => package,
                    None => Arc::new(
                        std::mem::take(&mut self.package)
                            .finish(std::mem::take(&mut self.models), self.source.clone())?,
                    ),
                };
                let mut effects = std::mem::take(&mut self.effects).finish()?;
                effects.bind_surface_ground(package.surface_ground.clone());
                if let Some(audio) = &mut self.audio {
                    audio.bind_surface_ground(package.surface_ground.clone());
                }
                let prepared = PreparedMap {
                    package,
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
        Ok(())
    }
}

pub(super) struct AppearanceJob {
    _job: Job,
    result: Rc<RefCell<Option<Result<AppearanceResult>>>>,
}
type AppearanceResult = (
    NativeAppearance,
    NativeAppearance,
    Arc<PreparedAppearanceRig>,
    Arc<menilla_world::effects::native::NativeEffectAssets>,
);
struct AppearanceReceiver {
    models: BTreeMap<String, Arc<DecodedModel>>,
    header: Option<Value>,
    done: bool,
    fingerprint: String,
    class_id: survivors_core::ClassId,
    request: CharacterAppearanceRequest,
    verified_source: bool,
    rig: Option<Vec<u8>>,
    native_effects: super::native_effect_assets::Receiver,
}
impl AppearanceJob {
    pub fn start(
        source: &WowSource,
        class: survivors_core::ClassId,
        request: CharacterAppearanceRequest,
    ) -> Result<Self> {
        let data = benilla_formats::web::data_base(&source.data)?;
        let mut receiver = AppearanceReceiver {
            models: BTreeMap::new(),
            header: None,
            done: false,
            fingerprint: source.fingerprint.clone(),
            class_id: class,
            request,
            verified_source: false,
            rig: None,
            native_effects: Default::default(),
        };
        let result = Rc::new(RefCell::new(None));
        let output = result.clone();
        let job = Job::start(
            appearance_contract::request(&data, &source.fingerprint, class, request),
            move |event| {
                if receiver.done {
                    return false;
                }
                match receiver.receive(event) {
                    Ok(Some(value)) => {
                        receiver.done = true;
                        *output.borrow_mut() = Some(Ok(value));
                    }
                    Ok(None) => {}
                    Err(error) => {
                        receiver.done = true;
                        *output.borrow_mut() = Some(Err(error));
                        return false;
                    }
                }
                true
            },
        )?;
        Ok(Self { _job: job, result })
    }
    pub fn poll(&mut self) -> Option<Result<AppearanceResult>> {
        self.result.borrow_mut().take()
    }
}
impl AppearanceReceiver {
    fn receive(&mut self, event: JsValue) -> Result<Option<AppearanceResult>> {
        let kind = field(&event, "kind");
        if kind.as_deref() == Some("identity") {
            anyhow::ensure!(
                !self.verified_source,
                "Duplicate appearance source identity"
            );
            anyhow::ensure!(
                field(&event, "key").as_deref() == Some(self.fingerprint.as_str()),
                "Resource bundle changed while loading appearance; reload the page"
            );
            self.verified_source = true;
            return Ok(None);
        }
        anyhow::ensure!(
            self.verified_source || kind.as_deref() == Some("error"),
            "Worker source identity was not verified"
        );
        match field(&event, "kind").as_deref() {
            Some("raw_batch") => install_raw_batch(&bytes(&event)?)?,
            Some("model") => {
                let key = field(&event, "key").context("model key missing")?;
                anyhow::ensure!(
                    matches!(key.as_str(), "world" | "preview") && !self.models.contains_key(&key),
                    "Unexpected or duplicate appearance model {key}"
                );
                self.models
                    .insert(key, Arc::new(wire::decode(&bytes(&event)?)?));
            }
            Some("appearance") => {
                anyhow::ensure!(self.header.is_none(), "Duplicate appearance header");
                // Both copies of canonical metadata use the same exact binary
                // value codec; JSON text parsing can round authored f64 values.
                let header = wire::decode_json(&bytes(&event)?)?;
                appearance_contract::validate_header(
                    &header,
                    &self.fingerprint,
                    self.class_id,
                    self.request,
                )?;
                self.header = Some(header);
            }
            Some("appearance_rig") => {
                anyhow::ensure!(self.rig.is_none(), "Duplicate appearance rig");
                self.rig = Some(bytes(&event)?);
            }
            Some("appearance_native_effects") => {
                self.native_effects.receive(&bytes(&event)?)?;
            }
            Some("done") => {
                let h = self.header.take().context("appearance header missing")?;
                let mut take =
                    |kind: &str, world: Option<&NativeAppearance>| -> Result<NativeAppearance> {
                        let mut decoded = self
                            .models
                            .remove(kind)
                            .context("appearance model missing")?;
                        if let Some(world) = world {
                            anyhow::ensure!(
                                decoded.source_rig.is_none() && decoded.source_info.is_none(),
                                "Preview source data must be shared with world"
                            );
                            anyhow::ensure!(
                                decoded.metadata["source_m2"] == world.model["source_m2"]
                                    && decoded.metadata["animation_bindings"]
                                        == world.model["animation_bindings"],
                                "Appearance source rig identity differs"
                            );
                            let model = Arc::get_mut(&mut decoded)
                                .context("Appearance model already shared before assembly")?;
                            model.source_rig = world.decoded.source_rig.clone();
                            model.source_info = world.decoded.source_info.clone();
                        }
                        anyhow::ensure!(
                            decoded.metadata == h[kind],
                            "Appearance {kind} binary model metadata differs from verified header"
                        );
                        Ok(NativeAppearance {
                            key: h[format!("{kind}_key")]
                                .as_str()
                                .context("appearance key missing")?
                                .into(),
                            model: h[kind].clone(),
                            decoded,
                        })
                    };
                let world = take("world", None)?;
                let preview = take("preview", Some(&world))?;
                let rig = PreparedAppearanceRig::decode_worker_with_model(
                    &self.rig.take().context("appearance rig missing")?,
                    &world,
                )?;
                rig.validate(&world)?;
                let native_effects = std::mem::take(&mut self.native_effects).finish()?;
                return Ok(Some((world, preview, rig, native_effects)));
            }
            Some("error") => {
                return Err(anyhow!(
                    field(&event, "detail").unwrap_or_else(|| "Appearance worker failed".into())
                ));
            }
            _ => return Err(anyhow!("Unexpected appearance worker message")),
        }
        Ok(None)
    }
}
