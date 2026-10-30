//! Public-command CPU acceptance driver. It neither draws nor patches simulation state.
//!
//! The same driver can feed a native smoke run; that is injected input, not OS input evidence.

#[cfg(any(not(target_arch = "wasm32"), test))]
use std::{error::Error, fs, path::Path};

#[cfg(any(not(target_arch = "wasm32"), test))]
use serde_json::{json, Value};
use survivors_core::{Command, Phase, Simulation, SkillId, Snapshot, UpgradeKind, Vec2};
#[cfg(any(not(target_arch = "wasm32"), test))]
use survivors_core::{CommandError, Config, Event, UpgradeAction, FIXED_DT, MAX_SPELL_SLOTS};

/// Submit one frame's deterministic test-player intent, without advancing time or consuming events.
pub fn autopilot(sim: &mut Simulation) {
    let snapshot = sim.snapshot();
    match snapshot.phase {
        Phase::Menu => {
            let _ = sim.command(Command::Start);
        }
        Phase::Playing => {
            let direction = steering(&snapshot);
            if let Some(target) = snapshot
                .enemies
                .iter()
                .filter(|e| e.polymorph_remaining <= 0.0)
                .min_by(|a, b| {
                    a.position
                        .distance(snapshot.hero.position)
                        .total_cmp(&b.position.distance(snapshot.hero.position))
                })
            {
                let delta = target.position - snapshot.hero.position;
                let _ = sim.command(Command::Locomotion(survivors_core::MovementInput {
                    facing: Some((-delta.x).atan2(-delta.z)),
                    ..Default::default()
                }));
            }
            let _ = sim.command(Command::Move(direction));
        }
        Phase::LevelUp => {
            if let Some(offer) = &snapshot.offer {
                let index = offer
                    .choices
                    .iter()
                    .enumerate()
                    .max_by(|(ai, a), (bi, b)| {
                        upgrade_value(&snapshot, a)
                            .total_cmp(&upgrade_value(&snapshot, b))
                            .then_with(|| bi.cmp(ai))
                    })
                    .map(|(index, _)| index);
                if let Some(index) = index {
                    let _ = sim.command(Command::ChooseUpgrade {
                        index,
                        offer_revision: offer.revision,
                    });
                }
            }
        }
        Phase::EquipmentChoice => {
            if let Some(offer) = &snapshot.equipment.offer {
                let index = offer
                    .choices
                    .iter()
                    .enumerate()
                    .max_by(|(ai, a), (bi, b)| {
                        equipment_value(&snapshot, a)
                            .total_cmp(&equipment_value(&snapshot, b))
                            .then_with(|| bi.cmp(ai))
                    })
                    .map_or(0, |(i, _)| i);
                let _ = sim.command(Command::ChooseEquipment {
                    index,
                    revision: offer.revision,
                });
            }
        }
        Phase::Paused | Phase::Won | Phase::Lost => {}
    }
}

fn equipment_value(snapshot: &Snapshot, choice: &survivors_core::EquipmentChoice) -> f32 {
    use survivors_core::{AmuletProc, JewelryEffect::*};
    let early = (1.0 - snapshot.elapsed / 900.0).clamp(0.0, 1.0);
    let effect_weight = |effect| match effect {
        Damage | CooldownHaste | DoubleCast => 1000.0,
        CritChance => 800.0,
        CritDamage => 150.0,
        MaxHealth => 250.0,
        ReductionAndHealth | HealthAndReduction => 500.0,
        Regeneration => 30.0,
        Area => 500.0,
        MovementSpeed => 900.0,
        PickupRange => 50.0,
        Experience => 650.0 * early,
        Gold => 160.0 * early,
        Luck => 250.0 * early,
        HealOnKill => 50.0,
        Revivals => 200.0,
        BuffStrength => {
            if snapshot.skills.iter().any(|s| s.id == SkillId::IceBarrier) {
                700.0
            } else {
                120.0
            }
        }
        Lifesteal => 2400.0,
        DotHaste => 150.0,
        Amulet => 0.0,
    };
    if choice.id.amulet().is_some() {
        let stat_weight = |tag| match tag {
            0 | 1 | 18 => 1000.0,
            2 => 250.0,
            3 => 800.0,
            4 => 150.0,
            5 => 700.0,
            6 => 30.0,
            7 => 900.0,
            11 => 160.0 * early,
            12 => 250.0 * early,
            _ => 200.0,
        };
        let value = |item: survivors_core::EquippedJewelry| {
            let d = item.id.amulet().unwrap();
            let stats: f32 = d
                .modifiers
                .iter()
                .map(|&(tag, v)| v * stat_weight(tag))
                .sum();
            let proc_value = match d.proc {
                AmuletProc::None => 0.0,
                AmuletProc::CheatDeath => 240.0,
                AmuletProc::ExtraTarget => 200.0,
                AmuletProc::DeathExplosion => 300.0,
                _ => 180.0,
            };
            stats * survivors_core::amulet_rank_scale(item.id, item.rank) + proc_value
        };
        return value(choice.result) - choice.previous.map_or(0.0, value);
    }
    choice.increment * effect_weight(choice.id.definition().effect)
}

