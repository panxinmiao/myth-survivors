//! SpellChainEffects ribbons ported from pinned benilla 7a403d0506fc4958f9aedb1f358d8032e3720240.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Sources: `benilla-app/src/entities/chain_beam.rs` and
//! `benilla-formats/src/spell_visual/chain_effects.rs`. `vis_chain.rs` concerns
//! visibility inheritance and is not the chain-spell renderer. All art and shape
//! parameters come from the actual SpellVisualKit/SpellChainEffects DBC rows.
//! Core MissileVisual events identify the chosen hop order. Their .08-second
//! damage staggering is deliberately independent of DBC visual bolt staggering.

use crate::presentation::wow_effect_pass::{FxBatch, FxBlend, FxFrame, FxVertex};
use anyhow::{Context, Result};
use benilla_formats::{
    ChainEffect, ChainProc, SpellCatalog, SpellVisualCatalog, MISSILE_ATTACH_TABLE,
};
use myth::prelude::{Mat4, Vec3};
use serde_json::{json, Value};
use survivors_core::{EntityId, Event, Phase, SkillId, Snapshot, Vec2};

const SUBDIVISION_FLOOR: f32 = 2.;
const MAX_SUBDIVISIONS: usize = 256;
const MAX_CHAINS: usize = 128;
const ADVECT_KEEP: f32 = 0.75;
const PERP_EPSILON: f32 = 0.001;
const CHAIN_ATTACH_FALLBACK: u16 = 34;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Binding {
    effect: ChainEffect,
    proc: ChainProc,
    texture: usize,
    dest_tag: u16,
    spell_id: u32,
    visual_id: u32,
    kit_id: u32,
}

struct Bolt {
    target: EntityId,
    from: Option<Vec3>,
    to: Option<Vec3>,
    start: f32,
    end: f32,
    strands: Vec<Vec<Vec3>>,
}

struct Beam {
    bolts: Vec<Bolt>,
    start: f32,
    expiry: f32,
    phase: f32,
    rng: u32,
    sampled_step: u64,
}

/// Presentation-only runtime. This owns neither combat state nor gameplay RNG.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ChainBeams {
    binding: Option<Binding>,
    #[serde(skip)]
    beams: Vec<Beam>,
    #[serde(skip)]
    run_id: Option<u64>,
    #[serde(skip)]
    age: f32,
    #[serde(skip)]
    step: u64,
    #[serde(skip)]
    scratch: Vec<Vec3>,
}

impl ChainBeams {
    /// Resolve the source spell's cast CharProc and let the existing FX asset
    /// loader provide the original decoded BLP texture's shared stream index.
    pub(super) fn load(
        spells: &SpellCatalog,
        visuals: &SpellVisualCatalog,
        load_texture: &mut dyn FnMut(&str) -> Result<usize>,
    ) -> Result<Self> {
        let spell_id = SkillId::ChainLightning.definition().spell_id;
        let spell = spells
            .get(spell_id)
            .context("chain lightning Spell.dbc row")?;
        let stages = visuals
            .stages(spell.visual)
            .context("chain lightning SpellVisual.dbc row")?;
        let kit = visuals
            .kit(stages.cast)
            .context("chain lightning cast SpellVisualKit.dbc row")?;
        let proc = kit
            .chain_proc()
            .context("chain lightning cast chain CharProc")?;
        let effect = visuals
            .chain_effect(proc.effect_id)
            .context("chain lightning SpellChainEffects.dbc row")?
            .clone();
        anyhow::ensure!(
            !proc.flag && proc.beams > 0,
            "chain lightning requires a timed cast chain"
        );
        anyhow::ensure!(
            !effect.texture.is_empty(),
            "chain lightning source chain texture is empty"
        );
        let texture = load_texture(&effect.texture)?;
        let dest_tag = MISSILE_ATTACH_TABLE
            .get(stages.missile_attach as usize)
            .copied()
            .unwrap_or(CHAIN_ATTACH_FALLBACK);
        Ok(Self {
            binding: Some(Binding {
                effect,
                proc,
                texture,
                dest_tag,
                spell_id,
                visual_id: spell.visual,
                kit_id: stages.cast,
            }),
            ..Self::default()
        })
    }

