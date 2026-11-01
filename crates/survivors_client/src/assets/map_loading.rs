//! Presentation-only load gate. Core remains in Menu until a real scene is ready.
#[cfg(not(target_arch = "wasm32"))]
use crate::presentation::wow_audio::WowAudio;
use crate::ui::messages::{format as message, text as tr};
use crate::{
    assets::wow_assets::{RegionLoadProgress, WowPackage},
    presentation::wow_audio::PreparedRegionAudio,
};
use myth::egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Vec2};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
};
use web_time::Instant;

use survivors_core::RegionId;
mod cache;
#[cfg(any(target_arch = "wasm32", test))]
pub(super) mod worker_contract;

pub struct PreparedMap {
    pub package: Arc<WowPackage>,
    pub audio: Option<PreparedRegionAudio>,
    pub effects: Option<crate::presentation::benilla_effects::BenillaEffects>,
}
pub(super) enum Message {
    Progress(RegionLoadProgress),
    Ready(Box<Result<PreparedMap, String>>),
}

#[derive(Default)]
pub struct MapLoading {
    job: Option<Receiver<Message>>,
    #[cfg(target_arch = "wasm32")]
    browser_job: Option<super::web_worker::MapJob>,
    job_region: Option<RegionId>,
    job_source: Option<cache::SourceKey>,
    requested: Option<RegionId>,
    requested_source: Option<cache::SourceKey>,
    queued: Option<(Arc<WowPackage>, PathBuf, bool, RegionId)>,
    cache: cache::RegionCache<WowPackage>,
    prepared: Option<PreparedMap>,
    pub active: bool,
    pub installing: bool,
    pub error: Option<String>,
    pub progress: Option<RegionLoadProgress>,
    started: Option<Instant>,
    pub jobs_started: u64,
}
impl MapLoading {
    /// Offline screenshot fixture; never starts a worker or advances the run.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn preview(region: RegionId) -> Self {
        Self {
            requested: Some(region),
            active: true,
            ..Default::default()
        }
    }
    #[cfg(test)]
    pub fn begin(&mut self, package: Arc<WowPackage>, data: PathBuf, audio: bool) {
        self.begin_region(package, data, audio, RegionId::Elwynn);
    }
    pub fn region(&self) -> RegionId {
        self.requested.unwrap_or(RegionId::Elwynn)
    }
    pub fn remember(&mut self, package: Arc<WowPackage>) {
        if package.region_ready() {
            self.cache.insert(
                package.config.region_id,
                &cache::SourceKey::new(&package.source.fingerprint, &package.source.data),
                package.clone(),
            );
        }
    }
    fn is_current_job(&self) -> bool {
        self.job_region == self.requested && self.job_source == self.requested_source
    }
    pub fn begin_region(
        &mut self,
        package: Arc<WowPackage>,
        data: PathBuf,
        audio: bool,
        region: RegionId,
    ) {
        self.active = true;
        self.error = None;
        self.requested = Some(region);
        let source_key = cache::SourceKey::new(&package.source.fingerprint, &package.source.data);
        self.requested_source = Some(source_key.clone());
        if self.installing {
            return;
        }
        if self.prepared.as_ref().is_some_and(|p| {
            p.package.config.region_id == region
                && p.package.source.fingerprint == package.source.fingerprint
                && p.package.source.data == package.source.data
                && p.effects.is_some()
                && (!audio || p.audio.is_some())
        }) {
            return;
        }
        if let Some(old) = self.prepared.take() {
            self.remember(old.package);
        }
        if self.job.is_some() {
            // One worker at a time; cancel/reselect replaces this one pending request.
            self.queued = (!self.is_current_job()).then_some((package, data, audio, region));
            return;
        }
        self.queued = None;
        self.started = Some(Instant::now());
        self.progress = None;
        let cached = self.cache.get(region, &source_key);
        let (send, receive) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let worker =
            super::web_worker::MapJob::start(package.source.clone(), audio, region, cached, send)
                .map(|job| self.browser_job = Some(job));
        #[cfg(not(target_arch = "wasm32"))]
        let worker = crate::platform::spawn_cpu("myth-map-loader", move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let package = if let Some(cached) = cached {
                    cached
                } else {
                    Arc::new(package.load_region_for(region, |p| {
                        let _ = send.send(Message::Progress(p));
                    })?)
                };
                let _ = send.send(Message::Progress(RegionLoadProgress {
                    stage: "region_audio",
                    completed: 0,
                    total: 1,
                }));
                let audio = if audio {
                    Some(WowAudio::prepare_region(
                        &package.source,
                        &package.manifest,
                        package.surface_ground.clone(),
                    )?)
                } else {
                    None
                };
                let _ = send.send(Message::Progress(RegionLoadProgress {
                    stage: "region_audio",
                    completed: 1,
                    total: 1,
                }));
                let _ = send.send(Message::Progress(RegionLoadProgress {
                    stage: "region_fx",
                    completed: 0,
                    total: 1,
                }));
                let mut effects =
                    crate::presentation::benilla_effects::BenillaEffects::load_with_source(
                        &data,
                        &package.source,
                    )?;
                effects.load_region_doodads(
                    &package.source,
                    &package.manifest,
                    package.surface_ground.clone(),
                )?;
                let _ = send.send(Message::Progress(RegionLoadProgress {
                    stage: "region_fx",
                    completed: 1,
                    total: 1,
                }));
                Ok::<_, anyhow::Error>(PreparedMap {
                    package,
                    audio,
                    effects: Some(effects),
                })
            }));
            let result = match result {
                Ok(result) => result.map_err(|e| format!("{e:#}")),
                Err(_) => Err(tr("client.load.thread_ended").into()),
            };
            let _ = send.send(Message::Ready(Box::new(result)));
        });
        match worker {
            Ok(_) => {
                self.job = Some(receive);
                self.job_region = Some(region);
                self.job_source = Some(source_key);
                self.jobs_started += 1;
            }
            Err(error) => {
                self.error = Some(message(
                    "client.load.start_failed",
                    &[("error", error.to_string())],
                ))
            }
        }
    }
    pub fn poll(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(worker) = &mut self.browser_job {
            worker.poll();
        }
        while let Some(job) = &self.job {
            match job.try_recv() {
                Ok(Message::Progress(p)) => {
                    if self.is_current_job() {
                        self.progress = Some(p);
                    }
                }
                Ok(Message::Ready(result)) => {
                    let current_job = self.is_current_job();
                    self.job = None;
                    #[cfg(target_arch = "wasm32")]
                    {
                        self.browser_job = None;
                    }
                    self.job_region = None;
                    self.job_source = None;
                    match *result {
                        Ok(p) => {
                            // A superseded request can belong to an old asset
                            // bundle. It must not poison the new source cache.
                            let source_matches =
                                self.requested_source.as_ref().is_none_or(|source| {
                                    source.matches(
                                        &p.package.source.fingerprint,
                                        &p.package.source.data,
                                    )
                                });
                            if source_matches {
                                self.remember(p.package.clone());
                            }
                            if current_job && source_matches {
                                self.prepared = Some(p);
                            } else if current_job {
                                self.error = Some(tr("client.load.source_changed").into());
                            }
                        }
                        Err(e) if current_job => self.error = Some(e),
                        Err(_) => {}
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let current_job = self.is_current_job();
                    self.job = None;
                    self.job_region = None;
                    self.job_source = None;
                    if current_job {
                        self.error = Some(tr("client.load.thread_stopped").into());
                    }
                }
            }
        }
        if self.job.is_none() {
            if let Some((package, data, audio, region)) = self.queued.take() {
                let active = self.active;
                self.begin_region(package, data, audio, region);
                self.active = active;
            }
        }
    }
    pub fn take_prepared(&mut self) -> Option<PreparedMap> {
        // A GPU/install failure may retain decoded CPU data for Retry. Keeping
        // the loading screen open must not turn that cache into an automatic
        // retry loop; only begin() clears the error after an explicit request.
        (self.active
            && self.error.is_none()
            && self.prepared.as_ref().is_some_and(|p| {
                Some(p.package.config.region_id) == self.requested
                    && self.requested_source.as_ref().is_none_or(|source| {
                        source.matches(&p.package.source.fingerprint, &p.package.source.data)
                    })
            }))
        .then(|| self.prepared.take())
        .flatten()
    }
    pub fn cancel(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.browser_job = None;
            self.job = None;
            self.job_region = None;
            self.job_source = None;
        }
        self.queued = None;
        self.active = false;
    }
    pub fn retain_decoded(&mut self, package: Arc<WowPackage>) {
        self.retain_prepared(PreparedMap {
            package,
            audio: None,
            effects: None,
        });
    }
    pub fn retain_prepared(&mut self, prepared: PreparedMap) {
        self.prepared = Some(prepared);
        self.installing = false;
    }
    pub fn finished(&mut self) {
        println!(
            "map_ready={}",
            serde_json::json!({"seconds":self.started.map(|s|s.elapsed().as_secs_f64()),"jobs_started":self.jobs_started})
        );
        self.active = false;
        self.installing = false;
    }
    pub fn fail(&mut self, message: String) {
        self.installing = false;
        self.error = Some(message);
    }
}

