//! WoW effect runtime adapted from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! This is a presentation consumer: only survivors_core determines hits, areas and missiles.
//! Original M2/BLP data is read from the caller's client; no generated alpha approximation.
#[path = "benilla_effects/ammunition.rs"]
mod ammunition;
#[path = "benilla_effects/chains.rs"]
mod chains;
pub(crate) mod hazards;
mod worker;
#[cfg(target_arch = "wasm32")]
pub(crate) use worker::{WorkerPart as EffectWorkerPart, WorkerReceiver as EffectWorkerReceiver};
mod model_events;
#[path = "benilla_effects/world_objects.rs"]
mod world_objects;

use super::wow_auras;
use anyhow::{Context, Result};
use benilla_formats::{self as bf, Chain, ParticleEmitterDef};
#[cfg(test)]
use benilla_formats::{RibbonEmitterDef, Skeleton};
use menilla_assets::effects::{FxFrame, FxTexture};
use menilla_assets::source_attachments::Endpoint;
use menilla_assets::spell_visual::{SourceSpellCatalog, SpellVisualDefinition};
use menilla_world::effects::kernel::{
    self, geometry, ground, mesh_batch, ribbon_batch, simulate_trail, InstanceSource, Model,
    ObjectClock, Pool, Stage, Trail, MAX_POOL,
};
#[cfg(test)]
use menilla_world::effects::kernel::{
    integrate_particle, sequence_time, Particle, ParticleStep, Ribbon,
};
use menilla_world::effects::missile::{CoreFrame, Flight, Runtime as MissileRuntime, SoundEvent};
use menilla_world::effects::{lighting, pose, SourceEffectFrame};
use menilla_world::{
    effects::weapon_trail::{UnitFrame as WeaponTrailUnit, WeaponTrailRuntime},
    runtime::source_camera_shake::{CameraShakes, ShakeData},
};
use myth::prelude::{Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};
use survivors_core::{Event, Phase, SkillId, Snapshot, Vec2};

const MAX_INSTANCES: usize = 384;
const MAX_PARTICLES: usize = 8192;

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
    snapshot.hero.absorb_aura_spell_id =
        (skill == SkillId::IceBarrier && time < 4.).then_some(skill.definition().spell_id);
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
        level: 1,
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
                        caster: survivors_core::ProjectileCaster::Hero,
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
                    caster: survivors_core::ProjectileCaster::Hero,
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
        SkillId::IceBarrier => {}
        SkillId::Polymorph => {
            if first {
                events.push(Event::SpellApplied {
                    skill,
                    target: ENEMY,
                    position: target,
                });
            }
        }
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
                    caster: survivors_core::ProjectileCaster::Hero,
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

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Binding {
    effect_id: u32,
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
    definition: Option<Arc<SpellVisualDefinition>>,
}
struct Instance {
    host: menilla_world::effects::host::EffectHost<Option<u64>>,
    parent_alpha: f32,
    parent_visible: bool,
    owner_lost: bool,
    retiring: bool,
    frozen_age: f32,
    frozen_emitters: Vec<Mat4>,
    tint: [f32; 4],
    draw_geometry: bool,
    source_placement_key: Option<String>,
    world_object: Option<world_objects::Key>,
    object_clock: Option<world_objects::Clock>,
    object_sound: Option<world_objects::SoundSource>,
    model_events: kernel::model_events::ModelEventCursor,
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
    area: Option<u64>,
    aura: Option<(SkillId, Option<u64>)>,
    source_aura: Option<u32>,
    enemy_aura: Option<(u64, u32)>,
    enemy_hazard: Option<u64>,
    pools: Vec<Pool>,
    trails: Vec<Trail>,
    rng: u32,
    room: Option<menilla_assets::source_wmo_portal::body::UnitRoomClaim>,
    policy: menilla_world::effects::EffectPolicy,
    policy_material: Option<menilla_world::effects::SourceEffectMaterial>,
    routing_cached: bool,
}

impl Instance {
    fn source(&self) -> InstanceSource {
        InstanceSource {
            object_clock: self.object_clock.map(|c| ObjectClock {
                slot: c.slot,
                frozen: c.frozen,
            }),
            age: if self.retiring {
                self.frozen_age
            } else {
                self.age
            },
            duration: self.duration,
            decay_age: self.decay_age,
            stage: self.stage,
            hold_birth: self.enemy_hazard.is_some(),
        }
    }
}