    pub(super) fn supports(&self, skill: SkillId) -> bool {
        skill == SkillId::ChainLightning && self.binding.is_some()
    }

    pub(super) fn clear_run(&mut self) {
        self.beams.clear();
        self.run_id = None;
        self.age = 0.;
        self.step = 0;
        self.scratch.clear();
    }

    pub(super) fn source(&self) -> Value {
        self.binding.as_ref().map_or(Value::Null, |b| {
            json!({
                "spell_id":b.spell_id,"visual_id":b.visual_id,"cast_kit":b.kit_id,
                "effect_id":b.proc.effect_id,"beams":b.proc.beams,"texture":b.effect.texture,
                "avg_seg_len":b.effect.avg_seg_len,"half_width":b.effect.half_width,
                "noise_scale":b.effect.noise_scale,"scroll_period_s":b.effect.scroll_period_s,
                "bolt_life_ms":b.effect.bolt_life_ms,"bolt_stagger_ms":b.effect.bolt_stagger_ms,
                "dest_tag":b.dest_tag,"active_chains":self.beams.len(),
                "runtime":"benilla-app/entities/chain_beam.rs"
            })
        })
    }

    pub(super) fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        ground: &dyn Fn(Vec2) -> f32,
        attachments: &dyn Fn(Option<u64>, u16) -> Option<Mat4>,
    ) {
        if self.run_id != Some(snapshot.run_id) {
            self.clear_run();
            self.run_id = Some(snapshot.run_id);
        }
        let Some(binding) = &self.binding else { return };
        let dt = if snapshot.phase == Phase::Playing && dt.is_finite() {
            dt.clamp(0., 0.1)
        } else {
            0.
        };
        self.age += dt;
        if dt > 0. {
            self.step = self.step.wrapping_add(1);
        }
        if snapshot.phase == Phase::Menu || snapshot.hero.hp <= 0. {
            self.beams.clear();
            return;
        }
        // Each new core chain starts at duration zero. Events are ordered by the
        // core, so multiple complete casts in one client frame remain distinct.
        let mut cast: Option<usize> = None;
        let life = binding.effect.bolt_life_ms as f32 / 1000.;
        let stagger = binding.effect.bolt_stagger_ms.min(u16::MAX as u32) as f32 / 1000.;
        for event in events {
            let Event::MissileVisual {
                id,
                skill: SkillId::ChainLightning,
                target,
                duration,
                ..
            } = event
            else {
                continue;
            };
            if *duration <= 0. || cast.is_none() {
                if self.beams.len() == MAX_CHAINS {
                    self.beams.remove(0);
                }
                self.beams.push(Beam {
                    bolts: Vec::new(),
                    start: self.age,
                    expiry: self.age,
                    phase: 0.,
                    rng: (0x9E37_79B9 ^ binding.spell_id.wrapping_mul(2654435761) ^ *id as u32)
                        .max(1),
                    sampled_step: u64::MAX,
                });
                cast = Some(self.beams.len() - 1);
            }
            let beam = &mut self.beams[cast.expect("cast created above")];
            let start = beam.start + beam.bolts.len() as f32 * stagger;
            beam.bolts.push(Bolt {
                target: *target,
                from: None,
                to: None,
                start,
                end: start + life,
                strands: vec![Vec::new(); binding.proc.beams as usize],
            });
            beam.expiry = beam.start + beam.bolts.len() as f32 * life;
        }
        self.beams.retain(|beam| self.age < beam.expiry);
        let endpoint = |actor: Option<EntityId>| -> Option<Vec3> {
            if let Some(id) = actor {
                // The original resolver first uses SpellVisual field9, then
                // literal attachment34, finally the unit's base position.
                // A corpse may still resolve through the actor library after
                // it leaves the combat snapshot; do not hide that valid end.
                attachments(Some(id), binding.dest_tag)
                    .or_else(|| attachments(Some(id), CHAIN_ATTACH_FALLBACK))
                    .map(|m| m.w_axis.truncate())
                    .or_else(|| {
                        let enemy = snapshot.enemies.iter().find(|enemy| enemy.id == id)?;
                        Some(Vec3::new(
                            enemy.position.x,
                            ground(enemy.position),
                            enemy.position.z,
                        ))
                    })
            } else {
                // Adapter limitation: this client exposes attachment IDs, not
                // M2 event-marker $CSL. Use the existing left spell attachment
                // 22 until that marker is exposed. The original fallback is
                // 0.75 * posed model height; this established avatar fallback
                // is 1.2 yards. Neither point participates in combat range.
                attachments(None, 0x16)
                    .map(|m| m.w_axis.truncate())
                    .or_else(|| {
                        Some(Vec3::new(
                            snapshot.hero.position.x,
                            ground(snapshot.hero.position) + 1.2,
                            snapshot.hero.position.z,
                        ))
                    })
            }
        };
        for beam in &mut self.beams {
            beam.phase = advance_scroll(beam.phase, dt, binding.effect.scroll_period_s).0;
            let mut previous = None;
            for bolt in &mut beam.bolts {
                bolt.from = endpoint(previous);
                bolt.to = endpoint(Some(bolt.target));
                previous = Some(bolt.target);
            }
        }
    }

    pub(super) fn frame(&mut self, eye: Vec3, target: Vec3) -> FxFrame {
        let mut frame = FxFrame::default();
        let Some(binding) = &self.binding else {
            return frame;
        };
        let forward = (target - eye).normalize_or(Vec3::NEG_Z);
        for beam in &mut self.beams {
            let mut batch = FxBatch {
                texture: binding.texture,
                blend: FxBlend::Add,
                wrap_u: true,
                wrap_v: true,
                ..FxBatch::default()
            };
            let scroll = advance_scroll(beam.phase, 0., binding.effect.scroll_period_s).1;
            for bolt in &mut beam.bolts {
                if !(bolt.start <= self.age && self.age < bolt.end) {
                    bolt.strands.iter_mut().for_each(Vec::clear);
                    continue;
                }
                let (Some(a), Some(b)) = (bolt.from, bolt.to) else {
                    bolt.strands.iter_mut().for_each(Vec::clear);
                    continue;
                };
                for points in &mut bolt.strands {
                    // A second render of the same sync (or a paused game) must
                    // not reroll jitter. Moving endpoints still track exactly.
                    if points.is_empty() || beam.sampled_step != self.step {
                        subdivide(a, b, &binding.effect, &mut beam.rng, &mut self.scratch);
                        advect(points, &self.scratch);
                    } else if points.len() > 1 {
                        points[0] = a;
                        let last = points.len() - 1;
                        points[last] = b;
                    }
                    push_strand(
                        &mut batch,
                        points,
                        binding.effect.half_width,
                        scroll,
                        forward,
                    );
                }
            }
            beam.sampled_step = self.step;
            if !batch.indices.is_empty() {
                frame.batches.push(batch);
            }
        }
        frame
    }
}

