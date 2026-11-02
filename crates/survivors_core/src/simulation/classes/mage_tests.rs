use super::*;

fn fixture(skill: SkillId) -> Simulation {
    let mut s = Simulation::with_config(
        102,
        Config {
            max_enemies: 0,
            bosses: vec![],
            obstacles: vec![],
            ..Config::default()
        },
    );
    s.phase = Phase::Playing;
    s.waiting_for_movement = false;
    s.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    s.skill_levels[skill.index()] = 1;
    s.cooldowns = [0.0; crate::SKILL_STORAGE_COUNT];
    s
}
fn target(s: &mut Simulation, p: Vec2) -> EntityId {
    s.add_enemy(
        p,
        &EnemyArchetype {
            hp: 10000.0,
            speed: 0.0,
            damage: 0.0,
            ..EnemyArchetype::default()
        },
    )
}
fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
}

#[test]
fn accepted_slow_and_root_hits_publish_only_their_actual_control_lifetimes() {
    let mut sim = fixture(SkillId::Frostbolt);
    let victim = target(&mut sim, Vec2::new(2., 0.));
    for skill in [SkillId::Frostbolt, SkillId::ThunderClap, SkillId::FrostNova] {
        sim.apply_hit(Hit {
            attack_id: None,
            target: victim,
            skill,
            damage: 0.,
            critical: false,
        });
    }
    let snapshot = sim.snapshot();
    for skill in [SkillId::Frostbolt, SkillId::ThunderClap, SkillId::FrostNova] {
        let aura = snapshot
            .class_debuffs
            .iter()
            .find(|a| a.spell_id == skill.definition().spell_id)
            .unwrap();
        assert_eq!(aura.target, victim);
        assert!(aura.remaining > 0.);
    }
    // Presentation provenance is deliberately not a causal rule/fingerprint input.
    let before = sim.state_hash();
    let held = std::mem::take(&mut sim.enemies[0].control_auras);
    assert_eq!(before, sim.state_hash());
    sim.enemies[0].control_auras = held;
    // A real control clear must hide the identity immediately. A different
    // subsequent slow cannot resurrect the cleared Frostbolt attribution.
    sim.enemies[0].slow = 0.;
    assert!(!sim
        .snapshot()
        .class_debuffs
        .iter()
        .any(|a| a.spell_id == SkillId::Frostbolt.definition().spell_id));
    sim.apply_hit(Hit {
        attack_id: None,
        target: victim,
        skill: SkillId::ThunderClap,
        damage: 0.,
        critical: false,
    });
    assert!(!sim
        .snapshot()
        .class_debuffs
        .iter()
        .any(|a| a.spell_id == SkillId::Frostbolt.definition().spell_id));
    sim.ticks += seconds_to_ticks(4.);
    assert!(sim.snapshot().class_debuffs.is_empty());
    sim.command(Command::Restart).unwrap();
    assert!(sim.snapshot().class_debuffs.is_empty());
}

const TARGETED_SPELLS: [SkillId; 5] = [
    SkillId::Fireball,
    SkillId::Frostbolt,
    SkillId::Pyroblast,
    SkillId::FireBlast,
    SkillId::ArcaneMissiles,
];

fn guardian_fixture(skill: SkillId) -> (Simulation, EntityId, Vec2) {
    let mut s = fixture(skill);
    s.config.max_enemies = 1;
    s.ticks = seconds_to_ticks(20.0);
    s.tick_guardians();
    let lair = s.guardian_snapshot().lairs[0].clone();
    (s, lair.entity_id.unwrap(), lair.position)
}

fn chosen_targets(s: &Simulation, hits: &[Hit]) -> Vec<EntityId> {
    hits.iter()
        .map(|hit| hit.target)
        .chain(s.projectiles.iter().map(|projectile| projectile.target))
        .collect()
}