fn skill_value(skill: &survivors_core::SkillSnapshot) -> f32 {
    let targets = skill.target_count.min(8) as f32;
    match skill.id {
        SkillId::Fireball | SkillId::FireBlast | SkillId::ArcaneMissiles | SkillId::Pyroblast => {
            skill.damage * targets / skill.cooldown
        }
        SkillId::Cleave
        | SkillId::MortalStrike
        | SkillId::Bloodthirst
        | SkillId::ShieldSlam
        | SkillId::Execute => skill.damage * targets.max(1.) / skill.cooldown,
        SkillId::Rend => {
            skill.damage * skill.periodic_ticks as f32 * targets.max(1.) / skill.cooldown
        }
        SkillId::BattleShout => {
            100. * skill.status_amount * (skill.duration / skill.cooldown).min(1.)
        }
        SkillId::Whirlwind
        | SkillId::ThunderClap
        | SkillId::DemoralizingShout
        | SkillId::Bloodrage => skill.damage * 6. / skill.cooldown,
        SkillId::Frostbolt => (skill.damage + 24.0) * targets / skill.cooldown,
        SkillId::IceBarrier => skill.absorb / skill.cooldown * 12.0,
        // Its pop is conditional and guardians/bosses cannot become sheep;
        // treating every cooldown as two guaranteed full hits crowds out AoE.
        SkillId::Polymorph => skill.damage * 0.5 / skill.cooldown,
        SkillId::ArcaneExplosion | SkillId::BlastWave | SkillId::ConeOfCold => {
            skill.damage * 6.0 / skill.cooldown
        }
        SkillId::FrostNova => (skill.damage * 5.0 + 110.0 * skill.radius / 10.0) / skill.cooldown,
        SkillId::Blizzard | SkillId::Flamestrike => {
            let victims = (skill.radius * skill.radius / 12.0).clamp(3.0, 10.0);
            let ticks = (skill.duration / skill.tick_interval).round();
            skill.damage * ticks * victims / skill.cooldown
                + if skill.id == SkillId::Blizzard {
                    45.0 * (skill.duration / skill.cooldown).min(1.0)
                } else {
                    0.0
                }
        }
        _ => {
            use survivors_core::SpellBehavior;
            let ticks = if matches!(
                skill.id.definition().behavior,
                SpellBehavior::GroundArea | SpellBehavior::Totem | SpellBehavior::TargetDot
            ) {
                skill.periodic_ticks.max(1) as f32
            } else {
                1.
            };
            let victims = if matches!(
                skill.id.definition().behavior,
                SpellBehavior::SelfArea | SpellBehavior::GroundArea
            ) {
                6.
            } else {
                skill.target_count.max(1) as f32
            };
            (skill.damage * ticks * victims + skill.absorb + skill.status_amount * 50.)
                / skill.cooldown.max(0.1)
        }
    }
}

fn upgrade_value(snapshot: &Snapshot, choice: &survivors_core::UpgradeChoice) -> f32 {
    if choice.kind == UpgradeKind::Heal {
        return (1.0 - snapshot.hero.hp / snapshot.hero.max_hp) * 500.0;
    }
    let Some(next) = &choice.preview else {
        return 0.0;
    };
    let old = snapshot.skills.iter().find(|skill| skill.id == next.id);
    let gain = skill_value(next) - old.map_or(0.0, skill_value);
    // Learn control before spending the early levels on low-impact area damage.
    // Once learned, evaluate the actual card's targets/CD/damage rather than
    // always selecting the same spell name regardless of its rolled trait.
    let learning = if old.is_none() {
        match next.id {
            SkillId::Bloodthirst => 280.0,
            SkillId::ThunderClap => 220.0,
            SkillId::Whirlwind => 180.0,
            SkillId::DemoralizingShout => 140.0,
            SkillId::Rend => 120.0,
            SkillId::FrostNova => 140.0,
            SkillId::Blizzard => 240.0,
            SkillId::Frostbolt => 30.0,
            SkillId::FireBlast => 35.0,
            SkillId::Flamestrike => 220.0,
            SkillId::IceBarrier => 450.0,
            SkillId::Polymorph => 0.0,
            SkillId::ArcaneExplosion | SkillId::BlastWave => 160.0,
            SkillId::ArcaneMissiles | SkillId::Pyroblast => 70.0,
            _ => 0.0,
        }
    } else {
        0.0
    };
    gain * 5.0 + learning
}

