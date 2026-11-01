//! Fixed-step execution of recovered Mage talent effects.
//! Numeric records are in talents-original.json. Pet following/target selection
//! is a Myth spatial adapter; the source display, attack and periodic spell are retained.
use super::*;
use crate::talents::{is_arcane, is_fire};

#[derive(Clone, Debug)]
struct Ignite {
    target: EntityId,
    damage: f32,
    next_tick: u64,
    remaining: u8,
}
#[derive(Clone, Debug, Default)]
pub(super) struct TalentRuntimeState {
    pub settlement: Option<TalentSettlement>,
    proc_guard: bool,
    fire_crits: u32,
    hot_streak_times: Vec<u64>,
    pyroclasm_times: Vec<u64>,
    next_nova: u64,
    pet_ready: u64,
    ignites: Vec<Ignite>,
    stuns: Vec<(EntityId, u64)>,
}

impl Simulation {
    /// Shared original secondary-hit context also suppresses equipment procs.
    pub(super) fn talent_proc_active(&self) -> bool {
        self.talent_runtime.proc_guard || self.warrior_proc_active() || self.classes.proc_guard
    }
    pub(super) fn talent_stunned(&self, id: EntityId) -> bool {
        self.talent_runtime
            .stuns
            .iter()
            .any(|&(target, until)| target == id && self.ticks < until)
    }
    pub(super) fn talent_clear_stun(&mut self, id: EntityId) {
        self.talent_runtime
            .stuns
            .retain(|&(target, _)| target != id);
    }
    pub(super) fn talent_stun(&mut self, id: EntityId, seconds: f32) {
        let until = self.ticks + seconds_to_ticks(seconds);
        if let Some((_, end)) = self.talent_runtime.stuns.iter_mut().find(|s| s.0 == id) {
            *end = (*end).max(until);
        } else {
            self.talent_runtime.stuns.push((id, until));
        }
        if let Some(enemy) = self.enemies.iter_mut().find(|e| e.id == id) {
            enemy.casting_until = None;
        }
    }
    pub fn restore_talents(&mut self, profile: TalentProfileSnapshot) -> Result<(), CommandError> {
        if self.phase != Phase::Menu {
            return Err(CommandError::WrongPhase);
        }
        if profile.class_id != self.config.class_id {
            return Err(CommandError::InvalidChoice);
        }
        self.talents =
            TalentProfile::from_snapshot(profile).map_err(|_| CommandError::InvalidChoice)?;
        self.hp = self.max_hp();
        Ok(())
    }
    pub(super) fn talent_snapshot(&self) -> TalentSnapshot {
        let profile = self.talents.snapshot();
        let (earned, into, next) = talent_progress(profile.total_xp);
        let pet = self
            .talents
            .bonuses()
            .water_elemental
            .then(|| {
                let (sin, cos) = self.locomotion.facing.sin_cos();
                TalentPetSnapshot {
                    position: self.position + Vec2::new(cos, -sin) * 2.4,
                    facing: self.locomotion.facing,
                    display_id: 110,
                    scale: 0.55,
                }
            })
            .filter(|_| self.phase != Phase::Menu);
        TalentSnapshot {
            profile,
            earned_points: earned,
            spent_points: self.talents.spent_points(),
            available_points: self.talents.available_points(),
            tree_points: std::array::from_fn(|i| self.talents.tree_points(i)),
            xp_into_point: into,
            xp_for_next_point: next,
            settlement: self.talent_runtime.settlement.clone(),
            pet,
        }
    }
    pub(super) fn begin_talents(&mut self) {
        self.talent_runtime = TalentRuntimeState {
            next_nova: 480,
            pet_ready: 60,
            ..Default::default()
        };
        if self.config.class_id == ClassId::Warrior {
            self.begin_warrior_talents();
            return;
        }
        if self.config.class_id != ClassId::Mage {
            self.begin_class_talents();
            return;
        }
        let bonuses = self.talents.bonuses();
        let start = if bonuses.water_elemental {
            SkillId::Frostbolt
        } else if bonuses.echo_chain {
            SkillId::ArcaneMissiles
        } else {
            SkillId::Fireball
        };
        self.skill_levels[SkillId::Fireball.index()] = 0;
        self.skill_levels[start.index()] = 1;
        self.skill_order = vec![start];
        if bonuses.pyroclasm {
            self.skill_levels[SkillId::Pyroblast.index()] = 1;
            self.skill_order.push(SkillId::Pyroblast);
        }
    }
    pub(super) fn settle_talents(&mut self, won: bool) {
        // `finish` may be observed repeatedly by presentation. Exactly one
        // authority transaction can award this run, including defeat rewards.
        if self.talent_runtime.settlement.is_some() {
            return;
        }
        let reward = TalentSettlement::from_run(
            self.elapsed(),
            self.kills,
            self.bosses.iter().filter(|b| b.defeated).count() as u32,
            won,
            self.config.enemy_density / 100.0,
            self.config.region_id.raw(),
        );
        self.talent_runtime.settlement = Some(self.talents.award(reward));
    }
    pub(super) fn talent_adjust_hit(&self, mut hit: Hit) -> Hit {
        if !self.talent_runtime.proc_guard
            && self
                .enemies
                .iter()
                .find(|e| e.id == hit.target)
                .is_some_and(|e| {
                    e.root > 0.0
                        || e.slow > 0.0
                        || e.polymorph_until > self.ticks
                        || self.talent_stunned(e.id)
                })
        {
            hit.damage *= 1.0 + self.talents.bonuses().controlled_damage;
        }
        hit
    }
    pub(super) fn talent_echo_count(&mut self, chance: f32) -> u32 {
        // VA145906ef1..145907062: floor(p) guaranteed repeats, then only
        // fract(p) for each chained Bernoulli roll. Tag24 adds three rolls;
        // a failed roll ends the chain, even when floor(p) is nonzero.
        let chance = chance.max(0.0);
        let mut repeats = chance.floor() as u32;
        let fraction = chance.fract();
        let rolls = if self.talents.bonuses().echo_chain {
            4
        } else {
            1
        };
        if fraction > 0.0 {
            for _ in 0..rolls {
                if self.rng.f32() >= fraction {
                    break;
                }
                repeats = repeats.saturating_add(1);
            }
        }
        repeats
    }
    pub(super) fn talent_after_cast(&mut self, hits: &mut Vec<Hit>) {
        if self.talent_runtime.proc_guard {
            return;
        }
        let b = self.talents.bonuses();
        if b.clearcasting_chance > 0.0 && self.rng.f32() < b.clearcasting_chance {
            self.talent_free_cast(SkillId::ArcaneExplosion, hits);
        }
    }
    fn talent_free_cast(&mut self, id: SkillId, hits: &mut Vec<Hit>) {
        let i = id.index();
        let old = self.skill_levels[i];
        self.skill_levels[i] = old.max(1);
        let guard = self.talent_runtime.proc_guard;
        self.talent_runtime.proc_guard = true;
        self.cast_once(id, hits);
        self.talent_runtime.proc_guard = guard;
        self.skill_levels[i] = old;
    }
    pub(super) fn talent_on_hit(&mut self, hit: Hit, position: Vec2, max_hp: f32, killed: bool) {
        if self.talent_runtime.proc_guard {
            return;
        }
        let b = self.talents.bonuses();
        let fire = is_fire(hit.skill);
        let frost = !fire && !is_arcane(hit.skill);
        if !killed {
            let stun = fire && b.fire_stun_chance > 0.0 && self.rng.f32() < b.fire_stun_chance;
            let freeze = frost && b.frostbite_chance > 0.0 && self.rng.f32() < b.frostbite_chance;
            if stun {
                let duration = if self.enemies.iter().any(|e| e.id == hit.target && e.boss) {
                    0.3
                } else {
                    1.0
                };
                // Raw effect8 status3 is stun; status2 (Frostbite) is only root.
                self.talent_stun(hit.target, duration);
            }
            if freeze {
                if let Some(e) = self.enemies.iter_mut().find(|e| e.id == hit.target) {
                    e.root = e.root.max(1.5 * if e.boss { 0.3 } else { 1.0 });
                }
            }
            if fire && hit.critical && b.ignite {
                // VA145944812..866 rounds duration to tick count; 14594555a..610
                // rolls remaining same-source damage into the refreshed DoT.
                let carry: f32 = self
                    .talent_runtime
                    .ignites
                    .iter()
                    .filter(|dot| dot.target == hit.target)
                    .map(|dot| dot.damage * f32::from(dot.remaining))
                    .sum();
                self.talent_runtime
                    .ignites
                    .retain(|dot| dot.target != hit.target);
                self.talent_runtime.ignites.push(Ignite {
                    target: hit.target,
                    damage: (hit.damage * 0.8 + carry) / 4.0,
                    // Original constructor1458bd70f stores now, so the next
                    // enemy update consumes tick one; it does not wait one second.
                    next_tick: self.ticks + 1,
                    remaining: 4,
                });
            }
        }
        self.talent_runtime.proc_guard = true;
        if hit.skill == SkillId::Frostbolt && b.splitting_ice {
            self.talent_splash(position, 5.0, hit.damage, hit.skill, Some(hit.target));
        }
        if hit.skill == SkillId::ArcaneMissiles && b.arcane_bounce {
            let next = self
                .enemies
                .iter()
                .filter(|e| {
                    e.id != hit.target && e.hp > 0.0 && e.position.distance(position) <= 10.0
                })
                .min_by(|a, b| {
                    a.position
                        .distance(position)
                        .total_cmp(&b.position.distance(position))
                        .then(a.id.cmp(&b.id))
                })
                .map(|e| e.id);
            if let Some(target) = next {
                self.apply_hit(Hit {
                    attack_id: None,
                    target,
                    ..hit
                });
            }
        }
        self.talent_runtime
            .pyroclasm_times
            .retain(|&t| self.ticks.saturating_sub(t) < 60);
        if fire && killed && b.pyroclasm && self.talent_runtime.pyroclasm_times.len() < 3 {
            self.talent_runtime.pyroclasm_times.push(self.ticks);
            self.talent_splash(position, 6.0, max_hp * 0.25, SkillId::BlastWave, None);
        }
        self.talent_runtime.proc_guard = false;
        if fire && hit.critical && b.hot_streak {
            self.talent_runtime.fire_crits =
                self.talent_runtime.fire_crits.saturating_add(1).min(4);
            self.talent_runtime
                .hot_streak_times
                .retain(|&t| self.ticks.saturating_sub(t) < 60);
            if self.talent_runtime.fire_crits >= 4 && self.talent_runtime.hot_streak_times.len() < 2
            {
                self.talent_runtime.fire_crits = 0;
                self.talent_runtime.hot_streak_times.push(self.ticks);
                let mut hits = vec![];
                self.talent_free_cast(SkillId::Pyroblast, &mut hits);
                for hit in hits {
                    self.apply_hit(hit);
                }
            }
        }
    }
    fn talent_splash(
        &mut self,
        position: Vec2,
        radius: f32,
        damage: f32,
        skill: SkillId,
        exclude: Option<EntityId>,
    ) {
        let targets: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| Some(e.id) != exclude && e.position.distance(position) < radius)
            .map(|e| e.id)
            .collect();
        self.events.push(Event::SpellBurst {
            skill,
            position,
            radius,
        });
        for target in targets {
            self.apply_hit(Hit {
                attack_id: None,
                target,
                skill,
                damage,
                critical: false,
            });
        }
    }
    pub(super) fn hash_talents(&self, h: &mut Fingerprint) {
        let profile = self.talents.snapshot();
        h.u64(u64::from(profile.total_xp));
        h.u64(u64::from(profile.active_loadout));
        for ranks in profile.loadouts {
            for rank in ranks {
                h.u64(u64::from(rank));
            }
        }
        let r = &self.talent_runtime;
        h.u64(u64::from(r.fire_crits));
        h.u64(r.proc_guard as u64);
        h.u64(r.next_nova);
        h.u64(r.pet_ready);
        h.u64(r.settlement.is_some() as u64);
        for times in [&r.hot_streak_times, &r.pyroclasm_times] {
            h.u64(times.len() as u64);
            for &t in times {
                h.u64(t);
            }
        }
        for d in &r.ignites {
            h.u64(d.target);
            h.f32(d.damage);
            h.u64(d.next_tick);
            h.u64(u64::from(d.remaining));
        }
        h.u64(r.stuns.len() as u64);
        for &(target, until) in &r.stuns {
            h.u64(target);
            h.u64(until);
        }
    }
    pub(super) fn step_talents(&mut self, hits: &mut Vec<Hit>) {
        self.talent_runtime.stuns.retain(|&(target, until)| {
            self.ticks < until && self.enemies.iter().any(|e| e.id == target && e.hp > 0.0)
        });
        let mut due = vec![];
        for dot in &mut self.talent_runtime.ignites {
            if self.ticks >= dot.next_tick && dot.remaining > 0 {
                due.push(Hit {
                    attack_id: None,
                    target: dot.target,
                    skill: SkillId::Fireball,
                    damage: dot.damage,
                    critical: false,
                });
                dot.remaining -= 1;
                dot.next_tick += 60;
            }
        }
        self.talent_runtime
            .ignites
            .retain(|d| d.remaining > 0 && self.enemies.iter().any(|e| e.id == d.target));
        self.talent_runtime.proc_guard = true;
        for hit in due {
            self.apply_hit(hit);
        }
        self.talent_runtime.proc_guard = false;
        if !self.talents.bonuses().water_elemental {
            return;
        }
        if self.ticks >= self.talent_runtime.next_nova {
            self.talent_free_cast(SkillId::FrostNova, hits);
            self.talent_runtime.next_nova = self.ticks + 480;
        }
        if self.ticks < self.talent_runtime.pet_ready {
            return;
        }
        let Some(pet) = self.talent_snapshot().pet else {
            return;
        };
        let target = self
            .enemies
            .iter()
            .filter(|e| e.hp > 0.0 && e.position.distance(pet.position) <= 30.0)
            .min_by(|a, b| {
                a.position
                    .distance(pet.position)
                    .total_cmp(&b.position.distance(pet.position))
                    .then(a.id.cmp(&b.id))
            })
            .map(|e| (e.id, e.position));
        if let Some((target, position)) = target {
            let damage =
                50.0 * (1.0 + 0.03 * self.level.saturating_sub(1) as f32 + self.bonuses().damage);
            let (damage, critical) = self.roll_damage(damage);
            let total = pet.position.distance(position) / 20.0;
            let id = self.serial();
            self.projectiles.push(Projectile {
                caster: ProjectileCaster::TalentPet,
                id,
                skill: SkillId::Frostbolt,
                radius: 0.35,
                target,
                origin: pet.position,
                target_position: position,
                remaining: total,
                total,
                released: true,
                damage,
                critical,
            });
            self.events.push(Event::TalentPetCast {
                skill: SkillId::Frostbolt,
                projectile: id,
                target_id: target,
                origin: pet.position,
                target: position,
            });
            self.talent_runtime.pet_ready = self.ticks + 132;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prepared(tree: usize) -> Simulation {
        let mut sim = Simulation::new(9);
        let xp = (0..51).map(|i| 80 + i * 15).sum();
        let mut p = TalentProfile::from_snapshot(TalentProfileSnapshot {
            total_xp: xp,
            ..Default::default()
        })
        .unwrap();
        for node in &MAGE_TALENTS[tree * 13..tree * 13 + 13] {
            for _ in 0..node.max_rank {
                if p.learn(node.index).is_err() {
                    break;
                }
            }
        }
        sim.restore_talents(p.snapshot()).unwrap();
        sim.command(Command::Start).unwrap();
        sim
    }
    #[test]
    fn capstones_change_actual_starting_spells_and_pet() {
        let arcane = prepared(0);
        assert_eq!(arcane.skill_order[0], SkillId::ArcaneMissiles);
        assert_eq!(arcane.skill(SkillId::ArcaneMissiles).target_count, 6);
        let fire = prepared(1);
        assert!(fire.skill_order.contains(&SkillId::Pyroblast));
        let frost = prepared(2);
        assert_eq!(frost.skill_order[0], SkillId::Frostbolt);
        assert!(frost.talent_snapshot().pet.is_some());
    }
    #[test]
    fn talent_pet_cast_publishes_the_existing_projectile_identity_without_extra_rule_work() {
        let mut sim = prepared(2);
        let victim = target(&mut sim, 10.);
        sim.ticks = sim.talent_runtime.pet_ready;
        sim.talent_runtime.next_nova = u64::MAX;
        sim.events.clear();
        let pet = sim.talent_snapshot().pet.unwrap();
        let serial = sim.next_id;
        let ticks = sim.ticks;
        let raw = 50. * (1. + 0.03 * sim.level.saturating_sub(1) as f32 + sim.bonuses().damage);
        let mut control = prepared(2);
        target(&mut control, 10.);
        let (expected_damage, expected_crit) = control.roll_damage(raw);
        sim.step_talents(&mut Vec::new());
        assert_eq!(sim.next_id, serial + 1);
        assert_eq!(sim.ticks, ticks);
        assert_eq!(sim.rng.0, control.rng.0);
        let projectile = sim.projectiles.last().unwrap();
        assert_eq!(
            (projectile.id, projectile.caster, projectile.target),
            (serial, ProjectileCaster::TalentPet, victim)
        );
        assert_eq!(
            (projectile.damage, projectile.critical),
            (expected_damage, expected_crit)
        );
        assert_eq!(
            projectile.total,
            pet.position.distance(projectile.target_position) / 20.
        );
        assert_eq!(projectile.remaining, projectile.total);
        assert!(sim.events.iter().any(|event|matches!(event,Event::TalentPetCast {skill:SkillId::Frostbolt,projectile:id,target_id,..} if *id==serial&&*target_id==victim)));
        assert!(
            !sim.events
                .iter()
                .any(|event| matches!(event, Event::Cast { .. })),
            "a pet GO is not a second hero cast"
        );
        let state = sim.state_hash();
        let snapshot = sim.snapshot();
        assert_eq!(sim.state_hash(), state);
        assert_eq!(
            snapshot
                .projectiles
                .iter()
                .find(|p| p.id == serial)
                .unwrap()
                .caster,
            ProjectileCaster::TalentPet
        );
    }

    #[test]
    fn echo_chain_rolls_only_fraction_above_guaranteed_repeats() {
        let mut sim = prepared(0);
        assert!(sim.talents.bonuses().echo_chain);
        assert_eq!(sim.talent_echo_count(1.0), 1);
        assert_eq!(sim.talent_echo_count(2.0), 2);
        let mut saw_chain = false;
        for seed in 0..1024 {
            sim.rng = Rng(seed * 2 + 1);
            let fractional = sim.talent_echo_count(0.25);
            sim.rng = Rng(seed * 2 + 1);
            let with_guaranteed = sim.talent_echo_count(1.25);
            assert_eq!(with_guaranteed, fractional + 1);
            assert!(fractional <= 4);
            saw_chain |= fractional > 1;
        }
        assert!(saw_chain);
        sim.talents.reset();
        for seed in 0..1024 {
            sim.rng = Rng(seed * 2 + 1);
            assert!(sim.talent_echo_count(1.25) <= 2);
        }
    }
    #[test]
    fn impact_interrupts_casts_and_blocks_melee_and_ranged_until_expiry() {
        for ranged in [false, true] {
            let mut sim = prepared(1);
            let id = target(&mut sim, 0.0);
            sim.position = Vec2::ZERO;
            let e = sim.enemies.iter_mut().find(|e| e.id == id).unwrap();
            e.attack_cd = 0.0;
            e.damage = 10.0;
            e.casting_until = ranged.then_some(0);
            e.ranged = ranged.then_some(RangedAttack {
                spell_id: 133,
                range: 30.0,
                cast_time: 1.0,
            });
            for _ in 0..512 {
                sim.talent_on_hit(
                    Hit {
                        attack_id: None,
                        target: id,
                        skill: SkillId::Fireball,
                        damage: 1.0,
                        critical: false,
                    },
                    Vec2::ZERO,
                    10000.0,
                    false,
                );
                if sim.talent_stunned(id) {
                    break;
                }
            }
            assert!(sim.talent_stunned(id));
            let e = sim.enemies.iter().find(|e| e.id == id).unwrap();
            assert_eq!(e.root, 0.0); // Stun is not the Frostbite movement-only status.
            assert_eq!(e.casting_until, None);
            let hp = sim.hp;
            sim.events.clear();
            for tick in 0..60 {
                sim.ticks = tick;
                sim.move_enemies();
            }
            assert_eq!(sim.hp, hp);
            assert!(!sim.events.iter().any(|e| matches!(
                e,
                Event::EnemyAttack { .. } | Event::EnemyCastStarted { .. }
            )));
            sim.ticks = 60;
            sim.move_enemies();
            if ranged {
                assert_eq!(sim.hp, hp);
                assert!(sim.events.iter().any(
                    |e| matches!(e, Event::EnemyCastStarted { id: actor, .. } if *actor == id)
                ));
                sim.ticks = 120;
                sim.move_enemies();
            }
            assert!(sim.hp < hp);
        }
    }
    #[test]
    fn shatter_recognizes_stun_but_not_an_expired_stun() {
        let mut sim = prepared(2);
        let id = target(&mut sim, 10.0);
        let hit = Hit {
            attack_id: None,
            target: id,
            skill: SkillId::ArcaneMissiles,
            damage: 100.0,
            critical: false,
        };
        sim.talent_stun(id, 1.0);
        assert_eq!(sim.talent_adjust_hit(hit).damage, 125.0);
        sim.ticks = 60;
        assert_eq!(sim.talent_adjust_hit(hit).damage, 100.0);
    }
    #[test]
    fn settlement_is_once_and_survives_restart_and_menu() {
        let mut sim = Simulation::new(5);
        sim.command(Command::Start).unwrap();
        sim.ticks = 964 * 60;
        sim.kills = 5770;
        for b in &mut sim.bosses {
            b.defeated = true;
        }
        sim.finish(true);
        let total = sim.talents.snapshot().total_xp;
        assert_eq!(total, 1170);
        sim.finish(true);
        assert_eq!(sim.talents.snapshot().total_xp, total);
        sim.command(Command::Restart).unwrap();
        assert_eq!(sim.talents.snapshot().total_xp, total);
        assert!(sim.talent_runtime.settlement.is_none());
        assert_eq!(
            sim.command(Command::LearnTalent { index: 0 }),
            Err(CommandError::WrongPhase)
        );
    }
    fn target(sim: &mut Simulation, x: f32) -> EntityId {
        let id = sim.add_enemy(Vec2::new(x, 0.0), &EnemyArchetype::default());
        let e = sim.enemies.iter_mut().find(|e| e.id == id).unwrap();
        e.hp = 10000.0;
        e.max_hp = 10000.0;
        id
    }
    fn health(sim: &Simulation, target: EntityId) -> f32 {
        sim.enemies.iter().find(|e| e.id == target).unwrap().hp
    }
    #[test]
    fn ignite_rolls_remaining_damage_into_four_one_second_ticks() {
        let mut sim = prepared(1);
        let id = target(&mut sim, 10.0);
        let hit = Hit {
            attack_id: None,
            target: id,
            skill: SkillId::Fireball,
            damage: 100.0,
            critical: true,
        };
        sim.apply_hit(hit);
        sim.ticks = 1;
        sim.step_talents(&mut vec![]);
        assert_eq!(health(&sim, id), 9880.0);
        sim.apply_hit(hit); // 60 residual + 80 new damage => four ticks of 35.
        assert_eq!(sim.talent_runtime.ignites.len(), 1);
        assert_eq!(sim.talent_runtime.ignites[0].damage, 35.0);
        for time in [2, 62, 122, 182] {
            sim.ticks = time;
            sim.step_talents(&mut vec![]);
        }
        assert_eq!(health(&sim, id), 9640.0);
        assert!(sim.talent_runtime.ignites.is_empty());
        assert_eq!(sim.talent_runtime.fire_crits, 2); // DoT does not recursively count as fire crits.
    }
    #[test]
    fn arcane_bounces_once_and_frost_splashes_one_full_hit() {
        let mut arcane = prepared(0);
        let a = target(&mut arcane, 10.0);
        let b = target(&mut arcane, 11.0);
        let c = target(&mut arcane, 12.0);
        arcane.apply_hit(Hit {
            attack_id: None,
            target: a,
            skill: SkillId::ArcaneMissiles,
            damage: 100.0,
            critical: false,
        });
        assert_eq!(
            (health(&arcane, a), health(&arcane, b), health(&arcane, c)),
            (9900.0, 9900.0, 10000.0)
        );
        let mut frost = prepared(2);
        let a = target(&mut frost, 10.0);
        let b = target(&mut frost, 14.9);
        let c = target(&mut frost, 15.1);
        frost.apply_hit(Hit {
            attack_id: None,
            target: a,
            skill: SkillId::Frostbolt,
            damage: 100.0,
            critical: false,
        });
        assert_eq!(
            (health(&frost, a), health(&frost, b), health(&frost, c)),
            (9900.0, 9900.0, 10000.0)
        );
    }
    #[test]
    fn hot_streak_uses_a_rolling_one_second_window() {
        let mut sim = prepared(1);
        let id = target(&mut sim, 10.0);
        let hit = Hit {
            attack_id: None,
            target: id,
            skill: SkillId::Fireball,
            damage: 1.0,
            critical: true,
        };
        for _ in 0..12 {
            sim.apply_hit(hit);
        }
        assert_eq!(sim.talent_runtime.hot_streak_times.len(), 2);
        assert_eq!(sim.talent_runtime.fire_crits, 4);
        assert_eq!(
            sim.projectiles
                .iter()
                .filter(|p| p.skill == SkillId::Pyroblast)
                .count(),
            2
        );
        sim.ticks = 59;
        sim.apply_hit(hit);
        assert_eq!(sim.talent_runtime.fire_crits, 4);
        sim.ticks = 60;
        sim.apply_hit(hit);
        assert_eq!(sim.talent_runtime.fire_crits, 0);
        assert_eq!(
            sim.projectiles
                .iter()
                .filter(|p| p.skill == SkillId::Pyroblast)
                .count(),
            3
        );
    }
    #[test]
    fn endless_continues_state_without_reawarding_the_run() {
        let mut sim = Simulation::new(5);
        sim.command(Command::Start).unwrap();
        sim.ticks = 964 * 60;
        sim.kills = 5770;
        for b in &mut sim.bosses {
            b.defeated = true;
        }
        let enemy = target(&mut sim, 10.0);
        sim.finish(true);
        let xp = sim.talents.snapshot().total_xp;
        sim.command(Command::ContinueEndless).unwrap();
        assert!(sim.endless);
        assert_eq!(sim.phase, Phase::Playing);
        assert_eq!(health(&sim, enemy), 10000.0);
        assert_eq!(sim.ticks, 964 * 60);
        assert!(sim.result.is_none());
        sim.ticks += 600;
        sim.kills += 100;
        sim.finish(false);
        assert_eq!(sim.talents.snapshot().total_xp, xp);
        assert_eq!(
            sim.command(Command::ContinueEndless),
            Err(CommandError::WrongPhase)
        );
        sim.command(Command::Restart).unwrap();
        assert!(!sim.endless);
    }
}
