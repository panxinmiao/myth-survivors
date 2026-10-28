//! Presentation-only movable tally and permanent boss-loot notifications.
//! Locale labels come from the extracted original client; durations/layout are
//! explicitly Myth adaptations. Rewards enter only through core GearLooted events.
use super::{texts::original as tr, GOLD, MUTED, PAPER};
use myth::egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{fs, io::Write};
use survivors_core::{Event, GearId, Phase, Snapshot};

const TOAST_SECONDS: f32 = 6.;
const MAX_TOASTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Position([f32; 2]);
impl Position {
    fn from_rect(rect: Rect, safe: Rect) -> Self {
        let travel = (safe.size() - rect.size()).max(Vec2::ZERO);
        let offset = rect.min - safe.min;
        Self([
            if travel.x > 0. {
                (offset.x / travel.x).clamp(0., 1.)
            } else {
                0.
            },
            if travel.y > 0. {
                (offset.y / travel.y).clamp(0., 1.)
            } else {
                0.
            },
        ])
    }
    fn place(self, safe: Rect, size: Vec2) -> Rect {
        let size = size.min(safe.size());
        let travel = (safe.size() - size).max(Vec2::ZERO);
        Rect::from_min_size(safe.min + travel * Vec2::new(self.0[0], self.0[1]), size)
    }
}

#[derive(Clone, Debug)]
struct Toast {
    id: GearId,
    is_new: bool,
    age: f32,
}

#[derive(Default)]
pub struct BattlefieldHud {
    position: Option<Position>,
    path: Option<PathBuf>,
    dirty: bool,
    drag_offset: Option<Vec2>,
    input_frame: Option<u64>,
    run_id: Option<u64>,
    active: Vec<Toast>,
    queued: VecDeque<Toast>,
    admitted: u64,
    last_rect: Option<Rect>,
}

impl BattlefieldHud {
    pub fn configure_profile(&mut self, profile: &Path) -> Result<(), String> {
        let path = profile.join("hud-layout.json");
        self.position = read_position(&path)?;
        self.path = Some(path);
        self.dirty = false;
        Ok(())
    }

