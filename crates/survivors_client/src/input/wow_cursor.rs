//! Original WoW cursor pictures and world context, adapted from pinned benilla
//! `cursor.rs` / `target/cursor_mode.rs`. Windows uses an owned OS cursor on this
//! game's window, so pointer motion does not wait for a rendered game frame.
//! The final egui picture remains a fallback for other platforms or API failure.
#[cfg(windows)]
mod native_windows;
use benilla_formats::Chain;
use myth::{app::Window, egui::egui, prelude::Engine};
use std::{collections::BTreeMap, error::Error, path::Path};
use survivors_core::{GuardianStatus, LootKind, Phase, Snapshot};
use winit::event::WindowEvent;

use crate::presentation::wow_world::{WorldHover, WowWorld};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CursorKind {
    Point,
    Attack,
    UnableAttack,
    Interact,
    UnableInteract,
}
impl CursorKind {
    const ALL: [Self; 5] = [
        Self::Point,
        Self::Attack,
        Self::UnableAttack,
        Self::Interact,
        Self::UnableInteract,
    ];
    fn stem(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Attack => "Attack",
            Self::UnableAttack => "UnableAttack",
            Self::Interact => "Interact",
            Self::UnableInteract => "UnableInteract",
        }
    }
}

/// benilla's visual sword range (10.45 yards), not a spell cast-range limit.
const ATTACK_RANGE_SQ: f32 = 109.2025;
/// Existing Survivors authoritative chest pickup radius. The hint must not
/// promise the generic Vanilla 5.5556-yard interaction that this game lacks.
const CHEST_RANGE: f32 = 3.;