#[test]
fn targeted_spells_prioritize_awake_guardian_and_keep_locked_impact() {
    for skill in TARGETED_SPELLS {
        let (mut s, guardian, home) = guardian_fixture(skill);
        s.position = home + Vec2::new(20.0, 0.0);
        s.tick_guardians();
        assert_eq!(s.guardian_status(guardian), Some(GuardianStatus::Awake));
        let guardian_enemy = s.enemies.iter().find(|e| e.id == guardian).unwrap();
        assert!(guardian_enemy.elite && !guardian_enemy.boss);
        // The ordinary enemy is on the flight path, in front of the guardian.
        let near = s.position + Vec2::new(-1.0, 0.0);
        let ordinary = target(&mut s, near);
        let ordinary_hp = s.enemies.last().unwrap().hp;
        let guardian_hp = s.enemies.iter().find(|e| e.id == guardian).unwrap().hp;
        let mut hits = vec![];
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![guardian; s.skill(skill).target_count as usize],
            "{skill:?} must focus the activated guardian before the near enemy"
        );
        for _ in 0..300 {
            s.tick_projectiles(&mut hits);
        }
        assert!(s.projectiles.is_empty());
        assert_eq!(hits.len(), s.skill(skill).target_count as usize);
        assert!(hits.iter().all(|hit| hit.target == guardian));
        for hit in hits {
            s.apply_hit(hit);
        }
        assert_eq!(
            s.enemies.iter().find(|e| e.id == ordinary).unwrap().hp,
            ordinary_hp
        );
        assert!(s.enemies.iter().find(|e| e.id == guardian).unwrap().hp < guardian_hp);
    }
}

#[test]
fn targeted_spells_prioritize_boss_over_nearer_enemy() {
    for skill in TARGETED_SPELLS {
        let mut s = fixture(skill);
        target(&mut s, Vec2::new(1.0, 0.0));
        let boss = s.add_boss(Vec2::new(20.0, 0.0), &elwynn_bosses()[0]);
        let mut hits = vec![];
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![boss; s.skill(skill).target_count as usize]
        );
        for _ in 0..300 {
            s.tick_projectiles(&mut hits);
        }
        assert!(hits.iter().all(|hit| hit.target == boss));
        assert_eq!(hits.len(), s.skill(skill).target_count as usize);
    }
}

#[test]
fn targeted_spells_do_not_wake_dormant_or_leashed_guardians() {
    for skill in TARGETED_SPELLS {
        let (mut s, guardian, home) = guardian_fixture(skill);
        // Inside every targeted spell's range, just outside the 20-unit wake radius.
        s.position = home + Vec2::new(21.0, 0.0);
        s.tick_guardians();
        assert_eq!(s.guardian_status(guardian), Some(GuardianStatus::Dormant));
        let mut hits = vec![];
        assert!(
            !s.cast_once(skill, &mut hits),
            "{skill:?} auto-pulled a dormant guardian"
        );
        assert!(chosen_targets(&s, &hits).is_empty());
        let position = s.position + Vec2::new(-1.0, 0.0);
        let ordinary = target(&mut s, position);
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![ordinary; s.skill(skill).target_count as usize]
        );
        s.enemies.retain(|e| e.id != ordinary);
        s.projectiles.clear();
        hits.clear();
        // Normal proximity activation still makes it a valid priority target.
        s.position = home + Vec2::new(20.0, 0.0);
        s.tick_guardians();
        assert_eq!(s.guardian_status(guardian), Some(GuardianStatus::Awake));
        assert!(s.cast_once(skill, &mut hits));
        assert!(chosen_targets(&s, &hits).iter().all(|id| *id == guardian));
        s.projectiles.clear();
        hits.clear();
        // A returning guardian can remain within shooting range after its leash.
        s.position = home + Vec2::new(-98.0, 0.0);
        s.enemies
            .iter_mut()
            .find(|e| e.id == guardian)
            .unwrap()
            .position = s.position + Vec2::new(-5.0, 0.0);
        s.tick_guardians();
        assert_eq!(s.guardian_status(guardian), Some(GuardianStatus::Dormant));
        assert!(!s.cast_once(skill, &mut hits));
        assert!(chosen_targets(&s, &hits).is_empty());
    }
}

