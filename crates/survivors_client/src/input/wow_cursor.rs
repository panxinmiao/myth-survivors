//! Survivors hover/availability facts over the shared source cursor output.
use crate::presentation::wow_world::{WorldHover, WowWorld};
#[cfg(test)]
use benilla_formats::Chain;
use menilla_world::{
    runtime::source_input::{attack_cursor, AttackCursorFacts, CursorKind},
    ui::cursor::CursorPictures,
};
use myth::{app::Window, egui::egui, prelude::Engine};
use std::path::Path;
use survivors_core::{GuardianStatus, LootKind, Phase, Snapshot};
use winit::event::WindowEvent;
/// Existing Survivors authoritative chest pickup radius. The hint must not
/// promise the generic Vanilla 5.5556-yard interaction that this game lacks.
const CHEST_RANGE: f32 = 3.;

fn classify(
    snapshot: &Snapshot,
    hover: Option<WorldHover>,
    distance_squared: Option<f32>,
) -> CursorKind {
    if snapshot.phase != Phase::Playing || snapshot.hero.hp <= 0. {
        return CursorKind::Point;
    }
    match hover {
        Some(WorldHover::Enemy(id)) => {
            let Some(_) = snapshot.enemies.iter().find(|e| e.id == id && e.hp > 0.) else {
                return CursorKind::Point;
            };
            let dormant = snapshot
                .guardians
                .lairs
                .iter()
                .any(|l| l.entity_id == Some(id) && l.status != GuardianStatus::Awake);
            if dormant {
                return CursorKind::UnableAttack;
            }
            let Some(distance_squared) = distance_squared else {
                return CursorKind::Point;
            };
            match attack_cursor(AttackCursorFacts {
                can_attack: true,
                dead_or_ghost: false,
                mounted: false,
                pacified: false,
                control_lost: false,
                distance_squared,
            }) {
                Some(true) => CursorKind::UnableAttack,
                Some(false) => CursorKind::Attack,
                None => CursorKind::Point,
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

pub(crate) struct WowCursor {
    pictures: CursorPictures,
    position: Option<[f32; 2]>,
    focused: bool,
    hovered: Option<WorldHover>,
    looking: bool,
}
impl WowCursor {
    pub fn new(ctx: &egui::Context, data: &Path, window: &dyn Window) -> Self {
        Self {
            pictures: CursorPictures::new(ctx, data, window, &CursorKind::ALL),
            position: None,
            focused: true,
            hovered: None,
            looking: false,
        }
    }
    pub fn event(&mut self, window: &dyn Window, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                if !focused {
                    self.position = None;
                    self.hovered = None;
                    self.pictures.restore(window);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = [position.x as f32, position.y as f32];
                if !self.looking {
                    self.position = p.iter().all(|v| v.is_finite()).then_some(p);
                }
            }
            WindowEvent::CursorLeft { .. } if !self.looking => {
                self.position = None;
                self.hovered = None;
                self.pictures.restore(window);
            }
            _ => {}
        }
    }
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        snapshot: &Snapshot,
        world: &WowWorld,
        engine: &Engine,
        regions: &[egui::Rect],
        looking: bool,
        captured: bool,
    ) {
        self.looking = looking;
        let scale = ctx.pixels_per_point().max(0.01);
        let point = self
            .position
            .map(|p| egui::pos2(p[0] / scale, p[1] / scale));
        let over_ui = point.is_none_or(|p| regions.iter().any(|r| r.contains(p)));
        self.hovered = if over_ui || looking || !self.focused || snapshot.phase != Phase::Playing {
            None
        } else {
            self.position
                .and_then(|p| world.hover_object(engine, snapshot, p, engine.size()))
        };
        let distance = match self.hovered {
            Some(WorldHover::Enemy(id)) => world
                .source_unit_origin(engine, None)
                .zip(world.source_unit_origin(engine, Some(id)))
                .map(|(a, b)| a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()),
            _ => None,
        };
        let kind = classify(snapshot, self.hovered, distance);
        self.pictures
            .draw(ctx, self.position, self.focused, captured, kind);
    }
    pub fn finish_frame(&self, window: &dyn Window) {
        self.pictures.finish_frame(window);
    }
    pub(crate) fn hovered(&self) -> Option<WorldHover> {
        self.hovered
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Command, LootPickupSnapshot, Simulation, Vec2};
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
            classify(&snapshot, Some(WorldHover::Loot(1)), None),
            CursorKind::Interact
        );
        snapshot.loot.gold -= 1;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1)), None),
            CursorKind::UnableInteract
        );
        snapshot.loot.pickups[0].kind = LootKind::Guardian;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1)), None),
            CursorKind::Interact
        );
        snapshot.loot.pickups[0].position.x += 0.1;
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1)), None),
            CursorKind::UnableInteract
        );
        snapshot.loot.pickups.clear();
        assert_eq!(
            classify(&snapshot, Some(WorldHover::Loot(1)), None),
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
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
            CursorKind::Attack
        );
        snapshot.enemies[0].position.x += 1.;
        assert_eq!(
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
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
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
            CursorKind::UnableAttack
        );
        snapshot.guardians.lairs[0].status = GuardianStatus::Awake;
        assert_eq!(
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
            CursorKind::Attack
        );
        snapshot.enemies[0].hp = 0.;
        assert_eq!(
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
            CursorKind::Point
        );
        snapshot.phase = Phase::Paused;
        assert_eq!(
            classify(
                &snapshot,
                Some(WorldHover::Enemy(71)),
                Some(
                    snapshot
                        .hero
                        .position
                        .distance(snapshot.enemies[0].position)
                        .powi(2)
                )
            ),
            CursorKind::Point
        );
    }

    #[test]
    #[ignore = "reads installed original WoW MPQ cursor art"]
    fn installed_original_cursor_pixels_decode() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("MYTH_WOW_DATA required");
        let chain = Chain::open(Path::new(&data)).unwrap();
        for kind in CursorKind::ALL {
            let (size, rgba) = menilla_world::ui::cursor::decode_pixels(&chain, kind).unwrap();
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
