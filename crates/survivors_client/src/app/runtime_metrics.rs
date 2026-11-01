//! Opt-in observation of the ordinary windowed runtime, shared by baseline comparisons.
//! Intervals use a separate clock: the engine's simulation dt is intentionally clamped.
use super::{Engine, Phase};
use serde::Serialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use web_time::Instant;

const MAX_FRAMES: usize = 16_384;
thread_local! { static METRICS: RefCell<Option<Metrics>> = const { RefCell::new(None) }; }

struct Metrics {
    started: Instant,
    launch_offset_ms: f64,
    duration_seconds: f64,
    #[cfg(not(target_arch = "wasm32"))]
    output: std::path::PathBuf,
    physical_size: (u32, u32),
    vsync: bool,
    render_path: String,
    adapter: Option<Value>,
    previous_update: Option<Instant>,
    frame_started: Option<Instant>,
    pending: Option<Frame>,
    frames: Vec<Frame>,
    discarded: usize,
    requested_ms: Option<f64>,
    ready_ms: Option<f64>,
    presented_ms: Option<f64>,
    eager_region: bool,
    measurement_completed: bool,
    observer_collect_ms: f64,
    observer_publish_ms: f64,
    gpu_supported: Option<bool>,
    gpu_sampling: bool,
    gpu_samples: Vec<GpuSample>,
    last_gpu_frame: Option<u64>,
    discarded_gpu_samples: usize,
    rdg_phase_names: Vec<String>,
    rdg_detail_names: Vec<String>,
    done: bool,
    timed_out: bool,
}

#[derive(Serialize)]
struct Frame {
    at_ms: f64,
    interval_ms: Option<f64>,
    game_update_ms: f64,
    update_to_render_ms: f64,
    render_ms: f64,
    phase: &'static str,
    loading: bool,
    focused: bool,
    presented: bool,
    renderer_frame: Option<u64>,
    vsync: bool,
    sections_ms: [f64; 20],
    rdg_cpu_phase_ms: Vec<f64>,
    rdg_cpu_detail_ms: Vec<f64>,
    render_world: Option<RenderWorldSample>,
    mesh_submissions: Option<MeshSubmissionsSample>,
    mesh_cohorts: Option<MeshCohortsSample>,
    scene_update: Option<SceneUpdateSample>,
}

#[derive(Serialize)]
struct SceneUpdateSample {
    sections_ms: [f64; 10],
    behavior_instances: usize,
    behavior_classes_sampled: bool,
    behavior_classes: Vec<BehaviorClassSample>,
}

#[derive(Serialize)]
struct BehaviorClassSample {
    name: &'static str,
    calls: u32,
    elapsed_ms: f64,
}

#[derive(Serialize)]
struct MeshSubmissionsSample {
    cpu_indexed_draws: u32,
    cpu_nonindexed_draws: u32,
    gpu_indexed_indirect_draws: u32,
    pipeline_sets: u32,
    material_bind_group_sets: u32,
    object_bind_group_sets: u32,
    vertex_buffer_sets: u32,
    index_buffer_sets: u32,
}

#[derive(Serialize)]
struct MeshCohortsSample {
    sampled: bool,
    visible_items: u32,
    custom_items: u32,
    skinned_items: u32,
    transparent_items: u32,
    rigid_opaque_items: u32,
    unavailable_materials: u32,
    unique_geometries: u32,
    unique_materials: u32,
    exact_cohorts: u32,
    optimistic_cohorts: u32,
    exact_repeated_items: u32,
    optimistic_repeated_items: u32,
    largest_optimistic_cohorts: [u32; 8],
}