#[test]
fn targeted_priority_respects_life_range_and_inclusive_boundary() {
    for skill in TARGETED_SPELLS {
        let mut s = fixture(skill);
        let range = s.skill(skill).range;
        let ordinary = target(&mut s, Vec2::new(1.0, 0.0));
        let outside = s.add_boss(Vec2::new(range + 0.1, 0.0), &elwynn_bosses()[0]);
        let dead = s.add_boss(Vec2::new(0.5, 0.0), &elwynn_bosses()[1]);
        s.enemies.iter_mut().find(|e| e.id == dead).unwrap().hp = 0.0;
        let mut hits = vec![];
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![ordinary; s.skill(skill).target_count as usize]
        );
        s.projectiles.clear();
        hits.clear();
        s.enemies
            .iter_mut()
            .find(|e| e.id == outside)
            .unwrap()
            .position = Vec2::new(range, 0.0);
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![outside; s.skill(skill).target_count as usize]
        );
    }
}

#[test]
fn projectile_priority_orders_distance_then_id_and_fills_distinct_targets() {
    for skill in [SkillId::Fireball, SkillId::Frostbolt, SkillId::Pyroblast] {
        let mut s = fixture(skill);
        let near = target(&mut s, Vec2::new(1.0, 0.0));
        let far = target(&mut s, Vec2::new(2.0, 0.0));
        let distant_boss = s.add_boss(Vec2::new(20.0, 0.0), &elwynn_bosses()[0]);
        let first_boss = s.add_boss(Vec2::new(15.0, 0.0), &elwynn_bosses()[1]);
        let second_boss = s.add_boss(Vec2::new(-15.0, 0.0), &elwynn_bosses()[2]);
        s.enemies.reverse();
        s.skill_target_count[skill.index()] = 6;
        let mut hits = vec![];
        assert!(s.cast_once(skill, &mut hits));
        assert_eq!(
            chosen_targets(&s, &hits),
            vec![first_boss, second_boss, distant_boss, near, far]
        );
    }
}

#[test]
fn random_priority_pools_are_stable_and_arcane_retains_ordinary_elites() {
    for skill in [SkillId::ArcaneMissiles, SkillId::FireBlast] {
        let mut results = vec![];
        for reverse_storage in [false, true] {
            let mut s = fixture(skill);
            let ordinary = target(&mut s, Vec2::new(1.0, 0.0));
            let elite = target(&mut s, Vec2::new(10.0, 0.0));
            s.enemies.iter_mut().find(|e| e.id == elite).unwrap().elite = true;
            let first = s.add_boss(Vec2::new(20.0, 0.0), &elwynn_bosses()[0]);
            let second = s.add_boss(Vec2::new(-20.0, 0.0), &elwynn_bosses()[1]);
            s.skill_target_count[skill.index()] = 6;
            if reverse_storage {
                s.enemies.reverse();
            }
            let mut hits = vec![];
            assert!(s.cast_once(skill, &mut hits));
            let targets = chosen_targets(&s, &hits);
            assert_eq!(targets.len(), 6);
            assert!(!targets.contains(&ordinary));
            assert!(targets.contains(&first) && targets.contains(&second));
            assert_eq!(targets.contains(&elite), skill == SkillId::ArcaneMissiles);
            results.push((targets, s.rng.0));
        }
        assert_eq!(
            results[0], results[1],
            "{skill:?} depended on enemy storage order"
        );
    }
}