fn classify(snapshot: &Snapshot, hover: Option<WorldHover>) -> CursorKind {
    if snapshot.phase != Phase::Playing || snapshot.hero.hp <= 0. {
        return CursorKind::Point;
    }
    match hover {
        Some(WorldHover::Enemy(id)) => {
            let Some(enemy) = snapshot.enemies.iter().find(|e| e.id == id && e.hp > 0.) else {
                return CursorKind::Point;
            };
            let dormant = snapshot
                .guardians
                .lairs
                .iter()
                .any(|l| l.entity_id == Some(id) && l.status != GuardianStatus::Awake);
            let distance = snapshot.hero.position.distance(enemy.position);
            if dormant || distance * distance > ATTACK_RANGE_SQ {
                CursorKind::UnableAttack
            } else {
                CursorKind::Attack
            }
        }
        Some(WorldHover::Loot(id)) => {
            let Some(loot) = snapshot.loot.pickups.iter().find(|p| p.id == id) else {
                return CursorKind::Point;
            };
            if loot.kind == LootKind::Gold {
                return CursorKind::Point;
            }
            if snapshot.hero.position.distance(loot.position) > CHEST_RANGE
                || (loot.kind == LootKind::Cache && snapshot.loot.gold < snapshot.loot.cache_cost)
            {
                CursorKind::UnableInteract
            } else {
                CursorKind::Interact
            }
        }
        None => CursorKind::Point,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    Native,
    Hidden,
    Software(CursorKind),
}

fn display(
    focused: bool,
    inside: bool,
    dragging: bool,
    kind: CursorKind,
    available: impl Fn(CursorKind) -> bool,
) -> Display {
    if !focused || !inside {
        return Display::Native;
    }
    if dragging {
        return Display::Hidden;
    }
    if available(kind) {
        Display::Software(kind)
    } else if available(CursorKind::Point) {
        Display::Software(CursorKind::Point)
    } else {
        Display::Native
    }
}

pub(crate) struct WowCursor {
    images: BTreeMap<CursorKind, egui::TextureHandle>,
    #[cfg(windows)]
    native: Option<native_windows::NativeCursors>,
    position: Option<[f32; 2]>,
    focused: bool,
    frame_display: Display,
    hovered: Option<WorldHover>,
}
impl WowCursor {
    pub fn new(ctx: &egui::Context, data: &Path, window: &dyn Window) -> Self {
        let mut cursor = Self {
            images: BTreeMap::new(),
            #[cfg(windows)]
            native: None,
            position: None,
            focused: true,
            frame_display: Display::Native,
            hovered: None,
        };
        #[cfg(windows)]
        let mut native_pixels = Vec::new();
        match Chain::open(data) {
            Ok(chain) => {
                for kind in CursorKind::ALL {
                    match decode(&chain, kind) {
                        Ok((size, rgba)) => {
                            cursor.images.insert(
                                kind,
                                ctx.load_texture(
                                    format!("source-cursor:{}", kind.stem()),
                                    egui::ColorImage::from_rgba_unmultiplied(size, &rgba),
                                    egui::TextureOptions::LINEAR,
                                ),
                            );
                            #[cfg(windows)]
                            native_pixels.push((kind, size, rgba));
                        }
                        Err(error) => {
                            eprintln!("source cursor {} unavailable: {error}", kind.stem())
                        }
                    }
                }
            }
            Err(error) => eprintln!("source cursor archive unavailable: {error}"),
        }
        #[cfg(windows)]
        match native_windows::NativeCursors::new(
            crate::platform::native_window(window),
            &native_pixels,
        ) {
            Ok(native) => {
                cursor.native = Some(native);
                println!("source_cursor_backend=windows-native");
            }
            Err(error) => {
                eprintln!("native cursor unavailable; using software fallback: {error}");
            }
        }
        #[cfg(not(windows))]
        let _ = window;
        cursor
    }

    /// Called for every OS event even if a modal consumes it. Restore immediately
    /// on focus loss/leave, since a sleeping/unfocused window may not draw again.
    pub fn event(&mut self, window: &dyn Window, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                if !focused {
                    self.position = None;
                    self.hovered = None;
                    self.restore(window);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = [position.x as f32, position.y as f32];
                self.position = p.iter().all(|v| v.is_finite()).then_some(p);
            }
            WindowEvent::CursorLeft { .. } => {
                self.position = None;
                self.hovered = None;
                self.restore(window);
            }
            _ => {}
        }
    }

    /// Call last in the completed egui layout, with all modal and FrameXML
    /// pointer regions in logical egui points. Painting never consumes input.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        snapshot: &Snapshot,
        world: &WowWorld,
        engine: &Engine,
        regions: &[egui::Rect],
        dragging: bool,
    ) {
        let scale = ctx.pixels_per_point().max(0.01);
        let point = self
            .position
            .map(|p| egui::pos2(p[0] / scale, p[1] / scale));
        let over_ui = point.is_none_or(|p| regions.iter().any(|r| r.contains(p)));
        self.hovered = if over_ui || dragging || !self.focused || snapshot.phase != Phase::Playing {
            None
        } else {
            self.position
                .and_then(|p| world.hover_object(engine, snapshot, p, engine.size()))
        };
        let kind = classify(snapshot, self.hovered);
        self.frame_display = display(self.focused, point.is_some(), dragging, kind, |k| {
            self.images.contains_key(&k)
        });
        match self.frame_display {
            Display::Software(kind) => {
                // egui's own cursor request must remain stable. It must neither
                // hide the native custom cursor nor change it to a link hand.
                // finish_frame reapplies our shape after egui platform output;
                // WM_SETCURSOR keeps the same shape between game frames.
                if self.native_available(kind) {
                    ctx.set_cursor_icon(egui::CursorIcon::Default);
                    return;
                }
                let texture = &self.images[&kind];
                // benilla cursor.rs: hotspot (0,0), no atlas crop or Y flip.
                // Preserve authored physical size across DPI/egui scaling.
                let rect = egui::Rect::from_min_size(
                    point.expect("software cursor has a position"),
                    texture.size_vec2() / scale,
                );
                ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("wow-cursor"),
                ))
                .image(
                    texture.id(),
                    rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                ctx.set_cursor_icon(egui::CursorIcon::None);
            }
            Display::Hidden => ctx.set_cursor_icon(egui::CursorIcon::None),
            Display::Native => ctx.set_cursor_icon(egui::CursorIcon::Default),
        }
    }

    /// egui-winit applies its OS cursor output in end_frame. Call after that so
    /// widget hover icons cannot expose a second native pointer. For focus loss,
    /// leave or missing source art this explicitly restores the OS arrow.
    pub fn finish_frame(&self, window: &dyn Window) {
        if self.frame_display == Display::Native || !self.focused || self.position.is_none() {
            self.restore(window);
        } else if let Display::Software(kind) = self.frame_display {
            #[cfg(windows)]
            if let Some(native) = self.native.as_ref().filter(|n| n.available(kind)) {
                window.set_cursor_visible(true);
                native.select(kind);
                return;
            }
            #[cfg(not(windows))]
            let _ = kind;
            self.suspend_native();
            window.set_cursor_visible(false);
        } else {
            self.suspend_native();
            window.set_cursor_visible(false);
        }
    }

    /// The final layout's world pick, shared by the cursor and model feedback.
    pub(crate) fn hovered(&self) -> Option<WorldHover> {
        self.hovered
    }

    fn restore(&self, window: &dyn Window) {
        self.suspend_native();
        window.set_cursor_visible(true);
        window.set_cursor_icon(myth::app::CursorIcon::Default);
    }

    fn native_available(&self, kind: CursorKind) -> bool {
        #[cfg(windows)]
        {
            self.native.as_ref().is_some_and(|n| n.available(kind))
        }
        #[cfg(not(windows))]
        {
            let _ = kind;
            false
        }
    }

    fn suspend_native(&self) {
        #[cfg(windows)]
        if let Some(native) = &self.native {
            native.suspend();
        }
    }
}

