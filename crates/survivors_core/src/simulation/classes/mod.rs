//! Unified class dispatch and shared source-effect runtime. All damage, timers,
//! targets, summons and talent triggers remain under Simulation authority.
use super::*;
mod behavior;
#[cfg(test)]
mod behavior_tests;
mod casting;
mod effects;
mod mage;
mod periodic;
mod procs;
mod reactive;
mod summons;
mod targeting;

pub(super) mod warrior;
use crate::class_effects::{active_effects, SourceEffect};
#[derive(Clone, Debug)]
struct Dot {
    target: EntityId,
    skill: SkillId,
    damage: f32,
    next: u64,
    interval: u64,
    remaining: u32,
    secondary: bool,
}
#[derive(Clone, Debug)]
struct PendingDot {
    id: EntityId,
    target: EntityId,
    skill: SkillId,
    damage: f32,
    seconds: f32,
    interval: f32,
    due: u64,
}
#[derive(Clone, Debug)]
struct PendingClassHit {
    id: EntityId,
    due: u64,
    hit: Hit,
}
#[derive(Clone, Debug)]
struct Buff {
    skill: SkillId,
    until: u64,
    strength: f32,
    next: u64,
    total: f32,
}
#[derive(Clone, Debug)]
struct Summon {
    snapshot: SummonSnapshot,
    /// Tag29 occurrence identity (talent index * 16 + effect offset), not skin.
    initial_effect_key: Option<usize>,
    until: u64,
    next: u64,
    damage: f32,
    damage_scale: f32,
    interval: f32,
    range: f32,
    targets: u32,
    spell_id: u32,
}
#[derive(Clone, Debug)]
struct PetMissile {
    id: u64,
    summon: EntityId,
    spell_id: u32,
    due: u64,
    hit: Hit,
    pet: bool,
}
#[derive(Clone, Debug)]
struct PetMotion {
    goal: Vec2,
    speed: f32,
    decision: u64,
    target: Option<EntityId>,
    formation_angle: f32,
    empowered: bool,
}
#[derive(Clone, Debug, Default)]
pub(super) struct ClassRuntime {
    pub(super) form: Option<u32>,
    /// Readback identity only; the original shared absorb pool still owns settlement.
    pub(super) absorb_aura: Option<SkillId>,
    pub(super) proc_guard: bool,
    dots: Vec<Dot>,
    pending_dots: Vec<PendingDot>,
    pending_hits: Vec<PendingClassHit>,
    buffs: Vec<Buff>,
    summons: Vec<Summon>,
    missiles: Vec<PetMissile>,
    ready: BTreeMap<usize, u64>,
    counters: BTreeMap<usize, u32>,
    proc_windows: BTreeMap<usize, Vec<u64>>,
    statuses: BTreeMap<EntityId, (u64, f32, f32)>,
    fears: BTreeMap<EntityId, u64>,
    pet_focus: BTreeMap<EntityId, (EntityId, u32)>,
    pet_motion: BTreeMap<EntityId, PetMotion>,
    stat_buffs: BTreeMap<usize, (usize, u64, f32)>,
    last_heal: f32,
    shield_absorbed: f32,
    shield_peak: f32,
    immune_until: u64,
    combo: u32,
    combo_tokens: f32,
    shards: u32,
    shard_next: u64,
    marks: Vec<(SkillId, EntityId, f32)>,
    reactive_ready: BTreeMap<SkillId, u64>,
    redemption: Vec<(Vec2, u8)>,
    redemption_depth: u8,
}
impl ClassRuntime {
    pub(super) fn fingerprint(&self, h: &mut Fingerprint) {
        for (&id, &until) in &self.fears {
            h.u64(id);
            h.u64(until);
        }
        for (&pet, &(target, count)) in &self.pet_focus {
            h.u64(pet);
            h.u64(target);
            h.u64(count as u64);
        }
        for (&pet, motion) in &self.pet_motion {
            h.u64(pet);
            h.f32(motion.goal.x);
            h.f32(motion.goal.z);
            h.f32(motion.speed);
            h.u64(motion.decision);
            h.u64(motion.target.unwrap_or(0));
            h.f32(motion.formation_angle);
            h.u64(motion.empowered as u64);
        }
        h.u64(self.combo as u64);
        h.f32(self.combo_tokens);
        h.u64(self.shards as u64);
        h.u64(self.shard_next);
        h.f32(self.shield_absorbed);
        h.f32(self.shield_peak);
        h.u64(self.immune_until);
        h.f32(self.last_heal);
        for missile in &self.missiles {
            h.u64(missile.id);
            h.u64(missile.summon);
            h.u64(missile.spell_id as u64);
            h.u64(missile.due);
            h.u64(missile.hit.target);
            h.u64(missile.hit.skill.index() as u64);
            h.f32(missile.hit.damage);
            h.u64(missile.hit.critical as u64);
            h.u64(missile.pet as u64);
        }
        for (&key, &(stat, end, value)) in &self.stat_buffs {
            h.u64(key as u64);
            h.u64(stat as u64);
            h.u64(end);
            h.f32(value);
        }
        for (skill, id, tokens) in &self.marks {
            h.u64(skill.index() as u64);
            h.u64(*id);
            h.f32(*tokens);
        }
        for (skill, ready) in &self.reactive_ready {
            h.u64(skill.index() as u64);
            h.u64(*ready);
        }
        for (p, depth) in &self.redemption {
            h.f32(p.x);
            h.f32(p.z);
            h.u64(*depth as u64);
        }
        h.u64(self.redemption_depth as u64);
        h.u64(self.form.unwrap_or(0) as u64);
        h.u64(self.proc_guard as u64);
        for d in &self.dots {
            h.u64(d.target);
            h.u64(d.skill.index() as u64);
            h.f32(d.damage);
            h.u64(d.next);
            h.u64(d.interval);
            h.u64(d.remaining as u64);
            h.u64(d.secondary as u64);
        }
        for d in &self.pending_dots {
            h.u64(d.id);
            h.u64(d.target);
            h.u64(d.skill.index() as u64);
            h.f32(d.damage);
            h.f32(d.seconds);
            h.f32(d.interval);
            h.u64(d.due);
        }
        for p in &self.pending_hits {
            h.u64(p.id);
            h.u64(p.due);
            h.u64(p.hit.skill.index() as u64);
            h.u64(p.hit.target);
            h.f32(p.hit.damage);
            h.u64(p.hit.critical as u64);
        }
        for b in &self.buffs {
            h.u64(b.skill.index() as u64);
            h.u64(b.until);
            h.f32(b.strength);
            h.u64(b.next);
            h.f32(b.total);
        }
        for s in &self.summons {
            h.u64(s.snapshot.id);
            h.u64(s.snapshot.display_id as u64);
            h.u64(s.initial_effect_key.map_or(0, |key| key as u64 + 1));
            h.f32(s.snapshot.position.x);
            h.f32(s.snapshot.position.z);
            h.u64(s.until);
            h.u64(s.next);
            h.f32(s.damage);
            h.f32(s.damage_scale);
            h.f32(s.interval);
            h.f32(s.range);
            h.u64(s.targets as u64);
            h.u64(s.spell_id as u64);
            h.u64(s.snapshot.skill.index() as u64);
            h.u64(s.snapshot.kind as u64);
            h.f32(s.snapshot.facing);
            h.f32(s.snapshot.scale);
        }
        for (&k, &v) in &self.ready {
            h.u64(k as u64);
            h.u64(v);
        }
        for (&k, &v) in &self.counters {
            h.u64(k as u64);
            h.u64(v as u64);
        }
        for (&key, times) in &self.proc_windows {
            h.u64(key as u64);
            for &time in times {
                h.u64(time);
            }
        }
        for (&id, &(end, weak, vuln)) in &self.statuses {
            h.u64(id);
            h.u64(end);
            h.f32(weak);
            h.f32(vuln);
        }
    }
}
#[cfg(test)]
mod tests;

/// Literal travel table in original pet helper145971ef4..14597208d.
/// The default leaves flight time zero (e.g. Searing Pain), not 24 yd/s.
fn source_pet_missile_speed(spell_id: u32) -> f32 {
    match spell_id {
        3606 => 19.,
        116 | 10181 => 28.,
        133 | 6353 | 6789 | 11366 => 24.,
        403 | 686 | 2812 | 5197 | 7269 | 27383 => 20.,
        1510 | 2643 | 6996 => 30.,
        75 | 1978 | 3044 | 5116 | 6917 | 19434 => 40.,
        _ => 0.,
    }
}