const STAGES: &[(&str, &str)] = &[
    ("region_prefetch", "client.load.stage.region_prefetch"),
    ("terrain_tiles", "client.load.stage.terrain_tiles"),
    ("terrain_mesh", "client.load.stage.terrain_mesh"),
    ("terrain_textures", "client.load.stage.terrain_textures"),
    ("terrain_ground", "client.load.stage.terrain_ground"),
    ("terrain_props", "client.load.stage.terrain_props"),
    ("terrain_buildings", "client.load.stage.terrain_buildings"),
    ("terrain_metadata", "client.load.stage.terrain_metadata"),
    ("region_validation", "client.load.stage.region_validation"),
    ("region_audio", "client.load.stage.region_audio"),
    ("region_fx", "client.load.stage.region_fx"),
];
fn stage_fraction(progress: Option<&RegionLoadProgress>, installing: bool) -> (f32, String) {
    if installing {
        return (0.96, tr("client.load.display").into());
    }
    let Some(p) = progress else {
        return (0., tr("client.load.battlefield").into());
    };
    if p.stage == "region_publish" {
        let fraction = if p.total == 0 {
            0.
        } else {
            (p.completed as f32 / p.total as f32).clamp(0., 1.)
        };
        return (
            0.94 + 0.02 * fraction,
            format!("{}  {}/{}", tr("client.load.display"), p.completed, p.total),
        );
    }
    // Indoor WDT/WMO maps use the same progress slots as the corresponding
    // outdoor work, without presenting ADT labels or jumping back to zero.
    let (stage, custom_label) = match p.stage {
        "wmo_geometry" => ("terrain_mesh", Some(tr("client.load.wmo_geometry"))),
        "wmo_doodads" => ("terrain_props", Some(tr("client.load.wmo_doodads"))),
        _ => (p.stage, None),
    };
    let (index, (_, label)) = STAGES
        .iter()
        .enumerate()
        .find(|(_, s)| s.0 == stage)
        .unwrap_or((0, &STAGES[0]));
    let label = custom_label.unwrap_or_else(|| tr(label));
    let fraction = if p.total == 0 {
        0.
    } else {
        (p.completed as f32 / p.total as f32).clamp(0., 1.)
    };
    // Completed work stages, not a wall-clock timer or remaining-time promise.
    (
        ((index as f32 + fraction) / STAGES.len() as f32) * 0.94,
        format!("{label}  {}/{}", p.completed, p.total),
    )
}