#[test]
fn thirteen_original_mage_records_keep_reference_damage_cd_and_target_counts() {
    let mut s = fixture(SkillId::Fireball);
    s.skill_levels = [1; crate::SKILL_STORAGE_COUNT];
    // Independent fixed-client numeric reference points; ground values are per pulse.
    for (id, damage, cd, targets) in [
        (SkillId::Frostbolt, 51.1, 2.1, 1),
        (SkillId::FrostNova, 8.61, 9.8, 0),
        (SkillId::Blizzard, 6.09, 11.2, 0),
        (SkillId::Fireball, 70.7, 1.82, 1),
        (SkillId::FireBlast, 95.2, 4.2, 1),
        (SkillId::Flamestrike, 12.39, 9.8, 0),
        (SkillId::ArcaneMissiles, 35.28, 2.52, 4),
        (SkillId::ArcaneExplosion, 17.64, 3.5, 0),
        (SkillId::ConeOfCold, 24.36, 5.6, 0),
        (SkillId::BlastWave, 23.73, 11.2, 0),
        (SkillId::Pyroblast, 531.3, 9.8, 1),
        (SkillId::IceBarrier, 0.0, 21.0, 0),
        (SkillId::Polymorph, 161.0, 3.0002, 0),
    ] {
        let skill = s.skill(id);
        close(skill.damage, damage);
        close(skill.cooldown, cd);
        assert_eq!(id.definition().targets, targets);
        if targets > 0 {
            assert_eq!(skill.target_count, targets);
        }
    }
    close(s.skill(SkillId::Flamestrike).duration, 8.4);
    close(s.skill(SkillId::Flamestrike).tick_interval, 2.1);
    close(s.skill(SkillId::Blizzard).duration, 9.8);
    close(s.skill(SkillId::Blizzard).tick_interval, 0.98);
}

#[test]
fn arcane_four_missiles_release_at_twelve_hundredths_and_prefer_bosses() {
    let mut s = fixture(SkillId::ArcaneMissiles);
    let ordinary = target(&mut s, Vec2::new(2.0, 0.0));
    let boss = s.add_boss(Vec2::new(20.0, 0.0), &elwynn_bosses()[0]);
    let mut hits = vec![];
    s.cast_skills(&mut hits);
    assert!(hits.is_empty());
    assert_eq!(s.projectiles.len(), 4);
    assert!(s
        .projectiles
        .iter()
        .all(|p| p.target == boss && p.target != ordinary));
    for (i, p) in s.projectiles.iter().enumerate() {
        close(p.remaining, 1.0 + i as f32 * 0.12);
    }
    let visual = s
        .events
        .iter()
        .filter_map(|e| match e {
            Event::MissileVisual {
                id,
                target,
                duration,
                ..
            } => Some((*id, *target, *duration)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        visual.len(),
        4,
        "all four original GO visuals dispatch on the cast tick"
    );
    for ((id, target, duration), p) in visual.iter().zip(&s.projectiles) {
        assert_eq!(*id, p.id);
        assert_eq!(*target, boss);
        close(*duration, 1.0);
    }
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(
                e,
                Event::Cast {
                    skill: SkillId::ArcaneMissiles,
                    ..
                }
            ))
            .count(),
        1
    );
    let mut releases = vec![0];
    let mut released = 1;
    let mut damage_ticks = Vec::new();
    s.events.clear();
    for tick in 1..=90 {
        let previous_hits = hits.len();
        s.tick_projectiles(&mut hits);
        damage_ticks.extend(std::iter::repeat_n(tick, hits.len() - previous_hits));
        let now = s.projectiles.iter().filter(|p| p.released).count();
        if now > released {
            releases.push(tick);
            released = now;
        }
        assert!(!s.drain_events().iter().any(|e| matches!(
            e,
            Event::Cast {
                skill: SkillId::ArcaneMissiles,
                ..
            }
        )));
    }
    assert_eq!(releases, vec![0, 8, 15, 22]);
    assert_eq!(hits.len(), 4);
    assert_eq!(
        damage_ticks,
        vec![61, 68, 75, 82],
        "visual dispatch cannot accelerate core damage"
    );
}