pub struct BenillaEffects {
    chains: chains::ChainBeams,
    shake_data: ShakeData,
    camera_shakes: CameraShakes,
    weapon_trails: WeaponTrailRuntime<Option<u64>>,
    presentation_time: f32,
    kit_plays: u64,
    shake_groups: u64,
    supplemental: crate::assets::content::SupplementalSource,
    world_objects: world_objects::WorldObjects,
    gameobject_sounds: Vec<menilla_world::sound::SourceSoundEvent>,
    textures: Vec<FxTexture>,
    texture_paths: Vec<String>,
    source_blob_texture: Option<usize>,
    blood_catalog: menilla_assets::source_blood::BloodCatalog,
    blood_models: BTreeMap<u32, usize>,
    surface_prepared: menilla_world::runtime::source_surface_feedback::PreparedSurfaceFeedback,
    surface_textures: menilla_world::runtime::source_surface_feedback::SurfaceTextures,
    surface_ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    parent_frames: Option<BTreeMap<Option<u64>, menilla_world::effects::host::ParentFrame>>,
    aura_armed: BTreeSet<(Option<u64>, u32)>,
    models: Vec<Model>,
    model_cache: BTreeMap<String, usize>,
    auto_shot_weapons: BTreeMap<u32, Spell>,
    ranged_release: ammunition::ReleaseQueue,
    spells: [Spell; SkillId::RUNTIME.len()],
    boss_spells: BTreeMap<u32, Spell>,
    boss_casts: BTreeMap<u32, u64>,
    hazard_lifecycle: hazards::Lifecycle,
    dynamic_objects: menilla_world::effects::dynamic_object::DynamicObjects<(bool, u64), usize>,
    spell_effect_level: i32,
    instances: Vec<Instance>,
    known_projectiles: BTreeSet<u64>,
    visual_missiles: BTreeSet<u64>,
    flights: MissileRuntime<SkillId>,
    summon_flights: BTreeMap<(u64, u32, u64), Vec<f32>>,
    known_areas: BTreeSet<u64>,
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
        self.gameobject_sounds.clear();
        self.aura_armed.clear();
        self.chains.clear_run();
        self.camera_shakes.clear();
        self.weapon_trails.clear();
        self.kit_plays = 0;
        self.shake_groups = 0;
        self.known_projectiles.clear();
        self.visual_missiles.clear();
        self.flights.clear();
        self.summon_flights.clear();
        self.known_areas.clear();
        self.dynamic_objects.clear();
        self.hazard_lifecycle.clear();
        self.run_id = u64::MAX;
    }
    pub fn empty() -> Self {
        Self {
            chains: Default::default(),
            shake_data: Default::default(),
            camera_shakes: Default::default(),
            weapon_trails: Default::default(),
            presentation_time: 0.,
            kit_plays: 0,
            shake_groups: 0,
            supplemental: Default::default(),
            world_objects: world_objects::WorldObjects::default(),
            gameobject_sounds: Vec::new(),
            textures: vec![FxTexture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
                mipmaps: Vec::new(),
            }],
            texture_paths: vec!["<white>".into()],
            source_blob_texture: None,
            blood_catalog: Default::default(),
            blood_models: Default::default(),
            surface_prepared: Default::default(),
            surface_textures: Default::default(),
            surface_ground: None,
            parent_frames: None,
            aura_armed: Default::default(),
            models: Vec::new(),
            model_cache: BTreeMap::new(),
            auto_shot_weapons: BTreeMap::new(),
            ranged_release: Default::default(),
            spells: std::array::from_fn(|_| Spell::default()),
            boss_spells: BTreeMap::new(),
            boss_casts: BTreeMap::new(),
            hazard_lifecycle: hazards::Lifecycle::default(),
            dynamic_objects: Default::default(),
            spell_effect_level: 2,
            instances: Vec::new(),
            known_projectiles: BTreeSet::new(),
            visual_missiles: BTreeSet::new(),
            flights: MissileRuntime::default(),
            summon_flights: BTreeMap::new(),
            known_areas: BTreeSet::new(),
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
        let mut chain = Chain::open(data_dir)?;
        let supplemental = crate::assets::content::SupplementalSource::from_environment(&chain)?;
        let catalog = Arc::new(SourceSpellCatalog::load(&mut chain)?);
        let creatures = Arc::new(bf::load_creature_catalog(&mut chain)?);
        Self::load_snapshot(data_dir, supplemental, catalog, creatures)
    }
    /// Shared immutable source facts, including the cold Worker definition.
    /// No DBC read or second spell decoder runs on the render thread.
    pub(crate) fn spell_visual_definitions(&self) -> BTreeMap<u32, Arc<SpellVisualDefinition>> {
        self.spells
            .iter()
            .chain(self.boss_spells.values())
            .filter_map(|spell| spell.definition.clone())
            .map(|definition| (definition.spell_id, definition))
            .collect()
    }
    pub fn load_with_source(
        data_dir: &Path,
        source: &crate::assets::content::WowSource,
    ) -> Result<Self> {
        Self::load_snapshot(
            data_dir,
            source.supplemental_snapshot(),
            source.spell_visuals()?,
            source.creatures()?,
        )
    }
    fn load_snapshot(
        data_dir: &Path,
        supplemental: crate::assets::content::SupplementalSource,
        catalog: Arc<SourceSpellCatalog>,
        creatures: Arc<bf::CreatureCatalog>,
    ) -> Result<Self> {
        let mut chain = Chain::open(data_dir)?;
        let mut out = Self::empty();
        // Loading thread/Worker only. The render host receives these exact tables.
        out.shake_data = ShakeData::load(&mut chain)?;
        out.source_blob_texture =
            Some(out.load_texture(&mut chain, Some(r"textures\shadowblob.blp"))?);
        out.blood_catalog = menilla_assets::source_blood::BloodCatalog::load_with_creatures(
            &mut chain, &creatures,
        )?;
        for effect in out.blood_catalog.models().cloned().collect::<Vec<_>>() {
            let model = out.load_model(&mut chain, &effect.path)?;
            out.blood_models.insert(effect.effect_id, model);
        }
        out.surface_prepared =
            menilla_world::runtime::source_surface_feedback::PreparedSurfaceFeedback::read_with_creatures(
                &mut chain, &creatures,
            )?;
        out.surface_textures.ring =
            out.load_texture(&mut chain, Some(r"xtextures\splash\splash.blp"))?;
        out.surface_textures.wake =
            out.load_texture(&mut chain, Some(r"xtextures\splash\wake.blp"))?;
        let inks = out.surface_prepared.texture_paths().clone();
        for (id, path) in inks {
            let texture = out.load_texture(&mut chain, Some(&path))?;
            out.surface_textures.inks.insert(id, texture);
        }
        for texture in std::iter::once(out.surface_textures.ring)
            .chain(std::iter::once(out.surface_textures.wake))
            .chain(out.surface_textures.inks.values().copied())
        {
            out.textures[texture].mipmaps.clear();
        }
        out.supplemental = supplemental;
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
            let definition = catalog.resolve(id, None)?;
            let mut visual = Spell {
                source: definition.source_metadata(),
                definition: Some(definition.clone()),
                ..Default::default()
            };
            for binding in &definition.bindings {
                let model = out.load_model(&mut chain, &binding.path)?;
                visual.bindings.push(Binding {
                    effect_id: binding.effect_id,
                    stage: binding.stage,
                    model,
                    attachment: binding.attachment,
                });
            }
            if let Some(shard) = &definition.shard {
                let model = out.load_model(&mut chain, &shard.path)?;
                visual.shard = Some((model, shard.rate));
            }
            if let Some(skill) = skill {
                out.spells[index(skill)] = visual;
            } else {
                out.boss_spells.insert(id, visual);
            }
        }
        ammunition::load(&mut out, &mut chain, &catalog)?;
        let definitions = out.spell_visual_definitions().into_values();
        out.chains = chains::ChainBeams::load(&catalog, definitions, &mut |path| {
            out.load_texture(&mut chain, Some(path))
        })?;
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
        kernel::prepare::texture(
            &|path| self.supplemental.read(chain, path),
            &mut kernel::prepare::TextureTable {
                textures: &mut self.textures,
                paths: &mut self.texture_paths,
            },
            path,
        )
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
        let path = bf::m2_file_name(path).context("FX model path is not M2")?;
        let cache_key = format!(
            "{}|{}",
            path.to_ascii_lowercase(),
            object_texture.unwrap_or("").to_ascii_lowercase()
        );
        if let Some(&i) = self.model_cache.get(&cache_key) {
            return Ok(i);
        }
        let model = kernel::prepare::model(
            &|path| chain.read(path),
            &|path| self.supplemental.read(chain, path),
            &mut kernel::prepare::TextureTable {
                textures: &mut self.textures,
                paths: &mut self.texture_paths,
            },
            &path,
            object_texture,
        )?;
        let i = self.models.len();
        self.models.push(model);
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
    /// The world's existing source-clock observation, never an independent timer.
    pub fn set_presentation_time(&mut self, now: f32) {
        if now.is_finite() {
            self.presentation_time = now;
        }
    }
    pub fn set_spell_effect_level(&mut self, level: i32) {
        self.spell_effect_level = level;
    }
    pub fn source_blob_texture(&self) -> Option<usize> {
        self.source_blob_texture
    }
    pub fn camera_shake_offset(
        &mut self,
        eye: Vec3,
        followed_facing_yaw: f32,
        suspended: bool,
    ) -> Vec3 {
        self.camera_shakes
            .evaluate(eye, followed_facing_yaw, self.presentation_time, suspended)
    }
    pub fn weapon_trail_frame(
        &mut self,
        now_ms: u32,
        units: impl IntoIterator<Item = WeaponTrailUnit<Option<u64>>>,
        eye: Vec3,
        target: Vec3,
    ) -> FxFrame {
        self.weapon_trails
            .after_animation(now_ms, units, eye, target)
    }
    pub fn stats(&self) -> Value {
        json!({"dynamic_objects":self.dynamic_objects.stats(),"spell_effect_level":self.spell_effect_level,"kit_side_effects":{"actual_kit_plays":self.kit_plays,"shake_groups":self.shake_groups,
            "live_shakes":self.camera_shakes.len(),"shake_presets":self.shake_data.presets.len(),"shake_catalog_groups":self.shake_data.groups.len(),
            "presentation_time":self.presentation_time,"weapon_trails":self.weapon_trails.stats()},"procedural_chains":self.chains.source(),"world_objects":self.world_objects.report(&self.instances),"backend":"Menilla source FX kernel and authored-gamma world stream","source_models":self.model_report,"source_spells":self.spells.iter().map(|s|&s.source).collect::<Vec<_>>(),"ground_projection":{"last_frame_batches":self.projected_batches,"last_frame_triangles":self.projected_triangles,"qualification":"source ground_quad on world/base attachment only","receiver":"original ADT triangles clipped to posed source rectangle and vertical slab","raster_bias":32768},"boss_visual_spells":self.boss_spells.keys().collect::<Vec<_>>(),"boss_casts":self.boss_casts,"source_spell_radii":self.spells.iter().map(|s|s.definition.as_deref().map_or(0.,|d|d.source_radius)).collect::<Vec<_>>(),"textures":self.texture_paths,"active_instances":self.instances.len(),"active_missiles":self.instances.iter().filter(|i|i.projectile.is_some()&&i.decay_age.is_none()).map(|i|json!({"projectile":i.projectile,"source":self.models[i.model].path,"position":[i.transform.w_axis.x,i.transform.w_axis.y,i.transform.w_axis.z]})).collect::<Vec<_>>(),"active_geometry_particles":self.instances.iter().flat_map(|i|self.models[i.model].emitters.iter().zip(&i.pools)).filter(|(e,_)|e.geometry.is_some()).map(|(_,p)|p.particles.len()).sum::<usize>(),"active_particles":self.instances.iter().flat_map(|i|&i.pools).map(kernel::recursive::live_count).sum::<usize>(),"spawned_particles":self.spawned_particles,"spawned_instances":self.spawned_instances,"ribbon_edges":self.ribbon_edges,"attachment_samples":self.attachment_samples,"missing_attachment_samples":self.attachment_misses,"missile_height_attachment_samples":self.missile_height_samples,"missile_height_fallbacks":self.missile_height_fallbacks,"missile_contract":"Arcane: exact-target immediate GO volley, independent .12-index delayed core damage; other spells: core XZ/lifetime. source $CSL/$CSR/$CST launch and per-definition target attachment; full live XYZ endpoints; unavailable units retain confirmed destination/base facts","dropped_visuals":self.dropped,"casts":SkillId::RUNTIME.into_iter().map(|id|(id.definition().key,self.casts[id.index()])).collect::<BTreeMap<_,_>>(),"limits":{"instances":MAX_INSTANCES,"particles":MAX_PARTICLES,"per_emitter":MAX_POOL,"geometry_draws_per_emitter":geometry::MAX_DRAW_PARTICLES},"clock_contract":"instant core Cast emits release; no invented precast duration or delayed damage","source_subsets":{"bone_animation":true,"uv_animation":true,"ribbons":true,"raw_atlas":true,"additive_blend":true,"geometry_particles":true,"geometry_lighting":true,"geometry_environment_uv":true,"geometry_second_texture_stage":true,"recursive_emitters":true,"sound":false}})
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
        if self
            .instances
            .iter()
            .filter(|instance| !instance.retiring)
            .count()
            >= MAX_INSTANCES
        {
            self.dropped += 1;
            return;
        }
        let source = &self.models[model];
        self.serial = self.serial.wrapping_add(1);
        self.instances.push(Instance {
            host: Default::default(),
            parent_alpha: 1.,
            parent_visible: true,
            owner_lost: false,
            retiring: false,
            frozen_age: 0.,
            frozen_emitters: Vec::new(),
            tint: [1.; 4],
            draw_geometry: true,
            source_placement_key: None,
            world_object: None,
            object_clock: None,
            object_sound: None,
            model_events: Default::default(),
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
            area,
            aura: None,
            source_aura: None,
            enemy_aura: None,
            enemy_hazard: None,
            pools: source.emitters.iter().map(|_| Pool::default()).collect(),
            trails: source.ribbons.iter().map(|_| Trail::default()).collect(),
            rng: self.serial.wrapping_mul(747796405).max(1),
            room: None,
            policy: menilla_world::effects::EffectPolicy::default(),
            policy_material: None,
            routing_cached: false,
        });
        self.spawned_instances += 1;
    }
    pub fn set_parent_frames(
        &mut self,
        frames: BTreeMap<Option<u64>, menilla_world::effects::host::ParentFrame>,
    ) {
        self.parent_frames = Some(frames);
        let parents = &self.parent_frames;
        self.instances.retain_mut(|instance| {
            let state = parent_verdict(&instance.host, parents);
            instance.parent_alpha = state.alpha;
            instance.parent_visible = state.visible;
            state.exists
        });
    }
    pub fn surface_resources(
        &self,
    ) -> (
        &menilla_world::runtime::source_surface_feedback::PreparedSurfaceFeedback,
        &menilla_world::runtime::source_surface_feedback::SurfaceTextures,
        Option<&menilla_world::sound::footsteps::FootstepData>,
    ) {
        (
            &self.surface_prepared,
            &self.surface_textures,
            self.surface_ground.as_deref(),
        )
    }
    fn replace_slot(&mut self, host: menilla_world::effects::host::EffectHost<Option<u64>>) {
        for old in &mut self.instances {
            if !host.replaces(&old.host, old.decay_age.is_some(), old.retiring) {
                continue;
            }
            let model = &self.models[old.model];
            let (clip, t) = model.clock(&old.source());
            let palette = pose::palette(
                &model.skeleton,
                &model.globals,
                clip,
                t,
                old.age,
                old.transform,
                self.eye,
                self.target,
            );
            old.frozen_emitters =
                menilla_world::effects::host::emitter_frames(model, &palette, old.transform);
            old.frozen_age = old.age;
            old.retiring = true;
            old.draw_geometry = false;
            old.attached = None;
            old.host = Default::default();
            old.parent_alpha = 1.;
            old.parent_visible = true;
            old.trails.clear();
        }
    }
    pub fn play_blood(&mut self, request: menilla_world::effects::blood::BloodRequest) {
        let Some(play) = menilla_world::effects::blood::resolve(&self.blood_catalog, request)
        else {
            return;
        };
        let Some(&model) = self.blood_models.get(&play.effect.effect_id) else {
            return;
        };
        let owner = if play.victim == 0 {
            None
        } else {
            Some(play.victim)
        };
        let host = menilla_world::effects::host::EffectHost::new(
            Some(owner),
            play.effect.effect_id,
            play.attachment,
        );
        self.replace_slot(host);
        let start = self.instances.len();
        self.spawn(
            model,
            Stage::Impact,
            Mat4::from_translation(request.victim_position),
            0.,
            Some((owner, play.attachment)),
            None,
            None,
        );
        if self.instances.len() > start {
            self.instances[start].host = host;
        }
    }
    /// Source play_kit ordering: shake, unit CharProc lanes, then authored model slots.
    /// A world point is not a unit; it may shake without acquiring chain/trail owners.
    fn kit_side_effects(
        &mut self,
        definition: &SpellVisualDefinition,
        stage: Stage,
        transform: Mat4,
        actor: Option<Option<u64>>,
    ) {
        let Some(kit) = definition.kit(stage) else {
            return;
        };
        self.kit_plays += 1;
        if let Some(group) = kit.shake {
            self.shake_groups += 1;
            self.camera_shakes.add_group(
                group,
                &self.shake_data,
                transform.w_axis.truncate(),
                self.presentation_time,
            );
        }
        if let Some(owner) = actor {
            self.chains
                .play_kit(definition.spell_id, stage, owner, kit.id);
            for trail in kit.char_procs().filter_map(|proc| proc.as_weapon_trail()) {
                self.weapon_trails.arm(owner, trail);
            }
        }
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
        if let Some(definition) = self.spells[index(skill)].definition.clone() {
            self.kit_side_effects(&definition, stage, transform, actor);
        }
        for b in self.spells[index(skill)]
            .bindings
            .clone()
            .into_iter()
            .filter(|b| b.stage == stage)
        {
            let host =
                menilla_world::effects::host::EffectHost::new(actor, b.effect_id, b.attachment);
            self.replace_slot(host);
            let attached =
                actor.and_then(|a| (b.attachment != u16::MAX).then_some((a, b.attachment)));
            let start = self.instances.len();
            self.spawn(
                b.model, stage, transform, duration, attached, projectile, area,
            );
            if self.instances.len() > start {
                self.instances[start].host = host;
            }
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
        let (definition, bindings) = self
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
            .map(|s| (s.definition.clone(), s.bindings.clone()))
            .unwrap_or_default();
        if let Some(definition) = definition {
            self.kit_side_effects(&definition, stage, transform, actor);
        }
        for b in bindings.into_iter().filter(|b| b.stage == stage) {
            let host =
                menilla_world::effects::host::EffectHost::new(actor, b.effect_id, b.attachment);
            self.replace_slot(host);
            let attached =
                actor.and_then(|a| (b.attachment != u16::MAX).then_some((a, b.attachment)));
            let start = self.instances.len();
            self.spawn(b.model, stage, transform, duration, attached, None, None);
            if self.instances.len() > start {
                self.instances[start].host = host;
            }
        }
    }
    fn aura(&mut self, skill: SkillId, actor: Option<u64>, transform: Mat4, live: bool) {
        if !live {
            return;
        }
        if !self.aura_armed.insert((actor, skill.definition().spell_id)) {
            return;
        }
        let start = self.instances.len();
        self.stage(skill, Stage::State, transform, 0.2, Some(actor), None, None);
        for instance in &mut self.instances[start..] {
            instance.aura = Some((skill, actor));
        }
    }
    pub(crate) fn take_missile_events(&mut self) -> Vec<SoundEvent> {
        self.flights.take_sounds()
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
        attachments: &dyn Fn(Option<u64>, Endpoint) -> Option<Mat4>,
        source: Option<&menilla_world::runtime::scene_state::SourceSceneState>,
    ) {
        ammunition::select(self, snapshot);
        if self.run_id != snapshot.run_id {
            self.ranged_release.clear();
            self.instances.clear();
            self.gameobject_sounds.clear();
            self.aura_armed.clear();
            self.chains.clear_run();
            self.camera_shakes.clear();
            self.weapon_trails.clear();
            self.kit_plays = 0;
            self.shake_groups = 0;
            self.known_projectiles.clear();
            self.visual_missiles.clear();
            self.flights.clear();
            self.summon_flights.clear();
            self.known_areas.clear();
            self.dynamic_objects.clear();
            self.hazard_lifecycle.clear();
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
        // Source aura watch removes before adding. Its armed set outlives the
        // effect node: another spell replacing a slot must not rearm this aura.
        self.aura_armed
            .retain(|&(owner, spell)| wow_auras::contains(snapshot, owner, spell));
        for instance in &mut self.instances {
            let aura = instance
                .aura
                .map(|(skill, owner)| (owner, skill.definition().spell_id))
                .or(instance.source_aura.map(|spell| (None, spell)))
                .or(instance
                    .enemy_aura
                    .map(|(owner, spell)| (Some(owner), spell)));
            if aura.is_some_and(|(owner, spell)| !wow_auras::contains(snapshot, owner, spell))
                && instance.decay_age.is_none()
                && !instance.retiring
            {
                instance.duration = instance.age;
                instance.decay_age = Some(0.);
            }
        }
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
            if !self.aura_armed.insert((Some(aura.owner), aura.spell_id)) {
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
        if let Some(spell) = snapshot.hero.absorb_aura_spell_id {
            let cast_now = events.iter().any(|event| matches!(event, Event::Cast { skill, .. } if skill.definition().spell_id == spell));
            if !cast_now
                && wow_auras::contains(snapshot, None, spell)
                && self.aura_armed.insert((None, spell))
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
        if let Some(spell) = snapshot.hero.form_spell_id {
            if wow_auras::contains(snapshot, None, spell) && self.aura_armed.insert((None, spell)) {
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
                    let target_tag = self
                        .boss_spells
                        .get(spell_id)
                        .and_then(|spell| spell.definition.as_deref())
                        .and_then(|definition| definition.missile_attach);
                    let launch = spatial_endpoint(
                        attachments,
                        Some(*summon),
                        Endpoint::MissileLaunch,
                        at(*origin, ground),
                    );
                    let endpoint = spatial_endpoint(
                        attachments,
                        Some(*target),
                        Endpoint::MissileTarget(target_tag),
                        at(*target_position, ground),
                    );
                    let source = Flight {
                        launch,
                        origin: [origin.x, origin.z],
                        initial_remaining: duration.max(0.001),
                        target_actor: Some(*target),
                        target_tag,
                        last_target: endpoint,
                    };
                    let transform = source.place(
                        [origin.x, origin.z],
                        [target_position.x, target_position.z],
                        *duration,
                        endpoint,
                    );
                    let sounds = self
                        .boss_spells
                        .get(spell_id)
                        .or_else(|| {
                            SkillId::RUNTIME
                                .iter()
                                .find(|skill| skill.definition().spell_id == *spell_id)
                                .map(|skill| &self.spells[index(*skill)])
                        })
                        .and_then(|spell| spell.definition.as_deref())
                        .map(|definition| definition.sounds)
                        .unwrap_or_default();
                    self.flights.start_visual(
                        *id,
                        source,
                        [target_position.x, target_position.z],
                        *duration,
                        false,
                        sounds.missile,
                        None,
                        None,
                    );
                    let start = self.instances.len();
                    self.boss_stage(*spell_id, Stage::Missile, transform, *duration, None);
                    for instance in &mut self.instances[start..] {
                        instance.projectile = Some(*id);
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
                    let source_radius = self.spells[index(*skill)]
                        .definition
                        .as_deref()
                        .map_or(0., |d| d.source_radius);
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
                        self.aura(
                            *skill,
                            None,
                            m,
                            wow_auras::contains(snapshot, None, skill.definition().spell_id),
                        );
                    }
                    if self.spells[index(*skill)]
                        .definition
                        .as_deref()
                        .is_some_and(|d| d.channeled)
                        && *duration > 0.
                    {
                        self.stage(*skill, Stage::Channel, m, *duration, Some(None), None, None);
                    }
                }
                Event::SpellApplied {
                    skill,
                    target,
                    position,
                } => {
                    let frame = Mat4::from_translation(at(*position, ground));
                    self.stage(
                        *skill,
                        Stage::Impact,
                        frame,
                        0.,
                        Some(Some(*target)),
                        None,
                        None,
                    );
                    self.aura(*skill, Some(*target), frame, true);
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
                    let launch = spatial_endpoint(
                        attachments,
                        None,
                        Endpoint::MissileLaunch,
                        at(*origin, ground),
                    );
                    let target_tag = self.spells[index(*skill)]
                        .definition
                        .as_deref()
                        .and_then(|definition| definition.missile_attach);
                    let endpoint = spatial_endpoint(
                        attachments,
                        Some(*target),
                        Endpoint::MissileTarget(target_tag),
                        at(*target_position, ground),
                    );
                    let source = Flight {
                        launch,
                        origin: [origin.x, origin.z],
                        initial_remaining: duration.max(0.001),
                        target_actor: Some(*target),
                        target_tag,
                        last_target: endpoint,
                    };
                    let transform = source.place(
                        [origin.x, origin.z],
                        [target_position.x, target_position.z],
                        *duration,
                        endpoint,
                    );
                    let sounds = self.spells[index(*skill)]
                        .definition
                        .as_deref()
                        .map(|definition| definition.sounds)
                        .unwrap_or_default();
                    let arrival = (*skill == SkillId::ArcaneMissiles).then_some(*skill);
                    self.flights.start_visual(
                        *id,
                        source,
                        [target_position.x, target_position.z],
                        *duration,
                        false,
                        sounds.missile,
                        arrival,
                        arrival.and(sounds.impact),
                    );
                    self.stage(
                        *skill,
                        Stage::Missile,
                        transform,
                        *duration,
                        None,
                        Some(*id),
                        None,
                    );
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
                Event::TalentPetCast {
                    skill,
                    origin,
                    target,
                    ..
                } => {
                    let owner = super::wow_actor_pose::caster_owner(
                        survivors_core::ProjectileCaster::TalentPet,
                    );
                    // This is an accepted pet GO, never a second Hero Cast or an
                    // impact. The true projectile/Hit own flight and arrival.
                    self.boss_stage(
                        skill.definition().spell_id,
                        Stage::Cast,
                        placement(*origin, *target, ground),
                        0.,
                        Some(owner),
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
                    let source = self.spells[index(*skill)]
                        .definition
                        .as_deref()
                        .map_or(0., |d| d.source_radius);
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
                let caster = super::wow_actor_pose::caster_owner(p.caster);
                let launch = if let Some(m) = attachments(caster, Endpoint::MissileLaunch) {
                    self.missile_height_samples += 1;
                    m.w_axis.truncate()
                } else {
                    self.missile_height_fallbacks += 1;
                    at(p.origin, ground)
                };
                let target_actor = Some(p.target);
                let target_tag = self.spells[index(p.skill)]
                    .definition
                    .as_deref()
                    .and_then(|definition| definition.missile_attach);
                let last_target = spatial_endpoint(
                    attachments,
                    target_actor,
                    Endpoint::MissileTarget(target_tag),
                    at(p.target_position, ground),
                );
                self.flights.start_core(
                    p.id,
                    Flight {
                        launch,
                        origin: [p.origin.x, p.origin.z],
                        initial_remaining: p.remaining.max(0.01),
                        target_actor,
                        target_tag,
                        last_target,
                    },
                    CoreFrame {
                        position: [p.position.x, p.position.z],
                        target_position: [p.target_position.x, p.target_position.z],
                        remaining: p.remaining,
                    },
                    self.spells[index(p.skill)]
                        .definition
                        .as_deref()
                        .and_then(|definition| definition.sounds.missile),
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
        let live_areas = snapshot.areas.iter().map(|a| a.id).collect::<BTreeSet<_>>();
        for a in &snapshot.areas {
            if self.known_areas.insert(a.id) {
                let mut transform = Mat4::from_translation(at(a.position, ground));
                let source_radius = self.spells[index(a.skill)]
                    .definition
                    .as_deref()
                    .map_or(0., |d| d.source_radius);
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
                let owner = (false, a.id);
                self.dynamic_objects.begin(
                    owner,
                    a.id.rotate_left(1),
                    model,
                    a.radius,
                    rate,
                    self.spell_effect_level,
                );
                for birth in self
                    .dynamic_objects
                    .step(&owner, at(a.position, ground), dt)
                {
                    self.spawn(
                        birth.model,
                        Stage::Shard,
                        Mat4::from_translation(birth.position),
                        0.,
                        None,
                        None,
                        None,
                    );
                }
            }
        }
        self.known_areas.retain(|id| live_areas.contains(id));
        self.sync_hazard_effects(snapshot, dt, ground);
        self.dynamic_objects.retain(|(enemy, id)| {
            if *enemy {
                snapshot
                    .enemy_hazards
                    .iter()
                    .any(|h| h.id == *id && hazards::live(snapshot, h))
            } else {
                live_areas.contains(id)
            }
        });
        let mut remaining = MAX_PARTICLES.saturating_sub(
            self.instances
                .iter()
                .flat_map(|i| &i.pools)
                .map(kernel::recursive::live_count)
                .sum::<usize>(),
        );
        let height_samples = std::cell::Cell::new(0u64);
        let height_fallbacks = std::cell::Cell::new(0u64);
        let visual_arrivals = self.flights.advance(
            dt,
            &|id| {
                snapshot
                    .projectiles
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| CoreFrame {
                        position: [p.position.x, p.position.z],
                        target_position: [p.target_position.x, p.target_position.z],
                        remaining: p.remaining,
                    })
            },
            &|id| {
                snapshot
                    .enemies
                    .iter()
                    .find(|enemy| enemy.id == id)
                    .map(|enemy| [enemy.position.x, enemy.position.z])
            },
            &|actor, tag| {
                let point = attachments(Some(actor), Endpoint::MissileTarget(tag))
                    .map(|m| m.w_axis.truncate());
                if point.is_some() {
                    height_samples.set(height_samples.get() + 1);
                } else {
                    height_fallbacks.set(height_fallbacks.get() + 1);
                }
                point
            },
        );
        self.missile_height_samples += height_samples.get();
        self.missile_height_fallbacks += height_fallbacks.get();
        let routing = source.and_then(kernel::routing::RoutingFrame::new);
        for instance in &mut self.instances {
            let model = &self.models[instance.model];
            let parent = parent_verdict(&instance.host, &self.parent_frames);
            instance.parent_alpha = parent.alpha;
            instance.parent_visible = parent.visible;
            if !parent.exists {
                instance.owner_lost = true;
                continue;
            }
            let dt = if instance.object_clock.is_some_and(|clock| clock.frozen) {
                0.
            } else {
                dt
            };
            instance.age += dt;
            if !instance.retiring {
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
                let aura = instance
                    .aura
                    .map(|(skill, owner)| (owner, skill.definition().spell_id))
                    .or(instance.source_aura.map(|spell| (None, spell)))
                    .or(instance
                        .enemy_aura
                        .map(|(owner, spell)| (Some(owner), spell)));
                if let Some((owner, spell)) = aura {
                    instance.duration = if wow_auras::contains(snapshot, owner, spell) {
                        instance.age + 0.1
                    } else {
                        instance.age
                    };
                }
                if let Some((actor, tag)) = instance.attached {
                    if let Some(m) = attachments(actor, Endpoint::Spell(tag)) {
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
                if let Some(id) = instance.projectile {
                    if let Some(frame) = self.flights.get(&id) {
                        instance.duration = instance.age + frame.remaining_for_parts();
                        instance.transform = frame.transform;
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
            }
            instance.policy = menilla_world::effects::EffectPolicy::default();
            instance.policy_material = None;
            instance.routing_cached = routing.is_some();
            if let Some(routing) = &routing {
                match routing.policy(
                    instance.transform,
                    model.bounds.as_ref(),
                    instance.room.as_ref(),
                    0,
                ) {
                    Ok((policy, room, material)) => {
                        instance.policy = policy;
                        instance.room = Some(room);
                        instance.policy_material = material;
                    }
                    Err(_) => instance.policy.visible = false,
                }
            }
            // Source culled owners freeze pools/trails, without accumulating a
            // catch-up dt. Core-driven transform and lifetime facts remain live.
            let exposed = instance.policy.visible
                && instance.policy.alpha > 0.
                && instance.parent_visible
                && instance.parent_alpha > 0.;
            let model_markers = model_events::sample(instance, model, exposed);
            if !exposed {
                continue;
            }
            let (clip, t) = model.clock(&instance.source());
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
            let model_world_events = model_events::world_events(instance, &palette, &model_markers);
            self.camera_shakes.consume_model_events(
                &model_world_events,
                &self.shake_data,
                self.eye,
                self.presentation_time,
            );
            if let Some(source) = &instance.object_sound {
                self.gameobject_sounds
                    .extend(model_world_events.iter().filter_map(|event| {
                        menilla_world::sound::gameobject::marker(
                            source.owner.clone(),
                            event.ident,
                            &source.slots,
                            event.point.to_array(),
                        )
                    }));
            }
            let emitting = !instance.retiring
                && (instance.decay_age.is_none() || model.has_live_decay(&instance.source()));
            for (emitter_index, (e, pool)) in
                model.emitters.iter().zip(&mut instance.pools).enumerate()
            {
                let transform = instance
                    .frozen_emitters
                    .get(emitter_index)
                    .copied()
                    .unwrap_or_else(|| {
                        instance.transform
                            * pose::basis()
                            * palette
                                .get(e.source.bone as usize)
                                .copied()
                                .unwrap_or(Mat4::IDENTITY)
                    });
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
                    &|position| source.and_then(|scene| scene.cast_ground_down(position, 20.)),
                    menilla_world::effects::dynamic_object::spell_effect_scale(
                        self.spell_effect_level.clamp(0, 2),
                    ),
                );
                kernel::recursive::prepare(pool, e, instance.rng);
                let (children, child_deferred) = kernel::recursive::simulate(
                    e,
                    pool,
                    transform,
                    instance.age,
                    dt,
                    emitting,
                    &mut remaining,
                    menilla_world::effects::dynamic_object::spell_effect_scale(
                        self.spell_effect_level.clamp(0, 2),
                    ),
                );
                self.spawned_particles += (births + children) as u64;
                self.dropped += (dropped + child_deferred) as u64;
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
            if i.owner_lost {
                return false;
            }
            if i.retiring {
                return i
                    .pools
                    .iter()
                    .any(|pool| kernel::recursive::live_count(pool) > 0);
            }
            i.decay_age.is_none()
                || self.models[i.model].has_live_decay(&i.source())
                || (i.policy.visible
                    && i.policy.alpha > 0.
                    && (i.pools.iter().any(|p| kernel::recursive::live_count(p) > 0)
                        || i.trails.iter().any(|t| !t.edges.is_empty())))
        });
        // Source CMissile arrival owns impact art. Damage log arrives separately and may be
        // offset by .12 * volley index; it creates only damage text, never another explosion.
        for arrival in visual_arrivals {
            let (skill, actor, transform) = (
                arrival.payload,
                arrival.target_actor,
                Mat4::from_translation(arrival.position),
            );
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
        self.chains.sample_endpoints(attachments);
    }
    /// Independent fixtures have no loaded world; their source geometry remains visible.
    #[cfg(test)]
    pub fn frame(
        &mut self,
        eye: Vec3,
        target: Vec3,
        receivers: &dyn Fn(Vec2, Vec2) -> Vec<[[f32; 3]; 3]>,
    ) -> FxFrame {
        let (mut far, near) = self.frames(eye, target, receivers, None, None);
        far.batches.extend(near.batches);
        far
    }

    /// Each owner uses the shared camera/room/light publication. The returned
    /// streams straddle native liquid transparency in the source frame ladder.
    pub fn frames(
        &mut self,
        eye: Vec3,
        target: Vec3,
        receivers: &dyn Fn(Vec2, Vec2) -> Vec<[[f32; 3]; 3]>,
        source: Option<&menilla_world::runtime::scene_state::SourceSceneState>,
        light: Option<&SourceEffectFrame>,
    ) -> (FxFrame, FxFrame) {
        self.set_view(eye, target);
        self.projected_batches = 0;
        self.projected_triangles = 0;
        let forward = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let routing = source.and_then(kernel::routing::RoutingFrame::new);
        // Owner-last rungs and camera depth are the source's independent sort key.
        let mut ordered: Vec<_> = (0..self.instances.len()).collect();
        ordered.sort_by(|&a, &b| {
            let key = |index: usize| {
                let i = &self.instances[index];
                let model = &self.models[i.model];
                let reach = model.owner_reach;
                -(i.transform.w_axis.truncate() - eye).dot(forward)
                    + bf::owner_last_rung(reach * i.transform.x_axis.truncate().length())
            };
            key(a).total_cmp(&key(b)).then_with(|| a.cmp(&b))
        });
        let mut near = FxFrame::default();
        let mut far = FxFrame::default();
        for index in ordered {
            let i = &mut self.instances[index];
            let model = &self.models[i.model];
            let parent = parent_verdict(&i.host, &self.parent_frames);
            if !parent.exists || !parent.visible || parent.alpha <= 0. {
                continue;
            }
            let mut policy = menilla_world::effects::EffectPolicy::default();
            let mut material = None;
            if let Some(routing) = &routing {
                if i.routing_cached {
                    policy = i.policy;
                    material = i.policy_material;
                } else {
                    match routing.policy(i.transform, model.bounds.as_ref(), i.room.as_ref(), 0) {
                        Ok((resolved, room, row)) => {
                            policy = resolved;
                            material = row;
                            i.room = Some(room);
                            i.policy = policy;
                            i.policy_material = material;
                            i.routing_cached = true;
                        }
                        Err(_) => continue,
                    }
                }
            }
            if !policy.visible || policy.alpha <= 0. {
                continue;
            }
            let frame = if policy.far_side_of_water {
                &mut far
            } else {
                &mut near
            };
            let first_batch = frame.batches.len();
            let (clip, t) = model.clock(&i.source());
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
            let draw_model =
                i.draw_geometry && (i.decay_age.is_none() || model.has_live_decay(&i.source()));
            if draw_model {
                for mesh in &model.meshes {
                    if let Some(mut batch) = mesh_batch(mesh, &palette, i.transform, seq, t, i.age)
                    {
                        lighting::model_mesh_light(
                            &mut batch,
                            mesh,
                            &palette,
                            i.transform,
                            seq,
                            t,
                            i.age,
                            light,
                            material.as_ref().or_else(|| {
                                i.source_placement_key
                                    .as_ref()
                                    .and_then(|key| light.and_then(|l| l.statics.get(key)))
                            }),
                        );
                        if let Some(corners) = mesh.ground_corners.filter(|_| i.ground_anchor) {
                            let host_receivers =
                                |min: myth::prelude::Vec2, max: myth::prelude::Vec2| {
                                    receivers(Vec2::new(min.x, min.y), Vec2::new(max.x, max.y))
                                };
                            if !ground::project(&mut batch, corners, &host_receivers) {
                                continue;
                            }
                            self.projected_batches += 1;
                            self.projected_triangles += batch.indices.len() / 3;
                        }
                        frame.batches.push(batch);
                    }
                }
            }
            for (emitter_index, (emitter, pool)) in model.emitters.iter().zip(&i.pools).enumerate()
            {
                let transform = i
                    .frozen_emitters
                    .get(emitter_index)
                    .copied()
                    .unwrap_or_else(|| {
                        i.transform
                            * pose::basis()
                            * palette
                                .get(emitter.source.bone as usize)
                                .copied()
                                .unwrap_or(Mat4::IDENTITY)
                    });
                if let Some(geometry) = &emitter.geometry {
                    geometry::append(
                        geometry,
                        &emitter.source,
                        pool,
                        transform,
                        eye,
                        light,
                        frame,
                    );
                } else {
                    let mut batch =
                        kernel::particle_batch(emitter, pool, transform, right, up, eye);
                    lighting::quad_light(&mut batch, emitter.source.lit, policy.committed_light);
                    lighting::particle_fog(&mut batch, emitter.source.flags, emitter.source.blend);
                    if !batch.vertices.is_empty() {
                        frame.batches.push(batch);
                    }
                }
                kernel::recursive::append(
                    emitter,
                    pool,
                    transform,
                    right,
                    up,
                    eye,
                    1.,
                    Mat4::IDENTITY,
                    light.is_some(),
                    policy.committed_light,
                    frame,
                );
            }
            for (ribbon, trail) in model.ribbons.iter().zip(&i.trails) {
                let mut batch = ribbon_batch(ribbon, trail);
                lighting::particle_fog(&mut batch, 0, ribbon.source.blend);
                if !batch.vertices.is_empty() {
                    frame.batches.push(batch);
                }
            }
            let owner_sort_key = -(i.transform.w_axis.truncate() - eye).dot(forward)
                + bf::owner_last_rung(model.owner_reach * i.transform.x_axis.truncate().length());
            for batch in &mut frame.batches[first_batch..] {
                batch.owner_sort_key = Some(owner_sort_key);
                for vertex in &mut batch.vertices {
                    for (channel, tint) in vertex.color.iter_mut().zip(i.tint) {
                        *channel *= tint;
                    }
                    vertex.color[3] *= policy.alpha * parent.alpha;
                }
            }
        }
        // The survivor chain dispatcher owns hop timing; its source draw kernel
        // remains an ordinary near-world stream rather than an overlay on UI.
        near.batches.extend(self.chains.frame(eye, target).batches);
        (far, near)
    }
}

fn parent_verdict(
    host: &menilla_world::effects::host::EffectHost<Option<u64>>,
    parents: &Option<BTreeMap<Option<u64>, menilla_world::effects::host::ParentFrame>>,
) -> menilla_world::effects::host::HostVerdict {
    // Standalone CPU fixtures explicitly have no loaded world; production
    // publishes Some(map), including an empty map after all owners disappear.
    let frame = if let Some(parents) = parents {
        host.parent.and_then(|owner| parents.get(&owner).copied())
    } else {
        Some(menilla_world::effects::host::ParentFrame {
            alpha: 1.,
            visible: true,
        })
    };
    host.sample(frame)
}

fn index(id: SkillId) -> usize {
    id.index()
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

fn spatial_endpoint(
    attachments: &dyn Fn(Option<u64>, Endpoint) -> Option<Mat4>,
    actor: Option<u64>,
    request: Endpoint,
    unavailable: Vec3,
) -> Vec3 {
    attachments(actor, request).map_or(unavailable, |frame| frame.w_axis.truncate())
}

#[allow(clippy::too_many_arguments)]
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
    ground: &dyn Fn(Vec3) -> Option<f32>,
    density: f32,
) -> (usize, usize) {
    if dt <= 0. {
        return (0, 0);
    }
    kernel::simulate_pool(
        def,
        pool,
        transform,
        seq,
        time,
        age,
        dt,
        enabled,
        rng,
        budget,
        ground,
        density,
        Mat4::IDENTITY,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invisible_source_missiles_keep_one_real_frame_and_only_arcane_arrival_impact() {
        use menilla_assets::spell_visual::SpellSounds;
        let simulation = survivors_core::Simulation::new(51);
        let hash = simulation.state_hash();
        let mut snapshot = simulation.snapshot();
        snapshot.phase = Phase::Playing;
        let mut fx = BenillaEffects::empty();
        for skill in [SkillId::Frostbolt, SkillId::ArcaneMissiles] {
            fx.spells[index(skill)].definition = Some(Arc::new(SpellVisualDefinition {
                spell_id: skill.definition().spell_id,
                sounds: SpellSounds {
                    missile: Some(123),
                    impact: Some(456),
                    ..Default::default()
                },
                ..Default::default()
            }));
        }
        snapshot
            .projectiles
            .push(survivors_core::ProjectileSnapshot {
                id: 600,
                caster: survivors_core::ProjectileCaster::Hero,
                skill: SkillId::Frostbolt,
                target: 7,
                origin: Vec2::ZERO,
                total: 1.,
                position: Vec2::new(2., 0.),
                target_position: Vec2::new(10., 0.),
                remaining: 0.5,
            });
        let attachments = |owner: Option<u64>, _: Endpoint| {
            Some(Mat4::from_translation(if owner.is_none() {
                Vec3::new(0., 3., 0.)
            } else {
                Vec3::new(10., 5., 0.)
            }))
        };
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &attachments, None);
        assert!(
            fx.instances.is_empty(),
            "flight facts do not require a drawable model"
        );
        let frame = fx.flights.get(&600).unwrap().transform.w_axis.truncate();
        let sounds = fx.take_missile_events();
        assert_eq!(
            sounds
                .iter()
                .filter(|event| matches!(event, SoundEvent::Start { .. }))
                .count(),
            1
        );
        assert!(sounds.iter().any(|event| matches!(event, SoundEvent::Move { id:600, position } if Vec3::from(*position)==frame)));
        snapshot.projectiles.clear();
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &attachments, None);
        assert_eq!(fx.take_missile_events(), [SoundEvent::Stop { id: 600 }]);
        let visual = Event::MissileVisual {
            id: 601,
            skill: SkillId::ArcaneMissiles,
            origin: Vec2::ZERO,
            target: 7,
            target_position: Vec2::new(10., 0.),
            duration: 0.02,
        };
        fx.sync(&snapshot, &[visual], 0.02, &|_| 0., &attachments, None);
        let sounds = fx.take_missile_events();
        assert_eq!(
            sounds
                .iter()
                .filter(|event| matches!(
                    event,
                    SoundEvent::Impact {
                        kit: 456,
                        position
                    } if *position == [10., 5., 0.]
                ))
                .count(),
            1
        );
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &attachments, None);
        assert!(fx.take_missile_events().is_empty());
        assert_eq!(simulation.state_hash(), hash);
    }

    fn slot_model() -> Model {
        let source = ParticleEmitterDef {
            flags: 0,
            position: [0.; 3],
            bone: 0,
            shape: bf::ParticleShape::Plane,
            blend: bf::ParticleBlend::Alpha,
            lit: false,
            geometry_model: None,
            recursion_model: None,
            texture: None,
            tile_rows: 1,
            tile_cols: 1,
            head_tail: 0,
            timing: bf::EmitTiming::constant(0.),
            params: bf::EmitParams::constant(bf::ParamsNow {
                lifespan: 1.,
                ..Default::default()
            }),
            drag: 0.,
            tail_time: 0.,
            angular_velocity_min: [0.; 3],
            angular_velocity_max: [0.; 3],
            inherit_scale: 0.,
            follow_speed1: 0.,
            follow_scale1: 0.,
            follow_speed2: 0.,
            follow_scale2: 0.,
            twinkle_speed: 0.,
            twinkle_percent: 1.,
            twinkle_min: 0.,
            twinkle_max: 0.,
            spline: None,
            spin: 0.,
            over_life: bf::OverLife {
                mid: 0.5,
                color: [[1.; 4]; 3],
                scale: [0.2; 3],
                head_cells: [bf::CellRamp::new(0, 0); 2],
                tail_cells: [bf::CellRamp::new(0, 0); 2],
                repeat: [1.; 2],
            },
        };
        Model {
            path: "shared-record-fixture".into(),
            bounds: None,
            owner_reach: 0.,
            meshes: vec![],
            skeleton: Default::default(),
            globals: vec![],
            animations: vec![],
            idle_seq: None,
            emitters: vec![kernel::Emitter {
                source,
                texture: 0,
                geometry: None,
                children: vec![],
            }],
            ribbons: vec![],
        }
    }
    #[test]
    fn source_caster_pet_uses_own_launch_and_cast_host_with_one_confirmed_impact() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(slot_model());
        let skill = SkillId::Frostbolt;
        fx.spells[index(skill)].bindings = vec![
            Binding {
                effect_id: 501,
                stage: Stage::Cast,
                model: 0,
                attachment: 15,
            },
            Binding {
                effect_id: 502,
                stage: Stage::Missile,
                model: 0,
                attachment: u16::MAX,
            },
            Binding {
                effect_id: 503,
                stage: Stage::Impact,
                model: 0,
                attachment: 15,
            },
        ];
        let (mut snapshot, _) =
            preview_step(&survivors_core::Simulation::new(42).snapshot(), skill, 0.);
        let target = snapshot.enemies[0].id;
        let origin = Vec2::new(3., 0.);
        let destination = snapshot.enemies[0].position;
        snapshot.talents.pet = Some(survivors_core::TalentPetSnapshot {
            position: origin,
            facing: 0.,
            display_id: 110,
            scale: 0.55,
        });
        snapshot.projectiles = vec![survivors_core::ProjectileSnapshot {
            id: 9001,
            caster: survivors_core::ProjectileCaster::TalentPet,
            skill,
            target,
            origin,
            total: 1.,
            position: origin,
            target_position: destination,
            remaining: 1.,
        }];
        let pet = super::super::wow_actor_pose::TALENT_PET_OWNER;
        let pet_point = Vec3::new(7., 3., 0.);
        let attachments = |owner: Option<u64>, _: Endpoint| {
            Some(Mat4::from_translation(if owner == Some(pet) {
                pet_point
            } else if owner.is_none() {
                Vec3::new(-10., 1., 0.)
            } else {
                Vec3::new(destination.x, 1., destination.z)
            }))
        };
        fx.sync(
            &snapshot,
            &[Event::TalentPetCast {
                skill,
                projectile: 9001,
                target_id: target,
                origin,
                target: destination,
            }],
            0.02,
            &|_| 0.,
            &attachments,
            None,
        );
        assert_eq!(fx.flights.get(&9001).unwrap().source.launch, pet_point);
        assert_eq!(
            fx.instances
                .iter()
                .filter(|i| i.stage == Stage::Cast && i.host.parent == Some(Some(pet)))
                .count(),
            1
        );
        assert!(
            !fx.instances.iter().any(|i| i.stage == Stage::Impact),
            "accepted GO is not an invented impact"
        );
        assert_eq!(
            fx.casts[index(skill)],
            0,
            "the pet GO never pretends to be a hero Cast"
        );
        snapshot.projectiles.clear();
        fx.sync(
            &snapshot,
            &[Event::Hit {
                target,
                position: destination,
                skill,
                damage: 50.,
                critical: false,
            }],
            0.02,
            &|_| 0.,
            &attachments,
            None,
        );
        assert_eq!(
            fx.instances
                .iter()
                .filter(|i| i.stage == Stage::Impact && i.host.parent == Some(Some(target)))
                .count(),
            1
        );
    }

    #[test]
    fn source_host_slot_replacement_retires_particles_owner_loss_frees_models_and_live_aura_does_not_rearm(
    ) {
        use menilla_world::effects::host::ParentFrame;
        let mut fx = BenillaEffects::empty();
        fx.models.push(slot_model());
        fx.spells[index(SkillId::FaerieFire)]
            .bindings
            .push(Binding {
                effect_id: 501,
                stage: Stage::State,
                model: 0,
                attachment: 15,
            });
        fx.spells[index(SkillId::Moonfire)].bindings.push(Binding {
            effect_id: 501,
            stage: Stage::Impact,
            model: 0,
            attachment: 15,
        });
        let (mut snapshot, _) = preview_step(
            &survivors_core::Simulation::new(42).snapshot(),
            SkillId::FaerieFire,
            0.,
        );
        snapshot.enemies.truncate(1);
        let owner = snapshot.enemies[0].id;
        snapshot.class_marks = vec![survivors_core::ClassMarkSnapshot {
            skill: SkillId::FaerieFire,
            target: owner,
        }];
        let attachments = |_, _| Some(Mat4::IDENTITY);
        fx.sync(&snapshot, &[], 0.02, &|_| 0., &attachments, None);
        assert_eq!(fx.instances.len(), 1);
        fx.instances[0].pools[0].particles.push(Particle {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            age: 0.,
            life: 0.03,
            phase: 0,
            fresh: true,
            rotation: Quat::IDENTITY,
            angular_velocity: Vec3::ZERO,
        });
        fx.set_parent_frames(BTreeMap::from([(
            Some(owner),
            ParentFrame {
                alpha: 0.25,
                visible: true,
            },
        )]));
        assert_eq!(fx.instances[0].parent_alpha, 0.25);
        fx.stage(
            SkillId::Moonfire,
            Stage::Impact,
            Mat4::IDENTITY,
            10.,
            Some(Some(owner)),
            None,
            None,
        );
        assert_eq!(fx.instances.iter().filter(|i| !i.retiring).count(), 1);
        let orphan = fx.instances.iter().find(|i| i.retiring).unwrap();
        assert!(!orphan.draw_geometry && orphan.attached.is_none() && orphan.host.parent.is_none());
        assert_eq!(kernel::recursive::live_count(&orphan.pools[0]), 1);
        fx.set_parent_frames(BTreeMap::new());
        assert_eq!(
            fx.instances.len(),
            1,
            "parent loss frees the new model while replaced particles finish independently"
        );
        assert!(fx.instances[0].retiring);
        let begun = fx.spawned_instances;
        fx.sync(&snapshot, &[], 0.1, &|_| 0., &attachments, None);
        assert!(
            fx.instances.is_empty(),
            "retired particle dies without a new birth or a Decay model"
        );
        fx.sync(&snapshot, &[], 0.1, &|_| 0., &attachments, None);
        assert_eq!(
            fx.spawned_instances, begun,
            "a live aura is an edge owner, not a missing-model retry"
        );
        snapshot.class_marks.clear();
        fx.sync(&snapshot, &[], 0.1, &|_| 0., &attachments, None);
        snapshot
            .class_marks
            .push(survivors_core::ClassMarkSnapshot {
                skill: SkillId::FaerieFire,
                target: owner,
            });
        fx.sync(&snapshot, &[], 0.1, &|_| 0., &attachments, None);
        assert_eq!(
            fx.spawned_instances,
            begun + 1,
            "a real new aura edge arms once again"
        );
    }

    #[test]
    fn a_decoded_zero_model_kit_dispatches_shake_chain_and_real_blade_trail() {
        use menilla_assets::spell_visual::{CharProcDefinition, KitDefinition};
        use menilla_world::{
            effects::chain::ChainBinding, runtime::source_camera_shake::CameraShake,
        };
        let skill = SkillId::Cleave;
        let spell_id = skill.definition().spell_id;
        let mut fx = BenillaEffects::empty();
        let mut slots = [None; bf::KIT_CHAR_PROCS];
        slots[0] = Some(CharProcDefinition {
            ty: 8,
            params: [0x00f8_2929 as f32, 0., 600., 100.],
        });
        fx.spells[index(skill)].definition = Some(Arc::new(SpellVisualDefinition {
            spell_id,
            kits: vec![KitDefinition {
                stage: Stage::Cast,
                id: 324,
                animation_id: Some(16),
                sound: None,
                shake: Some(4),
                effects: vec![],
                char_proc_slots: slots,
            }],
            ..Default::default()
        }));
        fx.shake_data.groups.insert(4, [1, 0, 0]);
        fx.shake_data.presets.insert(
            1,
            CameraShake {
                id: 1,
                shake_type: 0,
                direction: 2,
                amplitude: 36.,
                frequency: 1.,
                duration: 1.,
                phase: 0.,
                coefficient: 0.,
            },
        );
        // This is the same typed cold binding the existing Worker decoder owns.
        // There is deliberately no FX model or synthetic stand-in geometry.
        let source = ChainBinding {
            effect: bf::ChainEffect {
                avg_seg_len: 2.,
                half_width: 0.5,
                noise_scale: 0.04,
                scroll_period_s: -0.5,
                bolt_life_ms: 300,
                bolt_stagger_ms: 0,
                texture: "fixture.blp".into(),
            },
            proc: bf::ChainProc {
                effect_id: 1,
                beams: 1,
                flag: false,
                ty: 12,
            },
            texture: 0,
            dest_tag: None,
        };
        fx.chains = serde_json::from_value(json!({"bindings":[{"spell_id":spell_id,"visual_id":1,
            "stage":"Cast","kit_id":324,"source":source}],"channeled_spells":[]}))
        .unwrap();
        let mut snapshot = survivors_core::Simulation::new(1).snapshot();
        snapshot.phase = Phase::Playing;
        let endpoints = |owner, _| {
            Some(Mat4::from_translation(if owner == Some(7) {
                Vec3::X * 10.
            } else {
                Vec3::ZERO
            }))
        };
        fx.chains.sync(
            &snapshot,
            &[Event::Hit {
                target: 7,
                position: Vec2::new(10., 0.),
                damage: 12.,
                critical: false,
                skill,
            }],
            0.,
            &|_| 0.,
            &endpoints,
        );
        fx.set_presentation_time(10.);
        fx.stage(
            skill,
            Stage::Cast,
            Mat4::IDENTITY,
            0.,
            Some(None),
            None,
            None,
        );
        assert!(fx.instances.is_empty());
        fx.chains.sample_endpoints(&endpoints);
        assert!(!fx
            .chains
            .frame(Vec3::Z * 10., Vec3::ZERO)
            .batches
            .is_empty());
        fx.set_presentation_time(10.25);
        assert!((fx.camera_shake_offset(Vec3::ZERO, 0., false).y - 1.).abs() < 1e-6);
        let mut scene = myth::prelude::Scene::new();
        let root = scene.add_node(myth::prelude::Node::new());
        let blade = |x| WeaponTrailUnit {
            owner: None,
            animation_start_serial: 1,
            visible: true,
            ambient: [1.; 3],
            props: vec![menilla_world::runtime::source_equipment::EquippedProp {
                root,
                display: 1,
                index: 0,
                hand: 0,
                bottom: Vec3::X * x,
                top: Vec3::X * x + Vec3::Y,
            }],
        };
        assert!(fx
            .weapon_trail_frame(10_000, [blade(0.)], Vec3::Z * 10., Vec3::ZERO)
            .batches
            .is_empty());
        assert!(!fx
            .weapon_trail_frame(10_016, [blade(0.2)], Vec3::Z * 10., Vec3::ZERO)
            .batches
            .is_empty());
        fx.clear_run();
        // A world-point Kit retains its shake but cannot invent a unit for the
        // chain or weapon latch. No model binding is needed in either case.
        fx.stage(skill, Stage::Cast, Mat4::IDENTITY, 0., None, None, None);
        assert_eq!(fx.camera_shakes.len(), 1);
        assert_eq!(fx.weapon_trails.stats()["arms"], 0);
        assert_eq!(fx.chains.source()["active_chains"], 0);
    }

    #[test]
    fn polymorph_receipt_binds_the_confirmed_unit_and_reaps_its_actual_state() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "identity-contract".into(),
            bounds: None,
            owner_reach: 0.,
            idle_seq: None,
            meshes: vec![],
            skeleton: Skeleton { bones: vec![] },
            globals: vec![],
            animations: vec![],
            emitters: vec![],
            ribbons: vec![],
        });
        for stage in [Stage::Impact, Stage::State] {
            fx.spells[index(SkillId::Polymorph)].bindings.push(Binding {
                effect_id: 0,
                stage,
                model: 0,
                attachment: 15,
            });
        }
        let sim = survivors_core::Simulation::new(42);
        let before = sim.state_hash();
        let (mut snapshot, mut events) = preview_step(&sim.snapshot(), SkillId::Polymorph, 0.);
        let mut chosen = snapshot.enemies[0].clone();
        chosen.id += 1;
        snapshot.enemies[0].polymorph_remaining = 0.;
        let id = chosen.id;
        snapshot.enemies.push(chosen);
        for event in &mut events {
            if let Event::SpellApplied { target, .. } = event {
                *target = id;
            }
        }
        let attachment = |actor: Option<u64>, _: Endpoint| {
            Some(Mat4::from_translation(Vec3::new(
                if actor == Some(id) { 2. } else { 1. },
                1.,
                0.,
            )))
        };
        fx.sync(&snapshot, &events, 1. / 60., &|_| 0., &attachment, None);
        assert_eq!(fx.instances.len(), 2);
        assert!(fx
            .instances
            .iter()
            .all(|i| i.attached == Some((Some(id), 15))));
        let count = fx.spawned_instances;
        snapshot.enemies[1].position.x += 5.;
        fx.sync(&snapshot, &[], 1. / 60., &|_| 0., &attachment, None);
        assert_eq!(fx.spawned_instances, count);
        assert!(fx
            .instances
            .iter()
            .any(|i| i.aura == Some((SkillId::Polymorph, Some(id))) && i.decay_age.is_none()));
        snapshot.enemies[1].polymorph_remaining = 0.;
        fx.sync(&snapshot, &[], 1. / 60., &|_| 0., &attachment, None);
        assert!(fx
            .instances
            .iter()
            .filter(|i| i.aura == Some((SkillId::Polymorph, Some(id))))
            .all(|i| i.decay_age.is_some()));
        assert_eq!(sim.state_hash(), before);
    }

    #[test]
    fn faerie_fire_state_tracks_marks_without_restarting_and_reuses_class_spell_kits() {
        let mut fx = BenillaEffects::empty();
        fx.models.push(Model {
            path: "synthetic-mark-fixture".into(),
            bounds: None,
            owner_reach: 0.,
            idle_seq: None,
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
                effect_id: 0,
                stage: Stage::State,
                model: 0,
                attachment: 15,
            });
        fx.spells[index(SkillId::Moonfire)].bindings.push(Binding {
            effect_id: 0,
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
        let attachments = |actor: Option<u64>, _: Endpoint| {
            Some(Mat4::from_translation(Vec3::new(
                if actor == Some(first) { 1. } else { 2. },
                1.,
                -8.,
            )))
        };
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        assert_eq!(fx.instances.len(), 1);
        assert_eq!(fx.instances[0].attached, Some((Some(first), 15)));
        let count = fx.spawned_instances;
        for _ in 0..120 {
            fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        }
        assert_eq!(
            fx.spawned_instances, count,
            "persistent aura is not a repeated impact"
        );
        assert!(fx.instances[0].decay_age.is_none());
        let age = fx.instances[0].age;
        snapshot.phase = Phase::Paused;
        fx.sync(&snapshot, &[], 1., &ground, &attachments, None);
        assert_eq!(fx.instances[0].age, age);

        snapshot.phase = Phase::Playing;
        snapshot.class_marks[0].target = second;
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        assert!(fx
            .instances
            .iter()
            .filter(|i| i.aura == Some((SkillId::FaerieFire, Some(first))))
            .all(|i| i.decay_age.is_some()));
        assert!(fx
            .instances
            .iter()
            .any(|i| i.aura == Some((SkillId::FaerieFire, Some(second)))
                && i.decay_age.is_none()
                && i.transform.w_axis.x == 2.));
        snapshot.enemies[1].hp = 0.;
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        assert!(fx
            .instances
            .iter()
            .filter(|i| i.aura.is_some())
            .all(|i| i.decay_age.is_some()));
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
            None,
        );
        assert!(
            fx.instances
                .iter()
                .any(|i| i.stage == Stage::Impact && i.decay_age.is_none()),
            "8921 must reuse loaded Moonfire art even without a boss catalog entry"
        );
        snapshot.run_id += 1;
        snapshot.class_marks.clear();
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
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
            level: 1,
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
            |_: Option<u64>, _: Endpoint| Some(Mat4::from_translation(Vec3::new(0., 1., -8.)));
        assert!(
            fx.boss_spells.contains_key(&6524),
            "guardian ground slam is loaded"
        );
        assert!(fx.boss_spells[&133]
            .bindings
            .iter()
            .any(|b| b.stage == Stage::Precast));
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
            None,
        );
        assert_eq!(fx.boss_casts[&133], 1);
        assert!(fx
            .instances
            .iter()
            .any(|i| i.stage == Stage::Precast
                && i.attached.is_some_and(|(id, _)| id == Some(actor))));
        let ages = fx.instances.iter().map(|i| i.age).collect::<Vec<_>>();
        snapshot.phase = Phase::Paused;
        fx.sync(&snapshot, &[], 1., &ground, &attachments, None);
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
            None,
        );
        assert!(fx.instances.iter().any(|i| i.stage == Stage::Impact));
        // Region tag 23 retains the original State binding until the core
        // removes the shield (expiry, crystal mechanic, or owner death).
        assert!(fx.boss_spells[&642]
            .bindings
            .iter()
            .any(|b| b.stage == Stage::State));
        snapshot
            .enemy_auras
            .push(survivors_core::EnemyAuraSnapshot {
                owner: actor,
                spell_id: 642,
                remaining: 4.,
            });
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        assert!(fx
            .instances
            .iter()
            .any(|i| i.enemy_aura == Some((actor, 642))
                && i.stage == Stage::State
                && i.decay_age.is_none()));
        snapshot.enemy_auras.clear();
        fx.sync(&snapshot, &[], 1. / 60., &ground, &attachments, None);
        assert!(fx
            .instances
            .iter()
            .filter(|i| i.enemy_aura == Some((actor, 642)))
            .all(|i| i.decay_age.is_some()));
        // Environmental damage still presents a resolved impact when the
        // target was removed in the same simulation batch. It cannot borrow
        // a dead target's attachment or resurrect a gameplay projectile.
        snapshot.enemies.clear();
        let before_impact = fx.serial;
        let no_attachments = |_: Option<u64>, _: Endpoint| None;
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
            None,
        );
        assert!(fx.serial != before_impact);
        assert!(fx.instances.iter().any(|i| i.stage == Stage::Impact
            && i.attached.is_none()
            && (i.transform.w_axis.truncate() - at(point, &ground)).length() < 0.001));
        assert!(fx
            .instances
            .iter()
            .filter(|i| i.stage == Stage::Precast)
            .all(|i| i.decay_age.is_some()));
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
        let attachments = |_: Option<u64>, _: Endpoint| Some(Mat4::IDENTITY);
        assert!(fx.spells[index(SkillId::Fireball)]
            .bindings
            .iter()
            .any(|b| {
                b.stage == Stage::Missile
                    && fx.models[b.model]
                        .path
                        .to_ascii_lowercase()
                        .contains("fireball")
            }));
        assert!(fx.spells[index(SkillId::FireBlast)]
            .bindings
            .iter()
            .any(|b| b.stage == Stage::Impact));
        assert!(fx.spells[index(SkillId::ArcaneMissiles)]
            .bindings
            .iter()
            .any(|b| b.stage == Stage::Missile
                && fx.models[b.model]
                    .path
                    .to_ascii_lowercase()
                    .contains("arcane_missile_lvl2")));
        assert!(!fx.spells[index(SkillId::Flamestrike)]
            .definition
            .as_deref()
            .is_some_and(|d| d.channeled));
        for skill in SkillId::RUNTIME {
            base.run_id += 1;
            let mut emitted = false;
            for frame in 0..300 {
                let (snapshot, events) = preview_step(&base, skill, frame as f32 / 60.);
                fx.sync(&snapshot, &events, 1. / 60., &ground, &attachments, None);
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
                        assert!(fx.models[missile.model]
                            .path
                            .contains("Arcane_Missile_Lvl2"));
                        assert!(
                            missile.attached.is_none(),
                            "missile must follow its core owner, not a caster hand"
                        );
                        assert!(fx.flights.get(&missile.projectile.unwrap()).is_some());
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
                    assert!(fx
                        .instances
                        .iter()
                        .filter(|i| i.stage == Stage::Missile)
                        .all(|i| i.decay_age.is_some()));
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
                    assert!(fx
                        .instances
                        .iter()
                        .filter(|i| i.stage == Stage::Missile)
                        .all(|i| i.decay_age.is_some()));
                }
                if frame > 241 && skill == SkillId::Flamestrike {
                    assert!(fx
                        .instances
                        .iter()
                        .filter(|i| i.stage == Stage::Area)
                        .all(|i| i.decay_age.is_some()));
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
