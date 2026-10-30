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
    previous_update: Option<Instant>,
    frame_started: Option<Instant>,
    pending: Option<Frame>,
    frames: Vec<Frame>,
    discarded: usize,
    requested_ms: Option<f64>,
    ready_ms: Option<f64>,
    presented_ms: Option<f64>,
    last_report: Instant,
    force_report: bool,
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
            previous_update: None,
            frame_started: None,
            pending: None,
            frames: Vec::new(),
            discarded: 0,
            requested_ms: None,
            ready_ms: None,
            presented_ms: None,
            last_report: now,
            force_report: true,
            done: false,
            timed_out: false,
        })
    });
    #[cfg(target_arch = "wasm32")]
    let _ = output;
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
    METRICS.with(|slot| {
        if let Some(m) = slot.borrow_mut().as_mut() {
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
            });
        }
    });
    Guard {
        started: now,
        render: false,
    }
}
pub(super) fn render() -> Guard {
    let now = Instant::now();
    METRICS.with(|slot| {
        if let Some(m) = slot.borrow_mut().as_mut() {
            if let (Some(frame), Some(started)) = (m.pending.as_mut(), m.frame_started) {
                frame.update_to_render_ms = now.duration_since(started).as_secs_f64() * 1000.0;
            }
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
        let report = METRICS.with(|slot| {
            let mut slot = slot.borrow_mut();
            let m = slot.as_mut()?;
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
                if m.force_report || m.last_report.elapsed().as_secs_f64() >= 1.0 {
                    m.force_report = false;
                    m.last_report = Instant::now();
                    return Some(m.report(false));
                }
            }
            None
        });
        if let Some(report) = report {
            publish(&report);
        }
    }
}

pub(super) fn map_requested() {
    METRICS.with(|slot| {
        if let Some(m) = slot.borrow_mut().as_mut().filter(|m| !m.done) {
            if m.requested_ms.is_none() {
                m.requested_ms = Some(m.elapsed_ms());
                m.force_report = true;
            }
        }
    });
}
pub(super) fn map_ready() {
    METRICS.with(|slot| {
        if let Some(m) = slot.borrow_mut().as_mut().filter(|m| !m.done) {
            if m.ready_ms.is_none() {
                m.ready_ms = Some(m.elapsed_ms());
                m.force_report = true;
            }
        }
    });
}
pub(super) fn presented(engine: &Engine, playing: bool, loading: bool) {
    if !enabled() {
        return;
    }
    let presented = engine
        .renderer
        .latest_rdg_diagnostics()
        .is_some_and(|d| d.presented());
    METRICS.with(|slot| {
        if let Some(m) = slot.borrow_mut().as_mut() {
            if let Some(frame) = &mut m.pending {
                frame.presented = presented;
            }
            if presented && playing && !loading && m.ready_ms.is_some() && m.presented_ms.is_none()
            {
                m.presented_ms = Some(m.elapsed_ms());
                m.force_report = true;
            }
        }
    });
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
            && m.requested_ms.is_some_and(|start| elapsed - start >= 120_000.0);
        if !m.done && (actual_exit || deadline || m.timed_out) {
            m.done = true;
            let report = m.report(true);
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

impl Metrics {
    fn elapsed_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
    fn report(&self, raw: bool) -> Value {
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
            "schema":1,"done":self.done,"startup_timed_out":self.timed_out,"phase":self.frames.last().map(|f|f.phase),
            "elapsed_ms":self.elapsed_ms(),"launch_offset_ms":self.launch_offset_ms,
            "physical_size":{"width":self.physical_size.0,"height":self.physical_size.1},
            "render_path":self.render_path,"vsync":self.vsync,"sample_seconds_after_present":self.duration_seconds,
            "map_requested_ms":self.requested_ms,"map_ready_ms":self.ready_ms,"first_world_present_ms":self.presented_ms,
            "entry_to_present_ms":self.requested_ms.zip(self.presented_ms).map(|(a,b)|b-a),
            "frames":self.frames.len(),"discarded_frames":self.discarded,
            "unfocused_frames":self.frames.iter().filter(|f|!f.focused).count(),
            "playing":summary(&focused),"stable_playing_after_2s":summary(&stable),
            "scope":"Independent update intervals; update-to-render includes engine update; render is CPU encode/submit. Presented marks surface API presentation, not GPU/compositor completion. Startup is recorded separately; focused Playing samples exclude pause/menus.",
            "gpu_ms":null,"gpu_note":"GPU timestamp sampling is not enabled by this standard-build observer."
        });
        if raw {
            value["raw_frames"] = json!(&self.frames);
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
        "render_cpu_ms":distribution(frames.iter().map(|f|f.render_ms).collect(), false)})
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