#[test]
fn cone_uses_hero_facing_and_excludes_flanks_and_targets_behind() {
    let mut s = fixture(SkillId::ConeOfCold);
    s.locomotion.facing = 0.0;
    let front = target(&mut s, Vec2::new(0.0, -8.0));
    target(&mut s, Vec2::new(0.0, 8.0));
    target(&mut s, Vec2::new(8.0, 0.0));
    let mut hits = vec![];
    s.cast_skills(&mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, front);
    s.locomotion.facing = std::f32::consts::PI;
    s.cooldowns[SkillId::ConeOfCold.index()] = 0.0;
    hits.clear();
    s.cast_skills(&mut hits);
    assert_eq!(hits.len(), 1);
    assert_ne!(hits[0].target, front);
}

#[test]
fn ice_barrier_identity_comes_from_real_cast_and_ends_at_the_actual_absorb_owner() {
    let mut s = fixture(SkillId::IceBarrier);
    let mut hits = vec![];
    let spell = SkillId::IceBarrier.definition().spell_id;
    // A proc pool blocks the original recast gate, but does not invent a class aura.
    s.hero_shield = 20.;
    s.cast_skills(&mut hits);
    assert_eq!(s.snapshot().hero.absorb_aura_spell_id, None);
    s.hero_shield = 0.;
    s.cast_skills(&mut hits);
    assert_eq!(s.snapshot().hero.absorb_aura_spell_id, Some(spell));
    let shield = s.hero_shield;
    s.receive_damage(shield + 1., 0);
    assert_eq!(s.snapshot().hero.absorb_aura_spell_id, None);
    s.hero_shield = 20.;
    assert_eq!(s.snapshot().hero.absorb_aura_spell_id, None);

    // The existing Dwarf named-owner rule replaces class absorb with Stoneform
    // while unrelated proc shield remains. No aggregate-zero heuristic can see it.
    let mut dwarf = fixture(SkillId::IceBarrier);
    dwarf.config.race_id = RaceId::Dwarf; // Config retains legacy class/race fixtures.
    dwarf.cast_skills(&mut hits);
    assert_eq!(dwarf.snapshot().hero.absorb_aura_spell_id, Some(spell));
    dwarf.hero_shield += 20.;
    dwarf.ticks = 30;
    dwarf.step_racial();
    assert!(dwarf.hero_shield > 20.);
    assert_eq!(dwarf.snapshot().hero.absorb_aura_spell_id, None);
}

#[test]
fn shield_absorbs_overflow_and_waits_for_its_existing_cooldown() {
    let mut s = fixture(SkillId::IceBarrier);
    let mut hits = vec![];
    s.cast_skills(&mut hits);
    let shield = s.hero_shield;
    let hp = s.hp;
    assert!(shield > 0.0);
    s.receive_damage(shield * 0.4, 0);
    close(s.hp, hp);
    close(s.hero_shield, shield * 0.6);
    s.receive_damage(shield * 0.6 + 10.0, 0);
    close(s.hero_shield, 0.0);
    close(s.hp, hp - 10.0);
    s.cast_skills(&mut hits);
    assert_eq!(s.hero_shield, 0.0);
    s.cooldowns[SkillId::IceBarrier.index()] = 0.0;
    s.cast_skills(&mut hits);
    close(s.hero_shield, shield);
    // Cooldown can finish under an intact shield; it does not refresh a damaged shield.
    s.hero_shield = shield * 0.5;
    s.cooldowns[SkillId::IceBarrier.index()] = 0.0;
    s.cast_skills(&mut hits);
    close(s.hero_shield, shield * 0.5);
    s.receive_damage(shield * 0.5, 0);
    s.cast_skills(&mut hits);
    close(s.hero_shield, shield);
}