pub struct LoadingUi {
    art: BTreeMap<u8, egui::TextureHandle>,
    border: Option<egui::TextureHandle>,
    fill: Option<egui::TextureHandle>,
}
#[derive(Default)]
pub struct LoadIntent {
    pub cancel: bool,
    pub retry: bool,
}
impl LoadingUi {
    pub fn new(ctx: &egui::Context, data: &Path) -> Self {
        let mut out = Self {
            art: BTreeMap::new(),
            border: None,
            fill: None,
        };
        let result = (|| -> anyhow::Result<()> {
            let chain = benilla_formats::Chain::open(data)?;
            let load = |path: &str| -> anyhow::Result<egui::TextureHandle> {
                let decoded = benilla_blp::decode(&chain.read(path)?)?;
                let mip = decoded
                    .mips
                    .first()
                    .ok_or_else(|| anyhow::anyhow!("empty loading image"))?;
                Ok(ctx.load_texture(
                    path,
                    egui::ColorImage::from_rgba_unmultiplied(
                        [mip.width as usize, mip.height as usize],
                        &mip.rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                ))
            };
            for region in crate::assets::content::native_region::RegionIdentity::ALL {
                let path = format!(
                    r"Interface\Glues\LoadingScreens\{}.blp",
                    region.loading_texture()
                );
                match load(&path) {
                    Ok(texture) => {
                        out.art.insert(region.raw(), texture);
                    }
                    Err(error) => eprintln!(
                        "region_loading_art_missing={} path={path} error={error:#}",
                        region.key()
                    ),
                }
            }
            out.border = Some(load("Interface\\Glues\\LoadingBar\\Loading-BarBorder.blp")?);
            out.fill = Some(load("Interface\\Glues\\LoadingBar\\Loading-BarFill.blp")?);
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("loading_screen_art_unavailable={error:#}");
        }
        out
    }
    pub fn draw(&self, ctx: &egui::Context, state: &MapLoading) -> LoadIntent {
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("map-loading"),
        ));
        painter.rect_filled(screen, 0., Color32::BLACK);
        // Original 4:3 fitted viewport, original border/fill descriptor fractions.
        let fit = Vec2::new(
            (screen.height() * 4. / 3.).min(screen.width()),
            (screen.width() * 3. / 4.).min(screen.height()),
        );
        let rect = Rect::from_center_size(screen.center(), fit);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
        let art = self.art.get(&state.region().raw());
        if let Some(art) = art {
            painter.image(art.id(), rect, uv, Color32::WHITE);
        }
        let (fraction, label) = stage_fraction(state.progress.as_ref(), state.installing);
        let local = |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(rect.min + fit * Vec2::new(x, y), fit * Vec2::new(w, h))
        };
        if let Some(fill) = &self.fill {
            painter.image(
                fill.id(),
                local(0.2375, 0.9125, 0.525 * fraction, 0.025),
                uv,
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(
                local(0.2375, 0.9125, 0.525 * fraction, 0.025),
                2.,
                Color32::from_rgb(212, 166, 64),
            );
        }
        if let Some(border) = &self.border {
            painter.image(border.id(), local(0.2, 0.9, 0.6, 0.05), uv, Color32::WHITE);
        }
        let scale = (screen.height() / 800.).clamp(0.8, 1.6);
        let label = format!(
            "{} · {label}",
            crate::assets::content_selection::region_name(state.region())
        );
        let text = state.error.as_deref().unwrap_or(&label);
        let caption = Rect::from_center_size(
            Pos2::new(screen.center().x, rect.bottom() - fit.y * 0.15),
            Vec2::new(fit.x * 0.8, 54. * scale),
        );
        painter.rect_filled(caption, 5., Color32::from_black_alpha(205));
        let galley = painter.layout(
            text.into(),
            FontId::proportional(17. * scale),
            Color32::from_rgb(242, 215, 152),
            caption.width() - 24.,
        );
        painter.galley(
            caption.center() - galley.size() * 0.5,
            galley,
            Color32::WHITE,
        );
        let mut intent = LoadIntent::default();
        egui::Area::new(egui::Id::new("load-controls"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0., -12. * scale))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if state.error.is_some() {
                        intent.retry = ui.button(tr("client.load.retry")).clicked();
                    }
                    intent.cancel = ui.button(tr("client.load.back")).clicked();
                });
            });
        intent.cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        intent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_comes_from_real_work_and_never_claims_scene_ready() {
        let mut previous = 0.;
        for &(stage, _) in STAGES {
            for completed in [0, 1, 10] {
                let (value, _) = stage_fraction(
                    Some(&RegionLoadProgress {
                        stage,
                        completed,
                        total: 10,
                    }),
                    false,
                );
                assert!(value >= previous);
                assert!(value < 1.);
                previous = value;
            }
        }
        assert!(stage_fraction(None, true).0 > previous);
    }
    #[test]
    fn cancellation_does_not_restart_or_discard_inflight_job() {
        let (_tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            active: true,
            jobs_started: 1,
            ..Default::default()
        };
        gate.cancel();
        gate.poll();
        assert!(!gate.active);
        assert!(gate.job.is_some());
        assert_eq!(gate.jobs_started, 1);
        assert!(gate.take_prepared().is_none());
    }

    #[test]
    fn disconnected_worker_leaves_a_retryable_error_without_starting() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            active: true,
            jobs_started: 1,
            ..Default::default()
        };
        drop(tx);
        gate.poll();
        assert!(gate.job.is_none());
        assert!(gate.active, "the error screen remains available");
        assert!(gate
            .error
            .as_deref()
            .unwrap()
            .contains("地图加载线程已停止"));
        assert!(!gate.installing);
        assert!(gate.take_prepared().is_none());
        let error = gate.error.clone();
        gate.poll();
        assert_eq!(gate.error, error);
        assert_eq!(gate.jobs_started, 1);
    }

    #[test]
    fn worker_failure_is_not_overwritten_by_channel_disconnect() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            active: true,
            ..Default::default()
        };
        tx.send(Message::Ready(Box::new(Err("missing ADT tile".into()))))
            .unwrap();
        drop(tx);
        gate.poll();
        assert_eq!(gate.error.as_deref(), Some("missing ADT tile"));
        assert!(gate.job.is_none());
        assert!(!gate.installing);
        assert!(gate.take_prepared().is_none());
    }

    #[test]
    fn late_progress_and_failure_cannot_reopen_a_cancelled_load() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            active: true,
            jobs_started: 1,
            ..Default::default()
        };
        gate.cancel();
        tx.send(Message::Progress(RegionLoadProgress {
            stage: "terrain_tiles",
            completed: 2,
            total: 4,
        }))
        .unwrap();
        tx.send(Message::Ready(Box::new(Err(
            "cancelled worker failed".into()
        ))))
        .unwrap();
        gate.poll();
        assert!(!gate.active);
        assert!(gate.job.is_none());
        assert_eq!(gate.progress.as_ref().unwrap().completed, 2);
        assert_eq!(gate.error.as_deref(), Some("cancelled worker failed"));
        assert!(gate.take_prepared().is_none());
        assert_eq!(gate.jobs_started, 1);
    }

    #[test]
    fn superseded_region_failure_does_not_replace_current_loading_status() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            job_region: Some(RegionId::Elwynn),
            requested: Some(RegionId::Duskwood),
            active: true,
            ..Default::default()
        };
        tx.send(Message::Progress(RegionLoadProgress {
            stage: "terrain_tiles",
            completed: 4,
            total: 4,
        }))
        .unwrap();
        tx.send(Message::Ready(Box::new(Err("old Elwynn failure".into()))))
            .unwrap();
        gate.poll();
        assert!(gate.error.is_none());
        assert!(gate.progress.is_none());
        assert_eq!(gate.region(), RegionId::Duskwood);
        assert!(gate.active);
    }

    #[test]
    fn superseded_worker_disconnect_cannot_fail_the_new_region() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            job_region: Some(RegionId::Elwynn),
            requested: Some(RegionId::Duskwood),
            active: true,
            ..Default::default()
        };
        drop(tx);
        gate.poll();
        assert!(gate.error.is_none());
        assert!(gate.active);
    }

    #[test]
    fn same_region_from_an_old_bundle_cannot_replace_new_progress_or_error() {
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            job_region: Some(RegionId::Elwynn),
            requested: Some(RegionId::Elwynn),
            job_source: Some(cache::SourceKey::new("old", Path::new("data"))),
            requested_source: Some(cache::SourceKey::new("new", Path::new("data"))),
            active: true,
            ..Default::default()
        };
        tx.send(Message::Progress(RegionLoadProgress {
            stage: "region_fx",
            completed: 1,
            total: 1,
        }))
        .unwrap();
        tx.send(Message::Ready(Box::new(Err("stale source failure".into()))))
            .unwrap();
        gate.poll();
        assert!(gate.progress.is_none());
        assert!(gate.error.is_none());
        assert!(gate.take_prepared().is_none());
        assert!(gate.active);
    }

    #[test]
    #[ignore = "requires local user-provided WoW MPQs for the opaque package payload"]
    fn cached_success_requires_entry_and_failed_install_requires_explicit_retry() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"Data"));
        // A completed result includes the real terrain and deferred FX. A menu
        // package with effects=None is deliberately incomplete and must not be
        // accepted as a cached success by the production gate.
        let package = Arc::new(
            WowPackage::load_menu(&data)
                .unwrap()
                .load_region_for(RegionId::Elwynn, |_| {})
                .unwrap(),
        );
        let mut effects = crate::presentation::benilla_effects::BenillaEffects::load_with_source(
            &data,
            &package.source,
        )
        .unwrap();
        effects
            .load_region_doodads(
                &package.source,
                &package.manifest,
                package.surface_ground.clone(),
            )
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let mut gate = MapLoading {
            job: Some(rx),
            job_region: Some(RegionId::Elwynn),
            requested: Some(RegionId::Elwynn),
            active: true,
            jobs_started: 1,
            ..Default::default()
        };
        gate.cancel();
        tx.send(Message::Ready(Box::new(Ok(PreparedMap {
            package: package.clone(),
            audio: None,
            effects: Some(effects),
        }))))
        .unwrap();
        gate.poll();
        assert!(!gate.active);
        assert!(gate.job.is_none());
        assert!(gate.take_prepared().is_none());
        assert!(gate.prepared.is_some());

        gate.begin(package.clone(), data.clone(), false);
        let prepared = gate.take_prepared().expect("explicit entry consumes cache");
        assert!(Arc::ptr_eq(&prepared.package, &package));
        assert!(gate.job.is_none());
        assert_eq!(gate.jobs_started, 1, "entry must reuse decoded data");

        gate.installing = true;
        gate.retain_prepared(prepared);
        gate.fail("GPU scene unavailable".into());
        for _ in 0..3 {
            gate.poll();
            assert!(gate.take_prepared().is_none(), "error must not auto-retry");
        }
        assert!(gate.prepared.is_some());
        assert!(gate.active);
        assert!(!gate.installing);
        gate.begin(package.clone(), data.clone(), false);
        assert!(gate.error.is_none());
        assert!(Arc::ptr_eq(
            &gate.take_prepared().unwrap().package,
            &package
        ));
        assert_eq!(gate.jobs_started, 1, "retry must not decode the map again");

        // A post-install render failure has retained terrain only. Explicit
        // retry must prepare FX again while reusing the same decoded package;
        // merely keeping the error screen open may never spawn that worker.
        gate.retain_decoded(package.clone());
        gate.fail("render publication unavailable".into());
        for _ in 0..3 {
            gate.poll();
            assert!(gate.take_prepared().is_none());
            assert!(gate.job.is_none());
        }
        gate.begin(package.clone(), data, false);
        assert_eq!(gate.jobs_started, 2, "only an explicit retry prepares FX");
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        while gate.job.is_some() && Instant::now() < deadline {
            gate.poll();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(gate.job.is_none(), "retry worker did not finish");
        assert!(gate.error.is_none(), "{:?}", gate.error);
        let retried = gate.take_prepared().expect("explicit retry completes FX");
        assert!(
            Arc::ptr_eq(&retried.package, &package),
            "terrain was decoded again"
        );
        assert!(retried.effects.is_some());
    }
}