/// Copy existing transaction counters; names/reason formatting wait until final output.
#[derive(Clone, Copy)]
struct RenderWorldSample(myth::renderer::graph::core::RdgRenderWorldSnapshot);
impl Serialize for RenderWorldSample {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let w = self.0;
        let mut state = serializer.serialize_struct("RenderWorldSample", 15)?;
        state.serialize_field("scene_id", &w.scene_id())?;
        state.serialize_field("revision", &w.revision())?;
        state.serialize_field("mutation_count", &w.mutation_count())?;
        state.serialize_field(
            "hierarchy_dirty_roots_examined",
            &w.hierarchy_dirty_roots_examined(),
        )?;
        state.serialize_field(
            "hierarchy_dirty_parent_links_examined",
            &w.hierarchy_dirty_parent_links_examined(),
        )?;
        state.serialize_field("hierarchy_nodes_visited", &w.hierarchy_nodes_visited())?;
        state.serialize_field("hierarchy_nodes_updated", &w.hierarchy_nodes_updated())?;
        state.serialize_field("hierarchy_full_traversal", &w.hierarchy_full_traversal())?;
        state.serialize_field("render_item_count", &w.render_item_count())?;
        state.serialize_field("render_items_examined", &w.render_items_examined())?;
        state.serialize_field("render_items_updated", &w.render_items_updated())?;
        state.serialize_field("render_items_reused", &w.render_items_reused())?;
        state.serialize_field("render_items_rebuilt", &w.render_items_rebuilt())?;
        state.serialize_field("gpu_members_rebuilt", &w.gpu_members_rebuilt())?;
        state.serialize_field(
            "rebuild_reason",
            &w.rebuild_reason().map(|reason| format!("{reason:?}")),
        )?;
        state.end()
    }
}

#[derive(Serialize)]
struct GpuSample {
    renderer_frame: u64,
    observed_at_ms: f64,
    sample_lag: u64,
    gpu_total_ms: f64,
    upload_prefix_ms: f64,
    passes_ms: Vec<(&'static str, f64)>,
    dropped_samples: u64,
    map_errors: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum Section {
    CoreStep,
    WorldSync,
    ViewQueue,
    UiLayout,
    SourceAfterAnimation,
    PreviewRender,
    SourceWorldPublish,
    SourceFxBuild,
    NativeModelFx,
    SourceUiPrepare,
    DoodadGatePrepare,
    DoodadPosePublish,
    WorldSourceSync,
    SourceSoundGather,
    SourceLightingSync,
    SourceBodyVisibility,
    SourceTerrainPublish,
    UiBindings,
    StockUiTick,
    StockUiRebuild,
}
const SECTION_NAMES: [&str; 20] = [
    "core_step",
    "world_sync",
    "view_queue",
    "ui_layout",
    "source_after_animation",
    "preview_render",
    "source_world_publish",
    "source_fx_build",
    "native_model_fx",
    "source_ui_prepare",
    "doodad_gate_prepare",
    "doodad_pose_publish",
    "world_source_sync",
    "source_sound_gather",
    "source_lighting_sync",
    "source_body_visibility",
    "source_terrain_publish",
    "ui_bindings",
    "stock_ui_tick",
    "stock_ui_rebuild",
];

pub(crate) struct SectionGuard {
    section: Section,
    started: Instant,
}
pub(crate) fn section(section: Section) -> Option<SectionGuard> {
    enabled().then(|| SectionGuard {
        section,
        started: Instant::now(),
    })
}
impl Drop for SectionGuard {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed().as_secs_f64() * 1000.;
        record(|m| {
            if let Some(frame) = &mut m.pending {
                frame.sections_ms[self.section as usize] += elapsed;
            }
        });
    }
}

/// Collection is timed separately; sorting/serialization happens after sampling.
fn record(f: impl FnOnce(&mut Metrics)) {
    METRICS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(m) = slot.as_mut().filter(|m| !m.done) {
            let started = Instant::now();
            f(m);
            m.observer_collect_ms += started.elapsed().as_secs_f64() * 1000.;
        }
    });
}