pub(crate) fn steering(snapshot: &Snapshot) -> Vec2 {
    let hero = snapshot.hero.position;
    let melee = crate::presentation::class_presentation::melee_class(snapshot.class_id);
    let boundary = snapshot.arena.half_size - 1.0;
    let boss_goal = snapshot
        .enemies
        .iter()
        .filter(|e| e.boss)
        .min_by(|a, b| a.hp.total_cmp(&b.hp).then(a.id.cmp(&b.id)));
    let guardian_goal = snapshot
        .guardians
        .lairs
        .iter()
        .filter(|l| l.entity_id.is_some())
        .filter(|_| boss_goal.is_none())
        .filter(|l| l.status == survivors_core::GuardianStatus::Awake)
        .min_by(|a, b| {
            let priority = |l: &survivors_core::GuardianLairSnapshot| {
                if l.status == survivors_core::GuardianStatus::Awake {
                    0
                } else {
                    1
                }
            };
            priority(a).cmp(&priority(b)).then_with(|| {
                a.position
                    .distance(hero)
                    .total_cmp(&b.position.distance(hero))
            })
        });
    // The old 66-yard orbit passed every lair, woke it and then crossed its
    // 97.5-yard leash. Use an inner farming orbit, or commit to one lair.
    let center = guardian_goal.map_or(Vec2::ZERO, |l| l.position);
    let offset = hero - center;
    // Orbiting a moving pursuer makes the orbit itself drift towards the edge.
    // Keep a stable center and use the separate spell-range penalty below.
    let orbit_radius = if boss_goal.is_some() { 24.0 } else { 18.0 };
    let radial = if offset.length_squared() < 1.0 {
        Vec2::new(1.0, 0.0)
    } else {
        offset.normalized()
    };
    let tangent = Vec2::new(-radial.z, radial.x);
    let desired = snapshot
        .loot
        .pickups
        .iter()
        .filter(|p| {
            p.kind == survivors_core::LootKind::Cache
                && (guardian_goal.is_some() || p.position.length() < 50.0)
                && (boss_goal.is_none() || p.position.distance(hero) < 30.0)
                && snapshot.loot.gold >= snapshot.loot.cache_cost
                && snapshot.guardians.lairs.iter().all(|l| {
                    guardian_goal.is_some_and(|g| g.index == l.index)
                        || l.entity_id.is_none()
                        || p.position.distance(l.position) > 38.0
                })
                && guardian_goal.is_none_or(|g| p.position.distance(g.position) < 60.0)
        })
        .min_by(|a, b| {
            a.position
                .distance(hero)
                .total_cmp(&b.position.distance(hero))
        })
        .map_or_else(
            || {
                (tangent + radial * ((orbit_radius - offset.length()) * 0.14).clamp(-1.0, 1.0))
                    .normalized()
            },
            |cache| (cache.position - hero).normalized(),
        );
    let melee_goal = melee
        .then(|| {
            snapshot
                .enemies
                .iter()
                .filter(|enemy| enemy.polymorph_remaining <= 0.)
                .min_by(|a, b| {
                    a.position
                        .distance(hero)
                        .total_cmp(&b.position.distance(hero))
                })
        })
        .flatten();
    let desired = melee_goal
        .filter(|enemy| enemy.position.distance(hero) > 6.)
        .map_or(desired, |enemy| (enemy.position - hero).normalized());
    let mut best = (f32::INFINITY, Vec2::ZERO);
    for index in 0..33 {
        let direction = if index == 32 {
            Vec2::ZERO
        } else {
            let angle = index as f32 * std::f32::consts::TAU / 32.0;
            Vec2::new(angle.cos(), angle.sin())
        };
        let mut score = (direction - desired).length_squared() * 4.0;
        let mut blocked = false;
        // Look ahead far enough to avoid winning one half-second while walking
        // into a corner. Collision probes use the public arena geometry only.
        for step in 1..=6 {
            let time = step as f32 * 0.25;
            let point = hero + direction * (snapshot.hero.speed * time);
            let safe_radius = snapshot
                .arena
                .battlefield_radius
                .unwrap_or(snapshot.arena.half_size)
                * 0.76;
            score += (point.length() - safe_radius).max(0.0).powi(2) * 5.0;
            if point.x.abs() > boundary
                || point.z.abs() > boundary
                || snapshot
                    .arena
                    .battlefield_radius
                    .is_some_and(|r| point.length() > r + 8.0)
            {
                blocked = true;
                break;
            }
            if snapshot.arena.obstacles.iter().any(|obstacle| {
                (point.x - obstacle.center.x).abs() < obstacle.half_size.x + 0.65
                    && (point.z - obstacle.center.z).abs() < obstacle.half_size.z + 0.65
            }) {
                blocked = true;
                break;
            }
        }
        if blocked {
            continue;
        }
        let future = hero + direction * (snapshot.hero.speed * 1.5);
        for lair in &snapshot.guardians.lairs {
            if lair.entity_id.is_some() && !guardian_goal.is_some_and(|g| g.index == lair.index) {
                score += (38.0 - future.distance(lair.position)).max(0.0).powi(2) * 12.0;
            }
        }
        if let Some(goal) = guardian_goal {
            score += (future.distance(goal.position) - 75.0).max(0.0).powi(2) * 30.0;
        }
        for hazard in &snapshot.enemy_hazards {
            let point = hero + direction * (snapshot.hero.speed * hazard.remaining.min(1.5));
            let delta = point - hazard.position;
            let distance = delta.length();
            let danger = match hazard.shape {
                survivors_core::HazardShape::Circle { radius } => distance < radius + 1.0,
                survivors_core::HazardShape::Ring { inner, outer } => {
                    distance > inner - 1.0 && distance < outer + 1.0
                }
                survivors_core::HazardShape::Cone { radius, angle } => {
                    distance < radius + 1.0
                        && (delta.normalized().x * hazard.direction.x
                            + delta.normalized().z * hazard.direction.z)
                            > (angle * 0.5).cos()
                }
                survivors_core::HazardShape::Line { length, width } => {
                    let f = delta.x * hazard.direction.x + delta.z * hazard.direction.z;
                    f >= -1.0
                        && f <= length + 1.0
                        && (delta.x * hazard.direction.z - delta.z * hazard.direction.x).abs()
                            < width * 0.5 + 1.0
                }
            };
            if danger {
                score += 2000.0 + hazard.damage * 20.0;
            }
        }
        score += (future.distance(center) - orbit_radius).abs() * 0.25;
        // Keep an encountered boss inside the actual spell envelope. Running
        // indefinitely at full speed can survive while barely firing at it.
        if let Some(boss) = snapshot
            .enemies
            .iter()
            .filter(|enemy| enemy.boss)
            .min_by(|a, b| {
                a.position
                    .distance(hero)
                    .total_cmp(&b.position.distance(hero))
            })
        {
            let chase = future - boss.position;
            let predicted = boss.position
                + chase.normalized()
                    * (chase.length() - boss.attack_range)
                        .max(0.0)
                        .min(boss.speed * 1.5);
            score += (future.distance(predicted) - if melee { 5.5 } else { 24.0 })
                .max(0.0)
                .powi(2)
                * if melee { 8. } else { 1. };
        }
        if let Some(target) = melee_goal {
            let chase = future - target.position;
            let predicted = target.position
                + chase.normalized()
                    * (chase.length() - target.attack_range)
                        .max(0.)
                        .min(target.speed * 1.5);
            score += (future.distance(predicted) - 5.5).max(0.).powi(2) * 3.;
        }
        for enemy in &snapshot.enemies {
            if enemy.polymorph_remaining > 1.5 {
                continue;
            }
            let mut predicted = enemy.position;
            // These two publicly identified Elwynn caster types use the source
            // 18-yard spell range. Their melee reach is not their threat radius.
            let caster = matches!(enemy.archetype_id, 603 | 607 | 703 | 707);
            for step in 1..=6 {
                let time = step as f32 * 0.25;
                let point = hero + direction * (snapshot.hero.speed * time);
                let chase = point - predicted;
                let slowed = if enemy.slow_remaining > time {
                    if enemy.boss {
                        0.75
                    } else {
                        0.6
                    }
                } else {
                    1.0
                };
                let speed = if enemy.root_remaining > time {
                    0.0
                } else {
                    enemy.speed * slowed
                };
                let stop_range = if caster { 18.0 } else { enemy.attack_range };
                let travel = if enemy.casting.is_some() {
                    0.0
                } else {
                    (chase.length() - stop_range).max(0.0).min(speed * 0.25)
                };
                predicted += chase.normalized() * travel;
                let distance = point.distance(predicted);
                let margin = if caster {
                    if enemy
                        .casting
                        .as_ref()
                        .is_some_and(|cast| cast.remaining <= time + 0.2)
                    {
                        18.5
                    } else {
                        12.0
                    }
                } else {
                    enemy.attack_range + if enemy.boss { 1.6 } else { 1.0 }
                };
                let danger = (margin - distance).max(0.0);
                score += danger
                    * danger
                    * if enemy.boss || caster {
                        80.0
                    } else if enemy.elite {
                        20.0
                    } else {
                        9.0
                    };
            }
        }
        if direction == Vec2::ZERO {
            score += 6.0;
        }
        if score < best.0 {
            best = (score, direction);
        }
    }
    best.1
}