#[test]
fn polymorph_boss_immunity_three_sheep_cap_and_explicit_egg_adapter_exclusion() {
    let mut s = fixture(SkillId::Polymorph);
    let boss = s.add_boss(Vec2::new(5.0, 0.0), &elwynn_bosses()[0]);
    let egg = s.add_enemy(
        Vec2::new(6.0, 0.0),
        &EnemyArchetype {
            id: 9600,
            ..EnemyArchetype::default()
        },
    );
    let rng = s.rng.0;
    for _ in 0..100 {
        s.try_polymorph(boss);
        s.try_polymorph(egg);
    }
    assert_eq!(s.rng.0, rng);
    let mut ids = vec![];
    for i in 0..4 {
        ids.push(target(&mut s, Vec2::new(i as f32, 0.0)));
    }
    for id in ids.iter().take(3) {
        for _ in 0..300 {
            s.cooldowns[SkillId::Polymorph.index()] = 0.0;
            s.try_polymorph(*id);
            if s.enemies
                .iter()
                .any(|e| e.id == *id && e.polymorph_until > 0)
            {
                break;
            }
        }
    }
    assert_eq!(
        s.enemies.iter().filter(|e| e.polymorph_until > 0).count(),
        3
    );
    s.cooldowns[SkillId::Polymorph.index()] = 0.0;
    let rng = s.rng.0;
    s.try_polymorph(ids[3]);
    assert_eq!(rng, s.rng.0);
    assert_eq!(
        s.enemies
            .iter()
            .find(|e| e.id == ids[3])
            .unwrap()
            .polymorph_until,
        0
    );
}

#[test]
fn polymorph_application_retains_identity_when_two_units_share_a_position() {
    let mut s = fixture(SkillId::Polymorph);
    let position = Vec2::new(2., 3.);
    let first = target(&mut s, position);
    let chosen = target(&mut s, position);
    for _ in 0..300 {
        s.cooldowns[SkillId::Polymorph.index()] = 0.;
        s.try_polymorph(chosen);
        if s.events
            .iter()
            .any(|event| matches!(event, Event::SpellApplied { target, .. } if *target==chosen))
        {
            break;
        }
    }
    assert_eq!(
        s.enemies
            .iter()
            .find(|enemy| enemy.id == first)
            .unwrap()
            .polymorph_until,
        0
    );
    assert!(
        s.enemies
            .iter()
            .find(|enemy| enemy.id == chosen)
            .unwrap()
            .polymorph_until
            > 0
    );
    let receipt = s.events.iter().position(|event|matches!(event, Event::SpellApplied { skill:SkillId::Polymorph,target,position:p } if *target==chosen && *p==position)).unwrap();
    assert!(matches!(
        s.events[receipt - 1],
        Event::Cast {
            skill: SkillId::Polymorph,
            ..
        }
    ));
}

#[test]
fn legendary_hand_of_justice_repeats_real_casts_with_one_shared_cooldown() {
    let mut s = fixture(SkillId::Fireball);
    target(&mut s, Vec2::new(0.0, -10.0));
    let hand = crate::JewelryId::ALL
        .into_iter()
        .find(|id| id.definition().key == "hoj")
        .unwrap();
    let revision = s
        .equipment
        .open_offer(crate::EquipmentSource::Cache, &[(hand, 4)])
        .unwrap()
        .revision;
    s.equipment.choose(0, revision).unwrap();
    let chance = s.bonuses().double_cast;
    assert!(chance > 0.0 && chance < 1.0);
    let cooldown = s.skill(SkillId::Fireball).cooldown;
    let mut repeated = 0;
    for _ in 0..128 {
        s.cooldowns[SkillId::Fireball.index()] = 0.0;
        let before = s.projectiles.len();
        s.cast_skills(&mut vec![]);
        let casts = s.projectiles.len() - before;
        assert!(
            (1..=2).contains(&casts),
            "repeat is one independent cast, not recursive"
        );
        repeated += usize::from(casts == 2);
        close(s.cooldowns[SkillId::Fireball.index()], cooldown);
        // Same-frame extra casts use the same original travel time; each has
        // its own projectile identity instead of extending the shared cooldown.
        let emitted = &s.projectiles[before..];
        for p in emitted {
            close(p.total, 10.0 / SkillId::Fireball.definition().speed);
            assert!(p.released);
        }
        if casts == 2 {
            assert_ne!(emitted[0].id, emitted[1].id);
        }
    }
    assert!(repeated > 0 && repeated < 128);
}

