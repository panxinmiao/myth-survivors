//! WoW effect runtime adapted from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! This is a presentation consumer: only survivors_core determines hits, areas and missiles.
//! Original M2/BLP data is read from the caller's client; no generated alpha approximation.
#[path = "benilla_effects/ammunition.rs"]
mod ammunition;
#[path = "benilla_effects/chains.rs"]
mod chains;
#[path = "benilla_effects/emit.rs"]
mod emit;
#[path = "benilla_effects/geometry.rs"]
mod geometry;
#[path = "benilla_effects/ground.rs"]
mod ground;
pub(crate) mod hazards;
#[path = "benilla_effects/pose.rs"]
mod pose;
mod worker;
#[cfg(target_arch = "wasm32")]
pub(crate) use worker::{WorkerPart as EffectWorkerPart, WorkerReceiver as EffectWorkerReceiver};
#[path = "benilla_effects/world_objects.rs"]
mod world_objects;

use crate::presentation::wow_effect_pass::{FxBatch, FxBlend, FxFrame, FxTexture, FxVertex};
use anyhow::{Context, Result};
use benilla_formats::{
    self as bf, Chain, GlobalSeqBone, ModelAnimation, ParticleEmitterDef, RenderSubmesh,
    RibbonEmitterDef, Skeleton,
};
use myth::prelude::{Mat4, Quat, Vec3};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use survivors_core::{Event, Phase, SkillId, Snapshot, Vec2};

const MAX_INSTANCES: usize = 384;
const MAX_PARTICLES: usize = 8192;
const MAX_POOL: usize = 1024;
const MAX_EDGES: usize = 256;
const SHARDS: [&str; 7] = [
    "Spells\\Blizzard_Impact_Base.mdx",
    "Spells\\RainOfFire_Impact_Base.mdx",
    "Spells\\CallLightning_Impact.mdx",
    "Spells\\FlamestrikeSmall_Impact_Base.mdx",
    "Spells\\DeathAndDecay_Area_Base.mdx",
    "Spells\\ArcaneShot_Area.mdx",
    "Spells\\StarShards_Impact_Base.mdx",
];