#[cfg(any(not(target_arch = "wasm32"), test))]
struct Counts {
    casts: [u64; SkillId::RUNTIME.len()],
    hits: [u64; SkillId::RUNTIME.len()],
    damage: [f64; SkillId::RUNTIME.len()],
    summon_hits: u64,
    summon_damage: f64,
    gems: u64,
    level_ups: u64,
    choices: u64,
    boss_spawns: u64,
    boss_deaths: u64,
    boss_spawns_by_id: [u64; 5],
    boss_deaths_by_id: [u64; 5],
    enemies_by_id: std::collections::BTreeMap<u32, u64>,
    endings: u64,
    boss_actions: u64,
    hordes: u64,
    cache_purchases: u64,
    equipment_choices: u64,
    gold: u64,
    incoming_damage_by_actor: std::collections::BTreeMap<u64, f64>,
    guardian_damage: std::collections::BTreeMap<u64, f64>,
    guardian_awakenings: u64,
    guardian_deaths: u64,
    guardian_leashes: u64,
    guardian_status: std::collections::BTreeMap<usize, survivors_core::GuardianStatus>,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Default for Counts {
    fn default() -> Self {
        Self {
            casts: [0; SkillId::RUNTIME.len()],
            hits: [0; SkillId::RUNTIME.len()],
            damage: [0.; SkillId::RUNTIME.len()],
            summon_hits: 0,
            summon_damage: 0.,
            gems: Default::default(),
            level_ups: Default::default(),
            choices: Default::default(),
            boss_spawns: Default::default(),
            boss_deaths: Default::default(),
            boss_spawns_by_id: Default::default(),
            boss_deaths_by_id: Default::default(),
            enemies_by_id: Default::default(),
            endings: Default::default(),
            boss_actions: Default::default(),
            hordes: Default::default(),
            cache_purchases: Default::default(),
            equipment_choices: Default::default(),
            gold: Default::default(),
            incoming_damage_by_actor: Default::default(),
            guardian_damage: Default::default(),
            guardian_awakenings: Default::default(),
            guardian_deaths: Default::default(),
            guardian_leashes: Default::default(),
            guardian_status: Default::default(),
        }
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Counts {
    fn observe(&mut self, snapshot: &Snapshot) {
        for lair in &snapshot.guardians.lairs {
            if self.guardian_status.insert(lair.index, lair.status)
                == Some(survivors_core::GuardianStatus::Awake)
                && lair.status == survivors_core::GuardianStatus::Dormant
            {
                self.guardian_leashes += 1;
            }
        }
    }
    fn record(&mut self, events: &[Event]) {
        for event in events {
            match event {
                Event::EnemyAttack { id, damage, .. } => {
                    *self.incoming_damage_by_actor.entry(*id).or_default() += f64::from(*damage)
                }
                Event::Cast { skill, .. } => self.casts[skill.index()] += 1,
                Event::Hit {
                    skill,
                    damage,
                    target,
                    ..
                }
                | Event::PeriodicHit {
                    skill,
                    damage,
                    target,
                    ..
                } => {
                    self.hits[skill.index()] += 1;
                    self.damage[skill.index()] += f64::from(*damage);
                    if let Some(total) = self.guardian_damage.get_mut(target) {
                        *total += f64::from(*damage);
                    }
                }
                Event::SummonHit { target, damage, .. } => {
                    self.summon_hits += 1;
                    self.summon_damage += f64::from(*damage);
                    if let Some(total) = self.guardian_damage.get_mut(target) {
                        *total += f64::from(*damage);
                    }
                }
                Event::GuardianSpawned { id, .. } => {
                    self.guardian_damage.insert(*id, 0.0);
                }
                Event::GuardianAwakened { .. } => self.guardian_awakenings += 1,
                Event::GuardianDefeated { .. } => self.guardian_deaths += 1,
                Event::GemCollected { .. } => self.gems += 1,
                Event::LevelUp { .. } => self.level_ups += 1,
                Event::UpgradeChosen { .. } => self.choices += 1,
                Event::BossSpawned { boss_id, .. } => {
                    self.boss_spawns += 1;
                    self.boss_spawns_by_id[boss_id.index() % 5] += 1;
                }
                Event::EnemyDied {
                    boss_id,
                    archetype_id,
                    ..
                } => {
                    *self.enemies_by_id.entry(*archetype_id).or_default() += 1;
                    if let Some(boss) = boss_id {
                        self.boss_deaths += 1;
                        self.boss_deaths_by_id[boss.index() % 5] += 1;
                    }
                }
                Event::RunEnded { .. } => self.endings += 1,
                Event::BossAction { .. } => self.boss_actions += 1,
                Event::HordeSpawned { .. } => self.hordes += 1,
                Event::CacheOpened { .. } => self.cache_purchases += 1,
                Event::EquipmentEquipped { .. } => self.equipment_choices += 1,
                Event::GoldCollected { amount, .. } => self.gold += u64::from(*amount),
                _ => {}
            }
        }
    }

    fn report(&self) -> Value {
        json!({
            "skills": SkillId::RUNTIME.into_iter().map(|skill| json!({
                "skill": skill.name(), "casts": self.casts[skill.index()],
                "hits": self.hits[skill.index()], "damage": self.damage[skill.index()]
            })).collect::<Vec<_>>(),
            "summon_hits":self.summon_hits,"summon_damage":self.summon_damage,
            "boss_actions":self.boss_actions,"hordes":self.hordes,"cache_purchases":self.cache_purchases,"equipment_choices":self.equipment_choices,"gold_collected":self.gold,
            "gems_collected": self.gems, "level_ups": self.level_ups,
            "upgrade_choices": self.choices, "boss_spawns": self.boss_spawns,
            "boss_deaths": self.boss_deaths, "run_ended_events": self.endings,
            "boss_spawns_by_id": self.boss_spawns_by_id, "boss_deaths_by_id": self.boss_deaths_by_id,
            "enemy_kills_by_id": self.enemies_by_id
            ,"incoming_damage_by_actor": self.incoming_damage_by_actor
            ,"guardians":{"awakenings":self.guardian_awakenings,"leashes":self.guardian_leashes,"deaths":self.guardian_deaths,"damage_by_entity":self.guardian_damage}
        })
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
struct Trace {
    snapshot: Snapshot,
    ticks: usize,
    final_hash: u64,
    checkpoint_hashes: Vec<u64>,
    checkpoints: Vec<Value>,
    counts: Counts,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn trace(seed: u64, config: Config, max_ticks: usize, drive: bool) -> Trace {
    let mut sim = Simulation::with_config(seed, config);
    let _ = sim.command(Command::Start);
    let mut counts = Counts::default();
    counts.record(&sim.drain_events());
    if !drive {
        // A stationary-loss fixture is still a started encounter. Standing at
        // the initial ready screen deliberately cannot lose or advance time.
        begin_stationary_encounter(&mut sim);
        counts.record(&sim.drain_events());
    }
    let mut checkpoints = Vec::new();
    let mut checkpoint_hashes = Vec::new();
    let mut last_phase = Phase::Menu;
    let mut next_second = 0.0;
    let mut ticks = 0;
    for tick in 0..max_ticks {
        if drive {
            autopilot(&mut sim);
        }
        sim.step(FIXED_DT);
        counts.record(&sim.drain_events());
        let snapshot = sim.snapshot();
        counts.observe(&snapshot);
        if snapshot.phase != last_phase || snapshot.elapsed >= next_second {
            checkpoints.push(brief(&snapshot));
            checkpoint_hashes.push(sim.state_hash());
            last_phase = snapshot.phase;
            next_second = (snapshot.elapsed / 10.0).floor() * 10.0 + 10.0;
        }
        ticks = tick + 1;
        if matches!(snapshot.phase, Phase::Won | Phase::Lost) {
            break;
        }
    }
    Trace {
        snapshot: sim.snapshot(),
        ticks,
        final_hash: sim.state_hash(),
        checkpoint_hashes,
        checkpoints,
        counts,
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn brief(snapshot: &Snapshot) -> Value {
    json!({
        "phase": format!("{:?}", snapshot.phase), "elapsed": snapshot.elapsed,
        "hp": snapshot.hero.hp, "max_hp": snapshot.hero.max_hp,"shield":snapshot.hero.shield,
        "gold":snapshot.loot.gold,"cache_cost":snapshot.loot.cache_cost,
        "equipment":snapshot.equipment.items.iter().map(|item|json!({"key":item.id.key(),"quality":item.quality,"rank":item.rank,"value":item.value})).collect::<Vec<_>>(),
        "gear":snapshot.gear.owned.iter().map(|id|id.raw()).collect::<Vec<_>>(),
        "position": [snapshot.hero.position.x,snapshot.hero.position.z],
        "level": snapshot.hero.level, "xp": snapshot.hero.xp,
        "kills": snapshot.kills, "damage_done": snapshot.damage_done,
        "enemies": snapshot.enemies.len(), "gems": snapshot.gems.len(),
        "projectiles": snapshot.projectiles.len(), "areas": snapshot.areas.len(),
        "boss_spawned": snapshot.boss_spawned, "boss_defeated": snapshot.boss_defeated,
        "bosses": snapshot.bosses.iter().map(|boss| json!({"id":boss.id.original_id(),"name":boss.id.name(),"spawn_seconds":boss.spawn_seconds,"spawned":boss.spawned,"defeated":boss.defeated})).collect::<Vec<_>>(),
        "live_bosses":snapshot.enemies.iter().filter(|e|e.boss).map(|e|json!({"id":e.archetype_id,"hp":e.hp,"position":[e.position.x,e.position.z],"attack_range":e.attack_range})).collect::<Vec<_>>(),
        "run_id": snapshot.run_id, "waiting_for_movement": snapshot.waiting_for_movement,
        "spell_slots_used": snapshot.skills.len(), "spell_slot_limit": MAX_SPELL_SLOTS,
        "skills": snapshot.skills.iter().map(|skill| json!({
            "skill": skill.id.name(), "rank": skill.level,
            "rarity": format!("{:?}", skill.rarity), "damage_bonus": skill.damage_bonus,
            "damage": skill.damage, "cooldown": skill.cooldown,
            "target_count":skill.target_count,"radius":skill.radius,"duration":skill.duration
        })).collect::<Vec<_>>()
    })
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn trace_report(trace: &Trace) -> Value {
    json!({
        "final": brief(&trace.snapshot), "ticks": trace.ticks,
        "state_hash": format!("{:016x}", trace.final_hash),
        "events": trace.counts.report(), "checkpoints": trace.checkpoints
        ,"final_threats":trace.snapshot.enemies.iter().map(|enemy|json!({
            "entity":enemy.id,"archetype":enemy.archetype_id,"hp":enemy.hp,"position":[enemy.position.x,enemy.position.z],
            "range":enemy.attack_range,"speed":enemy.speed,"root":enemy.root_remaining,"slow":enemy.slow_remaining
        })).collect::<Vec<_>>()
    })
}

/// Full-length acceptance for an imported level, using its unchanged rule config.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub fn run_level(directory: &Path, config: &Config) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(directory)?;
    let runs: Vec<_> = [42, 7, 1]
        .into_iter()
        .map(|seed| (seed, trace(seed, config.clone(), 60 * 1800, true)))
        .collect();
    let replay = trace(42, config.clone(), 60 * 1800, true);
    let deterministic = runs[0].1.final_hash == replay.final_hash
        && runs[0].1.checkpoint_hashes == replay.checkpoint_hashes;
    let mut loss_config = config.clone();
    loss_config.hero_hp = 1.0;
    let loss_fixture = trace(42, loss_config, 60 * 1800, false);
    let mut restart_sim = Simulation::with_config(42, config.clone());
    restart_sim.command(Command::Start)?;
    for _ in 0..60 * 1800 {
        autopilot(&mut restart_sim);
        restart_sim.step(FIXED_DT);
        restart_sim.drain_events();
        if matches!(restart_sim.snapshot().phase, Phase::Won | Phase::Lost) {
            break;
        }
    }
    let outcome = restart_sim.snapshot();
    restart_sim.command(Command::Restart)?;
    let reset = restart_sim.snapshot();
    let restarted = reset.phase == Phase::Playing
        && reset.run_id > outcome.run_id
        && reset.elapsed == 0.0
        && reset.kills == 0
        && reset.waiting_for_movement
        && reset.skills.len() == 1
        && reset.skills[0].id == SkillId::Fireball
        && reset.skills[0].level == 1
        && reset.skills[0].damage_bonus == 0.0
        && reset.hero.position == config.start_position;
    let won = runs.iter().all(|(_, run)| run.snapshot.phase == Phase::Won);
    let lost = loss_fixture.snapshot.phase == Phase::Lost;
    let passed = won && lost && deterministic && restarted;
    let report = json!({"coverage":"CPU public commands using imported level config; no GPU or OS input",
        "passed":passed,"full_length_unmodified_balance":true,"deterministic":deterministic,"restart_passed":restarted,
        "seeds":runs.iter().map(|(seed,run)|json!({"seed":seed,"trace":trace_report(run)})).collect::<Vec<_>>(),
        "loss_fixture":{"config_change":"hero_hp=1; same level geometry and normal damage", "input":"move one fixed step, then stand still", "trace":trace_report(&loss_fixture)},"spawn":[config.start_position.x,config.start_position.z],
        "obstacles":config.obstacles.len()});
    fs::write(
        directory.join("level-rules.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!(
        "Imported level CPU: wins={won}, low_hp_fixture_loss={lost}, deterministic={deterministic}, restart={restarted}"
    );
    if !passed {
        return Err("Imported level acceptance failed; see level-rules.json".into());
    }
    Ok(())
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn short_win_config() -> Config {
    Config {
        obstacles: Vec::new(),
        victory_seconds: 4.0,
        bosses: vec![survivors_core::BossEncounter {
            final_boss: true,
            spawn_seconds: 1.,
            hp: 1.,
            damage: 0.,
            speed: 0.1,
            ..survivors_core::elwynn_bosses().remove(0)
        }],
        enemy_types: vec![survivors_core::EnemyArchetype {
            hp: 1.,
            speed: 0.1,
            damage: 0.,
            ..Default::default()
        }],
        max_enemies: 8,
        enemy_density: 200.,
        spawn_radius: 3.0,
        hero_hp: 120.0,
        xp_rate: 4.0,
        ..Config::default()
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn wait_for_offer(sim: &mut Simulation, max_ticks: usize) -> bool {
    if sim.snapshot().phase == Phase::Menu {
        let _ = sim.command(Command::Start);
    }
    if sim.snapshot().waiting_for_movement {
        begin_stationary_encounter(sim);
        sim.drain_events();
    }
    for _ in 0..max_ticks {
        let snapshot = sim.snapshot();
        if snapshot.phase == Phase::LevelUp {
            return snapshot.offer.is_some();
        }
        if matches!(snapshot.phase, Phase::Won | Phase::Lost) {
            return false;
        }
        sim.step(FIXED_DT);
        sim.drain_events();
    }
    false
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn begin_stationary_encounter(sim: &mut Simulation) {
    let _ = sim.command(Command::Move(Vec2::new(1.0, 0.0)));
    sim.step(FIXED_DT);
    let _ = sim.command(Command::Move(Vec2::ZERO));
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn boundary_checks() -> Value {
    let mut config = short_win_config();
    config.victory_seconds = 30.0;
    config.bosses[0].spawn_seconds = 20.0;
    config.xp_rate = 100.0;
    config.spawn_radius = 2.0;
    let mut sim = Simulation::with_config(0x7e57, config);
    let started = sim.command(Command::Start).is_ok();
    sim.drain_events();
    let ready = sim.snapshot();
    for _ in 0..60 * 5 {
        sim.step(FIXED_DT);
    }
    let waiting = sim.snapshot();
    let no_waiting_events = sim.drain_events().is_empty();
    let initial_fireball_only = ready.skills.len() == 1
        && ready.skills[0].id == SkillId::Fireball
        && ready.skills[0].level == 1
        && ready.skills[0].damage_bonus == 0.0;
    let waits_without_combat = waiting.waiting_for_movement
        && waiting.elapsed == 0.0
        && waiting.hero.hp == ready.hero.hp
        && waiting.skills == ready.skills
        && waiting.enemies.is_empty()
        && waiting.projectiles.is_empty()
        && waiting.areas.is_empty()
        && no_waiting_events;
    begin_stationary_encounter(&mut sim);
    let began_on_movement = !sim.snapshot().waiting_for_movement && sim.snapshot().elapsed > 0.0;
    let paused = sim.command(Command::TogglePause).is_ok();
    let before_pause = sim.snapshot();
    sim.step(2.0);
    let pause_frozen = sim.snapshot() == before_pause;
    let resumed = sim.command(Command::TogglePause).is_ok();
    let offered = wait_for_offer(&mut sim, 60 * 12);
    let before_offer = sim.snapshot();
    sim.step(2.0);
    let upgrade_frozen = offered && sim.snapshot() == before_offer;
    let old_revision = before_offer.offer.as_ref().map(|offer| offer.revision);
    let old_run_id = before_offer.run_id;
    let restarted = sim.command(Command::Restart).is_ok();
    let reset = sim.snapshot();
    let cleared = restarted
        && reset.run_id > old_run_id
        && reset.elapsed == 0.0
        && reset.hero.level == 1
        && reset.hero.hp == reset.hero.max_hp
        && reset.waiting_for_movement
        && reset.skills.len() == 1
        && reset.skills[0].id == SkillId::Fireball
        && reset.skills[0].level == 1
        && reset.skills[0].damage_bonus == 0.0
        && reset.enemies.is_empty()
        && reset.gems.is_empty()
        && reset.projectiles.is_empty()
        && reset.areas.is_empty()
        && reset.offer.is_none()
        && reset.result.is_none();
    let offered_again = wait_for_offer(&mut sim, 60 * 12);
    let fresh = sim.snapshot().offer;
    let before_stale = sim.state_hash();
    let stale_rejected = old_revision.is_some_and(|revision| {
        sim.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: revision,
        }) == Err(CommandError::StaleOffer)
    }) && sim.state_hash() == before_stale;
    let revisions_distinct = match (&fresh, old_revision) {
        (Some(fresh), Some(old)) => fresh.revision != old,
        _ => false,
    };
    let (fresh_accepted, duplicate_rejected, learned_once, quality_applied, predicted_damage) =
        if let Some(offer) = fresh {
            let index = offer
                .choices
                .iter()
                .position(|choice| choice.action == UpgradeAction::LearnSkill)
                .unwrap_or(0);
            let choice = &offer.choices[index];
            let before = sim.snapshot();
            let command = Command::ChooseUpgrade {
                index,
                offer_revision: offer.revision,
            };
            let accepted = sim.command(command.clone()).is_ok();
            let after = sim.snapshot();
            let (learned, quality, damage) = if let UpgradeKind::Skill(id) = choice.kind {
                let skill = after.skills.iter().find(|skill| skill.id == id);
                let previous = before.skills.iter().find(|skill| skill.id == id);
                let learned = choice.action == UpgradeAction::LearnSkill
                    && previous.is_none()
                    && after.skills.len() == before.skills.len() + 1
                    && after.skills.len() <= MAX_SPELL_SLOTS
                    && after.skills.last().is_some_and(|skill| skill.id == id)
                    && after.skills[..before.skills.len()] == before.skills;
                let quality = skill.is_some_and(|skill| {
                    skill.level == choice.next_level
                        && (1. + skill.damage_bonus
                            - (1. + previous.map_or(0.0, |old| old.damage_bonus))
                                * (1. + choice.damage_bonus))
                            .abs()
                            < 0.00001
                        && skill.rarity
                            == previous.map_or(choice.rarity, |old| old.rarity.max(choice.rarity))
                });
                // Compare real rule values, not numbers parsed from localized copy.
                let preview = choice.preview.as_ref();
                let damage = skill.zip(preview).is_some_and(|(skill, preview)| {
                    (skill.damage - preview.damage).abs() < 0.001
                        && (skill.cooldown - preview.cooldown).abs() < 0.001
                        && (skill.radius - preview.radius).abs() < 0.001
                        && (skill.duration - preview.duration).abs() < 0.001
                });
                (learned, quality, damage)
            } else {
                (false, false, false)
            };
            let after_first = sim.state_hash();
            let rejected = sim.command(command).is_err() && sim.state_hash() == after_first;
            (accepted, rejected, learned, quality, damage)
        } else {
            (false, false, false, false, false)
        };
    let passed = started
        && initial_fireball_only
        && waits_without_combat
        && began_on_movement
        && paused
        && pause_frozen
        && resumed
        && offered
        && upgrade_frozen
        && cleared
        && offered_again
        && revisions_distinct
        && stale_rejected
        && fresh_accepted
        && duplicate_rejected
        && learned_once
        && quality_applied
        && predicted_damage;
    json!({
        "passed": passed, "started": started, "paused": paused,
        "initial_fireball_only": initial_fireball_only,
        "waiting_has_no_combat_or_elapsed_time": waits_without_combat,
        "movement_begins_encounter": began_on_movement,
        "pause_freezes_simulation": pause_frozen, "resumed": resumed,
        "upgrade_offer_reached": offered, "upgrade_freezes_simulation": upgrade_frozen,
        "restart_clears_run": cleared, "new_offer_reached": offered_again,
        "offer_revision_changes_across_restart": revisions_distinct,
        "stale_offer_rejected_without_mutation": stale_rejected,
        "fresh_offer_accepted": fresh_accepted,
        "duplicate_choice_rejected_without_mutation": duplicate_rejected,
        "new_spell_appended_once_without_changing_existing_spells": learned_once,
        "offered_rank_and_quality_applied": quality_applied,
        "card_damage_preview_matches_rules": predicted_damage,
        "restart_snapshot": brief(&reset)
    })
}

/// All four real content configurations, without stat, HP or RNG overrides.
/// Losing is recorded rather than hidden behind a special balance configuration.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub fn run_content(output: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    let mut rows = Vec::new();
    for class in survivors_core::ClassId::ALL {
        for region in survivors_core::RegionId::ALL {
            let config = Config::for_content(class, region);
            // Only the QA horizon changes; source spawn times and run stats
            // are unchanged. A weak fresh build can fight beyond 30 minutes.
            let first = trace(42, config.clone(), 60 * 3600, true);
            let repeat = trace(42, config, 60 * 3600, true);
            let deterministic = first.final_hash == repeat.final_hash
                && first.snapshot == repeat.snapshot
                && first.checkpoint_hashes == repeat.checkpoint_hashes;
            let isolated = first
                .snapshot
                .skills
                .iter()
                .all(|s| class.skills().contains(&s.id))
                && first.snapshot.class_id == class
                && first.snapshot.region_id == region;
            let terminal = matches!(first.snapshot.phase, Phase::Won | Phase::Lost);
            let passed = deterministic && isolated && terminal && first.counts.endings == 1;
            let report = json!({"evidence_layer":"CPU public commands; fresh class; source configuration; no HP or damage override", "passed":passed,
                "class":class.raw(),"region":region.raw(),"deterministic":deterministic,"isolated":isolated,
                "run":trace_report(&first)});
            fs::write(
                output.join(format!("{}-{}.json", class.key(), region.key())),
                serde_json::to_vec_pretty(&report)?,
            )?;
            println!(
                "content {:?}/{:?}: {:?}, {:.1}s, level {}, deterministic={deterministic}",
                class,
                region,
                first.snapshot.phase,
                first.snapshot.elapsed,
                first.snapshot.hero.level
            );
            rows.push(json!({"class":class.raw(),"region":region.raw(),"passed":passed,"won":first.snapshot.phase==Phase::Won,"elapsed":first.snapshot.elapsed}));
        }
    }
    let passed = rows.iter().all(|row| row["passed"] == true);
    fs::write(
        output.join("matrix.json"),
        serde_json::to_vec_pretty(&json!({"passed":passed,"combinations":rows}))?,
    )?;
    if passed {
        Ok(())
    } else {
        Err("Content replay acceptance failed; see matrix.json".into())
    }
}

/// Validate rules through the production public interface, writing CPU evidence before returning.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub fn run(output: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(output)?;
    let seed = 42;
    let first = trace(seed, Config::default(), 60 * 1800, true);
    let repeat = trace(seed, Config::default(), 60 * 1800, true);
    let deterministic = first.final_hash == repeat.final_hash
        && first.checkpoint_hashes == repeat.checkpoint_hashes
        && first.snapshot == repeat.snapshot;
    let short_win = trace(7, short_win_config(), 60 * 30, true);
    let loss_config = Config {
        obstacles: Vec::new(),
        hero_hp: 1.0,
        enemy_types: vec![survivors_core::EnemyArchetype {
            damage: 300.,
            speed: 30.,
            hp: 20_000.,
            ..Default::default()
        }],
        spawn_radius: 2.0,
        enemy_density: 400.,
        max_enemies: 12,
        victory_seconds: 20.0,
        bosses: Vec::new(),
        ..Config::default()
    };
    let short_loss = trace(9, loss_config, 60 * 15, false);
    let boundaries = boundary_checks();
    // One run can own six of thirteen spells. Barrier casts absorb damage and
    // correctly never emit Hit; every learned offensive spell must hit.
    // All thirteen behavior paths are covered separately by the core fixtures.
    let learned_skills_exercised = first.snapshot.skills.len() == MAX_SPELL_SLOTS
        && first.snapshot.skills.iter().all(|skill| {
            first.counts.casts[skill.id.index()] > 0
                && (skill.id == SkillId::IceBarrier || first.counts.hits[skill.id.index()] > 0)
        });
    let default_won = first.snapshot.phase == Phase::Won;
    let ended_once = first.counts.endings == 1;
    let boss_cycle = first.counts.boss_spawns_by_id == [1; 5]
        && first.counts.boss_deaths_by_id[4] == 1
        && first
            .counts
            .boss_deaths_by_id
            .iter()
            .all(|count| *count <= 1);
    let upgraded = first.counts.level_ups > 0 && first.counts.choices > 0;
    let passed = default_won
        && deterministic
        && learned_skills_exercised
        && ended_once
        && boss_cycle
        && upgraded
        && short_win.snapshot.phase == Phase::Won
        && short_loss.snapshot.phase == Phase::Lost
        && boundaries["passed"].as_bool() == Some(true);
    let report = json!({
        "evidence_layer": "CPU-only public-command simulation; no GPU or OS input",
        "passed": passed,
        "default_config_changed": false, "default_seed": seed,
        "checks": {
            "default_run_won": default_won, "same_seed_replayed": deterministic,
            "six_learned_skills_cast_and_offensive_skills_hit": learned_skills_exercised,
            "five_bosses_spawned_once_and_final_boss_defeated": boss_cycle,
            "all_five_bosses_defeated": first.counts.boss_deaths_by_id == [1;5], "upgrades_used": upgraded,
            "run_ended_once": ended_once,
            "short_win": short_win.snapshot.phase == Phase::Won,
            "short_loss": short_loss.snapshot.phase == Phase::Lost
        },
        "default_run": trace_report(&first), "default_repeat": trace_report(&repeat),
        "short_win_test_configuration": trace_report(&short_win),
        "short_loss_test_configuration": trace_report(&short_loss),
        "boundary_checks": boundaries
    });
    fs::write(
        output.join("core-acceptance.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!(
        "CPU core acceptance: {} (default {:?}, level {}, kills {}, boss {}, deterministic {})",
        if passed { "PASS" } else { "FAIL" },
        first.snapshot.phase,
        first.snapshot.hero.level,
        first.snapshot.kills,
        first.snapshot.boss_defeated,
        deterministic
    );
    if !passed {
        return Err(format!(
            "CPU acceptance failed; inspect {}",
            output.join("core-acceptance.json").display()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod driver_tests {
    use super::*;
    #[test]
    fn early_farming_uses_public_commands_without_repeated_guardian_awakening() {
        let mut sim = Simulation::new(42);
        let mut awakenings = 0;
        for _ in 0..60 * 45 {
            autopilot(&mut sim);
            sim.step(FIXED_DT);
            awakenings += sim
                .drain_events()
                .iter()
                .filter(|e| matches!(e, Event::GuardianAwakened { .. }))
                .count();
        }
        let snapshot = sim.snapshot();
        assert_eq!(snapshot.guardians.lairs.len(), 4);
        assert_eq!(awakenings, 0);
        assert!(snapshot.hero.level >= 3);
        assert!(snapshot.kills > 10);
    }
    #[test]
    fn equipment_driver_evaluates_offered_effects_instead_of_always_picking_first() {
        let snapshot = Simulation::new(42).snapshot();
        let mut equipment = survivors_core::EquipmentState::default();
        let offer = equipment
            .open_offer(
                survivors_core::EquipmentSource::Cache,
                &[
                    (survivors_core::JewelryId::from_key("remote").unwrap(), 0),
                    (
                        survivors_core::JewelryId::from_key("earthstrike").unwrap(),
                        0,
                    ),
                ],
            )
            .unwrap();
        assert!(
            equipment_value(&snapshot, &offer.choices[1])
                > equipment_value(&snapshot, &offer.choices[0])
        );
    }
}