fn decode(chain: &Chain, kind: CursorKind) -> Result<([usize; 2], Vec<u8>), Box<dyn Error>> {
    let bytes = chain.read(&format!("Interface\\Cursor\\{}.blp", kind.stem()))?;
    let decoded = benilla_blp::decode(&bytes)?;
    let mip = decoded.mips.first().ok_or("empty cursor mip chain")?;
    if mip.width == 0 || mip.height == 0 || mip.width > 256 || mip.height > 256 {
        return Err("invalid cursor dimensions".into());
    }
    Ok(([mip.width as usize, mip.height as usize], mip.rgba.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Command, LootPickupSnapshot, Simulation, Vec2};

    #[test]
    fn lifecycle_never_hides_an_unfocused_or_missing_cursor() {
        assert_eq!(
            display(false, true, true, CursorKind::Attack, |_| true),
            Display::Native
        );
        assert_eq!(
            display(true, false, true, CursorKind::Attack, |_| true),
            Display::Native
        );
        assert_eq!(
            display(true, true, false, CursorKind::Attack, |_| false),
            Display::Native
        );
        assert_eq!(
            display(true, true, false, CursorKind::Attack, |k| k
                == CursorKind::Point),
            Display::Software(CursorKind::Point)
        );
        assert_eq!(
            display(true, true, true, CursorKind::Point, |_| true),
            Display::Hidden
        );
    }

    #[test]
    fn chest_hint_obeys_actual_range_cost_and_live_pickup() {
        let mut sim = Simulation::new(17);
        sim.command(Command::Start).unwrap();
        let mut snapshot = sim.snapshot();
        snapshot.loot.pickups.push(LootPickupSnapshot {
            id: 1,
            position: snapshot.hero.position + Vec2::new(3., 0.),
            kind: LootKind::Cache,
            value: 0,
        });
        snapshot.loot.gold = snapshot.loot.cache_cost;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1))),
            CursorKind::Interact
        );
        snapshot.loot.gold -= 1;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1))),
            CursorKind::UnableInteract
        );
        snapshot.loot.pickups[0].kind = LootKind::Guardian;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1))),
            CursorKind::Interact
        );
        snapshot.loot.pickups[0].position.x += 0.1;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1))),
            CursorKind::UnableInteract
        );
        snapshot.loot.pickups.clear();
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1))),
            CursorKind::Point
        );
    }

    #[test]
    fn sword_is_a_visual_hint_and_dormant_or_dead_targets_are_not_active() {
        let mut sim = Simulation::new(17);
        sim.command(Command::Start).unwrap();
        let mut snapshot = sim.snapshot();
        snapshot.enemies.push(survivors_core::EnemySnapshot {
            id: 71,
            level: 1,
            position: snapshot.hero.position + Vec2::new(10., 0.),
            hp: 20.,
            max_hp: 20.,
            radius: 1.,
            boss: false,
            boss_id: None,
            archetype_id: 1,
            elite: true,
            casting: None,
            attack_range: 1.,
            attack_cooldown_remaining: 0.,
            speed: 1.,
            root_remaining: 0.,
            slow_remaining: 0.,
            polymorph_remaining: 0.,
        });
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::Attack
        );
        snapshot.enemies[0].position.x += 1.;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::UnableAttack
        );
        snapshot.enemies[0].position = snapshot.hero.position;
        snapshot
            .guardians
            .lairs
            .push(survivors_core::GuardianLairSnapshot {
                index: 0,
                archetype_id: 1,
                position: snapshot.hero.position,
                entity_id: Some(71),
                status: GuardianStatus::Dormant,
                respawn_seconds: 0.,
                casting_remaining: 0.,
            });
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::UnableAttack
        );
        snapshot.guardians.lairs[0].status = GuardianStatus::Awake;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::Attack
        );
        snapshot.enemies[0].hp = 0.;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::Point
        );
        snapshot.phase = Phase::Paused;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Enemy(71))),
            CursorKind::Point
        );
    }

    #[test]
    #[ignore = "reads installed original WoW MPQ cursor art"]
    fn installed_original_cursor_pixels_decode() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("MYTH_WOW_DATA required");
        let chain = Chain::open(Path::new(&data)).unwrap();
        for kind in CursorKind::ALL {
            let (size, rgba) = decode(&chain, kind).unwrap();
            assert_eq!(size, [32, 32]);
            assert_eq!(rgba.len(), 32 * 32 * 4);
            assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
            if let Some(directory) = std::env::var_os("MYTH_CURSOR_EVIDENCE") {
                std::fs::create_dir_all(&directory).unwrap();
                image::save_buffer(
                    Path::new(&directory).join(format!("{}.png", kind.stem())),
                    &rgba,
                    32,
                    32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            println!("{} 32x32, hotspot=0,0", kind.stem());
        }
    }
}