/// An explicitly synthetic presentation fixture. No Simulation is advanced or mutated.
/// Call at exact `frame / 60` times, beginning at zero; the ordinary sync/frame path renders it.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub fn preview_step(base: &Snapshot, skill: SkillId, time: f32) -> (Snapshot, Vec<Event>) {
    use survivors_core::{AreaSnapshot, EnemySnapshot, ProjectileSnapshot};
    const ENEMY: u64 = 9_000_001;
    const PROJECTILE: u64 = 9_000_002;
    const AREA: u64 = 9_000_003;
    let mut snapshot = base.clone();
    snapshot.phase = Phase::Playing;
    snapshot.waiting_for_movement = false;
    snapshot.elapsed = time;
    snapshot.offer = None;
    snapshot.result = None;
    snapshot.hero.shield = if skill == SkillId::IceBarrier && time < 4.0 {
        100.0
    } else {
        0.0
    };
    snapshot.projectiles.clear();
    snapshot.areas.clear();
    snapshot.gems.clear();
    snapshot.class_marks.clear();
    let origin = snapshot.hero.position;
    // Arcane Missiles needs room to show the original four staggered missiles.
    // The previous generic 5 yd / 1 s single shot clustered its twin-ribbon art
    // near the caster, which could be mistaken for a hand-cast effect.
    let target = Vec2::new(
        origin.x,
        origin.z
            - if skill == SkillId::ArcaneMissiles {
                12.0
            } else {
                5.0
            },
    );
    let radius = snapshot
        .skills
        .iter()
        .find(|s| s.id == skill)
        .map_or(0., |s| s.radius);
    snapshot.enemies = vec![EnemySnapshot {
        id: ENEMY,
        position: target,
        hp: 100.,
        max_hp: 100.,
        radius: 0.45,
        boss: false,
        boss_id: None,
        archetype_id: 601,
        elite: false,
        casting: None,
        attack_range: 3.,
        attack_cooldown_remaining: 0.,
        speed: 0.,
        root_remaining: if skill == SkillId::FrostNova {
            (2.5 - time).max(0.)
        } else {
            0.
        },
        slow_remaining: 0.,
        polymorph_remaining: if skill == SkillId::Polymorph {
            (10. - time).max(0.)
        } else {
            0.
        },
    }];
    let mut events = Vec::new();
    let first = time < survivors_core::FIXED_DT * 0.5;
    if first && !matches!(skill, SkillId::ArcaneMissiles | SkillId::FaerieFire) {
        events.push(Event::Cast {
            skill,
            origin,
            target,
            radius,
            duration: if matches!(skill, SkillId::Blizzard | SkillId::Flamestrike) {
                4.
            } else {
                0.
            },
        });
    }
    match skill {
        SkillId::FaerieFire => {
            // Synthetic mark -> neighbour arc -> priority replacement -> expiry
            // fixture. Ordinary gameplay gets every mark and hit from the core.
            let mut neighbour = snapshot.enemies[0].clone();
            neighbour.id += 1;
            neighbour.position += Vec2::new(3., -2.);
            snapshot.enemies.push(neighbour);
            let frame = (time / survivors_core::FIXED_DT).round() as u32;
            let marked = usize::from(time >= 2.);
            if time < 4. {
                snapshot
                    .class_marks
                    .push(survivors_core::ClassMarkSnapshot {
                        skill,
                        target: snapshot.enemies[marked].id,
                    });
            }
            if frame == 0 || frame == 120 {
                events.push(Event::SourceSpellVisual {
                    spell_id: 770,
                    origin,
                    target: snapshot.enemies[marked].position,
                    duration: 1.,
                });
            }
            if frame == 60 || frame == 180 {
                let other = &snapshot.enemies[1 - marked];
                events.push(Event::SourceSpellVisual {
                    spell_id: 8921,
                    origin: snapshot.enemies[marked].position,
                    target: other.position,
                    duration: 0.3,
                });
                events.push(Event::Hit {
                    target: other.id,
                    position: other.position,
                    damage: 80.,
                    critical: false,
                    skill,
                });
            }
        }
        SkillId::ArcaneMissiles => {
            let source = skill.definition();
            let flight_seconds = origin.distance(target) / source.speed;
            let frame = (time / survivors_core::FIXED_DT).round() as u32;
            let flight_frames = (flight_seconds / survivors_core::FIXED_DT).round() as u32;
            for shot in 0..source.targets {
                if first {
                    events.push(Event::MissileVisual {
                        id: PROJECTILE + u64::from(shot),
                        skill,
                        origin,
                        target: ENEMY,
                        target_position: target,
                        duration: flight_seconds,
                    });
                }
                // Match the fixed-step release of the core's source .12 s queue.
                let release_frame = (shot as f32 * 0.12 / survivors_core::FIXED_DT).ceil() as u32;
                if shot == 0 && frame == release_frame {
                    events.push(Event::Cast {
                        skill,
                        origin,
                        target,
                        radius,
                        duration: flight_seconds,
                    });
                }
                if frame >= release_frame && frame < release_frame + flight_frames {
                    let age = (frame - release_frame) as f32 * survivors_core::FIXED_DT;
                    snapshot.projectiles.push(ProjectileSnapshot {
                        id: PROJECTILE + u64::from(shot),
                        skill,
                        target: ENEMY,
                        origin,
                        total: flight_seconds,
                        position: origin + (target - origin) * (age / flight_seconds),
                        target_position: target,
                        remaining: flight_seconds - age,
                    });
                }
                if frame == release_frame + flight_frames {
                    events.push(Event::Hit {
                        target: ENEMY,
                        position: target,
                        damage: 0.,
                        critical: false,
                        skill,
                    });
                }
            }
        }
        SkillId::Frostbolt | SkillId::Fireball | SkillId::Pyroblast => {
            if time < 1. {
                snapshot.projectiles.push(ProjectileSnapshot {
                    id: PROJECTILE,
                    skill,
                    target: ENEMY,
                    origin,
                    total: 1.,
                    position: Vec2::new(origin.x, origin.z - 5. * time),
                    target_position: target,
                    remaining: 1. - time,
                });
            }
            if (time - 1.).abs() < survivors_core::FIXED_DT * 0.5 {
                events.push(Event::Hit {
                    target: ENEMY,
                    position: target,
                    damage: 0.,
                    critical: false,
                    skill,
                });
            }
        }
        SkillId::FrostNova
        | SkillId::FireBlast
        | SkillId::ArcaneExplosion
        | SkillId::ConeOfCold
        | SkillId::BlastWave => {
            if first {
                events.push(Event::Hit {
                    target: ENEMY,
                    position: target,
                    damage: 0.,
                    critical: false,
                    skill,
                });
            }
        }
        SkillId::Cleave
        | SkillId::Whirlwind
        | SkillId::ThunderClap
        | SkillId::MortalStrike
        | SkillId::Execute
        | SkillId::DemoralizingShout
        | SkillId::BattleShout
        | SkillId::Bloodthirst
        | SkillId::Rend
        | SkillId::ShieldSlam
        | SkillId::Bloodrage => {
            if first {
                events.push(Event::Hit {
                    target: 1,
                    position: target,
                    skill,
                    damage: 0.,
                    critical: false,
                });
            }
        }
        SkillId::IceBarrier | SkillId::Polymorph => {}
        SkillId::Blizzard | SkillId::Flamestrike => {
            if time < 4. {
                snapshot.areas.push(AreaSnapshot {
                    id: AREA,
                    skill,
                    position: target,
                    radius: 3.5,
                    remaining: 4. - time,
                    duration: 4.,
                });
            }
        }
        SkillId::ChainLightning => {
            for (index, offset) in [
                Vec2::new(0., -9.),
                Vec2::new(-4., -12.),
                Vec2::new(4., -15.),
            ]
            .into_iter()
            .enumerate()
            {
                let mut enemy = snapshot.enemies[0].clone();
                enemy.id = ENEMY + index as u64 * 10;
                enemy.position = origin + offset;
                if index == 0 {
                    snapshot.enemies[0] = enemy;
                } else {
                    snapshot.enemies.push(enemy);
                }
            }
            if first {
                let mut previous = origin;
                for (index, enemy) in snapshot.enemies.iter().enumerate() {
                    events.push(Event::MissileVisual {
                        id: PROJECTILE + index as u64,
                        skill,
                        origin: previous,
                        target: enemy.id,
                        target_position: enemy.position,
                        duration: index as f32 * 0.08,
                    });
                    previous = enemy.position;
                }
            }
        }
        _ => {
            // Controlled presentation fixture only; live targets and damage are
            // always supplied by the actual core simulation in ordinary play.
            let definition = skill.definition();
            let flight = if definition.speed > 0. {
                origin.distance(target) / definition.speed
            } else {
                0.
            };
            if flight > 0. && time < flight {
                snapshot.projectiles.push(ProjectileSnapshot {
                    id: PROJECTILE,
                    skill,
                    target: ENEMY,
                    origin,
                    total: flight,
                    position: origin + (target - origin) * (time / flight),
                    target_position: target,
                    remaining: flight - time,
                });
            }
            if (first && flight == 0.)
                || (flight > 0. && (time - flight).abs() < survivors_core::FIXED_DT * 0.5)
            {
                events.push(Event::Hit {
                    target: ENEMY,
                    position: target,
                    damage: 0.,
                    critical: false,
                    skill,
                });
            }
            if matches!(
                definition.behavior,
                survivors_core::SpellBehavior::GroundArea
            ) && time < definition.duration
            {
                snapshot.areas.push(AreaSnapshot {
                    id: AREA,
                    skill,
                    position: target,
                    radius: definition.radius,
                    remaining: definition.duration - time,
                    duration: definition.duration,
                });
            }
        }
    }
    (snapshot, events)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Stage {
    Precast,
    Cast,
    Impact,
    State,
    Channel,
    Missile,
    Area,
    Shard,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Binding {
    stage: Stage,
    model: usize,
    attachment: u16,
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
struct Spell {
    #[serde(with = "worker::json")]
    source: Value,
    bindings: Vec<Binding>,
    shard: Option<(usize, f32)>,
    source_radius: f32,
    channeled: bool,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Mesh {
    source: RenderSubmesh,
    texture: usize,
    ground_corners: Option<[usize; 4]>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Emitter {
    source: ParticleEmitterDef,
    texture: usize,
    geometry: Option<geometry::Geometry>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Ribbon {
    source: RibbonEmitterDef,
    texture: usize,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Model {
    path: String,
    meshes: Vec<Mesh>,
    skeleton: Skeleton,
    globals: Vec<GlobalSeqBone>,
    animations: Vec<ModelAnimation>,
    emitters: Vec<Emitter>,
    ribbons: Vec<Ribbon>,
}
impl Model {
    fn clip(&self, id: u16) -> Option<&ModelAnimation> {
        self.animations.iter().find(|a| a.anim_id == id)
    }
    fn birth_span(&self) -> f32 {
        self.clip(0)
            .or_else(|| self.animations.first())
            .map_or(1., |a| a.duration.max(0.02))
    }
    fn clock(&self, i: &Instance) -> (Option<&ModelAnimation>, f32) {
        if let Some(clock) = i.object_clock {
            let clip = clock
                .slot
                .and_then(|slot| self.animations.iter().find(|clip| clip.seq_index == slot));
            let age = if clock.frozen { 0. } else { i.age };
            return (
                clip,
                clip.map_or(age, |clip| sequence_time(age, clip.duration, clip.looping)),
            );
        }
        // benilla CMissile owns one sequence, not CEffect's Birth/Hold/Decay stages.
        // InFlight 144 wins where present; otherwise Stand/first, respecting its M2 loop bit.
        // In particular a clamping flight must not re-arm its burst tracks every second.
        if i.stage == Stage::Missile {
            let flight = self
                .clip(144)
                .or_else(|| self.clip(0))
                .or_else(|| self.animations.first());
            let age = if i.decay_age.is_some() {
                i.duration
            } else {
                i.age
            };
            return (
                flight,
                flight.map_or(age, |a| sequence_time(age, a.duration, a.looping)),
            );
        }
        if let Some(t) = i.decay_age {
            if let Some(decay) = self.clip(159) {
                return (Some(decay), t);
            }
            // Orphan particles drain in the last owner pose; there is no bind-pose snap.
            let birth = self.clip(0).or_else(|| self.animations.first());
            return (
                birth,
                birth.map_or(i.duration, |a| i.duration.min(a.duration)),
            );
        }
        let birth = self.clip(0).or_else(|| self.animations.first());
        if (i.stage == Stage::State || i.enemy_hazard.is_some()) && i.age >= self.birth_span() {
            if let Some(hold) = self.clip(158) {
                return (
                    Some(hold),
                    (i.age - self.birth_span()).rem_euclid(hold.duration.max(0.01)),
                );
            }
        }
        let t = birth.map_or(i.age, |a| {
            if a.looping || matches!(i.stage, Stage::Precast | Stage::Channel | Stage::Area) {
                i.age.rem_euclid(a.duration.max(0.01))
            } else {
                i.age.min(a.duration)
            }
        });
        (birth, t)
    }
    fn has_live_decay(&self, i: &Instance) -> bool {
        i.stage != Stage::Missile
            && self
                .clip(159)
                .is_some_and(|a| i.decay_age.is_some_and(|age| age < a.duration))
    }
}
fn sequence_time(age: f32, duration: f32, looping: bool) -> f32 {
    if looping {
        age.rem_euclid(duration.max(0.01))
    } else {
        age.min(duration)
    }
}
struct Particle {
    position: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    phase: u32,
    fresh: bool,
    rotation: Quat,
    angular_velocity: Vec3,
}
#[derive(Default)]
struct Pool {
    particles: Vec<Particle>,
    fraction: f32,
    gate: bool,
    previous: Option<Vec3>,
    inherit_age: f32,
    inherit_velocity: Vec3,
}
struct Edge {
    top: Vec3,
    bottom: Vec3,
    age: f32,
}
#[derive(Default)]
struct Trail {
    edges: Vec<Edge>,
    fraction: f32,
    visible: bool,
    head: Option<(Vec3, Vec3)>,
    age: f32,
}
struct Instance {
    tint: [f32; 4],
    draw_geometry: bool,
    world_object: Option<world_objects::Key>,
    object_clock: Option<world_objects::Clock>,
    rune_aura: Option<survivors_core::RuneKind>,
    model: usize,
    stage: Stage,
    age: f32,
    duration: f32,
    decay_age: Option<f32>,
    transform: Mat4,
    attachment_scale: f32,
    ground_anchor: bool,
    attached: Option<(Option<u64>, u16)>,
    projectile: Option<u64>,
    volley: Option<VolleyFlight>,
    area: Option<u64>,
    aura: Option<(SkillId, Option<u64>)>,
    source_aura: Option<u32>,
    enemy_aura: Option<(u64, u32)>,
    enemy_hazard: Option<u64>,
    pools: Vec<Pool>,
    trails: Vec<Trail>,
    rng: u32,
}

struct Flight {
    launch_y: f32,
    initial_remaining: f32,
    target_actor: Option<u64>,
}
/// Presentation flight begins at the source GO, independently of its delayed damage receipt.
struct VolleyFlight {
    skill: Option<SkillId>,
    position: Vec2,
    target_position: Vec2,
    remaining: f32,
    source: Flight,
    last_target_y: Option<f32>,
    hold_first_frame: bool,
}

pub struct BenillaEffects {
    chains: chains::ChainBeams,
    supplemental: myth_wow_assets::SupplementalSource,
    world_objects: world_objects::WorldObjects,
    textures: Vec<FxTexture>,
    texture_paths: Vec<String>,
    models: Vec<Model>,
    model_cache: BTreeMap<String, usize>,
    auto_shot_weapons: BTreeMap<u32, Spell>,
    ranged_release: ammunition::ReleaseQueue,
    spells: [Spell; SkillId::RUNTIME.len()],
    boss_spells: BTreeMap<u32, Spell>,
    boss_casts: BTreeMap<u32, u64>,
    hazard_lifecycle: hazards::Lifecycle,
    hazard_fraction: BTreeMap<u64, f32>,
    instances: Vec<Instance>,
    known_projectiles: BTreeSet<u64>,
    visual_missiles: BTreeSet<u64>,
    flights: BTreeMap<u64, Flight>,
    summon_flights: BTreeMap<(u64, u32, u64), Vec<f32>>,
    known_areas: BTreeSet<u64>,
    area_fraction: BTreeMap<u64, f32>,
    run_id: u64,
    serial: u32,
    casts: [u64; SkillId::RUNTIME.len()],
    spawned_particles: u64,
    spawned_instances: u64,
    dropped: u64,
    attachment_misses: u64,
    attachment_samples: u64,
    missile_height_samples: u64,
    missile_height_fallbacks: u64,
    ribbon_edges: u64,
    eye: Vec3,
    target: Vec3,
    model_report: Value,
    projected_batches: usize,
    projected_triangles: usize,
}

impl BenillaEffects {
    pub fn clear_run(&mut self) {
        self.ranged_release.clear();
        self.instances.clear();
        self.chains.clear_run();
        self.known_projectiles.clear();
        self.visual_missiles.clear();
        self.flights.clear();
        self.summon_flights.clear();
        self.known_areas.clear();
        self.area_fraction.clear();
        self.hazard_lifecycle.clear();
        self.hazard_fraction.clear();
        self.run_id = u64::MAX;
    }
    pub fn empty() -> Self {
        Self {
            chains: Default::default(),
            supplemental: Default::default(),
            world_objects: world_objects::WorldObjects::default(),
            textures: vec![FxTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
                mipmaps: Vec::new(),
            }],
            texture_paths: vec!["<white>".into()],
            models: Vec::new(),
            model_cache: BTreeMap::new(),
            auto_shot_weapons: BTreeMap::new(),
            ranged_release: Default::default(),
            spells: std::array::from_fn(|_| Spell::default()),
            boss_spells: BTreeMap::new(),
            boss_casts: BTreeMap::new(),
            hazard_lifecycle: hazards::Lifecycle::default(),
            hazard_fraction: BTreeMap::new(),
            instances: Vec::new(),
            known_projectiles: BTreeSet::new(),
            visual_missiles: BTreeSet::new(),
            flights: BTreeMap::new(),
            summon_flights: BTreeMap::new(),
            known_areas: BTreeSet::new(),
            area_fraction: BTreeMap::new(),
            run_id: u64::MAX,
            serial: 1,
            casts: [0; SkillId::RUNTIME.len()],
            spawned_particles: 0,
            spawned_instances: 0,
            dropped: 0,
            attachment_misses: 0,
            attachment_samples: 0,
            missile_height_samples: 0,
            missile_height_fallbacks: 0,
            ribbon_edges: 0,
            eye: Vec3::new(0., 7., 14.),
            target: Vec3::ZERO,
            model_report: Value::Null,
            projected_batches: 0,
            projected_triangles: 0,
        }
    }
    #[cfg(test)]
    pub fn load(data_dir: &Path) -> Result<Self> {
        let chain = Chain::open(data_dir)?;
        let supplemental = myth_wow_assets::SupplementalSource::from_environment(&chain)?;
        Self::load_snapshot(data_dir, supplemental)
    }
    /// Already decoded SpellVisualKit release facts; no render-thread MPQ read.
    pub(crate) fn cast_animation_facts(&self) -> BTreeMap<u32, u16> {
        self.spells.iter().filter_map(|spell| {
            Some((spell.source["spell_id"].as_u64()?.try_into().ok()?,
                spell.source["cast_animation"].as_u64()?.try_into().ok()?))
        }).collect()
    }
    pub fn load_with_source(data_dir: &Path, source: &myth_wow_assets::WowSource) -> Result<Self> {
        Self::load_snapshot(data_dir, source.supplemental_snapshot())
    }
    fn load_snapshot(
        data_dir: &Path,
        supplemental: myth_wow_assets::SupplementalSource,
    ) -> Result<Self> {
        let mut chain = Chain::open(data_dir)?;
        let catalog = bf::load_spell_catalog(&mut chain)?;
        let radii = bf::load_spell_radii(&mut chain)?;
        let visuals = bf::load_spell_visual_catalog(&mut chain)?;
        let mut out = Self::empty();
        out.supplemental = supplemental;
        out.chains = chains::ChainBeams::load(&catalog, &visuals, &mut |path| {
            out.load_texture(&mut chain, Some(path))
        })?;
        for (skill, id) in SkillId::RUNTIME
            .into_iter()
            .map(|skill| (Some(skill), skill.definition().spell_id))
            .chain(
                survivors_core::RaceId::ALL
                    .into_iter()
                    .map(|race| (None, race.racial().spell_id)),
            )
            .chain(
                survivors_core::SOURCE_VISUAL_SPELLS
                    .iter()
                    .map(|&id| (None, id)),
            )
            .chain(
                survivors_core::BOSS_VISUAL_SPELLS
                    .iter()
                    .map(|&id| (None, id)),
            )
            .chain([
                (None, 15237),
                (None, 11113),
                (None, 116),
                (None, 12654),
                (None, 133),
                (None, 20549),
                (None, 15284),
                (None, 20600),
                // Big Belly guardian's ground slam; the boss-only catalog does
                // not contain this original guardian spell.
                (None, 6524),
                (None, 23451),
                (None, 23505),
                (None, 23493),
                (None, 9634),
                (None, 768),
                (None, 15473),
            ])
        {
            let mut visual = Spell::default();
            let spell = catalog
                .get(id)
                .with_context(|| format!("missing spell {id}"))?;
            visual.channeled = spell.tooltip_channeled();
            visual.source_radius = spell
                .effect_radius_index
                .iter()
                .filter_map(|i| radii.get(*i).map(|r| r.radius))
                .fold(0., f32::max);
            // Some native weapon abilities intentionally have no SpellVisual.
            // Their feedback is the actor's melee animation and combat text.
            if spell.visual == 0 {
                visual.source = json!({"spell_id":id,"visual_id":0,"native_visual":"none"});
                if let Some(skill) = skill {
                    out.spells[index(skill)] = visual;
                } else {
                    out.boss_spells.insert(id, visual);
                }
                continue;
            }
            let stages = visuals
                .stages(spell.visual)
                .with_context(|| format!("missing SpellVisual {} for spell {id}", spell.visual))?;
            visual.source = json!({"spell_id":id,"visual_id":spell.visual,
                "dbc_speed":spell.speed,"missile_effect_id":stages.missile_model,
                "missile_path":visuals.effect_path(stages.missile_model),
                "cast_kit":stages.cast,"impact_kit":stages.impact,
                "cast_animation":visuals.kit(stages.cast).and_then(bf::VisualKit::positive_anim)});
            for (stage, kit_id) in [
                (Stage::Precast, stages.precast),
                (Stage::Cast, stages.cast),
                (Stage::Impact, stages.impact),
                (Stage::State, stages.state),
                (Stage::Channel, stages.channel),
            ] {
                if let Some(kit) = visuals.kit(kit_id) {
                    for (attachment, effect) in kit.effects() {
                        if let Some(path) = visuals.effect_path(effect) {
                            let model = out.load_model(&mut chain, path)?;
                            visual.bindings.push(Binding {
                                stage,
                                model,
                                attachment,
                            });
                        }
                    }
                }
            }
            for (stage, effect) in [
                (Stage::Missile, stages.missile_model),
                (Stage::Area, stages.area_effect),
            ] {
                if let Some(path) = visuals.effect_path(effect) {
                    let model = out.load_model(&mut chain, path)?;
                    visual.bindings.push(Binding {
                        stage,
                        model,
                        attachment: u16::MAX,
                    });
                }
            }
            if let Some(proc) = visuals
                .kit(stages.area_kit)
                .and_then(|k| k.char_procs().find(|p| p.ty == 9))
            {
                let path = SHARDS
                    .get(proc.small_int(0) as usize)
                    .context("unknown shard index")?;
                let model = out.load_model(&mut chain, path)?;
                visual.shard = Some((model, proc.params[1]));
            }
            if let Some(skill) = skill {
                out.spells[index(skill)] = visual;
            } else {
                out.boss_spells.insert(id, visual);
            }
        }
        ammunition::load(&mut out, &mut chain, &visuals)?;
        out.load_world_objects(&mut chain)?;
        out.model_report=json!(out.models.iter().map(|m|json!({
            "source":m.path,"meshes":m.meshes.len(),"bones":m.skeleton.bones.len(),
            "emitters":m.emitters.len(),"ribbons":m.ribbons.len(),
            "source_ground_quads":m.meshes.iter().filter(|m|m.ground_corners.is_some()).count(),
            "animations":m.animations.iter().map(|a|json!({"id":a.anim_id,"slot":a.seq_index,"seconds":a.duration,"looping":a.looping})).collect::<Vec<_>>(),
            "particle_tracks":m.emitters.iter().map(|e|json!({"bone":e.source.bone,"model_space":e.source.model_space(),"burst":e.source.burst(),"texture":e.texture})).collect::<Vec<_>>(),
            "ribbon_tracks":m.ribbons.iter().map(|r|json!({"bone":r.source.bone,"edges_per_second":r.source.edges_per_second,"edge_lifetime":r.source.edge_lifetime,"texture":r.texture,"blend_mode":r.source.blend_mode,"tile_cols":r.source.tile_cols,"tile_rows":r.source.tile_rows,"tex_slot":r.source.tex_slot})).collect::<Vec<_>>(),
            "uv_animated_meshes":m.meshes.iter().filter(|m|m.source.uv_anim.is_some()||m.source.uv_seq.is_some()).count(),
            "geometry_emitters":m.emitters.iter().filter(|e|e.source.geometry_model.is_some()).count(),
            "geometry_models":m.emitters.iter().filter_map(|e|e.geometry.as_ref()).map(|g|json!({
                "source":g.path,"meshes":g.meshes.len(),
                "triangles":g.meshes.iter().map(|m|m.source.indices.len()/3).sum::<usize>(),
                "materials":g.meshes.iter().map(|m|json!({"texture":m.texture,"blend":format!("{:?}",m.source.blend),"additive":m.source.additive,"emissive":m.source.emissive,"env_map":m.source.env_map,"stage1":m.source.stage1.is_some(),"depth_write":!m.source.no_depth_write,"two_sided":m.source.two_sided})).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "recursive_emitters":m.emitters.iter().filter(|e|e.source.recursion_model.is_some()).count(),
            "lit_emitters":m.emitters.iter().filter(|e|e.source.lit).count(),
            "mesh_materials":m.meshes.iter().map(|mesh|json!({"texture":mesh.texture,"wrap_u":mesh.source.wrap_x,"wrap_v":mesh.source.wrap_y,"emissive":mesh.source.emissive,"stage1":mesh.source.stage1.is_some()})).collect::<Vec<_>>()
        })).collect::<Vec<_>>());
        Ok(out)
    }
    fn load_texture(&mut self, chain: &mut Chain, path: Option<&str>) -> Result<usize> {
        anyhow::ensure!(
            self.textures.len() == self.texture_paths.len(),
            "effect textures are already owned by the GPU pass"
        );
        let Some(path) = path else { return Ok(0) };
        if let Some(i) = self
            .texture_paths
            .iter()
            .position(|s| s.eq_ignore_ascii_case(path))
        {
            return Ok(i);
        }
        let bytes = self
            .supplemental
            .read(chain, path)
            .with_context(|| format!("FX texture {path}"))?;
        let mut image = benilla_blp::decode(&bytes).with_context(|| format!("decoding {path}"))?;
        let level = image.mips.remove(0);
        let id = self.textures.len();
        self.textures.push(FxTexture {
            width: level.width,
            height: level.height,
            rgba: level.rgba,
            mipmaps: Vec::new(),
        });
        self.texture_paths.push(path.into());
        Ok(id)
    }
    fn load_model(&mut self, chain: &mut Chain, path: &str) -> Result<usize> {
        self.load_model_skin(chain, path, None)
    }
    fn load_model_skin(
        &mut self,
        chain: &mut Chain,
        path: &str,
        object_texture: Option<&str>,
    ) -> Result<usize> {
        let path = normalize_model(path);
        let cache_key = format!(
            "{}|{}",
            path.to_ascii_lowercase(),
            object_texture.unwrap_or("").to_ascii_lowercase()
        );
        if let Some(&i) = self.model_cache.get(&cache_key) {
            return Ok(i);
        }
        let bytes = chain
            .read_file(&path)
            .with_context(|| format!("FX model {path}"))?;
        let skeleton = bf::parse_m2_skeleton(&bytes)?;
        let animations = bf::parse_m2_animations(&bytes);
        let globals = bf::parse_m2_global_sequence_bones(&bytes);
        let mut meshes = Vec::new();
        for mut source in bf::load_m2_mesh(chain, &path)? {
            if source.char_slot == Some(bf::CharSkinSlot::Object) {
                source.texture = object_texture.map(str::to_owned);
            }
            let texture = self.load_texture(chain, source.texture.as_deref())?;
            let ground_corners = source.ground_quad().map(|q| {
                q.corners.map(|corner| {
                    source
                        .positions
                        .iter()
                        .position(|p| *p == corner)
                        .expect("ground_quad retains source corners")
                })
            });
            meshes.push(Mesh {
                source,
                texture,
                ground_corners,
            });
        }
        let mut emitters = Vec::new();
        for source in bf::parse_m2_particle_emitters(&bytes)? {
            let texture = self.load_texture(chain, source.texture.as_deref())?;
            let geometry = if let Some(path) = source.geometry_model.as_deref() {
                let path = normalize_model(path);
                let mut meshes = Vec::new();
                for source in bf::load_m2_mesh(chain, &path)
                    .with_context(|| format!("FX particle geometry {path}"))?
                {
                    let texture = self.load_texture(chain, source.texture.as_deref())?;
                    meshes.push(Mesh {
                        source,
                        texture,
                        ground_corners: None,
                    });
                }
                Some(geometry::Geometry { path, meshes })
            } else {
                None
            };
            emitters.push(Emitter {
                source,
                texture,
                geometry,
            });
        }
        let mut ribbons = Vec::new();
        for source in bf::parse_m2_ribbon_emitters(&bytes)? {
            let texture = self.load_texture(chain, source.texture.as_deref())?;
            ribbons.push(Ribbon { source, texture });
        }
        let i = self.models.len();
        self.models.push(Model {
            path,
            meshes,
            skeleton,
            globals,
            animations,
            emitters,
            ribbons,
        });
        self.model_cache.insert(cache_key, i);
        Ok(i)
    }
    /// Cold textures have one owner after publication: the rendering pass.
    /// Runtime models refer only to stable indices and texture_paths.
    pub(crate) fn take_textures(&mut self) -> Vec<FxTexture> {
        std::mem::take(&mut self.textures)
    }
    /// Publish this frame's camera before sync: ribbon heads and emitter billboards are
    /// sampled there, while mesh billboards are sampled later in frame().
    pub fn set_view(&mut self, eye: Vec3, target: Vec3) {
        self.eye = eye;
        self.target = target;
    }
    pub fn stats(&self) -> Value {
        json!({"procedural_chains":self.chains.source(),"world_objects":self.world_objects.report(&self.instances),"backend":"benilla 7a403d05 raw M2 runtime + Myth effect pass","source_models":self.model_report,"source_spells":self.spells.iter().map(|s|&s.source).collect::<Vec<_>>(),"ground_projection":{"last_frame_batches":self.projected_batches,"last_frame_triangles":self.projected_triangles,"qualification":"source ground_quad on world/base attachment only","receiver":"original ADT triangles clipped to posed source rectangle and vertical slab","raster_bias":32768},"boss_visual_spells":self.boss_spells.keys().collect::<Vec<_>>(),"boss_casts":self.boss_casts,"source_spell_radii":self.spells.iter().map(|s|s.source_radius).collect::<Vec<_>>(),"textures":self.texture_paths,"active_instances":self.instances.len(),"active_missiles":self.instances.iter().filter(|i|i.projectile.is_some()&&i.decay_age.is_none()).map(|i|json!({"projectile":i.projectile,"source":self.models[i.model].path,"position":[i.transform.w_axis.x,i.transform.w_axis.y,i.transform.w_axis.z]})).collect::<Vec<_>>(),"active_geometry_particles":self.instances.iter().flat_map(|i|self.models[i.model].emitters.iter().zip(&i.pools)).filter(|(e,_)|e.geometry.is_some()).map(|(_,p)|p.particles.len()).sum::<usize>(),"active_particles":self.instances.iter().flat_map(|i|&i.pools).map(|p|p.particles.len()).sum::<usize>(),"spawned_particles":self.spawned_particles,"spawned_instances":self.spawned_instances,"ribbon_edges":self.ribbon_edges,"attachment_samples":self.attachment_samples,"missing_attachment_samples":self.attachment_misses,"missile_height_attachment_samples":self.missile_height_samples,"missile_height_fallbacks":self.missile_height_fallbacks,"missile_contract":"Arcane: exact-target immediate GO volley, independent .12-index delayed core damage; other spells: core XZ/lifetime. Source 0x16 launch to 0x0f target; missing target uses ground+0.9","dropped_visuals":self.dropped,"casts":SkillId::RUNTIME.into_iter().map(|id|(id.definition().key,self.casts[id.index()])).collect::<BTreeMap<_,_>>(),"limits":{"instances":MAX_INSTANCES,"particles":MAX_PARTICLES,"per_emitter":MAX_POOL,"geometry_draws_per_emitter":geometry::MAX_DRAW_PARTICLES},"clock_contract":"instant core Cast emits release; no invented precast duration or delayed damage","source_subsets":{"bone_animation":true,"uv_animation":true,"ribbons":true,"raw_atlas":true,"additive_blend":true,"geometry_particles":true,"geometry_lighting":false,"geometry_environment_uv":false,"geometry_second_texture_stage":false,"recursive_emitters":false,"sound":false}})
    }
    #[allow(clippy::too_many_arguments)] // Source instance placement and three independent lifetime owners.
    fn spawn(
        &mut self,
        model: usize,
        stage: Stage,
        transform: Mat4,
        duration: f32,
        attached: Option<(Option<u64>, u16)>,
        projectile: Option<u64>,
        area: Option<u64>,
    ) {
        if self.instances.len() >= MAX_INSTANCES {
            self.dropped += 1;
            return;
        }
        let source = &self.models[model];
        self.serial = self.serial.wrapping_add(1);
        self.instances.push(Instance {
            tint: [1.; 4],
            draw_geometry: true,
            world_object: None,
            object_clock: None,
            rune_aura: None,
            model,
            stage,
            age: 0.,
            duration: if duration > 0. {
                duration
            } else {
                source.birth_span()
            },
            decay_age: None,
            transform,
            attachment_scale: transform.x_axis.truncate().length(),
            ground_anchor: projectile.is_none() && attached.is_none_or(|(_, tag)| tag == 0x13),
            attached,
            projectile,
            volley: None,
            area,
            aura: None,
            source_aura: None,
            enemy_aura: None,
            enemy_hazard: None,
            pools: source.emitters.iter().map(|_| Pool::default()).collect(),
            trails: source.ribbons.iter().map(|_| Trail::default()).collect(),
            rng: self.serial.wrapping_mul(747796405).max(1),
        });
        self.spawned_instances += 1;
    }
    #[allow(clippy::too_many_arguments)] // Kit dispatch forwards the source instance contract unchanged.
    fn stage(
        &mut self,
        skill: SkillId,
        stage: Stage,
        transform: Mat4,
        duration: f32,
        actor: Option<Option<u64>>,
        projectile: Option<u64>,
        area: Option<u64>,
    ) {
        for b in self.spells[index(skill)]
            .bindings
            .clone()
            .into_iter()
            .filter(|b| b.stage == stage)
        {
            let attached =
                actor.and_then(|a| (b.attachment != u16::MAX).then_some((a, b.attachment)));
            self.spawn(
                b.model, stage, transform, duration, attached, projectile, area,
            );
        }
    }
    fn boss_stage(
        &mut self,
        id: u32,
        stage: Stage,
        transform: Mat4,
        duration: f32,
        actor: Option<Option<u64>>,
    ) {
        let bindings = self
            .boss_spells
            .get(&id)
            // SourceSpellVisual also carries a class spell ID (for example
            // Faerie Fire's 770 mark and 8921 neighbour impact). Reuse its
            // already-loaded DBC kit rather than silently dropping the event.
            .or_else(|| {
                SkillId::RUNTIME
                    .iter()
                    .find(|skill| skill.definition().spell_id == id)
                    .map(|skill| &self.spells[index(*skill)])
            })
            .map(|s| s.bindings.clone())
            .unwrap_or_default();
        for b in bindings.into_iter().filter(|b| b.stage == stage) {
            let attached =
                actor.and_then(|a| (b.attachment != u16::MAX).then_some((a, b.attachment)));
            self.spawn(b.model, stage, transform, duration, attached, None, None);
        }
    }
    fn aura(&mut self, skill: SkillId, actor: Option<u64>, transform: Mat4, live: bool) {
        if !live {
            return;
        }
        if self.instances.iter().any(|instance| {
            instance.aura == Some((skill, actor))
                && instance.decay_age.is_none()
                && instance.duration > instance.age
        }) {
            return;
        }
        let start = self.instances.len();
        self.stage(skill, Stage::State, transform, 0.2, Some(actor), None, None);
        for instance in &mut self.instances[start..] {
            instance.aura = Some((skill, actor));
        }
    }
    pub(crate) fn set_missile_release_frame(
        &mut self,
        frame: menilla_world::runtime::actor_pose::MissileReleaseFrame,
    ) {
        self.ranged_release.frame = frame;
    }
    pub fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        ground: &dyn Fn(Vec2) -> f32,
        attachments: &dyn Fn(Option<u64>, u16) -> Option<Mat4>,
    ) {
        ammunition::select(self, snapshot);
        if self.run_id != snapshot.run_id {
            self.ranged_release.clear();
            self.instances.clear();
            self.chains.clear_run();
            self.known_projectiles.clear();
            self.visual_missiles.clear();
            self.flights.clear();
            self.summon_flights.clear();
            self.known_areas.clear();
            self.area_fraction.clear();
            self.hazard_lifecycle.clear();
            self.hazard_fraction.clear();
            self.run_id = snapshot.run_id;
            self.serial = (snapshot.seed as u32).max(1);
        }
        let dt = if snapshot.phase == Phase::Playing && dt.is_finite() {
            dt.clamp(0., 0.1)
        } else {
            0.
        };
        self.ranged_release.prepare(
            crate::presentation::class_presentation::primary_weapon(snapshot)
                .map(|weapon| weapon.display_id),
            snapshot.hero.hp > 0. && snapshot.phase != Phase::Menu,
        );
        self.summon_flights.retain(|_, times| {
            for time in times.iter_mut() {
                *time -= dt;
            }
            times.retain(|time| *time > 0.);
            !times.is_empty()
        });
        self.sync_world_objects(snapshot, ground);
        self.chains.sync(snapshot, events, dt, ground, attachments);
        self.hazard_lifecycle.retain(snapshot);
        for mark in &snapshot.class_marks {
            if let Some(enemy) = snapshot.enemies.iter().find(|enemy| {
                enemy.id == mark.target && enemy.hp > 0. && snapshot.phase != Phase::Menu
            }) {
                self.aura(
                    mark.skill,
                    Some(mark.target),
                    Mat4::from_translation(at(enemy.position, ground)),
                    true,
                );
            }
        }
        for dot in &snapshot.dot_effects {
            if let Some(enemy) = snapshot
                .enemies
                .iter()
                .find(|enemy| enemy.id == dot.target && enemy.hp > 0. && dot.remaining > 0.)
            {
                self.aura(
                    dot.skill,
                    Some(dot.target),
                    Mat4::from_translation(at(enemy.position, ground)),
                    true,
                );
            }
        }
        for aura in &snapshot.enemy_auras {
            if aura.remaining <= 0. || snapshot.phase == Phase::Menu {
                continue;
            }
            let Some(enemy) = snapshot
                .enemies
                .iter()
                .find(|e| e.id == aura.owner && e.hp > 0.)
            else {
                continue;
            };
            let key = (aura.owner, aura.spell_id);
            if self
                .instances
                .iter()
                .any(|i| i.enemy_aura == Some(key) && i.decay_age.is_none())
            {
                continue;
            }
            let start = self.instances.len();
            self.boss_stage(
                aura.spell_id,
                Stage::State,
                Mat4::from_translation(at(enemy.position, ground)),
                aura.remaining,
                Some(Some(aura.owner)),
            );
            for instance in &mut self.instances[start..] {
                instance.enemy_aura = Some(key);
            }
        }
        for buff in &snapshot.class_buffs {
            self.aura(
                buff.skill,
                None,
                Mat4::from_translation(at(snapshot.hero.position, ground)),
                buff.remaining > 0. && snapshot.hero.hp > 0.,
            );
        }
        if let Some(spell) = snapshot.hero.form_spell_id {
            if !self
                .instances
                .iter()
                .any(|instance| instance.source_aura == Some(spell) && instance.decay_age.is_none())
            {
                let start = self.instances.len();
                self.boss_stage(
                    spell,
                    Stage::State,
                    Mat4::from_translation(at(snapshot.hero.position, ground)),
                    0.2,
                    Some(None),
                );
                for instance in &mut self.instances[start..] {
                    instance.source_aura = Some(spell);
                }
            }
        }
        for event in events {
            match event {
                Event::SummonMissile {
                    id,
                    summon,
                    spell_id,
                    origin,
                    target,
                    target_position,
                    duration,
                } => {
                    self.summon_flights
                        .entry((*summon, *spell_id, *target))
                        .or_default()
                        .push(*duration + 3.);
                    self.boss_stage(
                        *spell_id,
                        Stage::Cast,
                        placement(*origin, *target_position, ground),
                        0.,
                        Some(Some(*summon)),
                    );
                    let launch_y = attachments(Some(*summon), 0x16)
                        .map_or_else(|| ground(*origin) + 0.9, |m| m.w_axis.y);
                    let target_y = attachments(Some(*target), 0x0f)
                        .map_or_else(|| ground(*target_position) + 0.9, |m| m.w_axis.y);
                    let source = Flight {
                        launch_y,
                        initial_remaining: duration.max(0.001),
                        target_actor: Some(*target),
                    };
                    let transform =
                        missile_placement(*origin, *target_position, *duration, &source, target_y);
                    let start = self.instances.len();
                    self.boss_stage(*spell_id, Stage::Missile, transform, *duration, None);
                    for instance in &mut self.instances[start..] {
                        instance.projectile = Some(*id);
                        instance.volley = Some(VolleyFlight {
                            skill: None,
                            position: *origin,
                            target_position: *target_position,
                            remaining: *duration,
                            last_target_y: None,
                            hold_first_frame: false,
                            source: Flight {
                                launch_y,
                                initial_remaining: duration.max(0.001),
                                target_actor: Some(*target),
                            },
                        });
                    }
                }
                Event::SummonHit {
                    summon,
                    spell_id,
                    target,
                    position,
                    ..
                } => {
                    if *spell_id > 0
                        && self
                            .summon_flights
                            .get_mut(&(*summon, *spell_id, *target))
                            .is_some_and(|times| times.pop().is_some())
                    {
                        self.boss_stage(
                            *spell_id,
                            Stage::Impact,
                            Mat4::from_translation(at(*position, ground)),
                            0.,
                            Some(Some(*target)),
                        );
                    }
                }
                Event::RuneCollected { kind, position, .. } => {
                    self.rune_collected(*kind, *position, snapshot, ground)
                }
                Event::SourceSpellVisual {
                    spell_id,
                    origin,
                    target,
                    duration,
                } => {
                    let transform = placement(*origin, *target, ground);
                    self.boss_stage(*spell_id, Stage::Cast, transform, 0., None);
                    self.boss_stage(
                        *spell_id,
                        Stage::Impact,
                        Mat4::from_translation(at(*target, ground)),
                        *duration,
                        None,
                    );
                }
                Event::Cast {
                    skill,
                    origin,
                    target,
                    duration,
                    radius,
                } => {
                    self.casts[index(*skill)] += 1;
                    let mut m = placement(*origin, *target, ground);
                    // Keep the source's 10 yd Nova art proportional to the core's current
                    // collision radius (9 yd at rank one), including later radius upgrades.
                    let source_radius = self.spells[index(*skill)].source_radius;
                    if matches!(
                        skill.definition().behavior,
                        survivors_core::SpellBehavior::SelfArea
                            | survivors_core::SpellBehavior::Cone
                            | survivors_core::SpellBehavior::Reactive
                    ) && *radius > 0.
                        && source_radius > 0.
                    {
                        m *= Mat4::from_scale(Vec3::splat(*radius / source_radius));
                    }
                    // Core spells are instantaneous. Precast is deliberately not fabricated after release.
                    self.stage(*skill, Stage::Cast, m, 0., Some(None), None, None);
                    // Flamestrike has a channel kit in the shared visual table, but its
                    // persistent area is not an ongoing caster channel. Only the actual
                    // channeled Blizzard owns a hand-channel presentation here.
                    if *skill == SkillId::IceBarrier {
                        self.aura(*skill, None, m, snapshot.hero.shield > 0.0);
                    } else if *skill == SkillId::Polymorph {
                        let actor = snapshot
                            .enemies
                            .iter()
                            .find(|e| e.position.distance(*target) < 0.001)
                            .map(|e| e.id);
                        let m = Mat4::from_translation(at(*target, ground));
                        self.stage(*skill, Stage::Impact, m, 0.0, actor.map(Some), None, None);
                        if let Some(actor) = actor {
                            self.aura(*skill, Some(actor), m, true);
                        }
                    }
                    if self.spells[index(*skill)].channeled && *duration > 0. {
                        self.stage(*skill, Stage::Channel, m, *duration, Some(None), None, None);
                    }
                }
                Event::MissileVisual {
                    id,
                    skill,
                    origin,
                    target,
                    target_position,
                    duration,
                } => {
                    if self.chains.supports(*skill) {
                        continue;
                    }
                    if !self.visual_missiles.insert(*id) {
                        continue;
                    }
                    let launch_y = attachments(None, 0x16)
                        .map_or_else(|| ground(*origin) + 0.9, |m| m.w_axis.y);
                    let start = self.instances.len();
                    let source = Flight {
                        launch_y,
                        initial_remaining: duration.max(0.001),
                        target_actor: Some(*target),
                    };
                    let target_y = attachments(Some(*target), 0x0f)
                        .map_or_else(|| ground(*target_position) + 0.9, |m| m.w_axis.y);
                    let transform =
                        missile_placement(*origin, *target_position, *duration, &source, target_y);
                    self.stage(
                        *skill,
                        Stage::Missile,
                        transform,
                        *duration,
                        None,
                        Some(*id),
                        None,
                    );
                    for instance in &mut self.instances[start..] {
                        instance.volley = Some(VolleyFlight {
                            skill: (*skill == SkillId::ArcaneMissiles).then_some(*skill),
                            position: *origin,
                            target_position: *target_position,
                            remaining: *duration,
                            last_target_y: None,
                            hold_first_frame: false,
                            source: Flight {
                                launch_y,
                                initial_remaining: duration.max(0.001),
                                target_actor: Some(*target),
                            },
                        });
                    }
                }
                Event::DotApplied {
                    skill,
                    target,
                    position,
                } => {
                    self.stage(
                        *skill,
                        Stage::Impact,
                        Mat4::from_translation(at(*position, ground)),
                        0.,
                        Some(Some(*target)),
                        None,
                        None,
                    );
                }
                Event::Hit {
                    target,
                    position,
                    skill,
                    ..
                } if !matches!(skill, SkillId::ArcaneMissiles | SkillId::FaerieFire) => {
                    // Faerie Fire's hit has a separate source-8921 visual; do
                    // not also apply the 770 mark impact to its neighbours.
                    let m = Mat4::from_translation(at(*position, ground));
                    self.stage(
                        *skill,
                        Stage::Impact,
                        m,
                        0.,
                        Some(Some(*target)),
                        None,
                        None,
                    );
                    if *skill == SkillId::FrostNova {
                        let duration = snapshot
                            .enemies
                            .iter()
                            .find(|e| e.id == *target)
                            .map_or(0., |e| e.root_remaining);
                        if duration > 0. {
                            self.stage(
                                *skill,
                                Stage::State,
                                m,
                                duration,
                                Some(Some(*target)),
                                None,
                                None,
                            );
                        }
                    }
                }
                Event::AmuletBurst {
                    position, spell_id, ..
                } if *spell_id > 0 => {
                    self.boss_stage(
                        *spell_id,
                        Stage::Cast,
                        Mat4::from_translation(at(*position, ground)),
                        0.,
                        None,
                    );
                }
                Event::AmuletHit {
                    target,
                    position,
                    spell_id,
                    ..
                }
                | Event::EnemyHazardHit {
                    target,
                    position,
                    spell_id,
                    ..
                } if *spell_id > 0 => {
                    self.boss_stage(
                        *spell_id,
                        Stage::Impact,
                        Mat4::from_translation(at(*position, ground)),
                        0.,
                        Some(Some(*target)),
                    );
                }
                Event::TalentPetCast { origin, target } => {
                    self.boss_stage(
                        116,
                        Stage::Cast,
                        placement(*origin, *target, ground),
                        0.,
                        None,
                    );
                    self.boss_stage(
                        116,
                        Stage::Impact,
                        Mat4::from_translation(at(*target, ground)),
                        0.,
                        None,
                    );
                }
                Event::RacialActivated {
                    spell_id,
                    position,
                    duration,
                    ..
                } => {
                    let frame = Mat4::from_translation(at(*position, ground));
                    self.boss_stage(*spell_id, Stage::Cast, frame, 0., Some(None));
                    self.boss_stage(*spell_id, Stage::State, frame, *duration, Some(None));
                }
                Event::RacialHit {
                    spell_id,
                    target,
                    position,
                    ..
                } => {
                    self.boss_stage(
                        *spell_id,
                        Stage::Impact,
                        Mat4::from_translation(at(*position, ground)),
                        0.,
                        Some(Some(*target)),
                    );
                }
                Event::RevivalPulse { position, .. } => {
                    let m = Mat4::from_translation(at(*position, ground));
                    self.boss_stage(15237, Stage::Cast, m, 0.0, Some(None));
                }
                Event::RevivalHit {
                    target, position, ..
                } => {
                    self.boss_stage(
                        15237,
                        Stage::Impact,
                        Mat4::from_translation(at(*position, ground)),
                        0.0,
                        Some(Some(*target)),
                    );
                }
                Event::SpellBurst {
                    skill,
                    position,
                    radius,
                } => {
                    let mut m = Mat4::from_translation(at(*position, ground));
                    let source = self.spells[index(*skill)].source_radius;
                    if source > 0.0 && *radius > 0.0 {
                        m *= Mat4::from_scale(Vec3::splat(*radius / source));
                    }
                    self.stage(*skill, Stage::Cast, m, 0.0, None, None, None);
                    self.stage(*skill, Stage::Impact, m, 0.0, None, None, None);
                }
                Event::BossAction {
                    id,
                    spell_id,
                    position,
                    target,
                    cast_time,
                    ..
                }
                | Event::EnemyCastStarted {
                    id,
                    spell_id,
                    position,
                    target,
                    cast_time,
                } if *spell_id > 0 => {
                    // Guardians share the original boss action executor but
                    // announce EnemyCastStarted, not BossAction. Both must use
                    // the same source SpellVisual precast/cast kits.
                    *self.boss_casts.entry(*spell_id).or_default() += 1;
                    self.hazard_lifecycle.begin(*id, *spell_id, *cast_time);
                    let m = placement(*position, *target, ground);
                    let stage = if *cast_time > 0.0 {
                        Stage::Precast
                    } else {
                        Stage::Cast
                    };
                    self.boss_stage(*spell_id, stage, m, *cast_time, Some(Some(*id)));
                }
                Event::EnemyHazardTriggered {
                    id,
                    owner,
                    spell_id,
                    position,
                    direction,
                    shape,
                    active_remaining,
                } => {
                    self.hazard_trigger(
                        snapshot,
                        *id,
                        *owner,
                        *spell_id,
                        *position,
                        *direction,
                        *shape,
                        *active_remaining,
                        ground,
                    );
                }
                _ => {}
            }
        }
        let live_projectiles = snapshot
            .projectiles
            .iter()
            .map(|p| p.id)
            .collect::<BTreeSet<_>>();
        for p in &snapshot.projectiles {
            // Arcane GO has already launched the whole visual volley; this snapshot belongs
            // to the later damage schedule and must never start a second visual.
            if p.skill == SkillId::ArcaneMissiles || self.visual_missiles.contains(&p.id) {
                continue;
            }
            if self.known_projectiles.insert(p.id) {
                if p.skill == SkillId::AutoShot {
                    if snapshot.hero.hp > 0. && snapshot.phase != Phase::Menu {
                        ammunition::enqueue(self, snapshot, p, ground, attachments);
                    }
                    continue;
                }
                let launch_y = if let Some(m) = attachments(None, 0x16) {
                    self.missile_height_samples += 1;
                    m.w_axis.y
                } else {
                    self.missile_height_fallbacks += 1;
                    ground(p.position) + 0.9
                };
                let target_actor = Some(p.target);
                self.flights.insert(
                    p.id,
                    Flight {
                        launch_y,
                        initial_remaining: p.remaining.max(0.01),
                        target_actor,
                    },
                );
                let m = placement(p.position, p.target_position, ground);
                self.stage(
                    p.skill,
                    Stage::Missile,
                    m,
                    p.remaining.max(0.01),
                    None,
                    Some(p.id),
                    None,
                );
            }
        }
        ammunition::launch(self, snapshot, ground, attachments);
        self.known_projectiles
            .retain(|id| live_projectiles.contains(id));
        self.flights.retain(|id, _| live_projectiles.contains(id));
        let live_areas = snapshot.areas.iter().map(|a| a.id).collect::<BTreeSet<_>>();
        for a in &snapshot.areas {
            if self.known_areas.insert(a.id) {
                let mut transform = Mat4::from_translation(at(a.position, ground));
                let source_radius = self.spells[index(a.skill)].source_radius;
                // The fire footprint follows the authoritative upgraded damage radius.
                // Blizzard shards already distribute using `a.radius` below.
                if a.radius > 0. && source_radius > 0. && !matches!(a.skill, SkillId::Blizzard) {
                    transform *= Mat4::from_scale(Vec3::splat(a.radius / source_radius));
                }
                self.stage(
                    a.skill,
                    Stage::Area,
                    transform,
                    a.remaining,
                    None,
                    None,
                    Some(a.id),
                );
            }
            if let Some((model, rate)) = self.spells[index(a.skill)].shard {
                let fraction = self.area_fraction.entry(a.id).or_default();
                *fraction += rate.max(0.) * dt;
                let births = (*fraction as usize).min(32);
                *fraction -= births as f32;
                for _ in 0..births {
                    let radius = a.radius * emit::rand01(&mut self.serial).sqrt();
                    let angle = emit::rand01(&mut self.serial) * std::f32::consts::TAU;
                    let p = Vec2::new(
                        a.position.x + radius * angle.cos(),
                        a.position.z + radius * angle.sin(),
                    );
                    self.spawn(
                        model,
                        Stage::Shard,
                        Mat4::from_translation(at(p, ground)),
                        0.,
                        None,
                        None,
                        None,
                    );
                }
            }
        }
        self.known_areas.retain(|id| live_areas.contains(id));
        self.area_fraction.retain(|id, _| live_areas.contains(id));
        self.sync_hazard_effects(snapshot, dt, ground);
        let mut remaining = MAX_PARTICLES.saturating_sub(
            self.instances
                .iter()
                .flat_map(|i| &i.pools)
                .map(|p| p.particles.len())
                .sum::<usize>(),
        );
        let mut visual_arrivals = Vec::new();
        for instance in &mut self.instances {
            let model = &self.models[instance.model];
            let dt = if instance.object_clock.is_some_and(|clock| clock.frozen) {
                0.
            } else {
                dt
            };
            instance.age += dt;
            if let Some(kind) = instance.rune_aura {
                instance.duration = instance.age
                    + snapshot
                        .runes
                        .buffs
                        .iter()
                        .find(|buff| buff.kind == kind)
                        .map_or(0., |buff| buff.remaining);
            }
            if instance.stage == Stage::Precast
                && instance.attached.is_some_and(|(actor, _)| {
                    actor.is_some_and(|id| {
                        !snapshot
                            .enemies
                            .iter()
                            .any(|enemy| enemy.id == id && enemy.hp > 0.)
                    })
                })
            {
                // A slain caster cannot retain a floating hand/fire precast.
                instance.duration = instance.age;
            }
            if let Some((skill, actor)) = instance.aura {
                let live = match skill {
                    SkillId::IceBarrier => snapshot.hero.shield > 0.0,
                    SkillId::Polymorph => snapshot
                        .enemies
                        .iter()
                        .any(|e| Some(e.id) == actor && e.polymorph_remaining > 0.0),
                    SkillId::FaerieFire | SkillId::HuntersMark => {
                        snapshot.phase != Phase::Menu
                            && snapshot
                                .class_marks
                                .iter()
                                .any(|mark| Some(mark.target) == actor && mark.skill == skill)
                            && snapshot
                                .enemies
                                .iter()
                                .any(|e| Some(e.id) == actor && e.hp > 0.)
                    }
                    _ if actor.is_some() => snapshot.dot_effects.iter().any(|dot| {
                        Some(dot.target) == actor && dot.skill == skill && dot.remaining > 0.
                    }),
                    _ => snapshot
                        .class_buffs
                        .iter()
                        .any(|buff| buff.skill == skill && buff.remaining > 0.),
                };
                instance.duration = if live {
                    instance.age + 0.1
                } else {
                    instance.age
                };
            }
            if let Some(spell) = instance.source_aura {
                instance.duration = if snapshot.hero.form_spell_id == Some(spell)
                    && snapshot.hero.hp > 0.
                    && snapshot.phase != Phase::Menu
                {
                    instance.age + 0.1
                } else {
                    instance.age
                };
            }
            if let Some((owner, spell)) = instance.enemy_aura {
                instance.duration = instance.age
                    + snapshot
                        .enemy_auras
                        .iter()
                        .find(|a| {
                            a.owner == owner
                                && a.spell_id == spell
                                && snapshot.phase != Phase::Menu
                                && snapshot.enemies.iter().any(|e| e.id == owner && e.hp > 0.)
                        })
                        .map_or(0., |a| a.remaining);
            }
            if let Some((actor, tag)) = instance.attached {
                if let Some(m) = attachments(actor, tag) {
                    instance.transform =
                        m * Mat4::from_scale(Vec3::splat(instance.attachment_scale));
                    self.attachment_samples += 1;
                } else {
                    self.attachment_misses += 1;
                    // A killed actor may disappear before its event is presented; preserve the event's world point.
                    instance.attached = None;
                }
            }
            hazards::update_instance(instance, snapshot, ground);
            if let Some(volley) = &mut instance.volley {
                if volley.remaining > 0.0 {
                    if let Some(enemy) = snapshot
                        .enemies
                        .iter()
                        .find(|e| Some(e.id) == volley.source.target_actor)
                    {
                        volley.target_position = enemy.position;
                    }
                    let flight_dt = if std::mem::take(&mut volley.hold_first_frame) {
                        0.
                    } else {
                        dt
                    };
                    let step = (flight_dt / volley.remaining.max(0.001)).clamp(0.0, 1.0);
                    volley.position =
                        volley.position + (volley.target_position - volley.position) * step;
                    volley.remaining = (volley.remaining - flight_dt).max(0.0);
                    let target_y = if let Some(m) = volley
                        .source
                        .target_actor
                        .and_then(|id| attachments(Some(id), 0x0f))
                    {
                        self.missile_height_samples += 1;
                        m.w_axis.y
                    } else {
                        self.missile_height_fallbacks += 1;
                        volley
                            .last_target_y
                            .unwrap_or_else(|| ground(volley.target_position) + 0.9)
                    };
                    volley.last_target_y = Some(target_y);
                    instance.transform = missile_placement(
                        volley.position,
                        volley.target_position,
                        volley.remaining,
                        &volley.source,
                        target_y,
                    );
                    instance.duration = instance.age + volley.remaining;
                    if volley.remaining == 0.0 {
                        if let Some(skill) = volley.skill {
                            visual_arrivals.push((
                                skill,
                                volley.source.target_actor,
                                Mat4::from_translation(Vec3::new(
                                    volley.target_position.x,
                                    target_y,
                                    volley.target_position.z,
                                )),
                            ));
                        }
                    }
                }
            } else if let Some(id) = instance.projectile {
                if let Some(p) = snapshot.projectiles.iter().find(|p| p.id == id) {
                    // The core owner decides arrival. A render-frame clock must not terminate
                    // a missile one tick early or during a long/stalled simulation frame.
                    instance.duration = instance.age + p.remaining.max(0.001);
                    if let Some(flight) = self.flights.get(&id) {
                        let target_y = if let Some(m) = flight
                            .target_actor
                            .and_then(|actor| attachments(Some(actor), 0x0f))
                        {
                            self.missile_height_samples += 1;
                            m.w_axis.y
                        } else {
                            self.missile_height_fallbacks += 1;
                            ground(p.target_position) + 0.9
                        };
                        instance.transform = missile_placement(
                            p.position,
                            p.target_position,
                            p.remaining,
                            flight,
                            target_y,
                        );
                    }
                } else {
                    instance.duration = instance.age;
                }
            }
            if instance.area.is_some_and(|id| !live_areas.contains(&id)) {
                instance.duration = instance.age;
            }
            if instance.age >= instance.duration && instance.decay_age.is_none() {
                instance.decay_age = Some(0.);
            }
            if let Some(t) = &mut instance.decay_age {
                *t += dt;
            }
            let (clip, t) = model.clock(instance);
            let seq = clip.map(|a| a.seq_index);
            let palette = pose::palette(
                &model.skeleton,
                &model.globals,
                clip,
                t,
                instance.age,
                instance.transform,
                self.eye,
                self.target,
            );
            let emitting = instance.decay_age.is_none() || model.has_live_decay(instance);
            for (e, pool) in model.emitters.iter().zip(&mut instance.pools) {
                let transform = instance.transform
                    * pose::basis()
                    * palette
                        .get(e.source.bone as usize)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                let (births, dropped) = simulate_pool(
                    &e.source,
                    pool,
                    transform,
                    seq,
                    t,
                    instance.age,
                    dt,
                    emitting,
                    &mut instance.rng,
                    &mut remaining,
                    ground,
                );
                self.spawned_particles += births as u64;
                self.dropped += dropped as u64;
            }
            for (r, trail) in model.ribbons.iter().zip(&mut instance.trails) {
                let transform = instance.transform
                    * pose::basis()
                    * palette
                        .get(r.source.bone as usize)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                self.ribbon_edges += simulate_trail(
                    &r.source,
                    trail,
                    transform,
                    clip.map_or(0, |a| a.anim_id),
                    t,
                    dt,
                    emitting,
                ) as u64;
            }
        }
        self.instances.retain(|i| {
            i.decay_age.is_none()
                || self.models[i.model].has_live_decay(i)
                || i.pools.iter().any(|p| !p.particles.is_empty())
                || i.trails.iter().any(|t| !t.edges.is_empty())
        });
        // Source CMissile arrival owns impact art. Damage log arrives separately and may be
        // offset by .12 * volley index; it creates only damage text, never another explosion.
        for (skill, actor, transform) in visual_arrivals {
            self.stage(
                skill,
                Stage::Impact,
                transform,
                0.0,
                actor.map(Some),
                None,
                None,
            );
        }
    }
    pub fn frame(
        &mut self,
        eye: Vec3,
        target: Vec3,
        receivers: &dyn Fn(Vec2, Vec2) -> Vec<[[f32; 3]; 3]>,
    ) -> FxFrame {
        self.set_view(eye, target);
        self.projected_batches = 0;
        self.projected_triangles = 0;
        let forward = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize();
        let mut ordered = self.instances.iter().collect::<Vec<_>>();
        ordered.sort_by(|a, b| {
            b.transform
                .w_axis
                .truncate()
                .distance_squared(eye)
                .total_cmp(&a.transform.w_axis.truncate().distance_squared(eye))
        });
        let mut frame = FxFrame {
            batches: Vec::new(),
        };
        for i in ordered {
            let first_batch = frame.batches.len();
            let model = &self.models[i.model];
            let (clip, t) = model.clock(i);
            let seq = clip.map(|a| a.seq_index);
            let palette = pose::palette(
                &model.skeleton,
                &model.globals,
                clip,
                t,
                i.age,
                i.transform,
                eye,
                target,
            );
            let draw_model = i.draw_geometry && (i.decay_age.is_none() || model.has_live_decay(i));
            if draw_model {
                for mesh in &model.meshes {
                    if let Some(mut batch) = mesh_batch(mesh, &palette, i.transform, seq, t, i.age)
                    {
                        if let Some(corners) = mesh.ground_corners.filter(|_| i.ground_anchor) {
                            if !ground::project(&mut batch, corners, receivers) {
                                continue;
                            }
                            self.projected_batches += 1;
                            self.projected_triangles += batch.indices.len() / 3;
                        }
                        frame.batches.push(batch);
                    }
                }
            }
            for (emitter, pool) in model.emitters.iter().zip(&i.pools) {
                let transform = i.transform
                    * pose::basis()
                    * palette
                        .get(emitter.source.bone as usize)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY);
                if let Some(geometry) = &emitter.geometry {
                    geometry::append(geometry, &emitter.source, pool, transform, eye, &mut frame);
                } else {
                    let b = particle_batch(emitter, pool, transform, right, up);
                    if !b.vertices.is_empty() {
                        frame.batches.push(b);
                    }
                }
            }
            for (r, trail) in model.ribbons.iter().zip(&i.trails) {
                let b = ribbon_batch(r, trail);
                if !b.vertices.is_empty() {
                    frame.batches.push(b);
                }
            }
            if i.tint != [1.; 4] {
                for batch in &mut frame.batches[first_batch..] {
                    for vertex in &mut batch.vertices {
                        for (channel, tint) in vertex.color.iter_mut().zip(i.tint) {
                            *channel *= tint;
                        }
                    }
                }
            }
        }
        frame.batches.extend(self.chains.frame(eye, target).batches);
        frame
    }
}

fn index(id: SkillId) -> usize {
    id.index()
}
fn normalize_model(path: &str) -> String {
    let p = path.replace('/', "\\");
    if p.to_ascii_lowercase().ends_with(".mdx") {
        format!("{}.m2", &p[..p.len() - 4])
    } else {
        p
    }
}
fn at(p: Vec2, ground: &dyn Fn(Vec2) -> f32) -> Vec3 {
    Vec3::new(p.x, ground(p), p.z)
}
fn placement(p: Vec2, target: Vec2, ground: &dyn Fn(Vec2) -> f32) -> Mat4 {
    let delta = Vec3::new(target.x - p.x, 0., target.z - p.z);
    let rotation = if delta.length_squared() > 1e-8 {
        Quat::from_rotation_arc(Vec3::NEG_Z, delta.normalize())
    } else {
        Quat::IDENTITY
    };
    Mat4::from_rotation_translation(rotation, at(p, ground))
}
fn missile_placement(
    p: Vec2,
    target: Vec2,
    remaining: f32,
    flight: &Flight,
    target_y: f32,
) -> Mat4 {
    let progress = (1. - remaining / flight.initial_remaining).clamp(0., 1.);
    let y = flight.launch_y + (target_y - flight.launch_y) * progress;
    let delta = Vec3::new(target.x - p.x, target_y - y, target.z - p.z);
    let rotation = if delta.length_squared() > 1e-8 {
        let yaw = (-delta.x).atan2(-delta.z);
        let pitch = delta.y.atan2(Vec3::new(delta.x, 0., delta.z).length());
        Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)
    } else {
        Quat::IDENTITY
    };
    Mat4::from_rotation_translation(rotation, Vec3::new(p.x, y, p.z))
}
fn particle_blend(blend: bf::ParticleBlend) -> FxBlend {
    match blend {
        bf::ParticleBlend::Add => FxBlend::Add,
        bf::ParticleBlend::Alpha => FxBlend::Alpha,
        bf::ParticleBlend::AlphaKey => FxBlend::AlphaKey,
        bf::ParticleBlend::Opaque => FxBlend::Opaque,
    }
}
fn batch(texture: usize, blend: FxBlend) -> FxBatch {
    FxBatch {
        texture,
        blend,
        vertices: Vec::new(),
        indices: Vec::new(),
        depth_write: matches!(blend, FxBlend::Opaque | FxBlend::AlphaKey),
        depth_test: true,
        two_sided: true,
        wrap_u: true,
        wrap_v: true,
        depth_bias: 0,
    }
}
fn quad(batch: &mut FxBatch, corners: [Vec3; 4], uv: [[f32; 2]; 4], color: [f32; 4]) {
    let n = batch.vertices.len() as u32;
    batch
        .vertices
        .extend(corners.into_iter().zip(uv).map(|(p, uv)| FxVertex {
            position: p.to_array(),
            uv,
            color,
        }));
    batch.indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
}

#[allow(clippy::too_many_arguments)] // Authored tracks, live bone frame and clocks are explicit simulation inputs.
fn simulate_pool(
    def: &ParticleEmitterDef,
    pool: &mut Pool,
    transform: Mat4,
    seq: Option<usize>,
    time: f32,
    age: f32,
    dt: f32,
    enabled: bool,
    rng: &mut u32,
    budget: &mut usize,
    ground: &dyn Fn(Vec2) -> f32,
) -> (usize, usize) {
    let now = def.params.sample(seq, time, age as f64);
    let anchored = !def.model_space();
    let origin = transform.transform_point3(Vec3::from(def.position));
    let delta = pool.previous.map_or(Vec3::ZERO, |p| origin - p);
    pool.previous = Some(origin);
    let follow = if def.follow_emitter() {
        def.follow_line().map_or(0., |(slope, base)| {
            (slope * delta.length() / dt.max(1e-6) + base).clamp(0., 1.)
        })
    } else {
        0.
    };
    pool.inherit_age += dt;
    if def.inherits_emitter_motion() && pool.inherit_age > 1. / 30. {
        pool.inherit_velocity = if pool.particles.is_empty() {
            Vec3::ZERO
        } else {
            delta * ((1. / 30.) / pool.inherit_age) * def.inherit_scale
        };
        pool.inherit_age = 0.;
    }
    let local_delta = if anchored {
        delta
    } else {
        transform.inverse().transform_vector3(delta)
    };
    let step = ParticleStep {
        dt,
        gravity: if anchored { Vec3::NEG_Y } else { Vec3::NEG_Z } * now.gravity,
        drag: def.drag,
        follow: local_delta * follow,
        kill_origin: def.kill_outbound().then_some(if anchored {
            origin
        } else {
            Vec3::from(def.position)
        }),
    };
    pool.particles.retain_mut(|p| integrate_particle(p, &step));
    let rate = def.timing.rate(seq, time, age as f64);
    let on = enabled && def.timing.emitting(seq, time, age as f64) && rate > 0.;
    let wanted = if def.burst() {
        if on && !pool.gate {
            rate.trunc() as usize
        } else {
            0
        }
    } else if on {
        pool.fraction += rate * dt;
        let n = pool.fraction as usize;
        pool.fraction -= n as f32;
        n
    } else {
        0
    };
    pool.gate = on;
    let count = wanted
        .min(MAX_POOL.saturating_sub(pool.particles.len()))
        .min(*budget);
    *budget -= count;
    for _ in 0..count {
        let (local, dir) = emit::emit_local(def, &now, rng);
        let variation = 1. + emit::rand_s11(rng) * now.speed_variation;
        let mut position = if anchored {
            transform.transform_point3(local)
        } else {
            local
        };
        let velocity = dir * now.emission_speed * variation;
        let mut velocity = if anchored {
            transform.transform_vector3(velocity)
        } else {
            velocity
        };
        if def.inherits_emitter_motion() && pool.inherit_velocity != Vec3::ZERO {
            velocity += if anchored {
                pool.inherit_velocity
            } else {
                transform.inverse().transform_vector3(pool.inherit_velocity)
            } * (1. + emit::rand_s11(rng) * now.speed_variation);
        }
        if def.ground_snap() && anchored {
            let height = ground(Vec2::new(position.x, position.z));
            position.y = height + def.over_life.sample(0.).size;
        }
        let (rotation, angular_velocity) = if def.geometry_model.is_some() {
            geometry::birth(
                anchored,
                Vec3::from(def.angular_velocity_min),
                Vec3::from(def.angular_velocity_max),
                def.tumble_random_sign(),
                transform,
                rng,
            )
        } else {
            (Quat::IDENTITY, Vec3::ZERO)
        };
        let phase = emit::next_u32(rng);
        let birth_age = if def.burst() {
            0.
        } else {
            emit::rand01(rng) * dt.min(0.1)
        };
        pool.particles.push(Particle {
            position,
            velocity,
            age: birth_age,
            life: now.lifespan.max(0.001),
            phase,
            fresh: true,
            rotation,
            angular_velocity,
        });
    }
    (count, wanted - count)
}

struct ParticleStep {
    dt: f32,
    gravity: Vec3,
    drag: f32,
    follow: Vec3,
    kill_origin: Option<Vec3>,
}

// Pinned benilla particles/sim.rs: pre-gravity displacement, half acceleration,
// post-step drag, and outbound kill measured relative to the live emitter.
fn integrate_particle(p: &mut Particle, step: &ParticleStep) -> bool {
    p.age += step.dt;
    if p.age >= p.life {
        return false;
    }
    if !p.fresh {
        p.position += step.follow;
    }
    p.fresh = false;
    geometry::integrate(&mut p.rotation, p.angular_velocity, step.dt);
    let velocity = p.velocity;
    p.position += velocity * step.dt + step.gravity * (0.5 * step.dt * step.dt);
    p.velocity += step.gravity * step.dt;
    p.velocity -= p.velocity * (step.dt * step.drag).min(1.);
    p.position.is_finite()
        && step
            .kill_origin
            .is_none_or(|origin| velocity.dot(p.position - origin) <= 0.)
}

fn particle_batch(
    emitter: &Emitter,
    pool: &Pool,
    transform: Mat4,
    right: Vec3,
    up: Vec3,
) -> FxBatch {
    let def = &emitter.source;
    let mut out = batch(emitter.texture, particle_blend(def.blend));
    for p in &pool.particles {
        let noise = emit::twinkle_noise(def.twinkle_speed, p.age, p.phase);
        if def.twinkle_percent < 1. && noise > def.twinkle_percent {
            continue;
        }
        let life = def.over_life.sample(p.age / p.life);
        let scale = if def.scale_size_by_instance() {
            transform.x_axis.truncate().length()
        } else {
            1.
        };
        let half = life.size * def.twinkle(noise) * scale;
        let center = if def.model_space() {
            transform.transform_point3(p.position)
        } else {
            p.position
        };
        let (base_r, base_u) = if def.xy_quad() {
            (
                transform.transform_vector3(Vec3::Y),
                transform.transform_vector3(Vec3::NEG_X),
            )
        } else {
            (right, up)
        };
        if def.head_tail != 1 {
            let angle = emit::spin_angle(def.spin, p.age, p.phase);
            let (s, c) = angle.sin_cos();
            let r = (base_r * c + base_u * s) * half;
            let u = (base_u * c - base_r * s) * half;
            quad(
                &mut out,
                [
                    center - r - u,
                    center + r - u,
                    center + r + u,
                    center - r + u,
                ],
                cell_uv(def.tile_cols, def.tile_rows, life.head_cell),
                life.color,
            );
        }
        if def.head_tail >= 1 {
            let velocity = if def.model_space() {
                transform.transform_vector3(p.velocity)
            } else {
                p.velocity
            };
            let tail = -velocity
                * if def.tail_clamps_to_age() {
                    def.tail_time.min(p.age)
                } else {
                    def.tail_time
                };
            let (tr, tu) = (tail.dot(right), tail.dot(up));
            let l2 = tr * tr + tu * tu;
            let uv = cell_uv(def.tile_cols, def.tile_rows, life.tail_cell);
            if l2 < 7.7e-4 {
                let r = right * half;
                let u = up * half;
                quad(
                    &mut out,
                    [
                        center - r - u,
                        center + r - u,
                        center + r + u,
                        center - r + u,
                    ],
                    uv,
                    life.color,
                );
            } else {
                let perp = (up * tr - right * tu) * (half / l2.sqrt());
                quad(
                    &mut out,
                    [
                        center - perp,
                        center + perp,
                        center + tail + perp,
                        center + tail - perp,
                    ],
                    [uv[0], uv[3], uv[2], uv[1]],
                    life.color,
                );
            }
        }
    }
    out
}
fn cell_uv(cols: u16, rows: u16, cell: u16) -> [[f32; 2]; 4] {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let x = (cell % cols) as f32 / cols as f32;
    let y = (cell / cols) as f32 / rows as f32;
    let u = x + 1. / cols as f32;
    let v = y + 1. / rows as f32;
    [[x, v], [u, v], [u, y], [x, y]]
}

fn mesh_batch(
    mesh: &Mesh,
    palette: &[Mat4],
    transform: Mat4,
    seq: Option<usize>,
    time: f32,
    age: f32,
) -> Option<FxBatch> {
    let m = &mesh.source;
    let alpha = m
        .alpha_anim
        .as_ref()
        .map_or(1., |a| a.sample(seq, time, age as f64));
    if alpha < 1e-4 {
        return None;
    }
    let mut rgb = m
        .rgb_anim
        .as_ref()
        .map_or([1.; 3], |a| a.sample(a.clock(time, age as f64)));
    if let Some(a) = m.rgb_seq.as_ref().and_then(|a| a.seq(seq)) {
        rgb = pose::sample_key(a, time, age as f64, [1.; 3]);
    }
    let blend = if m.additive {
        FxBlend::Add
    } else {
        match m.blend {
            bf::ModelBlend::Opaque => FxBlend::Opaque,
            bf::ModelBlend::AlphaTest => FxBlend::AlphaKey,
            bf::ModelBlend::Blend => FxBlend::Alpha,
            bf::ModelBlend::Mod => FxBlend::Multiply,
            bf::ModelBlend::Mod2x => FxBlend::Mod2x,
        }
    };
    let mut b = batch(mesh.texture, blend);
    b.depth_write = !m.no_depth_write;
    b.depth_test = !m.no_depth_test;
    b.two_sided = m.two_sided;
    b.wrap_u = m.wrap_x;
    b.wrap_v = m.wrap_y;
    let uv_translation = m.uv_seq.as_ref().and_then(|a| a.seq(seq)).map_or_else(
        || {
            m.uv_anim
                .as_ref()
                .map_or([0.; 2], |a| a.sample(a.clock(time, age as f64)))
        },
        |a| pose::sample_key(a, time, age as f64, [0.; 2]),
    );
    let uv_rotation = m
        .uv_rot_seq
        .as_ref()
        .and_then(|a| a.seq(seq))
        .map_or([0., 0., 0., 1.], |a| {
            pose::sample_key(a, time, age as f64, [0., 0., 0., 1.])
        });
    let uv_scale = m
        .uv_scale_seq
        .as_ref()
        .and_then(|a| a.seq(seq))
        .map_or([1.; 2], |a| pose::sample_key(a, time, age as f64, [1.; 2]));
    let root = transform * pose::basis();
    for (n, p) in m.positions.iter().enumerate() {
        let p = Vec3::from(*p);
        let mut posed = Vec3::ZERO;
        if let (Some(joints), Some(weights)) = (m.joints.get(n), m.weights.get(n)) {
            for (j, w) in joints.iter().zip(weights) {
                if *w > 0. {
                    posed += palette
                        .get(*j as usize)
                        .copied()
                        .unwrap_or(Mat4::IDENTITY)
                        .transform_point3(p)
                        * *w;
                }
            }
        } else {
            posed = p;
        }
        let mut color = m.vertex_colors.get(n).copied().unwrap_or([1.; 4]);
        if m.rgb_anim.is_some() || m.rgb_seq.is_some() {
            color[..3].copy_from_slice(&rgb);
        }
        color[3] *= alpha;
        b.vertices.push(FxVertex {
            position: root.transform_point3(posed).to_array(),
            uv: bf::uv_transform(
                m.uvs.get(n).copied().unwrap_or([0.; 2]),
                uv_translation,
                uv_rotation,
                uv_scale,
            ),
            color,
        });
    }
    b.indices = m.indices.clone();
    Some(b)
}

fn simulate_trail(
    def: &RibbonEmitterDef,
    trail: &mut Trail,
    transform: Mat4,
    anim: u16,
    time: f32,
    dt: f32,
    emitting: bool,
) -> usize {
    trail.age += dt;
    for edge in &mut trail.edges {
        let gravity = def.gravity * (2. * edge.age + dt) * dt;
        edge.top.y += gravity;
        edge.bottom.y += gravity;
        edge.age += dt;
    }
    trail.edges.retain(|e| e.age < def.edge_lifetime);
    trail.visible = def.visible.as_ref().is_none_or(|v| v.at(anim, time));
    trail.head = None;
    if !emitting || !trail.visible {
        return 0;
    }
    let node = transform.transform_point3(Vec3::from(def.position));
    let axis = transform.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
    let above = def.height_above.sample_ms(trail.age * 1000.).max(0.);
    let below = def.height_below.sample_ms(trail.age * 1000.).max(0.);
    trail.head = Some((node + axis * above, node - axis * below));
    trail.fraction += def.edges_per_second * dt;
    let n = trail.fraction as usize;
    trail.fraction -= n as f32;
    let n = n.min(MAX_EDGES.saturating_sub(trail.edges.len()));
    for k in 0..n {
        trail.edges.push(Edge {
            top: node + axis * above,
            bottom: node - axis * below,
            age: dt * (n - 1 - k) as f32 / n as f32,
        });
    }
    n
}
fn ribbon_batch(r: &Ribbon, trail: &Trail) -> FxBatch {
    let def = &r.source;
    let blend = match def.blend_mode {
        Some(3) => FxBlend::NoAlphaAdd,
        Some(4) => FxBlend::Add,
        Some(5) => FxBlend::Multiply,
        Some(6) => FxBlend::Mod2x,
        _ => particle_blend(def.blend),
    };
    let mut b = batch(r.texture, blend);
    if !trail.visible {
        return b;
    }
    let rgb = def.color.sample_ms(trail.age * 1000.);
    let color = [
        rgb[0],
        rgb[1],
        rgb[2],
        def.alpha.sample_ms(trail.age * 1000.).max(0.),
    ];
    let uv = cell_uv(def.tile_cols, def.tile_rows, def.tex_slot);
    let pairs = trail
        .head
        .into_iter()
        .map(|(top, bottom)| (top, bottom, 0.))
        .chain(
            trail
                .edges
                .iter()
                .rev()
                .map(|e| (e.top, e.bottom, (e.age / def.edge_lifetime).clamp(0., 1.))),
        )
        .collect::<Vec<_>>();
    for pair in pairs.windows(2) {
        let u0 = uv[0][0] + (uv[1][0] - uv[0][0]) * pair[0].2;
        let u1 = uv[0][0] + (uv[1][0] - uv[0][0]) * pair[1].2;
        quad(
            &mut b,
            [pair[0].1, pair[1].1, pair[1].0, pair[0].0],
            [
                [u0, uv[0][1]],
                [u1, uv[0][1]],
                [u1, uv[2][1]],
                [u0, uv[2][1]],
            ],
            color,
        );
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faerie_fire_state_tracks_marks_without_restarting_and_reuses_class_spell_kits() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "synthetic-mark-fixture".into(),
            meshes: vec![],
            skeleton: Skeleton { bones: vec![] },
            globals: vec![],
            animations: vec![],
            emitters: vec![],
            ribbons: vec![],
        });
        fx.spells[index(SkillId::FaerieFire)]
            .bindings
            .push(Binding {
                stage: Stage::State,
                model: 0,
                attachment: 15,
            });
        fx.spells[index(SkillId::Moonfire)].bindings.push(Binding {
            stage: Stage::Impact,
            model: 0,
            attachment: 15,
        });
        let simulation = survivors_core::Simulation::new(42);
        let before = simulation.state_hash();
        let (mut snapshot, _) = preview_step(&simulation.snapshot(), SkillId::FaerieFire, 0.);
        snapshot.enemies.truncate(1);
        let first = snapshot.enemies[0].id;
        let mut replacement = snapshot.enemies[0].clone();
        replacement.id += 1;
        let second = replacement.id;
        snapshot.enemies.push(replacement);
        snapshot.class_marks = vec![survivors_core::ClassMarkSnapshot {
            skill: SkillId::FaerieFire,
            target: first,
        }];
        let ground = |_: Vec2| 0.;
        let attachments = |actor: Option<u64>, _: u16| {
            Some(Mat4::from_translation(Vec3::new(
                if actor == Some(first) { 1. } else { 2. },
                1.,
                -8.,
            )))
        };
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert_eq!(fx.instances.len(), 1);
        assert_eq!(fx.instances[0].attached, Some((Some(first), 15)));
        let count = fx.spawned_instances;
        for _ in 0..120 {
            fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        }
        assert_eq!(
            fx.spawned_instances, count,
            "persistent aura is not a repeated impact"
        );
        assert!(fx.instances[0].decay_age.is_none());
        let age = fx.instances[0].age;
        snapshot.phase = Phase::Paused;
        fx.sync(&snapshot, &[], 1., &ground, &attachments);
        assert_eq!(fx.instances[0].age, age);

        snapshot.phase = Phase::Playing;
        snapshot.class_marks[0].target = second;
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert!(
            fx.instances
                .iter()
                .filter(|i| i.aura == Some((SkillId::FaerieFire, Some(first))))
                .all(|i| i.decay_age.is_some())
        );
        assert!(
            fx.instances
                .iter()
                .any(|i| i.aura == Some((SkillId::FaerieFire, Some(second)))
                    && i.decay_age.is_none()
                    && i.transform.w_axis.x == 2.)
        );
        snapshot.enemies[1].hp = 0.;
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert!(
            fx.instances
                .iter()
                .filter(|i| i.aura.is_some())
                .all(|i| i.decay_age.is_some())
        );
        fx.sync(
            &snapshot,
            &[Event::SourceSpellVisual {
                spell_id: 8921,
                origin: Vec2::ZERO,
                target: Vec2::new(3., -4.),
                duration: 0.3,
            }],
            1. / 60.,
            &ground,
            &attachments,
        );
        assert!(
            fx.instances
                .iter()
                .any(|i| i.stage == Stage::Impact && i.decay_age.is_none()),
            "8921 must reuse loaded Moonfire art even without a boss catalog entry"
        );
        snapshot.run_id += 1;
        snapshot.class_marks.clear();
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert!(fx.instances.is_empty());
        assert_eq!(simulation.state_hash(), before);
    }

    #[test]
    #[ignore = "reads original client MPQ guardian SpellVisual models and textures"]
    fn guardian_cast_routes_original_precast_and_impact_without_advancing_rules() {
        let mut fx = BenillaEffects::load(Path::new(r"Data")).unwrap();
        let simulation = survivors_core::Simulation::new(42);
        let before = simulation.state_hash();
        let mut snapshot = simulation.snapshot();
        snapshot.phase = Phase::Playing;
        let actor = 700;
        snapshot.enemies.push(survivors_core::EnemySnapshot {
            id: actor,
            position: Vec2::new(0., -8.),
            hp: 100.,
            max_hp: 100.,
            radius: 1.,
            boss: false,
            boss_id: None,
            archetype_id: 609,
            elite: true,
            casting: None,
            attack_range: 2.,
            attack_cooldown_remaining: 0.,
            speed: 0.,
            root_remaining: 0.,
            slow_remaining: 0.,
            polymorph_remaining: 0.,
        });
        let ground = |_: Vec2| 0.;
        let attachments =
            |_: Option<u64>, _: u16| Some(Mat4::from_translation(Vec3::new(0., 1., -8.)));
        assert!(
            fx.boss_spells.contains_key(&6524),
            "guardian ground slam is loaded"
        );
        assert!(
            fx.boss_spells[&133]
                .bindings
                .iter()
                .any(|b| b.stage == Stage::Precast)
        );
        fx.sync(
            &snapshot,
            &[Event::EnemyCastStarted {
                id: actor,
                spell_id: 133,
                position: Vec2::new(0., -8.),
                target: Vec2::ZERO,
                cast_time: 1.6,
            }],
            1. / 60.,
            &ground,
            &attachments,
        );
        assert_eq!(fx.boss_casts[&133], 1);
        assert!(
            fx.instances.iter().any(|i| i.stage == Stage::Precast
                && i.attached.is_some_and(|(id, _)| id == Some(actor)))
        );
        let ages = fx.instances.iter().map(|i| i.age).collect::<Vec<_>>();
        snapshot.phase = Phase::Paused;
        fx.sync(&snapshot, &[], 1., &ground, &attachments);
        assert_eq!(ages, fx.instances.iter().map(|i| i.age).collect::<Vec<_>>());
        snapshot.phase = Phase::Playing;
        fx.sync(
            &snapshot,
            &[Event::EnemyHazardTriggered {
                id: 71,
                owner: actor,
                spell_id: 133,
                position: Vec2::ZERO,
                direction: Vec2::new(0., 1.),
                shape: survivors_core::HazardShape::Circle { radius: 3. },
                active_remaining: 0.,
            }],
            1. / 60.,
            &ground,
            &attachments,
        );
        assert!(fx.instances.iter().any(|i| i.stage == Stage::Impact));
        // Region tag 23 retains the original State binding until the core
        // removes the shield (expiry, crystal mechanic, or owner death).
        assert!(
            fx.boss_spells[&642]
                .bindings
                .iter()
                .any(|b| b.stage == Stage::State)
        );
        snapshot
            .enemy_auras
            .push(survivors_core::EnemyAuraSnapshot {
                owner: actor,
                spell_id: 642,
                remaining: 4.,
            });
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert!(
            fx.instances
                .iter()
                .any(|i| i.enemy_aura == Some((actor, 642))
                    && i.stage == Stage::State
                    && i.decay_age.is_none())
        );
        snapshot.enemy_auras.clear();
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments);
        assert!(
            fx.instances
                .iter()
                .filter(|i| i.enemy_aura == Some((actor, 642)))
                .all(|i| i.decay_age.is_some())
        );
        // Environmental damage still presents a resolved impact when the
        // target was removed in the same simulation batch. It cannot borrow
        // a dead target's attachment or resurrect a gameplay projectile.
        snapshot.enemies.clear();
        let before_impact = fx.serial;
        let no_attachments = |_: Option<u64>, _: u16| None;
        let point = Vec2::new(3., -4.);
        fx.sync(
            &snapshot,
            &[Event::EnemyHazardHit {
                owner: actor,
                target: actor,
                spell_id: 133,
                position: point,
                damage: 17.,
            }],
            1. / 60.,
            &ground,
            &no_attachments,
        );
        assert!(fx.serial != before_impact);
        assert!(fx.instances.iter().any(|i| i.stage == Stage::Impact
            && i.attached.is_none()
            && (i.transform.w_axis.truncate() - at(point, &ground)).length() < 0.001));
        assert!(
            fx.instances
                .iter()
                .filter(|i| i.stage == Stage::Precast)
                .all(|i| i.decay_age.is_some())
        );
        assert_eq!(simulation.state_hash(), before);
    }

    #[test]
    #[ignore = "reads original client MPQ models and textures; CPU effect sampling"]
    fn all_original_mage_effects_follow_projectile_area_and_aura_owners() {
        let mut fx = BenillaEffects::load(Path::new(r"Data")).unwrap();
        let simulation = survivors_core::Simulation::new(42);
        let before = simulation.state_hash();
        let mut base = simulation.snapshot();
        let ground = |_: Vec2| 0.;
        let attachments = |_: Option<u64>, _: u16| Some(Mat4::IDENTITY);
        assert!(
            fx.spells[index(SkillId::Fireball)]
                .bindings
                .iter()
                .any(|b| {
                    b.stage == Stage::Missile && fx.models[b.model].path.contains("Fireball")
                })
        );
        assert!(
            fx.spells[index(SkillId::FireBlast)]
                .bindings
                .iter()
                .any(|b| b.stage == Stage::Impact)
        );
        assert!(
            fx.spells[index(SkillId::ArcaneMissiles)]
                .bindings
                .iter()
                .any(|b| b.stage == Stage::Missile
                    && fx.models[b.model].path.contains("Arcane_Missile_Lvl2"))
        );
        assert!(!fx.spells[index(SkillId::Flamestrike)].channeled);
        for skill in SkillId::RUNTIME {
            base.run_id += 1;
            let mut emitted = false;
            for frame in 0..300 {
                let (snapshot, events) = preview_step(&base, skill, frame as f32 / 60.);
                fx.sync(&snapshot, &events, 1. / 60., &ground, &attachments);
                if skill == SkillId::ArcaneMissiles && matches!(frame, 21 | 30) {
                    let missiles = fx
                        .instances
                        .iter()
                        .filter(|i| i.stage == Stage::Missile && i.decay_age.is_none())
                        .collect::<Vec<_>>();
                    assert_eq!(
                        missiles.len(),
                        4,
                        "the original GO dispatches the whole volley immediately"
                    );
                    for missile in missiles {
                        assert!(
                            fx.models[missile.model]
                                .path
                                .contains("Arcane_Missile_Lvl2")
                        );
                        assert!(
                            missile.attached.is_none(),
                            "missile must follow its core owner, not a caster hand"
                        );
                        assert!(missile.volley.is_some());
                        let travelled = (frame + 1) as f32 / 60.0 * 20.0;
                        assert!(
                            (missile.transform.w_axis.x - snapshot.hero.position.x).abs() < 1e-5
                        );
                        assert!(
                            (missile.transform.w_axis.z - (snapshot.hero.position.z - travelled))
                                .abs()
                                < 1e-3
                        );
                    }
                }
                if skill == SkillId::ArcaneMissiles && frame > 72 {
                    assert!(
                        fx.instances
                            .iter()
                            .filter(|i| i.stage == Stage::Missile)
                            .all(|i| i.decay_age.is_some())
                    );
                    assert!(fx.known_projectiles.is_empty());
                    assert!(fx.flights.is_empty());
                }
                if frame % 10 == 0 {
                    let draw = fx.frame(Vec3::new(0., 7., 14.), Vec3::ZERO, &|_, _| {
                        vec![
                            [[-20., 0., -20.], [20., 0., -20.], [20., 0., 20.]],
                            [[-20., 0., -20.], [20., 0., 20.], [-20., 0., 20.]],
                        ]
                    });
                    emitted |= draw.batches.iter().any(|b| !b.indices.is_empty());
                    assert!(
                        draw.batches.iter().flat_map(|b| &b.vertices).all(|v| {
                            v.position
                                .iter()
                                .chain(&v.uv)
                                .chain(&v.color)
                                .all(|x| x.is_finite())
                        }),
                        "non-finite source effect geometry: {skill:?}"
                    );
                }
                if skill == SkillId::Flamestrike && frame == 1 {
                    let area = fx
                        .instances
                        .iter()
                        .find(|i| i.stage == Stage::Area)
                        .unwrap();
                    assert_eq!(area.area, Some(9_000_003));
                    assert!(area.projectile.is_none());
                    assert!((area.transform.w_axis.z + 5.).abs() < 1e-5);
                    assert!(!fx.instances.iter().any(|i| i.stage == Stage::Channel));
                }
                if frame > 61 && skill == SkillId::Fireball {
                    assert!(
                        fx.instances
                            .iter()
                            .filter(|i| i.stage == Stage::Missile)
                            .all(|i| i.decay_age.is_some())
                    );
                }
                if frame > 241 && skill == SkillId::Flamestrike {
                    assert!(
                        fx.instances
                            .iter()
                            .filter(|i| i.stage == Stage::Area)
                            .all(|i| i.decay_age.is_some())
                    );
                }
            }
            assert!(
                emitted,
                "source effect never produced a drawable: {skill:?}"
            );
        }
        assert_eq!(
            simulation.state_hash(),
            before,
            "presentation mutated gameplay"
        );
        assert_eq!(fx.dropped, 0);
        println!("{}", serde_json::to_string_pretty(&fx.stats()).unwrap());
    }

    #[test]
    fn arcane_preview_has_immediate_visual_volley_and_staggered_damage() {
        let simulation = survivors_core::Simulation::new(42);
        let before = simulation.state_hash();
        let base = simulation.snapshot();
        let source = SkillId::ArcaneMissiles.definition();
        assert_eq!(source.targets, 4);
        assert_eq!(source.speed, 20.0);
        let mut releases = Vec::new();
        let mut hits = 0;
        let mut visuals = Vec::new();
        let mut previous = BTreeMap::<u64, Vec2>::new();
        for frame in 0..90 {
            let (snapshot, events) =
                preview_step(&base, SkillId::ArcaneMissiles, frame as f32 / 60.0);
            for event in events {
                match event {
                    Event::MissileVisual {
                        id,
                        skill: SkillId::ArcaneMissiles,
                        duration,
                        ..
                    } => {
                        visuals.push((frame, id));
                        assert!((duration - 0.6).abs() < 1e-6);
                    }
                    Event::Cast {
                        skill: SkillId::ArcaneMissiles,
                        ..
                    } => releases.push(frame),
                    Event::Hit {
                        skill: SkillId::ArcaneMissiles,
                        ..
                    } => hits += 1,
                    _ => {}
                }
            }
            if frame == 21 {
                assert_eq!(snapshot.projectiles.len(), 3);
            }
            if frame == 30 {
                assert_eq!(snapshot.projectiles.len(), 4);
            }
            let mut current = BTreeMap::new();
            for projectile in snapshot.projectiles {
                if let Some(position) = previous.get(&projectile.id) {
                    assert!(
                        (projectile.position.distance(*position) - source.speed / 60.0).abs()
                            < 1e-4
                    );
                }
                assert!(current.insert(projectile.id, projectile.position).is_none());
            }
            previous = current;
        }
        assert_eq!(
            releases,
            vec![0],
            "one caster gesture per four-missile volley"
        );
        assert_eq!(hits, 4);
        assert_eq!(visuals.len(), 4);
        assert!(visuals.iter().all(|(frame, _)| *frame == 0));
        assert_eq!(
            visuals
                .iter()
                .map(|(_, id)| *id)
                .collect::<BTreeSet<_>>()
                .len(),
            4
        );
        assert!(previous.is_empty());
        assert_eq!(
            simulation.state_hash(),
            before,
            "presentation preview must not mutate rules"
        );
    }

    fn particle(position: Vec3, velocity: Vec3) -> Particle {
        Particle {
            position,
            velocity,
            age: 0.,
            life: 4.,
            phase: 0,
            fresh: true,
            rotation: Quat::IDENTITY,
            angular_velocity: Vec3::ZERO,
        }
    }

    #[test]
    fn missile_keeps_core_xz_and_interpolates_live_bone_height() {
        let flight = Flight {
            launch_y: 2.,
            initial_remaining: 1.,
            target_actor: Some(7),
        };
        let p = Vec2::new(3., -4.);
        let target = Vec2::new(3., -8.);
        let m = missile_placement(p, target, 0.5, &flight, 1.);
        assert_eq!(m.w_axis.truncate(), Vec3::new(3., 1.5, -4.));
        let direction = Vec3::new(0., -0.5, -4.).normalize();
        assert!(
            m.transform_vector3(Vec3::NEG_Z)
                .abs_diff_eq(direction, 1e-5)
        );
    }

    #[test]
    fn particle_gravity_matches_ballistic_displacement_at_different_frame_rates() {
        for frames in [30, 60, 144] {
            let mut p = particle(Vec3::new(0., 10., 0.), Vec3::X * 2.);
            let step = ParticleStep {
                dt: 1. / frames as f32,
                gravity: Vec3::NEG_Y * 9.8,
                drag: 0.,
                follow: Vec3::ZERO,
                kill_origin: None,
            };
            for _ in 0..frames {
                assert!(integrate_particle(&mut p, &step));
            }
            assert!(p.position.abs_diff_eq(Vec3::new(2., 5.1, 0.), 0.0001));
            assert!(p.velocity.abs_diff_eq(Vec3::new(2., -9.8, 0.), 0.0001));
        }
    }

    #[test]
    fn outbound_kill_is_translation_invariant_and_uses_pre_gravity_velocity() {
        for origin in [Vec3::ZERO, Vec3::new(100., 40., -500.)] {
            let step = ParticleStep {
                dt: 0.1,
                gravity: Vec3::NEG_Y * 100.,
                drag: 0.,
                follow: Vec3::ZERO,
                kill_origin: Some(origin),
            };
            let mut inward = particle(origin + Vec3::X, Vec3::NEG_X);
            let mut outward = particle(origin + Vec3::X, Vec3::X);
            assert!(integrate_particle(&mut inward, &step));
            assert!(!integrate_particle(&mut outward, &step));
        }
    }

    #[test]
    fn ribbon_connects_live_head_between_commits_and_drains_after_owner_loss() {
        use bf::ValueTrack;
        let track = |v| ValueTrack {
            keys: vec![(0, v)],
            interp: 0,
        };
        let def = RibbonEmitterDef {
            bone: 0,
            position: [0.; 3],
            texture: None,
            blend: bf::ParticleBlend::Alpha,
            blend_mode: None,
            color: ValueTrack {
                keys: vec![(0, [1.; 3])],
                interp: 0,
            },
            alpha: track(1.),
            height_above: track(0.5),
            height_below: track(0.5),
            edges_per_second: 10.,
            edge_lifetime: 1.,
            gravity: 0.,
            tile_rows: 1,
            tile_cols: 1,
            tex_slot: 0,
            visible: None,
        };
        let mut trail = Trail::default();
        simulate_trail(&def, &mut trail, Mat4::IDENTITY, 0, 0., 0.1, true);
        let live = Mat4::from_translation(Vec3::X);
        simulate_trail(&def, &mut trail, live, 0, 0.12, 0.02, true);
        assert_eq!(trail.edges.len(), 1);
        let r = Ribbon {
            source: def,
            texture: 0,
        };
        let b = ribbon_batch(&r, &trail);
        assert_eq!(b.vertices.len(), 4);
        assert_eq!(b.vertices[0].position[0], 1.);
        assert_eq!(b.vertices[1].position[0], 0.);
        assert_eq!(b.vertices[0].uv[0], 0.);
        assert!(b.vertices[1].uv[0] > 0.);
        let first_edge = (trail.edges[0].top, trail.edges[0].bottom);
        for step in 1..=8 {
            let moving = Mat4::from_rotation_translation(
                Quat::from_rotation_z(step as f32 * 0.1),
                Vec3::new(1. + step as f32 * 0.3, 0., step as f32 * 0.2),
            );
            simulate_trail(
                &r.source,
                &mut trail,
                moving,
                0,
                0.12 + step as f32 * 0.02,
                0.02,
                true,
            );
        }
        assert_eq!(
            (trail.edges[0].top, trail.edges[0].bottom),
            first_edge,
            "committed world edges must not move when the missile rotates/translates"
        );
        let strip = ribbon_batch(&r, &trail);
        let quads = strip.vertices.as_chunks::<4>().0;
        assert!(quads.len() >= 2);
        for pair in quads.windows(2) {
            assert_eq!(pair[0][1].position, pair[1][0].position);
            assert_eq!(pair[0][2].position, pair[1][3].position);
            assert_eq!(
                pair[0][1].uv, pair[1][0].uv,
                "adjacent segments must share U; no per-segment texture restart"
            );
            assert_eq!(pair[0][2].uv, pair[1][3].uv);
            assert!(pair[0][0].uv[0] <= pair[0][1].uv[0]);
        }
        simulate_trail(&r.source, &mut trail, live, 0, 0.14, 0.02, false);
        assert!(trail.head.is_none());
        simulate_trail(&r.source, &mut trail, live, 0, 1.2, 1.2, false);
        assert!(trail.edges.is_empty());
    }

    #[test]
    fn source_flight_clock_clamps_nonlooping_tracks_and_wraps_only_authored_loops() {
        assert_eq!(sequence_time(1.2, 1.0, false), 1.0);
        assert!((sequence_time(1.2, 1.0, true) - 0.2).abs() < 1e-6);
    }
}