pub(super) fn initialize(launch_offset_ms: u128, engine: &Engine) {
    #[cfg(not(target_arch = "wasm32"))]
    let config = std::env::var_os("MYTH_SURVIVORS_PERF_OUT").and_then(|p| {
        let path = std::path::PathBuf::from(p);
        path.is_absolute().then(|| {
            let seconds = std::env::var("MYTH_SURVIVORS_PERF_SECONDS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(30.0);
            (path, seconds)
        })
    });
    #[cfg(target_arch = "wasm32")]
    let config = web_sys::window().and_then(|w| {
        let query = web_sys::UrlSearchParams::new_with_str(&w.location().search().ok()?).ok()?;
        (query.get("perf").as_deref() == Some("1")).then(|| {
            let seconds = query
                .get("perf_seconds")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(30.0);
            ((), seconds)
        })
    });
    let Some((output, seconds)) = config else {
        return;
    };
    let now = Instant::now();
    METRICS.with(|slot| {
        *slot.borrow_mut() = Some(Metrics {
            started: now,
            launch_offset_ms: launch_offset_ms as f64,
            duration_seconds: if seconds.is_finite() {
                seconds.clamp(1.0, 120.0)
            } else {
                30.0
            },
            #[cfg(not(target_arch = "wasm32"))]
            output,
            physical_size: engine.size(),
            vsync: engine.renderer.settings().vsync,
            render_path: format!("{:?}", engine.renderer.settings().path),
            adapter: engine
                .renderer
                .wgpu_ctx()
                .and_then(|ctx| ctx.adapter_info())
                .map(|info| {
                    json!({
                        "name": info.name, "backend": format!("{:?}", info.backend),
                        "driver": info.driver, "driver_info": info.driver_info,
                        "device_type": format!("{:?}", info.device_type),
                    })
                }),
            previous_update: None,
            frame_started: None,
            pending: None,
            frames: Vec::new(),
            discarded: 0,
            requested_ms: None,
            ready_ms: None,
            presented_ms: None,
            eager_region: false,
            measurement_completed: false,
            observer_collect_ms: 0.,
            observer_publish_ms: 0.,
            gpu_supported: None,
            gpu_sampling: false,
            gpu_samples: Vec::new(),
            last_gpu_frame: None,
            discarded_gpu_samples: 0,
            rdg_phase_names: Vec::new(),
            rdg_detail_names: Vec::new(),
            done: false,
            timed_out: false,
        })
    });
    #[cfg(target_arch = "wasm32")]
    let _ = output;
}

/// Called after real video settings apply. Eager preparation is not a map request.
pub(super) fn configured(engine: &mut Engine, eager_region: bool) {
    if !enabled() {
        return;
    }
    record(|m| {
        m.vsync = engine.renderer.settings().vsync;
        m.eager_region = eager_region;
        #[cfg(feature = "performance")]
        {
            use myth::renderer::graph::core::{RdgDetailPhase, RdgFramePhase};
            m.gpu_supported = Some(engine.renderer.rdg_gpu_timings_supported());
            #[cfg(not(target_arch = "wasm32"))]
            {
                m.gpu_sampling = m.gpu_supported == Some(true)
                    && engine.renderer.set_rdg_gpu_timing_sample_interval(1);
            }
            #[cfg(target_arch = "wasm32")]
            {
                engine.renderer.set_rdg_gpu_timing_sample_interval(0);
                m.gpu_sampling = false;
            }
            m.rdg_phase_names = RdgFramePhase::ALL
                .iter()
                .map(|p| format!("{p:?}"))
                .collect();
            m.rdg_detail_names = RdgDetailPhase::ALL
                .iter()
                .map(|p| format!("{p:?}"))
                .collect();
        }
    });
}

pub(super) fn enabled() -> bool {
    METRICS.with(|m| m.borrow().as_ref().is_some_and(|m| !m.done))
}

pub(super) struct Guard {
    started: Instant,
    render: bool,
}
pub(super) fn update(phase: Phase, loading: bool, size: (u32, u32), focused: bool) -> Guard {
    let now = Instant::now();
    record(|m| {
        let interval_ms = m
            .previous_update
            .replace(now)
            .map(|old| now.duration_since(old).as_secs_f64() * 1000.0);
        m.frame_started = Some(now);
        m.physical_size = size;
        m.pending = Some(Frame {
            at_ms: m.elapsed_ms(),
            interval_ms,
            game_update_ms: 0.0,
            update_to_render_ms: 0.0,
            render_ms: 0.0,
            phase: match phase {
                Phase::Menu => "Menu",
                Phase::Playing => "Playing",
                Phase::LevelUp => "LevelUp",
                Phase::EquipmentChoice => "EquipmentChoice",
                Phase::Paused => "Paused",
                Phase::Won => "Won",
                Phase::Lost => "Lost",
            },
            loading,
            focused,
            presented: false,
            renderer_frame: None,
            vsync: m.vsync,
            sections_ms: [0.; 20],
            rdg_cpu_phase_ms: Vec::new(),
            rdg_cpu_detail_ms: Vec::new(),
            render_world: None,
            mesh_submissions: None,
            mesh_cohorts: None,
            scene_update: None,
        });
    });
    Guard {
        started: now,
        render: false,
    }
}
pub(super) fn render() -> Guard {
    let now = Instant::now();
    record(|m| {
        if let (Some(frame), Some(started)) = (m.pending.as_mut(), m.frame_started) {
            frame.update_to_render_ms = now.duration_since(started).as_secs_f64() * 1000.0;
        }
    });
    Guard {
        started: now,
        render: true,
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        let elapsed_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        record(|m| {
            if let Some(frame) = m.pending.as_mut() {
                if self.render {
                    frame.render_ms = elapsed_ms;
                } else {
                    frame.game_update_ms = elapsed_ms;
                }
            }
            if self.render {
                if let Some(frame) = m.pending.take() {
                    if m.frames.len() < MAX_FRAMES {
                        m.frames.push(frame);
                    } else {
                        m.discarded += 1;
                    }
                }
            }
        });
    }
}

pub(super) fn map_requested() {
    record(|m| {
        if m.requested_ms.is_none() {
            m.requested_ms = Some(m.elapsed_ms());
            m.eager_region = false;
        }
    });
}
pub(super) fn map_ready() {
    record(|m| {
        if m.ready_ms.is_none() {
            m.ready_ms = Some(m.elapsed_ms());
        }
    });
}
pub(super) fn presented(engine: &mut Engine, playing: bool, loading: bool) {
    if !enabled() {
        #[cfg(feature = "performance")]
        METRICS.with(|slot| {
            if let Some(m) = slot.borrow_mut().as_mut().filter(|m| m.gpu_sampling) {
                engine.renderer.set_rdg_gpu_timing_sample_interval(0);
                m.gpu_sampling = false;
            }
        });
        return;
    }
    let diagnostic = engine.renderer.latest_rdg_diagnostics();
    let presented = diagnostic.is_some_and(|d| d.presented());
    let mut first_present = false;
    record(|m| {
        m.vsync = engine.renderer.settings().vsync;
        if let Some(frame) = &mut m.pending {
            frame.presented = presented;
            frame.vsync = m.vsync;
            frame.renderer_frame = diagnostic.and_then(|d| d.renderer_frame());
            frame.render_world = diagnostic.map(|d| RenderWorldSample(d.render_world()));
            #[cfg(feature = "performance")]
            if let Some(d) = diagnostic {
                use myth::renderer::graph::core::{RdgDetailPhase, RdgFramePhase};
                frame.scene_update = engine
                    .scene_manager
                    .active_scene()
                    .and_then(|scene| scene.latest_scene_update_timings())
                    .map(|sample| SceneUpdateSample {
                        sections_ms: sample.elapsed_ns.map(|ns| ns as f64 / 1_000_000.),
                        behavior_instances: sample.behavior_instances,
                        behavior_classes_sampled: sample.behavior_classes_sampled,
                        behavior_classes: sample
                            .behavior_classes
                            .iter()
                            .filter(|class| class.calls != 0)
                            .map(|class| BehaviorClassSample {
                                name: class.name,
                                calls: class.calls,
                                elapsed_ms: class.elapsed_ns as f64 / 1_000_000.,
                            })
                            .collect(),
                    });
                let cohorts = d.mesh_cohorts();
                if cohorts.sampled {
                    frame.mesh_cohorts = Some(MeshCohortsSample {
                        sampled: cohorts.sampled,
                        visible_items: cohorts.visible_items,
                        custom_items: cohorts.custom_items,
                        skinned_items: cohorts.skinned_items,
                        transparent_items: cohorts.transparent_items,
                        rigid_opaque_items: cohorts.rigid_opaque_items,
                        unavailable_materials: cohorts.unavailable_materials,
                        unique_geometries: cohorts.unique_geometries,
                        unique_materials: cohorts.unique_materials,
                        exact_cohorts: cohorts.exact_cohorts,
                        optimistic_cohorts: cohorts.optimistic_cohorts,
                        exact_repeated_items: cohorts.exact_repeated_items,
                        optimistic_repeated_items: cohorts.optimistic_repeated_items,
                        largest_optimistic_cohorts: cohorts.largest_optimistic_cohorts,
                    });
                }
                let draws = d.mesh_submissions();
                frame.mesh_submissions = Some(MeshSubmissionsSample {
                    cpu_indexed_draws: draws.cpu_indexed_draws,
                    cpu_nonindexed_draws: draws.cpu_nonindexed_draws,
                    gpu_indexed_indirect_draws: draws.gpu_indexed_indirect_draws,
                    pipeline_sets: draws.pipeline_sets,
                    material_bind_group_sets: draws.material_bind_group_sets,
                    object_bind_group_sets: draws.object_bind_group_sets,
                    vertex_buffer_sets: draws.vertex_buffer_sets,
                    index_buffer_sets: draws.index_buffer_sets,
                });
                frame.rdg_cpu_phase_ms = RdgFramePhase::ALL
                    .iter()
                    .map(|&p| d.phase_elapsed_ns(p) as f64 / 1_000_000.)
                    .collect();
                frame.rdg_cpu_detail_ms = RdgDetailPhase::ALL
                    .iter()
                    .map(|&p| d.detail_elapsed_ns(p) as f64 / 1_000_000.)
                    .collect();
            }
        }
        #[cfg(all(feature = "performance", not(target_arch = "wasm32")))]
        if let Some(sample) = engine.renderer.latest_rdg_gpu_timings().filter(|s| {
            m.last_gpu_frame
                .is_none_or(|last| s.renderer_frame() > last)
        }) {
            m.last_gpu_frame = Some(sample.renderer_frame());
            if m.gpu_samples.len() < MAX_FRAMES {
                m.gpu_samples.push(GpuSample {
                    renderer_frame: sample.renderer_frame(),
                    observed_at_ms: m.elapsed_ms(),
                    sample_lag: sample.sample_lag(),
                    gpu_total_ms: sample.gpu_total_ms(),
                    upload_prefix_ms: sample.upload_prefix_ms(),
                    passes_ms: sample
                        .passes()
                        .iter()
                        .map(|p| (p.name(), p.duration_ms()))
                        .collect(),
                    dropped_samples: sample.dropped_samples(),
                    map_errors: sample.map_errors(),
                });
            } else {
                m.discarded_gpu_samples += 1;
            }
        }
        if presented
            && playing
            && !loading
            && (m.ready_ms.is_some() || m.eager_region)
            && m.presented_ms.is_none()
        {
            m.presented_ms = Some(m.elapsed_ms());
            first_present = true;
        }
    });
    if first_present {
        let started = Instant::now();
        let status = METRICS.with(|slot| {
            let slot = slot.borrow();
            let m = slot.as_ref().expect("enabled metrics");
            json!({"schema":2,"done":false,"status_only":true,
                "first_world_present_ms":m.presented_ms,"map_requested_ms":m.requested_ms,
                "map_ready_ms":m.ready_ms,"vsync":m.vsync,"elapsed_ms":m.elapsed_ms()})
        });
        publish(&status);
        record(|m| m.observer_publish_ms += started.elapsed().as_secs_f64() * 1000.);
    }
}

/// Native auto-exit is opt-in and starts its sample window only after the world presents.
/// A missing ready world stops measurement 120 seconds after entry was requested.
pub(super) fn should_exit(actual_exit: bool) -> bool {
    let result = METRICS.with(|slot| {
        let mut slot = slot.borrow_mut();
        let m = slot.as_mut()?;
        let elapsed = m.elapsed_ms();
        let deadline = m
            .presented_ms
            .is_some_and(|start| elapsed - start >= m.duration_seconds * 1000.0);
        m.timed_out = m.presented_ms.is_none()
            && m.requested_ms
                .is_some_and(|start| elapsed - start >= 120_000.0);
        if !m.done && (actual_exit || deadline || m.timed_out) {
            m.done = true;
            m.measurement_completed = deadline && !actual_exit && !m.timed_out;
            let report_started = Instant::now();
            let mut report = m.report(true);
            report["observer"]["final_report_build_ms"] =
                json!(report_started.elapsed().as_secs_f64() * 1000.);
            #[cfg(not(target_arch = "wasm32"))]
            {
                if let Some(parent) = m.output.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match serde_json::to_vec_pretty(&report)
                    .and_then(|data| std::fs::write(&m.output, data).map_err(serde_json::Error::io))
                {
                    Ok(()) => println!("runtime_perf_saved={}", m.output.display()),
                    Err(error) => eprintln!("runtime_perf_save_failed={error}"),
                }
            }
            return Some((m.done, Some(report)));
        }
        Some((m.done, None))
    });
    if let Some((done, report)) = result {
        if let Some(report) = report {
            publish(&report);
        }
        #[cfg(not(target_arch = "wasm32"))]
        return actual_exit || done;
        #[cfg(target_arch = "wasm32")]
        let _ = done;
    }
    actual_exit
}

/// A bounded measurement deadline is not the smoke driver's win/restart result.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn measurement_completed() -> bool {
    METRICS.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|m| m.measurement_completed)
    })
}