fn jitter(rng: &mut u32) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    (*rng >> 8) as f32 / (1u32 << 24) as f32 * 2. - 1.
}

fn advance_scroll(phase: f32, dt: f32, period: f32) -> (f32, f32) {
    if period == 0. {
        return (0., 0.);
    }
    let phase = (phase + dt) % period;
    (phase, -phase / period)
}

fn subdivide(a: Vec3, b: Vec3, effect: &ChainEffect, rng: &mut u32, out: &mut Vec<Vec3>) {
    let length = a.distance(b);
    let n = if effect.avg_seg_len > 0. {
        (length / effect.avg_seg_len + SUBDIVISION_FLOOR).trunc() as usize
    } else {
        SUBDIVISION_FLOOR as usize
    }
    .clamp(SUBDIVISION_FLOOR as usize, MAX_SUBDIVISIONS);
    out.clear();
    out.reserve(n + 1);
    for i in 0..=n {
        let point = a.lerp(b, i as f32 / n as f32);
        out.push(if i == 0 || i == n {
            point
        } else {
            point + Vec3::new(jitter(rng), jitter(rng), jitter(rng)) * length * effect.noise_scale
        });
    }
}

fn advect(points: &mut Vec<Vec3>, fresh: &[Vec3]) {
    if points.len() == fresh.len() {
        let last = points.len() - 1;
        points[0] = fresh[0];
        points[last] = fresh[last];
        for i in 1..last {
            points[i] = points[i] * ADVECT_KEEP + fresh[i] * (1. - ADVECT_KEEP);
        }
    } else {
        points.clear();
        points.extend_from_slice(fresh);
    }
}