#[test]
fn polymorph_explosion_is_capped_and_does_not_recursively_pop_neighbors() {
    let mut s = fixture(SkillId::Polymorph);
    let ids = [
        target(&mut s, Vec2::new(0.0, 1.0)),
        target(&mut s, Vec2::new(1.0, 1.0)),
        target(&mut s, Vec2::new(30.0, 0.0)),
    ];
    for e in &mut s.enemies {
        e.polymorph_until = 600;
    }
    let hp = s.enemies[0].hp;
    s.events.clear();
    s.pop_polymorph(Vec2::new(0.0, 1.0), 10000.0);
    close(s.enemies[0].hp, hp - 161.0);
    close(s.enemies[1].hp, hp - 161.0);
    close(s.enemies[2].hp, hp);
    assert_eq!(s.enemies[0].polymorph_until, 0);
    assert_eq!(s.enemies[1].polymorph_until, 0);
    assert_eq!(s.enemies[2].polymorph_until, 600);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(
                e,
                Event::SpellBurst {
                    skill: SkillId::ArcaneExplosion,
                    ..
                }
            ))
            .count(),
        1
    );
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(
                e,
                Event::Hit {
                    skill: SkillId::Polymorph,
                    ..
                }
            ))
            .count(),
        2
    );
    assert!(ids
        .into_iter()
        .all(|id| s.enemies.iter().any(|e| e.id == id)));
}

fn equip_jewelry(s: &mut Simulation, key: &str, quality: u8) {
    let id = crate::JewelryId::from_key(key).unwrap();
    let revision = s
        .equipment
        .open_offer(crate::EquipmentSource::Cache, &[(id, quality)])
        .unwrap()
        .revision;
    s.equipment.choose(0, revision).unwrap();
}

#[test]
fn soulstone_returns_half_health_without_invulnerability_or_extra_charges() {
    let mut s = fixture(SkillId::Fireball);
    equip_jewelry(&mut s, "soulstone", 0);
    assert_eq!(s.equipment.revivals(), 1);
    s.receive_damage(10000.0, 0);
    close(s.hp, s.max_hp() * 0.5);
    assert_eq!(s.equipment.revivals(), 0);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::RevivalPulse { .. }))
            .count(),
        1
    );
    s.receive_damage(10.0, 0);
    close(s.hp, s.max_hp() * 0.5 - 10.0);
    s.receive_damage(10000.0, 0);
    assert_eq!(s.hp, 0.0);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::RevivalPulse { .. }))
            .count(),
        1
    );
}

#[test]
fn soulstone_pulse_uses_strict_twelve_yards_global_damage_and_no_critical_rng() {
    let mut s = fixture(SkillId::Polymorph);
    equip_jewelry(&mut s, "soulstone", 0);
    equip_jewelry(&mut s, "accuria", 0);
    s.level = 11;
    let inside = target(&mut s, Vec2::new(11.999, 0.0));
    let edge = target(&mut s, Vec2::new(12.0, 0.0));
    let outside = target(&mut s, Vec2::new(12.01, 0.0));
    for e in &mut s.enemies {
        e.hp = 10000.0;
        e.max_hp = 10000.0;
        e.radius = 4.0;
        e.polymorph_until = 600;
    }
    let damage = 200.0 * (1.3 + s.bonuses().damage);
    let rng = s.rng.0;
    s.receive_damage(10000.0, 0);
    assert_eq!(
        s.rng.0, rng,
        "noncritical pulse must not draw combat/proc RNG"
    );
    close(
        s.enemies.iter().find(|e| e.id == inside).unwrap().hp,
        10000.0 - damage,
    );
    for id in [edge, outside] {
        close(s.enemies.iter().find(|e| e.id == id).unwrap().hp, 10000.0);
    }
    close(s.damage_done as f32, damage);
    assert_eq!(s.enemies[0].polymorph_until, 0);
    assert!(!s.events.iter().any(|e| matches!(
        e,
        Event::Hit { .. } | Event::SpellBurst { .. } | Event::Cast { .. }
    )));
    let pulses: Vec<_> = s
        .events
        .iter()
        .filter_map(|e| match e {
            Event::RevivalPulse {
                position,
                radius,
                damage,
            } => Some((*position, *radius, *damage)),
            _ => None,
        })
        .collect();
    assert_eq!(pulses.len(), 1);
    close(pulses[0].1, 12.0);
    close(pulses[0].2, damage);
}

