//! Source zone guardian lairs, awakening, respawn, scaling and free rewards.
//! Source SHA and instruction addresses: artifacts/progression-restoration/guardians-source.json.
use super::boss_horde::{Ability, Action};
use super::*;

pub const GUARDIAN_MODEL_SCALE: f32 = 1.35;
/// Game rule: disengaged guards return at 14 yd/s (twice the base hero run
/// speed). This fast reset is a gameplay adjustment, not recovered WoW AI.
pub const GUARDIAN_RETURN_SPEED: f32 = 14.;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardianStatus {
    Dormant,
    Awake,
    Empty,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GuardianLairSnapshot {
    pub index: usize,
    pub archetype_id: u32,
    pub position: Vec2,
    pub entity_id: Option<EntityId>,
    pub status: GuardianStatus,
    pub respawn_seconds: f32,
    pub casting_remaining: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuardianSnapshot {
    pub kills: u32,
    pub lairs: Vec<GuardianLairSnapshot>,
}
#[derive(Clone, Debug)]
struct Lair {
    entry: u32,
    home: Vec2,
    entity: Option<EntityId>,
    awake: bool,
    respawn: u64,
    cooldowns: Vec<f32>,
    phases: u32,
    lock_until: u64,
    move_until: u64,
}
#[derive(Clone, Debug, Default)]
pub(super) struct GuardianState {
    lairs: Vec<Lair>,
    pub(super) kills: u32,
    initialized: bool,
}
include!("guardians_data.rs");

fn content_abilities(entry: u32) -> Vec<Ability> {
    if (709..=711).contains(&entry) {
        super::boss_horde::duskwood_guardian_abilities(entry)
    } else if (609..=611).contains(&entry) {
        abilities(entry)
    } else {
        super::boss_horde::all_region_guardian_abilities(entry)
    }
}
fn content_phases(entry: u32) -> Vec<(f32, Action)> {
    if (709..=711).contains(&entry) {
        super::boss_horde::duskwood_guardian_phases(entry)
    } else if (609..=611).contains(&entry) {
        phases(entry)
    } else {
        super::boss_horde::all_region_guardian_phases(entry)
    }
}

fn stats(
    spec: &EnemyArchetype,
    seconds: f32,
    kills: u32,
    zone: f32,
    region: RegionId,
) -> (f32, f32) {
    let m = seconds / 60.;
    // Source 1459835ae passes this zone's boss vector to 1459c7870.
    // Non-final bosses supply the health interpolation anchors.
    let anchors: Vec<_> = crate::encounter::region_bosses(region)
        .into_iter()
        .filter(|b| !b.final_boss)
        .map(|b| (b.spawn_seconds / 60., b.hp))
        .collect();
    let curve = if m <= anchors[0].0 {
        anchors[0].1 * (0.6 + 0.4 * m / anchors[0].0)
    } else {
        let upper = anchors
            .iter()
            .position(|(minute, _)| *minute >= m)
            .unwrap_or(anchors.len() - 1);
        let (t0, h0) = anchors[upper - 1];
        let (t1, h1) = anchors[upper];
        h0 + (h1 - h0) * (m - t0) / (t1 - t0)
    };
    let hp = (curve * 0.6).max(spec.hp * (1. + 0.12 * m + 0.009 * m * m) * 2.5)
        * zone
        * 3.
        * (1. + 0.25 * kills as f32);
    let damage = spec.damage
        * (1. + 0.08 * m + 0.004 * m * m)
        * zone.sqrt()
        * 1.4
        * (1. + 0.05 * kills as f32);
    (hp, damage)
}
fn model_scale(entry: u32) -> f32 {
    crate::encounter::actor_scale(entry) * GUARDIAN_MODEL_SCALE
}

impl Simulation {
    pub(super) fn guardian_snapshot(&self) -> GuardianSnapshot {
        GuardianSnapshot {
            kills: self.guardians.kills,
            lairs: self
                .guardians
                .lairs
                .iter()
                .enumerate()
                .map(|(index, l)| GuardianLairSnapshot {
                    index,
                    archetype_id: l.entry,
                    position: l.home,
                    entity_id: l.entity,
                    status: if l.entity.is_none() {
                        GuardianStatus::Empty
                    } else if l.awake {
                        GuardianStatus::Awake
                    } else {
                        GuardianStatus::Dormant
                    },
                    respawn_seconds: if l.entity.is_none() {
                        l.respawn.saturating_sub(self.ticks) as f32 * FIXED_DT
                    } else {
                        0.
                    },
                    casting_remaining: l.move_until.saturating_sub(self.ticks) as f32 * FIXED_DT,
                })
                .collect(),
        }
    }
    pub(super) fn is_guardian(&self, id: EntityId) -> bool {
        self.guardians.lairs.iter().any(|l| l.entity == Some(id))
    }
    pub(super) fn guardian_status(&self, id: EntityId) -> Option<GuardianStatus> {
        self.guardians
            .lairs
            .iter()
            .find(|l| l.entity == Some(id))
            .map(|l| {
                if l.awake {
                    GuardianStatus::Awake
                } else {
                    GuardianStatus::Dormant
                }
            })
    }
    pub(super) fn guardian_scale(&self, id: EntityId) -> Option<f32> {
        self.guardians
            .lairs
            .iter()
            .find(|l| l.entity == Some(id))
            .map(|l| model_scale(l.entry))
    }
    pub(super) fn guardian_movement_locked(&self, id: EntityId) -> bool {
        self.guardians
            .lairs
            .iter()
            .any(|l| l.entity == Some(id) && self.ticks < l.move_until)
    }
    pub(super) fn guardian_lock(&mut self, id: EntityId, ability: f32, movement: f32) {
        if let Some(l) = self
            .guardians
            .lairs
            .iter_mut()
            .find(|l| l.entity == Some(id))
        {
            l.lock_until = l.lock_until.max(self.ticks + seconds_to_ticks(ability));
            l.move_until = l.move_until.max(self.ticks + seconds_to_ticks(movement));
        }
    }
    /// Inactive guards run home instead of chasing or making melee attacks.
    pub(super) fn move_dormant_guardian(&mut self, id: EntityId) -> bool {
        let Some(l) = self.guardians.lairs.iter().find(|l| l.entity == Some(id)) else {
            return false;
        };
        if l.awake {
            return false;
        }
        let home = l.home;
        if let Some(i) = self.enemies.iter().position(|e| e.id == id) {
            let e = &self.enemies[i];
            let delta = home - e.position;
            if delta.length() > 0.3 {
                self.enemies[i].position = self.collide(
                    e.position,
                    e.position
                        + delta.normalized()
                            * (GUARDIAN_RETURN_SPEED * FIXED_DT).min(delta.length()),
                    e.radius,
                );
            }
        }
        true
    }
    pub(super) fn tick_guardians(&mut self) {
        if !self.guardians.initialized {
            self.guardians.initialized = true;
            // Explicit empty enemy fixtures must remain empty. Source lairs are
            // a normal zone rule, not additional actors in isolated unit tests.
            if self.config.max_enemies == 0 {
                return;
            }
            let pool: Vec<_> = self
                .config
                .enemy_types
                .iter()
                .filter(|e| self.config.region_id.guardian_entries().contains(&e.id))
                .map(|e| e.id)
                .collect();
            if pool.is_empty() {
                return;
            }
            let radius = self
                .config
                .battlefield_radius
                .unwrap_or(self.config.arena_half_size);
            for i in 0..4 {
                let angle = self.config.region_id.heading()
                    + std::f32::consts::FRAC_PI_4
                    + i as f32 * std::f32::consts::FRAC_PI_2;
                // Original WoW XY -> Myth XZ is (-y,-x).
                let ray = Vec2::new(-angle.sin(), -angle.cos());
                let home = [0.70, 0.62, 0.54, 0.46, 0.38]
                    .into_iter()
                    .map(|f| ray * (radius * f))
                    .find(|p| !self.blocked(*p, 4.) && self.floor(*p).is_some())
                    .unwrap_or_else(|| {
                        // Indoor source geometry has holes. Walk the fallback
                        // ray from the validated entrance, stopping at a wall
                        // or absent floor rather than inventing ground.
                        let start = self.config.start_position;
                        let target = ray * (radius * 0.5);
                        let mut valid = start;
                        for step in 1..=100 {
                            let point = start + (target - start) * (step as f32 / 100.);
                            if self.blocked(point, 1.) || self.floor(point).is_none() {
                                break;
                            }
                            valid = point;
                        }
                        valid
                    });
                let entry = pool[i % pool.len()];
                self.guardians.lairs.push(Lair {
                    entry,
                    home,
                    entity: None,
                    awake: false,
                    respawn: seconds_to_ticks(20.),
                    cooldowns: vec![],
                    phases: 0,
                    lock_until: 0,
                    move_until: 0,
                });
            }
        }
        let mut state = std::mem::take(&mut self.guardians);
        let mut actions = Vec::new();
        let mut cancel = Vec::new();
        for (index, lair) in state.lairs.iter_mut().enumerate() {
            let Some(spec) = self
                .config
                .enemy_types
                .iter()
                .find(|e| e.id == lair.entry)
                .cloned()
            else {
                continue;
            };
            if lair.entity.is_none() && self.ticks >= lair.respawn {
                let Some(home) = self.grounded_spawn_near(
                    lair.home,
                    self.config.start_position,
                    spec.radius * GUARDIAN_MODEL_SCALE,
                ) else {
                    continue;
                };
                lair.home = home;
                let id = self.add_enemy(home, &spec);
                let (hp, damage) = stats(
                    &spec,
                    self.elapsed(),
                    state.kills,
                    self.config.zone_multiplier * self.config.run_multiplier,
                    self.config.region_id,
                );
                let e = self.enemies.last_mut().unwrap();
                e.hp = hp;
                e.max_hp = hp;
                e.damage = damage;
                e.speed = spec.speed;
                e.xp = 0.;
                e.spawn_cost = 0.;
                e.radius = spec.radius * GUARDIAN_MODEL_SCALE;
                e.attack_range = model_scale(spec.id) * 1.2 + 2.2;
                lair.entity = Some(id);
                lair.awake = false;
                lair.phases = 0;
                lair.move_until = 0;
                lair.lock_until = 0;
                lair.cooldowns = content_abilities(lair.entry)
                    .iter()
                    .map(|a| a.cooldown * 0.5)
                    .collect();
                self.events.push(Event::GuardianSpawned {
                    id,
                    lair: index,
                    archetype_id: lair.entry,
                    position: lair.home,
                });
            }
            let Some(id) = lair.entity else { continue };
            let stunned = self.talent_stunned(id);
            let Some(e) = self.enemies.iter_mut().find(|e| e.id == id && e.hp > 0.) else {
                continue;
            };
            if lair.awake && self.position.distance(lair.home) > 97.5 {
                lair.awake = false;
                lair.phases = 0;
                lair.move_until = 0;
                lair.lock_until = 0;
                lair.cooldowns = content_abilities(lair.entry)
                    .iter()
                    .map(|a| a.cooldown * 0.5)
                    .collect();
                e.hp = e.max_hp;
                e.root = 0.;
                e.slow = 0.;
                e.slow_mult = 1.;
                e.casting_until = None;
                cancel.push(id);
            } else if !lair.awake
                // A retained periodic hit must not alternate wake/reset while
                // its target is still outside the same leash that reset it.
                && self.position.distance(lair.home) <= 97.5
                && (e.hp < e.max_hp
                    || (e.position.distance(lair.home) <= 3.
                        && e.position.distance(self.position) <= 20.))
            {
                lair.awake = true;
                let (hp, damage) = stats(
                    &spec,
                    self.ticks as f32 * FIXED_DT,
                    state.kills,
                    self.config.zone_multiplier * self.config.run_multiplier,
                    self.config.region_id,
                );
                if hp > e.max_hp {
                    e.hp = hp * (e.hp / e.max_hp);
                    e.max_hp = hp;
                }
                e.damage = e.damage.max(damage);
                self.events.push(Event::GuardianAwakened {
                    id,
                    lair: index,
                    archetype_id: lair.entry,
                });
            }
            if !lair.awake || self.ticks < lair.move_until || stunned {
                continue;
            }
            let mut exclusive = false;
            for (i, (threshold, action)) in content_phases(lair.entry).into_iter().enumerate() {
                if lair.phases & (1 << i) == 0 && e.hp / e.max_hp < threshold {
                    lair.phases |= 1 << i;
                    exclusive |= !action.passive();
                    actions.push((id, action));
                }
            }
            for (ability, cd) in content_abilities(lair.entry)
                .into_iter()
                .zip(&mut lair.cooldowns)
            {
                *cd -= FIXED_DT;
                if *cd <= 0.
                    && (ability.action.passive() || (!exclusive && self.ticks >= lair.lock_until))
                {
                    exclusive |= !ability.action.passive();
                    *cd = ability.cooldown;
                    actions.push((id, ability.action));
                }
            }
        }
        self.guardians = state;
        let mut combat = std::mem::take(&mut self.boss_horde);
        for id in cancel {
            self.talent_clear_stun(id);
            combat.cancel_owner(id);
        }
        for (id, action) in actions {
            self.perform_boss_action(&mut combat, id, action);
        }
        self.boss_horde = combat;
    }
    /// Returns true when this was a lair guardian: skip the ordinary elite cache/XP path.
    pub(super) fn guardian_enemy_died(&mut self, id: EntityId, position: Vec2) -> bool {
        let Some(index) = self
            .guardians
            .lairs
            .iter()
            .position(|l| l.entity == Some(id))
        else {
            return false;
        };
        let l = &mut self.guardians.lairs[index];
        l.entity = None;
        l.awake = false;
        l.respawn = self.ticks + seconds_to_ticks(180.);
        l.move_until = 0;
        l.lock_until = 0;
        self.guardians.kills += 1;
        self.guardian_equipment_reward(position, self.guardians.kills);
        // 0x145919c72..ceb adds the remaining XP (minimum 1), without an XP orb.
        if self.level < MAX_HERO_LEVEL {
            self.xp = 0.;
            self.level += 1;
            self.pending_levels += 1;
            self.hp = (self.hp + self.max_hp() * 0.2).min(self.max_hp());
            self.events.push(Event::LevelUp { level: self.level });
        }
        self.events.push(Event::GuardianDefeated {
            id,
            lair: index,
            kills: self.guardians.kills,
            gold: 25 + 5 * self.guardians.kills,
        });
        true
    }
    pub(super) fn hash_guardians(&self, h: &mut Fingerprint) {
        for b in format!("{:?}", self.guardians).bytes() {
            h.u64(u64::from(b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Simulation {
        let mut s = Simulation::with_config(
            11,
            Config {
                obstacles: vec![],
                bosses: vec![],
                ..Config::default()
            },
        );
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s.ticks = seconds_to_ticks(20.);
        s.tick_guardians();
        s
    }
    #[test]
    fn source_four_lairs_and_respawn_reward_are_one_transaction() {
        let mut s = fixture();
        assert_eq!(s.guardian_snapshot().lairs.len(), 4);
        assert_eq!(s.enemies.len(), 4);
        let id = s.guardians.lairs[0].entity.unwrap();
        let p = s.enemies[0].position;
        let level = s.level;
        s.enemies[0].hp = 0.;
        s.resolve_enemy_death(0);
        assert_eq!(s.guardians.kills, 1);
        assert_eq!(s.level, level + 1);
        assert_eq!(s.loot.snapshot().pending_rewards, 1);
        assert!(s
            .loot
            .snapshot()
            .pickups
            .iter()
            .any(|p| p.kind == equipment_runtime::LootKind::Gold && p.value == 30));
        assert!(s.gems.is_empty());
        assert!(!s.guardian_enemy_died(id, p));
        s.ticks += seconds_to_ticks(180.) - 1;
        s.tick_guardians();
        assert!(s.guardians.lairs[0].entity.is_none());
        s.ticks += 1;
        s.tick_guardians();
        assert!(s.guardians.lairs[0].entity.is_some());
        assert_ne!(s.guardians.lairs[0].entity, Some(id));
    }
    #[test]
    fn dormant_guardian_wakes_at_twenty_and_leashes_from_home() {
        let mut s = fixture();
        let home = s.guardians.lairs[0].home;
        let id = s.guardians.lairs[0].entity.unwrap();
        s.position = home + Vec2::new(20., 0.);
        s.tick_guardians();
        assert!(s.guardians.lairs[0].awake);
        let e = s.enemies.iter_mut().find(|e| e.id == id).unwrap();
        e.hp *= 0.5;
        e.root = 4.;
        s.position = home + Vec2::new(98., 0.);
        s.tick_guardians();
        assert!(!s.guardians.lairs[0].awake);
        let e = s.enemies.iter().find(|e| e.id == id).unwrap();
        assert_eq!(e.hp, e.max_hp);
        assert_eq!(e.root, 0.);
    }
    #[test]
    fn source_hp_curve_extrapolates_and_kill_scaling_is_separate() {
        let spec = elwynn_enemies().into_iter().find(|e| e.id == 609).unwrap();
        let (hp, dmg) = stats(&spec, 0., 0, 0.82, RegionId::Elwynn);
        assert!((hp - 3690.).abs() < 0.01);
        let (scaled, scaled_dmg) = stats(&spec, 0., 4, 0.82, RegionId::Elwynn);
        assert!((scaled / hp - 2.).abs() < 0.001);
        assert!((scaled_dmg / dmg - 1.2).abs() < 0.001);
        assert!(
            stats(&spec, 960., 0, 0.82, RegionId::Elwynn).0
                > stats(&spec, 720., 0, 0.82, RegionId::Elwynn).0
        );
    }
    #[test]
    fn first_occupation_is_at_twenty_seconds_and_restart_resets_lairs() {
        let mut s = Simulation::with_config(
            12,
            Config {
                obstacles: vec![],
                bosses: vec![],
                ..Config::default()
            },
        );
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s.ticks = seconds_to_ticks(20.) - 1;
        s.tick_guardians();
        assert_eq!(
            s.guardian_snapshot()
                .lairs
                .iter()
                .map(|l| l.archetype_id)
                .collect::<Vec<_>>(),
            vec![609, 610, 611, 609]
        );
        assert!(s.enemies.is_empty());
        s.ticks += 1;
        s.tick_guardians();
        assert_eq!(s.enemies.len(), 4);
        s.command(Command::Restart).unwrap();
        assert_eq!(s.guardians.kills, 0);
        assert!(s.guardians.lairs.is_empty());
    }
    #[test]
    fn guardian_level_choice_precedes_free_jewelry_and_has_no_elite_cache() {
        let mut s = fixture();
        s.xp = xp_to_next(s.level) - 1.;
        s.enemies[0].hp = 0.;
        s.resolve_enemy_death(0);
        assert_eq!(s.xp, 0.);
        assert_eq!(s.pending_levels, 1);
        assert_eq!(s.loot.snapshot().cache_cost, 20);
        assert!(!s
            .loot
            .snapshot()
            .pickups
            .iter()
            .any(|p| p.kind == equipment_runtime::LootKind::Cache));
        s.maybe_open_equipment_offer();
        assert!(s.equipment.offer().is_none());
        s.collect_gems();
        assert_eq!(s.phase, Phase::LevelUp);
        let revision = s.offer.as_ref().unwrap().revision;
        s.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: revision,
        })
        .unwrap();
        assert_eq!(s.phase, Phase::EquipmentChoice);
        assert_eq!(
            s.equipment.offer().unwrap().source,
            EquipmentSource::Guardian
        );
        assert_eq!(s.loot.snapshot().gold, 0);
        assert_eq!(s.loot.snapshot().cache_cost, 20);
        let snapshot = s.snapshot();
        let ticks = s.ticks;
        s.step(10.);
        assert_eq!(s.ticks, ticks);
        assert_eq!(s.snapshot().guardians, snapshot.guardians);
    }
    #[test]
    fn waking_recomputes_strength_preserving_damage_fraction() {
        let mut s = fixture();
        let id = s.guardians.lairs[0].entity.unwrap();
        let old = s.enemies[0].max_hp;
        s.enemies[0].hp = old * 0.4;
        s.guardians.kills = 3;
        s.ticks = seconds_to_ticks(180.);
        s.tick_guardians();
        let e = s.enemies.iter().find(|e| e.id == id).unwrap();
        assert!(e.max_hp > old);
        assert!((e.hp / e.max_hp - 0.4).abs() < 1e-5);
        assert!(s.guardians.lairs[0].awake);
        assert_eq!(s.loot.snapshot().pending_rewards, 0);
    }
    #[test]
    fn leash_returns_home_cancels_cast_and_guardian_is_not_polymorphed() {
        let mut s = fixture();
        let id = s.guardians.lairs[0].entity.unwrap();
        let home = s.guardians.lairs[0].home;
        s.position = home;
        s.tick_guardians();
        let mut combat = std::mem::take(&mut s.boss_horde);
        s.perform_boss_action(&mut combat, id, Action::Charge { spell: 100 });
        s.boss_horde = combat;
        assert!(!s.enemy_hazard_snapshots().is_empty());
        s.skill_levels[SkillId::Polymorph.index()] = 1;
        s.cooldowns[SkillId::Polymorph.index()] = 0.;
        for _ in 0..100 {
            s.try_polymorph(id);
        }
        assert_eq!(s.enemies[0].polymorph_until, 0);
        s.enemies[0].position = home + Vec2::new(10., 0.);
        s.position = home + Vec2::new(98., 0.);
        s.tick_guardians();
        assert!(s.enemy_hazard_snapshots().is_empty());
        let before = s.enemies[0].position.distance(home);
        let combat_speed = s.enemies[0].speed;
        let hp = s.hp;
        // A control arriving after reset cannot seize movement from the return
        // owner; the combat speed and ordinary control rules remain unchanged.
        s.talent_stun(id, 4.);
        s.enemies[0].root = 4.;
        s.enemies[0].slow = 4.;
        s.enemies[0].slow_mult = 0.1;
        s.move_enemies();
        let travelled = before - s.enemies[0].position.distance(home);
        assert!((travelled - GUARDIAN_RETURN_SPEED * FIXED_DT).abs() < 1e-5);
        assert_eq!(s.enemies[0].speed, combat_speed);
        assert_eq!(s.hp, hp);
    }
    #[test]
    fn guardian_counts_overlap_source_elite_counter_without_duplicate_rewards() {
        let mut s = fixture();
        let guardian = s.guardians.lairs[0].entity.unwrap();
        let index = s.enemies.iter().position(|e| e.id == guardian).unwrap();
        s.enemies[index].hp = 0.;
        s.resolve_enemy_death(index);
        assert_eq!((s.kills, s.elite_kills, s.guardians.kills), (1, 1, 1));
        let spec = s
            .config
            .enemy_types
            .iter()
            .find(|e| e.id == 609)
            .unwrap()
            .clone();
        let elite = s.add_enemy(Vec2::ZERO, &spec);
        let index = s.enemies.iter().position(|e| e.id == elite).unwrap();
        s.enemies[index].hp = 0.;
        s.resolve_enemy_death(index);
        assert_eq!((s.kills, s.elite_kills, s.guardians.kills), (2, 2, 1));
        assert_eq!(s.loot.snapshot().pending_rewards, 1);
        assert_eq!(
            s.loot
                .snapshot()
                .pickups
                .iter()
                .filter(|p| p.kind == equipment_runtime::LootKind::Cache)
                .count(),
            1
        );
        s.finish(false);
        let result = s.result.as_ref().unwrap();
        assert_eq!(
            (result.kills, result.elite_kills, result.guardian_kills),
            (2, 2, 1)
        );
        s.command(Command::Restart).unwrap();
        assert_eq!((s.kills, s.elite_kills, s.guardians.kills), (0, 0, 0));
    }
}