impl Metrics {
    fn elapsed_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
    fn report(&self, raw: bool) -> Value {
        #[cfg(feature = "performance")]
        let scene_update_names = myth::scene::SceneUpdateTimings::SECTION_NAMES.as_slice();
        #[cfg(not(feature = "performance"))]
        let scene_update_names: &[&str] = &[];
        let focused: Vec<_> = self
            .frames
            .iter()
            .filter(|f| f.focused && f.presented && f.phase == "Playing" && !f.loading)
            .collect();
        let stable: Vec<_> = focused
            .iter()
            .copied()
            .filter(|f| self.presented_ms.is_some_and(|s| f.at_ms >= s + 2000.0))
            .collect();
        let mut value = json!({
            "schema":2,"done":self.done,"startup_timed_out":self.timed_out,"measurement_completed":self.measurement_completed,"phase":self.frames.last().map(|f|f.phase),
            "elapsed_ms":self.elapsed_ms(),"launch_offset_ms":self.launch_offset_ms,
            "physical_size":{"width":self.physical_size.0,"height":self.physical_size.1},
            "render_path":self.render_path,"adapter":self.adapter,"vsync":self.vsync,"sample_seconds_after_present":self.duration_seconds,
            "map_requested_ms":self.requested_ms,"map_ready_ms":self.ready_ms,"first_world_present_ms":self.presented_ms,
            "entry_to_present_ms":self.requested_ms.zip(self.presented_ms).map(|(a,b)|b-a),
            "entry_mode":if self.eager_region {"eager_prepared"} else {"dynamic_entry"},
            "section_names":SECTION_NAMES,"rdg_phase_names":self.rdg_phase_names,"rdg_detail_names":self.rdg_detail_names,
            "scene_update_section_names":scene_update_names,
            "frames":self.frames.len(),"discarded_frames":self.discarded,
            "unfocused_frames":self.frames.iter().filter(|f|!f.focused).count(),
            "playing":summary(&focused),"stable_playing_after_2s":summary(&stable),
            "scope":"Independent update intervals; update-to-render includes engine update. Presented marks surface API presentation, not GPU/compositor completion. Focused Playing samples exclude pause/menus. The first six CPU sections are non-overlapping subsets, not the entire Engine update. Sections 6-9 and 13 are children of source_after_animation; sections 10-12 are children of world_sync; sections 14-16 are children of world_source_sync; sections 17-19 are children of view_queue. scene_update sections are consecutive stages inside Engine scene update, already included in update_to_render. Do not sum children with parents or assume they cover the whole parent. interval_ms ends at this update start and therefore describes the preceding frame plus scheduling delay.",
            "observer":{"collect_ms":self.observer_collect_ms,"first_present_publish_ms":self.observer_publish_ms,"summary_schedule":"One lightweight first-present status; final summary after measurement stops. No per-second sorting/report serialization. Collection/timer overhead remains in wall intervals; collect_ms covers recorder bookkeeping, not every timer read."},
            "performance_feature":cfg!(feature="performance"),
            "gpu_supported":self.gpu_supported,"gpu_sampling_enabled":self.gpu_sampling,"last_gpu_renderer_frame":self.last_gpu_frame,
            "gpu_ms":if self.gpu_supported==Some(true) && !self.gpu_samples.is_empty() {Some(gpu_summary(&self.gpu_samples,&stable))} else {None},
            "discarded_gpu_samples":self.discarded_gpu_samples,
            "gpu_note":if cfg!(target_arch="wasm32") {"Web performance feature collects CPU RDG diagnostics only. GPU timestamp sampling is disabled and gpu_ms is null; gpu_supported reports device capability, not sampling activity."} else {"Performance feature only. Asynchronous samples are deduplicated by renderer_frame and summary is matched to stable main-surface frames; missing samples are explicit. Total covers unified encoder staging prefix and live RDG passes, excludes queue uploads outside it and later readback. Preview attempts may appear in raw samples and are not summed into main-surface GPU time. No GPU wait is added; gpu_ms is null when no GPU samples were collected."},
            "draw_calls":null,"draw_call_note":"RDG pass/submission counts are not drawcall counts. No full-frame drawcall counter is provided by this bridge."
            ,"capture_policy":"Automatic smoke PNG/readback requests are skipped while this observer is active; gameplay, input driver and fixed steps are unchanged."
        });
        if raw {
            value["raw_frames"] = json!(&self.frames);
            value["raw_gpu_samples"] = json!(&self.gpu_samples);
        }
        value
    }
}
fn distribution(mut values: Vec<f64>, fps: bool) -> Value {
    values.retain(|v| v.is_finite() && *v > 0.0);
    values.sort_unstable_by(f64::total_cmp);
    if values.is_empty() {
        return json!({"samples":0});
    }
    let q = |p: f64| values[((values.len() - 1) as f64 * p).round() as usize];
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let mut result = json!({"samples":values.len(),"mean":mean,"median":q(0.5),"p95":q(0.95),"p99":q(0.99),"max":values.last()});
    if fps {
        result["mean_fps"] = json!(1000.0 / mean);
        result["median_fps"] = json!(1000.0 / q(0.5));
        result["max_fps"] = json!(1000.0 / values[0]);
    }
    result
}
fn summary(frames: &[&Frame]) -> Value {
    json!({"interval_ms":distribution(frames.iter().filter_map(|f|f.interval_ms).collect(), true),
        "game_update_ms":distribution(frames.iter().map(|f|f.game_update_ms).collect(), false),
        "update_to_render_ms":distribution(frames.iter().map(|f|f.update_to_render_ms).collect(), false),
        "render_cpu_ms":distribution(frames.iter().map(|f|f.render_ms).collect(), false),
        "sections_ms":SECTION_NAMES.iter().enumerate().map(|(i,name)|((*name).to_owned(),distribution(frames.iter().map(|f|f.sections_ms[i]).collect(),false))).collect::<serde_json::Map<_,_>>()})
}