    /// Call once after completed layout, never from an egui layout closure.
    pub fn persist(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.dirty) {
            return Ok(());
        }
        let Some(path) = &self.path else {
            return Ok(());
        };
        let Some(position) = self.position else {
            return Ok(());
        };
        #[cfg(target_arch = "wasm32")]
        let _writer =
            crate::profile::browser_storage::writer(path).map_err(|error| error.to_string())?;
        // A corrupt/future-version file is preserved even if it changed after startup.
        read_position(path)?;
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "format":"myth-survivors-hud-layout", "version":1, "tally":position.0
        }))
        .map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        if path.exists() {
            atomic_write(
                &path.with_extension("json.bak"),
                &fs::read(path).map_err(|e| e.to_string())?,
            )?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        return atomic_write(path, &bytes);
        #[cfg(target_arch = "wasm32")]
        crate::profile::browser_storage::replace(path, &bytes).map_err(|error| error.to_string())
    }

    /// This is an event consumer, not a reward/collection authority. Core event
    /// draining happens once outside layout; repeated paint cannot create toasts.
    pub fn observe(&mut self, state: &Snapshot, events: &[Event], dt: f32) {
        if self.run_id != Some(state.run_id) {
            self.run_id = Some(state.run_id);
            self.active.clear();
            self.queued.clear();
            self.admitted = 0;
            self.drag_offset = None;
        }
        if state.phase != Phase::Playing {
            self.drag_offset = None;
        }
        if matches!(state.phase, Phase::Playing | Phase::Won | Phase::Lost) {
            let dt = if dt.is_finite() {
                dt.clamp(0., 0.25)
            } else {
                0.
            };
            for toast in &mut self.active {
                toast.age += dt;
            }
            self.active.retain(|toast| toast.age < TOAST_SECONDS);
        }
        if state.phase == Phase::Menu {
            self.active.clear();
            self.queued.clear();
            return;
        }
        for event in events {
            if let Event::GearLooted { id, is_new } = event {
                self.queued.push_back(Toast {
                    id: *id,
                    is_new: *is_new,
                    age: 0.,
                });
                self.admitted += 1;
            }
        }
        while self.active.len() < MAX_TOASTS {
            let Some(toast) = self.queued.pop_front() else {
                break;
            };
            self.active.push(toast);
        }
    }

    pub fn draw_tally(&mut self, ui: &mut egui::Ui, state: &Snapshot, s: f32) -> Rect {
        let screen = ui.ctx().content_rect();
        let safe = screen.shrink(8. * s);
        let size = Vec2::new(340., 32.) * s;
        let default = Rect::from_min_size(
            Pos2::new(screen.right() - 560. * s, screen.top() + 88. * s),
            size,
        );
        let mut rect = self
            .position
            .unwrap_or_else(|| Position::from_rect(default, safe))
            .place(safe, size);
        let response = ui.interact(rect, egui::Id::new("battlefield-tally-drag"), Sense::drag());
        let frame = ui.ctx().cumulative_frame_nr();
        if self.input_frame != Some(frame) {
            self.input_frame = Some(frame);
            // Native input can deliver press/move/release between two renders.
            // egui deliberately does not classify that batch as a drag, and
            // primary_down() is already false. Consume the ordered events so
            // the release's final position is applied before dropping capture.
            for event in ui.input(|i| i.raw.events.clone()) {
                match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } if ui.is_enabled()
                        && rect.contains(pos)
                        && ui
                            .ctx()
                            .layer_id_at(pos)
                            .is_none_or(|layer| layer == ui.layer_id()) =>
                    {
                        self.drag_offset = Some(pos - rect.min);
                    }
                    egui::Event::PointerMoved(pos) => {
                        self.move_tally_pointer(pos, &mut rect, safe);
                    }
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        self.move_tally_pointer(pos, &mut rect, safe);
                        if self.drag_offset.take().is_some() {
                            self.dirty = true;
                        }
                    }
                    egui::Event::PointerGone | egui::Event::WindowFocused(false) => {
                        self.dirty |= self.drag_offset.take().is_some();
                    }
                    _ => {}
                }
            }
        }
        self.last_rect = Some(rect);
        let p = ui.painter();
        p.rect_filled(
            rect,
            4. * s,
            Color32::from_black_alpha(if response.hovered() || self.drag_offset.is_some() {
                185
            } else {
                135
            }),
        );
        if response.hovered() || self.drag_offset.is_some() {
            p.rect_stroke(
                rect,
                4. * s,
                Stroke::new(s, MUTED.gamma_multiply(0.65)),
                egui::StrokeKind::Inside,
            );
        }
        let label = format!(
            "{} {}   {} {}   宝箱 {}",
            tr("hud.kills"),
            state.kills,
            tr("hud.gold"),
            state.loot.gold,
            state.loot.cache_cost
        );
        let width = p
            .layout_no_wrap(label.clone(), FontId::proportional(16. * s), GOLD)
            .size()
            .x;
        let font_size = 16. * s * ((rect.width() - 18. * s) / width.max(1.)).min(1.);
        p.text(
            rect.center() + Vec2::splat(s),
            Align2::CENTER_CENTER,
            &label,
            FontId::proportional(font_size),
            Color32::BLACK,
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(font_size),
            GOLD,
        );
        response.on_hover_text("按住左键拖动信息面板");
        // Once UI owns a drag, every position remains blocked to world camera
        // and target clicks until release, including motion outside the panel.
        if self.drag_offset.is_some() {
            screen
        } else {
            rect
        }
    }

    fn move_tally_pointer(&mut self, pointer: Pos2, rect: &mut Rect, safe: Rect) {
        if let Some(offset) = self.drag_offset.filter(|_| pointer.is_finite()) {
            let requested = Rect::from_min_size(pointer - offset, rect.size());
            let position = Position::from_rect(requested, safe);
            *rect = position.place(safe, rect.size());
            self.position = Some(position);
        }
    }

    pub fn draw_toasts(
        &self,
        ctx: &egui::Context,
        state: &Snapshot,
        armory: &crate::ui::armory_ui::ArmoryUi,
    ) {
        if !matches!(state.phase, Phase::Playing | Phase::Won | Phase::Lost) {
            return;
        }
        let screen = ctx.content_rect();
        let s = (screen.width() / 1600.)
            .min(screen.height() / 900.)
            .clamp(0.55, 2.5);
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("permanent-loot-toasts"),
        ));
        for (index, toast) in self.active.iter().enumerate() {
            let enter = (toast.age / 0.22).clamp(0., 1.);
            let eased = 1. - (1. - enter).powi(3);
            let alpha = eased * ((TOAST_SECONDS - toast.age) / 0.65).clamp(0., 1.);
            let rect = Rect::from_min_size(
                Pos2::new(
                    screen.right() - (326. - (1. - eased) * 28.) * s,
                    screen.top() + (245. + index as f32 * 92.) * s,
                ),
                Vec2::new(310., 82.) * s,
            );
            let p = p.with_clip_rect(screen);
            p.rect_filled(
                rect,
                5. * s,
                Color32::from_rgba_unmultiplied(15, 12, 7, (235. * alpha) as u8),
            );
            let quality = gear_color(toast.id.quality());
            p.rect_stroke(
                rect,
                5. * s,
                Stroke::new(s, GOLD.gamma_multiply(alpha * 0.7)),
                egui::StrokeKind::Inside,
            );
            let icon =
                Rect::from_min_size(rect.min + Vec2::new(13., 18.) * s, Vec2::splat(46. * s));
            armory.gear_icon_tinted(&p, toast.id, icon, Color32::WHITE.gamma_multiply(alpha));
            p.rect_stroke(
                icon.expand(s),
                3. * s,
                Stroke::new(s, quality.gamma_multiply(alpha)),
                egui::StrokeKind::Outside,
            );
            let label_x = icon.right() + 12. * s;
            for (y, text, size, color) in [
                (13., tr("hud.loot").to_owned(), 12., MUTED),
                (31., toast.id.display_name_zh(), 17., quality),
                (
                    55.,
                    if toast.is_new {
                        tr("hud.new_in_collection")
                    } else {
                        tr("hud.already_collected")
                    }
                    .to_owned(),
                    13.,
                    if toast.is_new {
                        Color32::from_rgb(80, 255, 100)
                    } else {
                        PAPER
                    },
                ),
            ] {
                let width = p
                    .layout_no_wrap(text.clone(), FontId::proportional(size * s), color)
                    .size()
                    .x;
                let font_size =
                    size * s * ((rect.right() - label_x - 10. * s) / width.max(1.)).min(1.);
                p.text(
                    Pos2::new(label_x, rect.top() + y * s),
                    Align2::LEFT_TOP,
                    text,
                    FontId::proportional(font_size),
                    color.gamma_multiply(alpha),
                );
            }
        }
    }

    pub fn evidence(&self) -> serde_json::Value {
        serde_json::json!({"tally_rect":self.last_rect.map(|r|[r.min.x,r.min.y,r.max.x,r.max.y]),
            "tally_normalized":self.position.map(|p|p.0),"tally_dragging":self.drag_offset.is_some(),
            "loot_admitted":self.admitted,"loot_queued":self.queued.len(),
            "loot_active":self.active.iter().map(|t|serde_json::json!({"id":t.id.raw(),"new":t.is_new,"age":t.age})).collect::<Vec<_>>()})
    }
}

