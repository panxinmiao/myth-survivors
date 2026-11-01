//! Renderer-free public domain contract.
use crate::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub center: Vec2,
    pub half_size: Vec2,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Arena {
    pub half_size: f32,
    pub battlefield_radius: Option<f32>,
    pub obstacles: Vec<Obstacle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub class_id: ClassId,
    pub race_id: RaceId,
    pub region_id: RegionId,
    pub arena_half_size: f32,
    /// Original circular battlefield: return beyond radius+10 to radius+6.
    /// None leaves rectangular geometry fixtures unconstrained by that rule.
    pub battlefield_radius: Option<f32>,
    /// Generic planar spawn supplied by the level adapter, without an asset dependency.
    pub start_position: Vec2,
    pub obstacles: Vec<Obstacle>,
    /// Immutable XYZ ground triangles; empty selects a flat plane at Y=0.
    /// The core samples this geometry itself, without render callbacks or asset handles.
    /// Ground movement always selects the highest reachable support and falls
    /// when leaving a known ledge beyond the source slope-snap distance.
    pub ground_triangles: Vec<[[f32; 3]; 3]>,
    /// Immutable source body geometry, including walls, roofs and authored
    /// physical model faces. Source scene loading always supplies this explicitly.
    pub body_geometry: Arc<menilla_movement::BodyGeometry>,
    pub victory_seconds: f32,
    /// Authoritative encounter schedule; short custom tables are useful for tests.
    pub bosses: Vec<BossEncounter>,
    pub enemy_types: Vec<EnemyArchetype>,
    /// Original Elwynn zone scaling. Run multiplier is 1 for this unmodified run.
    pub zone_multiplier: f32,
    pub run_multiplier: f32,
    /// Optional lower ceiling for fixtures. Original density cap is 50..120
    /// total alive actors, including bosses and elites.
    pub max_enemies: usize,
    /// Original density option in percent.
    pub enemy_density: f32,
    pub spawn_radius: f32,
    pub hero_hp: f32,
    pub hero_speed: f32,
    /// Scenario multiplier; racial and equipment experience use player bonuses.
    pub xp_rate: f32,
    /// Explicit adapter for the original permanent skip unlock flag (+0x2a6).
    /// Default remains locked until its progression condition is restored.
    pub skip_unlocked: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            class_id: ClassId::Mage,
            race_id: RaceId::Human,
            region_id: RegionId::Elwynn,
            arena_half_size: 136.0,
            battlefield_radius: Some(120.0),
            start_position: Vec2::ZERO,
            obstacles: vec![
                Obstacle {
                    center: Vec2::new(-9.0, -5.0),
                    half_size: Vec2::new(1.8, 2.6),
                },
                Obstacle {
                    center: Vec2::new(10.0, 7.0),
                    half_size: Vec2::new(2.4, 1.6),
                },
                Obstacle {
                    center: Vec2::new(-10.0, 11.0),
                    half_size: Vec2::new(1.8, 1.8),
                },
                Obstacle {
                    center: Vec2::new(8.0, -12.0),
                    half_size: Vec2::new(2.0, 1.8),
                },
            ],
            ground_triangles: Vec::new(),
            body_geometry: Arc::new(menilla_movement::BodyGeometry::flat_floor(136.0)),
            victory_seconds: 960.0,
            bosses: elwynn_bosses(),
            enemy_types: elwynn_enemies(),
            zone_multiplier: 0.82,
            run_multiplier: 1.0,
            max_enemies: 120,
            enemy_density: 100.0,
            spawn_radius: 19.0,
            hero_hp: 215.0,
            hero_speed: 7.0,
            xp_rate: 1.0,
            skip_unlocked: false,
        }
    }
}