fn gpu_summary(samples: &[GpuSample], frames: &[&Frame]) -> Value {
    let serials: std::collections::BTreeSet<_> =
        frames.iter().filter_map(|f| f.renderer_frame).collect();
    let matched: Vec<_> = samples
        .iter()
        .filter(|s| serials.contains(&s.renderer_frame))
        .collect();
    json!({"main_surface_frames":serials.len(),"matched_samples":matched.len(),
        "missing_main_surface_samples":serials.len().saturating_sub(matched.len()),
        "gpu_total_ms":distribution(matched.iter().map(|s|s.gpu_total_ms).collect(),false),
        "upload_prefix_ms":distribution(matched.iter().map(|s|s.upload_prefix_ms).collect(),false),
        "last_dropped_samples":samples.last().map(|s|s.dropped_samples),
        "last_map_errors":samples.last().map(|s|s.map_errors)})
}
fn publish(report: &Value) {
    #[cfg(not(target_arch = "wasm32"))]
    println!("runtime_perf={report}");
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast, JsValue};
        if let Some(window) = web_sys::window() {
            if let Ok(callback) = js_sys::Reflect::get(&window, &"__myth_survivors_perf".into()) {
                if let Some(callback) = callback.dyn_ref::<js_sys::Function>() {
                    let _ = callback.call1(&JsValue::NULL, &JsValue::from_str(&report.to_string()));
                }
            }
        }
    }
}