fn gear_color(quality: u8) -> Color32 {
    match quality {
        1 => Color32::from_rgb(30, 255, 0),
        2 => Color32::from_rgb(0, 112, 221),
        3 | 5 => Color32::from_rgb(163, 53, 238),
        4 => Color32::from_rgb(255, 128, 0),
        _ => Color32::WHITE,
    }
}

fn read_position(path: &Path) -> Result<Option<Position>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = {
        match fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
            Ok(metadata) if metadata.len() > 4096 => {
                return Err("HUD 布局文件过大；原文件已保留。".into())
            }
            _ => {}
        }
        fs::read(path).map_err(|error| error.to_string())?
    };
    #[cfg(target_arch = "wasm32")]
    let bytes =
        match crate::profile::browser_storage::read(path).map_err(|error| error.to_string())? {
            Some(bytes) => bytes,
            None => return Ok(None),
        };
    if bytes.len() > 4096 {
        return Err("HUD 布局文件过大；原文件已保留。".into());
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if value["format"] != "myth-survivors-hud-layout" || value["version"] != 1 {
        return Err("未知 HUD 布局版本；原文件已保留。".into());
    }
    let values = value["tally"]
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or("无效 HUD 布局")?;
    let mut position = [0.; 2];
    for (i, v) in values.iter().enumerate() {
        position[i] = v
            .as_f64()
            .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
            .ok_or("无效 HUD 坐标；原文件已保留。")? as f32;
    }
    Ok(Some(Position(position)))
}