fn push_strand(batch: &mut FxBatch, points: &[Vec3], half_width: f32, scroll: f32, forward: Vec3) {
    if points.len() < 2 {
        return;
    }
    let perpendicular = |i: usize| {
        let raw = (points[i + 1] - points[i]).cross(forward);
        if raw.length() > PERP_EPSILON {
            raw.normalize()
        } else {
            raw
        }
    };
    let rail = |i: usize| -> (Vec3, Vec3, f32) {
        if i == 0 || i == points.len() - 1 {
            (points[i], points[i], 0.5)
        } else {
            let off = (perpendicular(i - 1) + perpendicular(i)) * 0.5 * half_width;
            (points[i] + off, points[i] - off, 0.)
        }
    };
    let span = (points.len() - 1) as f32;
    let mut a = rail(0);
    for i in 0..points.len() - 1 {
        let b = rail(i + 1);
        let ua = i as f32 / span + scroll;
        let ub = (i + 1) as f32 / span + scroll;
        let base = batch.vertices.len() as u32;
        for (point, uv) in [
            (a.1, [ua, if a.2 == 0.5 { 0.5 } else { 1. }]),
            (b.1, [ub, if b.2 == 0.5 { 0.5 } else { 1. }]),
            (b.0, [ub, b.2]),
            (a.0, [ua, a.2]),
        ] {
            batch.vertices.push(FxVertex {
                position: point.to_array(),
                uv,
                color: [1.; 4],
            });
        }
        batch
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        a = b;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source_effect() -> ChainEffect {
        ChainEffect {
            avg_seg_len: 2.78,
            half_width: 0.5,
            noise_scale: 0.04,
            scroll_period_s: 1.,
            bolt_life_ms: 1000,
            bolt_stagger_ms: 300,
            texture: "Textures\\SpellChainEffects\\Lightning.blp".into(),
        }
    }

    fn runtime() -> ChainBeams {
        ChainBeams {
            binding: Some(Binding {
                effect: source_effect(),
                proc: ChainProc {
                    effect_id: 1,
                    beams: 1,
                    flag: false,
                    ty: 12,
                },
                texture: 7,
                dest_tag: 34,
                spell_id: 421,
                visual_id: 36,
                kit_id: 321,
            }),
            ..ChainBeams::default()
        }
    }

    fn fixture() -> (Snapshot, Vec<Event>) {
        let base = survivors_core::Simulation::new(1).snapshot();
        let (mut snapshot, _) = super::super::preview_step(&base, SkillId::Fireball, 0.);
        snapshot.phase = Phase::Playing;
        let enemy = snapshot.enemies[0].clone();
        snapshot.enemies.clear();
        let mut events = Vec::new();
        let mut origin = snapshot.hero.position;
        for i in 0..3 {
            let mut enemy = enemy.clone();
            enemy.id = 100 + i;
            enemy.position = Vec2::new(5. + i as f32 * 5., 0.);
            events.push(Event::MissileVisual {
                id: 200 + i,
                skill: SkillId::ChainLightning,
                origin,
                target: enemy.id,
                target_position: enemy.position,
                duration: i as f32 * 0.08,
            });
            origin = enemy.position;
            snapshot.enemies.push(enemy);
        }
        (snapshot, events)
    }

    #[test]
    fn chain_uses_dbc_visual_stagger_tracks_live_units_and_freezes_when_paused() {
        let mut runtime = runtime();
        let (mut snapshot, events) = fixture();
        let ground = |_: Vec2| 0.;
        let attachments = |_: Option<u64>, _: u16| None;
        runtime.sync(&snapshot, &events, 0., &ground, &attachments);
        assert_eq!(runtime.beams.len(), 1);
        assert_eq!(runtime.beams[0].bolts.len(), 3);
        // Core damage's .08/.16 delays must not replace 300/600ms source art.
        assert_eq!(runtime.beams[0].bolts[1].start, 0.3);
        assert_eq!(runtime.beams[0].bolts[2].start, 0.6);
        let eye = Vec3::new(0., 5., 10.);
        let frame = runtime.frame(eye, Vec3::ZERO);
        assert_eq!(frame.batches.len(), 1);
        assert_eq!(frame.batches[0].texture, 7);
        assert_eq!(frame.batches[0].blend, FxBlend::Add);
        assert!(frame.batches[0].wrap_u && frame.batches[0].two_sided);
        assert!(!frame.batches[0].depth_write);
        assert!(runtime.beams[0].bolts[1].strands[0].is_empty());
        for _ in 0..3 {
            runtime.sync(&snapshot, &[], 0.1, &ground, &attachments);
        }
        runtime.sync(&snapshot, &[], 0.01, &ground, &attachments);
        runtime.frame(eye, Vec3::ZERO);
        assert!(!runtime.beams[0].bolts[1].strands[0].is_empty());
        assert!(runtime.beams[0].bolts[2].strands[0].is_empty());
        snapshot.enemies[0].position = Vec2::new(6., 1.);
        snapshot.phase = Phase::Paused;
        runtime.sync(&snapshot, &[], 10., &ground, &attachments);
        runtime.frame(eye, Vec3::ZERO);
        let frozen = runtime.beams[0].bolts[0].strands[0].clone();
        assert_eq!(frozen.last().copied(), Some(Vec3::new(6., 0., 1.)));
        runtime.sync(&snapshot, &[], 10., &ground, &attachments);
        runtime.frame(eye, Vec3::ZERO);
        assert_eq!(runtime.beams[0].bolts[0].strands[0], frozen);
        snapshot.run_id += 1;
        runtime.sync(&snapshot, &[], 0.1, &ground, &attachments);
        assert!(runtime.beams.is_empty());
    }

    #[test]
    fn missing_endpoint_hides_its_hops_without_retargeting_and_corpse_attachment_stays_valid() {
        let mut runtime = runtime();
        let (mut snapshot, events) = fixture();
        let ground = |_: Vec2| 0.;
        let no_attachments = |_: Option<u64>, _: u16| None;
        runtime.sync(&snapshot, &events, 0., &ground, &no_attachments);
        for _ in 0..7 {
            runtime.sync(&snapshot, &[], 0.1, &ground, &no_attachments);
        }
        snapshot.enemies.remove(0);
        runtime.sync(&snapshot, &[], 0., &ground, &no_attachments);
        runtime.frame(Vec3::Z * 10., Vec3::ZERO);
        let beam = &runtime.beams[0];
        assert!(beam.bolts[0].strands[0].is_empty());
        assert!(beam.bolts[1].strands[0].is_empty());
        assert!(!beam.bolts[2].strands[0].is_empty());
        let corpse = |id: Option<u64>, _: u16| {
            (id == Some(100)).then_some(Mat4::from_translation(Vec3::X * 5.))
        };
        runtime.sync(&snapshot, &[], 0., &ground, &corpse);
        runtime.frame(Vec3::Z * 10., Vec3::ZERO);
        assert!(!runtime.beams[0].bolts[0].strands[0].is_empty());
        assert!(!runtime.beams[0].bolts[1].strands[0].is_empty());
        for _ in 0..30 {
            runtime.sync(&snapshot, &[], 0.1, &ground, &corpse);
        }
        assert!(runtime.beams.is_empty());
    }

    #[test]
    fn source_ribbon_has_jittered_interior_pinned_ends_and_unmodified_white_texture_tint() {
        let mut points = Vec::new();
        subdivide(
            Vec3::ZERO,
            Vec3::X * 30.,
            &source_effect(),
            &mut 5,
            &mut points,
        );
        assert_eq!(points.len(), 13);
        assert_eq!(points[0], Vec3::ZERO);
        assert_eq!(points[12], Vec3::X * 30.);
        assert!(points[1..12].iter().any(|p| p.y.abs() > 0.01));
        for (i, p) in points.iter().enumerate() {
            let offset = *p - Vec3::X * (30. * i as f32 / 12.);
            assert!(offset.abs().max_element() <= 30. * 0.04 + 1e-5);
        }
        let mut batch = FxBatch::default();
        push_strand(&mut batch, &points, 0.5, -0.2, Vec3::NEG_Z);
        assert_eq!(batch.vertices.len(), 48);
        assert_eq!(batch.indices.len(), 72);
        assert!(batch.vertices.iter().all(|v| v.color == [1.; 4]));
        assert_eq!(batch.vertices[0].position, Vec3::ZERO.to_array());
        assert_eq!(batch.vertices[0].uv, [-0.2, 0.5]);
        assert_eq!(batch.vertices[46].position, (Vec3::X * 30.).to_array());
        assert_eq!(batch.vertices[46].uv, [0.8, 0.5]);
    }

    #[test]
    fn source_advection_preserves_endpoints_and_exact_three_quarter_history() {
        let mut points = vec![Vec3::ZERO, Vec3::Y, Vec3::X];
        let fresh = [Vec3::X, Vec3::Z, Vec3::Y];
        advect(&mut points, &fresh);
        assert_eq!(
            points,
            vec![Vec3::X, Vec3::Y * 0.75 + Vec3::Z * 0.25, Vec3::Y]
        );
        advect(&mut points, &[Vec3::ZERO, Vec3::X]);
        assert_eq!(points, vec![Vec3::ZERO, Vec3::X]);
    }

    #[test]
    fn source_scroll_sign_and_spindle_width_survive_myth_batch_conversion() {
        assert_eq!(advance_scroll(0., 0.25, 1.), (0.25, -0.25));
        assert_eq!(advance_scroll(0., 0.25, -0.5), (0.25, 0.5));
        assert_eq!(advance_scroll(5., 3., 0.), (0., 0.));
        let mut batch = FxBatch::default();
        push_strand(
            &mut batch,
            &[Vec3::ZERO, Vec3::X, Vec3::X * 2.],
            0.5,
            0.,
            Vec3::NEG_Z,
        );
        assert_eq!(
            Vec3::from(batch.vertices[2].position).distance(Vec3::from(batch.vertices[1].position)),
            1.
        );
        assert_eq!(batch.vertices[0].position, batch.vertices[3].position);
        assert_eq!(batch.vertices[5].position, batch.vertices[6].position);
        let mut along_camera = FxBatch::default();
        push_strand(
            &mut along_camera,
            &[Vec3::ZERO, Vec3::NEG_Z, Vec3::NEG_Z * 2.],
            0.5,
            0.,
            Vec3::NEG_Z,
        );
        assert!(along_camera
            .vertices
            .iter()
            .all(|v| Vec3::from(v.position).is_finite()));
        assert_eq!(
            along_camera.vertices[1].position,
            along_camera.vertices[2].position
        );
    }
}