#[test]
fn soulstone_enemy_deaths_award_xp_gold_cache_gear_and_boss_progress_once() {
    let mut s = fixture(SkillId::Fireball);
    equip_jewelry(&mut s, "soulstone", 0);
    s.config.enemy_density = 150.0; // Source .6 * 2 gear probability guarantees the test drop.
    let normal = target(&mut s, Vec2::new(2.0, 0.0));
    let elite = target(&mut s, Vec2::new(4.0, 0.0));
    let boss = s.add_boss(Vec2::new(6.0, 0.0), &elwynn_bosses()[0]);
    s.bosses.push(BossProgress {
        id: BossId::Hogger,
        spawn_seconds: 180.0,
        spawned: true,
        defeated: false,
        entity_id: Some(boss),
        final_boss: false,
    });
    for e in &mut s.enemies {
        e.hp = 50.0;
        e.xp = if e.id == normal {
            10.0
        } else if e.id == elite {
            7.0
        } else {
            25.0
        };
        e.elite = e.id == elite;
    }
    s.receive_damage(10000.0, normal);
    assert!(s.enemies.is_empty());
    assert_eq!(s.kills, 3);
    assert!(s.bosses[0].defeated);
    close(s.gems.iter().map(|g| g.xp).sum(), 63.0);
    let loot = s.loot.snapshot();
    assert!(loot
        .pickups
        .iter()
        .any(|p| p.kind == LootKind::Gold && p.value == 60));
    assert!(loot
        .pickups
        .iter()
        .any(|p| p.kind == LootKind::Gold && p.value == 15));
    assert_eq!(
        loot.pickups
            .iter()
            .filter(|p| p.kind == LootKind::Cache)
            .count(),
        1
    );
    assert_eq!(
        s.gear
            .snapshot()
            .owned
            .iter()
            .map(|id| id.raw())
            .collect::<Vec<_>>(),
        vec![108000]
    );
    assert!(s.gear.snapshot().equipped.iter().all(Option::is_none));
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::EnemyDied { .. }))
            .count(),
        3
    );
    close(s.damage_done as f32, 600.0);
    s.receive_damage(1.0, 0);
    assert_eq!(s.kills, 3);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::GearGranted { .. }))
            .count(),
        1
    );
}

#[test]
fn soulstone_mid_attack_removals_preserve_remaining_actor_turns() {
    let mut s = fixture(SkillId::Fireball);
    equip_jewelry(&mut s, "soulstone", 0);
    let attacker = target(&mut s, Vec2::new(1.0, 0.0));
    let victim = target(&mut s, Vec2::new(2.0, 0.0));
    let survivor = target(&mut s, Vec2::new(15.0, 0.0));
    for e in &mut s.enemies {
        e.hp = if e.id == survivor { 10000.0 } else { 100.0 };
        e.damage = if e.id == attacker { 10.0 } else { 3.0 };
        e.attack_cd = 0.0;
        e.attack_range = 20.0;
    }
    s.hp = 1.0;
    s.move_enemies();
    assert_eq!(s.enemies.len(), 1);
    assert_eq!(s.enemies[0].id, survivor);
    close(s.hp, s.max_hp() * 0.5 - 3.0);
    let attacks: Vec<_> = s
        .events
        .iter()
        .filter_map(|e| match e {
            Event::EnemyAttack { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(attacks, vec![attacker, survivor]);
    assert!(!attacks.contains(&victim));
}