#[cfg(not(target_arch = "wasm32"))]
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or("无效 HUD 布局目录")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(
        ".hud-layout-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result.map_err(|e| format!("无法保存 HUD 布局：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized_tally_stays_visible_after_drag_and_resize() {
        for size in [Vec2::new(960., 640.), Vec2::new(2560., 1440.)] {
            let safe = Rect::from_min_size(Pos2::new(8., 8.), size - Vec2::splat(16.));
            for p in [
                Pos2::new(-100., -100.),
                Pos2::new(4000., 4000.),
                Pos2::new(500., 200.),
            ] {
                let requested = Rect::from_min_size(p, Vec2::new(340., 32.));
                let stored = Position::from_rect(requested, safe);
                let rect = stored.place(safe, requested.size());
                assert!(safe.contains_rect(rect));
                assert_eq!(Position::from_rect(rect, safe), stored);
            }
        }
    }
    #[test]
    fn loot_events_distinguish_duplicates_pause_and_reset() {
        let mut hud = BattlefieldHud::default();
        let mut state = survivors_core::Simulation::new(19).snapshot();
        state.phase = Phase::Playing;
        let id = GearId::ALL[0];
        hud.observe(
            &state,
            &[
                Event::GearLooted { id, is_new: true },
                Event::GearGranted { id },
                Event::GearLooted { id, is_new: false },
            ],
            0.,
        );
        assert_eq!(hud.active.len(), 2);
        assert!(hud.active[0].is_new);
        assert!(!hud.active[1].is_new);
        state.phase = Phase::Paused;
        hud.observe(&state, &[], 1.);
        assert_eq!(hud.active[0].age, 0.);
        state.phase = Phase::Playing;
        for _ in 0..25 {
            hud.observe(&state, &[], 0.25);
        }
        assert!(hud.active.is_empty());
        assert_eq!(hud.admitted, 2);
        hud.observe(&state, &[Event::GearLooted { id, is_new: false }], 0.);
        state.run_id += 1;
        hud.observe(&state, &[], 0.);
        assert!(hud.active.is_empty());
    }
    #[test]
    fn tally_drag_captures_world_region_and_marks_one_persist_after_release() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let state = survivors_core::Simulation::new(7).snapshot();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 800.));
        let mut hud = BattlefieldHud::default();
        let mut frame = 0;
        let mut draw = |hud: &mut BattlefieldHud, events: Vec<egui::Event>| {
            frame += 1;
            let mut region = Rect::NOTHING;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ui| {
                    region = hud.draw_tally(ui, &state, 1.);
                },
            );
            region
        };
        draw(&mut hud, vec![]);
        draw(&mut hud, vec![]);
        let initial = hud.last_rect.unwrap();
        let origin = initial.center();
        draw(&mut hud, vec![egui::Event::PointerMoved(origin)]);
        draw(
            &mut hud,
            vec![egui::Event::PointerButton {
                pos: origin,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let target = Pos2::new(70., 720.);
        let region = draw(&mut hud, vec![egui::Event::PointerMoved(target)]);
        assert_eq!(region, screen, "UI owns the pointer until release");
        assert_ne!(hud.last_rect.unwrap(), initial);
        assert!(screen.contains_rect(hud.last_rect.unwrap()));
        draw(
            &mut hud,
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(hud.dirty);
        assert!(hud.drag_offset.is_none());
        let after = hud.last_rect;
        hud.dirty = false;
        draw(&mut hud, vec![]);
        assert_eq!(hud.last_rect, after);
        assert!(
            !hud.dirty,
            "idle repaint cannot schedule another disk write"
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn hud_layout_persistence_preserves_corruption() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/battlefield-feedback/hud-tests")
            .join(format!("myth-hud-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut hud = BattlefieldHud::default();
        hud.configure_profile(&dir).unwrap();
        hud.position = Some(Position([0.25, 0.75]));
        hud.dirty = true;
        hud.persist().unwrap();
        let mut loaded = BattlefieldHud::default();
        loaded.configure_profile(&dir).unwrap();
        assert_eq!(loaded.position, hud.position);
        let path = dir.join("hud-layout.json");
        fs::write(&path, b"corrupt").unwrap();
        hud.dirty = true;
        assert!(hud.persist().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"corrupt");
        fs::remove_file(path).unwrap();
        let _ = fs::remove_file(dir.join("hud-layout.json.bak"));
        fs::remove_dir(dir).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_batched_press_move_release_commits_final_position_and_persists() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let state = survivors_core::Simulation::new(7).snapshot();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 720.));
        let mut hud = BattlefieldHud::default();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/battlefield-feedback/hud-tests")
            .join(format!("myth-hud-batched-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        hud.configure_profile(&dir).unwrap();
        let mut frame = 0;
        let mut draw = |hud: &mut BattlefieldHud, events: Vec<egui::Event>| {
            frame += 1;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ui| {
                    hud.draw_tally(ui, &state, 0.8);
                },
            );
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut hud, vec![]);
        draw(&mut hud, vec![]);
        let initial = hud.last_rect.unwrap();
        let origin = initial.center();
        let target = origin + Vec2::new(-316., 81.);
        draw(
            &mut hud,
            vec![
                egui::Event::PointerMoved(origin),
                button(origin, true),
                egui::Event::PointerMoved(target),
                button(target, false),
            ],
        );
        let moved = hud.last_rect.unwrap();
        assert!((moved.min - initial.min - (target - origin)).length() < 0.01);
        assert!(hud.drag_offset.is_none());
        assert!(hud.dirty);
        hud.persist().unwrap();
        assert_eq!(
            read_position(&dir.join("hud-layout.json")).unwrap(),
            hud.position
        );
        draw(&mut hud, vec![]);
        assert_eq!(hud.last_rect, Some(moved));
        assert!(!hud.dirty, "repaint cannot replay the native event batch");

        // The release may also carry the last movement after an earlier frame's
        // press. Its final coordinate must not be lost to primary_down=false.
        let origin = moved.center();
        draw(
            &mut hud,
            vec![egui::Event::PointerMoved(origin), button(origin, true)],
        );
        let target = origin + Vec2::new(-60., 110.);
        draw(
            &mut hud,
            vec![egui::Event::PointerMoved(target), button(target, false)],
        );
        let released = hud.last_rect.unwrap();
        assert!((released.min - moved.min - (target - origin)).length() < 0.01);
        assert!(hud.drag_offset.is_none() && hud.dirty);
        fs::remove_file(dir.join("hud-layout.json")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
