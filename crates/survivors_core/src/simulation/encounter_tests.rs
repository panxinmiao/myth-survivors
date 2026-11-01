use super::*;

#[test]
fn original_xp_pickups_auto_pull_after_six_seconds_and_arrive_by_rule_deadline() {
    let mut sim = Simulation::with_config(
        3,
        Config {
            max_enemies: 0,
            bosses: vec![],
            ..Config::default()
        },
    );
    begin_stationary(&mut sim);
    sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    sim.drop_xp(Vec2::new(64.0, 0.0), 1.0);
    let born = sim.ticks;
    for _ in 0..360 {
        sim.step(FIXED_DT);
    }
    assert!(!sim.gems[0].pulled);
    sim.step(FIXED_DT);
    assert!(sim.gems[0].pulled);
    assert_eq!(sim.gems[0].arrival_tick, Some(born + 361 + 120));
    let deadline = sim.gems[0].arrival_tick.unwrap();
    sim.command(Command::TogglePause).unwrap();
    for _ in 0..100 {
        sim.step(0.25);
    }
    assert_eq!(sim.gems[0].arrival_tick, Some(deadline));
    sim.command(Command::TogglePause).unwrap();
    // Moving away cannot postpone the authoritative collection timestamp.
    sim.command(Command::Move(Vec2::new(-1.0, 0.0))).unwrap();
    while sim.ticks < deadline {
        sim.step(FIXED_DT);
    }
    assert!(sim.gems.is_empty());
    assert_eq!(sim.xp, 1.0); // round(1 * human 1.1), not fractional XP.
    assert_eq!(
        sim.drain_events()
            .iter()
            .filter(|e| matches!(e, Event::GemCollected { .. }))
            .count(),
        1
    );
}

#[test]
fn original_xp_merge_preserves_value_birth_and_nearest_unpulled_identity() {
    let mut sim = Simulation::new(4);
    for index in 0..45 {
        sim.drop_xp(Vec2::new(index as f32, 20.0), 1.0);
    }
    let nearest = sim.gems[32].id;
    sim.ticks = 200;
    sim.drop_xp(Vec2::new(32.1, 20.0), 7.0);
    assert_eq!(sim.gems.len(), 45);
    assert_eq!(sim.gems.iter().map(|g| g.xp).sum::<f32>(), 52.0);
    let merged = sim.gems.iter().find(|g| g.id == nearest).unwrap();
    assert_eq!(merged.xp, 8.0);
    assert_eq!(merged.spawned_tick, 0);
    assert_eq!(merged.position, Vec2::new(32.0, 20.0));
    sim.gems[0].pulled = true;
    sim.drop_xp(Vec2::ZERO, 2.0);
    assert_eq!(
        sim.gems.len(),
        46,
        "pulled XP does not occupy the 45 dormant slots"
    );
}

#[test]
fn original_actor_cap_includes_bosses_and_failed_budget_retains_only_selected_cost() {
    let mut sim = Simulation::new(5);
    assert_eq!(sim.actor_cap(), 50);
    sim.config.enemy_density = 200.0;
    assert_eq!(sim.actor_cap(), 100);
    sim.config.enemy_density = 500.0;
    assert_eq!(sim.actor_cap(), 120);
    sim.config.enemy_density = 100.0;
    sim.config.max_enemies = 2;
    sim.config.bosses.clear();
    sim.config.enemy_types = vec![EnemyArchetype {
        spawn_cost: 1.25,
        ..EnemyArchetype::default()
    }];
    let boss = elwynn_bosses().remove(0);
    sim.add_boss(Vec2::new(20.0, 0.0), &boss);
    sim.add_enemy(Vec2::new(25.0, 0.0), &sim.config.enemy_types[0].clone());
    let rng_before = sim.rng.0;
    sim.spawn_enemies();
    assert_eq!(
        sim.rng.0, rng_before,
        "sub-one budget never draws an enemy candidate"
    );
    sim.spawn_budget = 99.0;
    sim.spawn_enemies();
    assert_eq!(sim.enemies.len(), 2);
    assert_eq!(sim.spawn_budget, 1.25);
}

#[test]
fn fire_blast_cycles_a_single_target_with_staggered_unique_releases() {
    let mut sim = Simulation::with_config(
        7,
        Config {
            max_enemies: 0,
            bosses: vec![],
            ..Config::default()
        },
    );
    begin_stationary(&mut sim);
    sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    sim.skill_levels[SkillId::FireBlast.index()] = 1;
    sim.skill_target_count[SkillId::FireBlast.index()] = 3;
    sim.cooldowns = [1000.0; crate::SKILL_STORAGE_COUNT];
    sim.cooldowns[SkillId::FireBlast.index()] = 0.0;
    let id = sim.add_enemy(
        Vec2::new(10.0, 0.0),
        &EnemyArchetype {
            hp: 1e6,
            speed: 0.0,
            damage: 0.0,
            ..EnemyArchetype::default()
        },
    );
    sim.drain_events();
    let mut hits = Vec::new();
    sim.cast_skills(&mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, id);
    assert!(
        sim.snapshot().projectiles.is_empty(),
        "instant releases never render travelling missiles"
    );
    let mut release_ticks = vec![0];
    hits.clear();
    sim.tick_projectiles(&mut hits); // normal same-frame phase
    for tick in 1..=30 {
        hits.clear();
        sim.tick_projectiles(&mut hits);
        for hit in &hits {
            assert_eq!(hit.target, id);
            release_ticks.push(tick);
        }
    }
    assert_eq!(release_ticks, vec![0, 8, 15]);
    assert!(sim.projectiles.is_empty());
    assert_eq!(
        sim.events
            .iter()
            .filter(|event| matches!(
                event,
                Event::Cast {
                    skill: SkillId::FireBlast,
                    ..
                }
            ))
            .count(),
        3
    );
    sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    sim.skill_levels[SkillId::Fireball.index()] = 1;
    sim.skill_target_count[SkillId::Fireball.index()] = 3;
    sim.cooldowns = [1000.0; crate::SKILL_STORAGE_COUNT];
    sim.cooldowns[SkillId::Fireball.index()] = 0.0;
    sim.cast_skills(&mut hits);
    assert_eq!(
        sim.projectiles.len(),
        1,
        "projectile spells do not repeat a lone target"
    );
}

#[test]
fn original_circle_returns_past_130_to_126_and_is_optional_for_rectangular_fixtures() {
    let sim = Simulation::new(1);
    assert_eq!(
        sim.boundary_return(Vec2::new(129.0, 0.0)),
        Vec2::new(129.0, 0.0)
    );
    assert_eq!(
        sim.boundary_return(Vec2::new(131.0, 0.0)),
        Vec2::new(126.0, 0.0)
    );
    let diagonal = sim.boundary_return(Vec2::new(100.0, 100.0));
    assert!((diagonal.length() - 126.0).abs() < 0.0001);
    assert_eq!(diagonal.x, diagonal.z);
    let fixture = Simulation::with_config(
        1,
        Config {
            battlefield_radius: None,
            ..Config::default()
        },
    );
    assert_eq!(
        fixture.boundary_return(Vec2::new(131.0, 0.0)),
        Vec2::new(131.0, 0.0)
    );
}

#[test]
fn circular_return_near_real_elwynn_tree_uses_clear_support_and_can_move_again() {
    // Imported elwynntreecanopy01.mdx blocker 13948. At 37.1 degrees
    // the exact radius-126 target intersects its rounded capsule corner.
    let obstacle = Obstacle {
        center: Vec2::new(95.2235, 70.25301),
        half_size: Vec2::new(5.1721725, 5.840294),
    };
    let mut sim = Simulation::with_config(
        19,
        Config {
            obstacles: vec![obstacle],
            max_enemies: 0,
            bosses: vec![],
            ..Config::default()
        },
    );
    begin_stationary(&mut sim);
    let angle = 37.1_f32.to_radians();
    let radial = Vec2::new(angle.cos(), angle.sin());
    let unsafe_target = radial * 126.0;
    assert!(sim.blocked(unsafe_target, HERO_RADIUS));
    sim.position = radial * 129.99;
    assert!(!sim.blocked(sim.position, HERO_RADIUS));
    sim.command(Command::Move(radial)).unwrap();
    sim.step(FIXED_DT);
    let returned = sim.position;
    assert!(returned.length() <= 126.001);
    assert!(!sim.blocked(returned, HERO_RADIUS));
    assert!(returned.distance(unsafe_target) < 2.0);
    sim.command(Command::Move((returned - obstacle.center).normalized()))
        .unwrap();
    for _ in 0..10 {
        sim.step(FIXED_DT);
    }
    assert!(
        sim.position.distance(returned) > 0.5,
        "return cannot trap both movement axes"
    );
    assert!(!sim.blocked(sim.position, HERO_RADIUS));
}

fn begin_stationary(sim: &mut Simulation) {
    sim.command(Command::Start).unwrap();
    sim.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    sim.command(Command::Move(Vec2::ZERO)).unwrap();
}

#[test]
fn enemy_attack_receipt_distinguishes_melee_ranged_and_absorb_without_changing_settlement() {
    fn ready(ranged: bool, shield: f32) -> Simulation {
        let mut sim = Simulation::with_config(
            73,
            Config {
                max_enemies: 0,
                bosses: vec![],
                obstacles: vec![],
                zone_multiplier: 1.,
                run_multiplier: 1.,
                ..Config::default()
            },
        );
        begin_stationary(&mut sim);
        sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
        let spec = EnemyArchetype {
            damage: 8.,
            speed: 0.,
            attack_range: 2.,
            ranged: ranged.then_some(RangedAttack {
                spell_id: 133,
                range: 18.,
                cast_time: 0.2,
            }),
            ..EnemyArchetype::default()
        };
        sim.add_enemy(Vec2::new(if ranged { 12. } else { 1. }, 0.), &spec);
        sim.enemies[0].attack_cd = 0.;
        if ranged {
            sim.move_enemies();
            assert!(!sim
                .events
                .iter()
                .any(|event| matches!(event, Event::EnemyAttack { .. })));
            sim.ticks = sim.enemies[0].casting_until.unwrap();
        }
        sim.hero_shield = shield;
        sim.events.clear();
        sim
    }
    for (ranged, shield, damage, absorbed) in [
        (false, 0., 10., 0.),
        (true, 0., 10., 0.),
        (false, 4., 6., 4.),
        (false, 30., 0., 10.),
    ] {
        let mut actual = ready(ranged, shield);
        let mut control = ready(ranged, shield);
        let hp = actual.hp;
        let rng = actual.rng.0;
        let source = control.enemies[0].id;
        // The old settlement sequence is the independent control. No new
        // outcome publisher may move reflection, apply damage twice or roll RNG.
        let incoming = control.enemies[0].damage * control.enemy_damage_multiplier(source);
        control.amulet_melee_reflect(source, incoming);
        let expected = control.receive_damage(incoming, source);
        actual.move_enemies();
        let (kind, outcome) = actual
            .events
            .iter()
            .find_map(|event| match event {
                Event::EnemyAttackResolved {
                    id, kind, outcome, ..
                } if *id == source => Some((*kind, *outcome)),
                _ => None,
            })
            .expect("the actual completed attack must publish its settled result");
        assert_eq!(
            kind,
            if ranged {
                EnemyAttackKind::Ranged { spell_id: 133 }
            } else {
                EnemyAttackKind::Melee
            }
        );
        assert_eq!(
            outcome,
            DamageTakenOutcome {
                damage,
                absorbed,
                immune: false
            }
        );
        assert_eq!(outcome, expected);
        assert_eq!(actual.hp, hp - damage);
        assert_eq!(
            (
                actual.hp,
                actual.hero_shield,
                actual.damage_taken,
                actual.rng.0
            ),
            (
                control.hp,
                control.hero_shield,
                control.damage_taken,
                control.rng.0
            )
        );
        assert_eq!(actual.rng.0, rng);
        let attack = actual
            .events
            .iter()
            .position(|event| matches!(event, Event::EnemyAttack { .. }))
            .unwrap();
        let hurt = actual
            .events
            .iter()
            .position(|event| matches!(event, Event::HeroHurt { .. }))
            .unwrap();
        let resolved = actual
            .events
            .iter()
            .position(|event| matches!(event, Event::EnemyAttackResolved { .. }))
            .unwrap();
        assert!(attack < hurt && hurt < resolved);
        let Event::EnemyAttackResolved {
            hurt_event_back, ..
        } = actual.events[resolved]
        else {
            unreachable!()
        };
        assert_eq!(
            hurt_event_back,
            Some((resolved - hurt) as u32),
            "receipt names this exact receive_damage journal write"
        );
    }
}

fn clock_config() -> Config {
    let mut config = Config {
        max_enemies: 0,
        obstacles: vec![],
        ..Config::default()
    };
    for boss in &mut config.bosses {
        boss.damage = 0.0;
        boss.speed = 0.0;
    }
    config
}

#[test]
fn complete_original_timeline_uses_exact_ticks_and_final_death_can_leave_earlier_bosses_alive() {
    let mut sim = Simulation::with_config(42, clock_config());
    begin_stationary(&mut sim);
    sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    let mut spawns = Vec::new();
    for tick in 1..=960 * 60 {
        sim.step(FIXED_DT);
        for event in sim.drain_events() {
            if let Event::BossSpawned { boss_id, id } = event {
                spawns.push((tick, boss_id, id));
            }
        }
        if tick == 180 * 60 - 1 {
            sim.command(Command::TogglePause).unwrap();
            let frozen = sim.snapshot();
            for _ in 0..100 {
                sim.step(0.25);
            }
            assert_eq!(sim.snapshot(), frozen);
            sim.command(Command::TogglePause).unwrap();
        }
    }
    assert_eq!(sim.elapsed(), 960.0, "no elapsed float accumulation drift");
    assert_eq!(
        spawns
            .iter()
            .map(|&(tick, id, _)| (tick, id))
            .collect::<Vec<_>>(),
        vec![
            (180 * 60, BossId::Hogger),
            (360 * 60, BossId::MotherFang),
            (540 * 60, BossId::RhahkZor),
            (720 * 60, BossId::MrSmite),
            (960 * 60, BossId::EdwinVanCleef),
        ]
    );
    assert_eq!(
        sim.enemies.iter().filter(|enemy| enemy.boss).count(),
        5,
        "bosses coexist and ignore the ordinary actor cap; Mother may also have egg sacs"
    );
    assert_eq!(
        sim.phase,
        Phase::Playing,
        "16 minutes only spawns the final boss"
    );
    assert!(sim.bosses.iter().all(|boss| boss.spawned && !boss.defeated));
    for _ in 0..120 {
        sim.step(FIXED_DT);
    }
    assert!(!sim
        .drain_events()
        .iter()
        .any(|event| matches!(event, Event::BossSpawned { .. })));
    assert_eq!(sim.elapsed(), 962.0);
    let final_id = sim.bosses.last().unwrap().entity_id.unwrap();
    let lethal = Hit {
        attack_id: None,
        target: final_id,
        skill: SkillId::Fireball,
        damage: 1e8,
        critical: false,
    };
    sim.apply_hit(lethal);
    sim.apply_hit(lethal);
    sim.step(FIXED_DT);
    assert_eq!(sim.phase, Phase::Won);
    assert_eq!(sim.enemies.iter().filter(|enemy| enemy.boss).count(), 4);
    assert_eq!(sim.result.as_ref().unwrap().bosses_defeated, 1);
    let events = sim.drain_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                Event::EnemyDied {
                    boss_id: Some(BossId::EdwinVanCleef),
                    ..
                }
            ))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::RunEnded { won: true }))
            .count(),
        1
    );
    let old_id = sim.next_id;
    sim.command(Command::Restart).unwrap();
    assert_eq!(sim.elapsed(), 0.0);
    assert!(sim.waiting_for_movement && sim.enemies.is_empty());
    assert!(sim
        .bosses
        .iter()
        .all(|boss| !boss.spawned && !boss.defeated && boss.entity_id.is_none()));
    assert!(sim.next_id >= old_id);
    assert_eq!(sim.next_elite_tick, 240 * 60);
    assert_eq!(sim.spawn_budget, 0.0);
}

#[test]
fn full_sixteen_minute_clock_replays_at_thirty_and_sixty_hz() {
    let mut a = Simulation::with_config(19, clock_config());
    let mut b = Simulation::with_config(19, clock_config());
    for sim in [&mut a, &mut b] {
        begin_stationary(sim);
        sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    }
    for _ in 0..960 * 30 {
        a.step(FIXED_DT);
        a.step(FIXED_DT);
        b.step(FIXED_DT * 2.0);
        a.drain_events();
        b.drain_events();
    }
    assert_eq!(a.elapsed(), 960.0);
    assert_eq!(a.snapshot(), b.snapshot());
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn extracted_enemy_scaling_and_intro_gates_are_applied_at_spawn() {
    let mut sim = Simulation::new(7);
    let kobold = elwynn_enemies().remove(0);
    sim.add_enemy(Vec2::new(12.0, 0.0), &kobold);
    assert!((sim.enemies[0].max_hp - 97.416).abs() < 0.001);
    assert!((sim.enemies[0].speed - 5.25).abs() < 0.001);
    let hogger = elwynn_bosses().remove(0);
    sim.add_boss(Vec2::new(15.0, 0.0), &hogger);
    assert!((sim.enemies[1].max_hp - 16974.0).abs() < 0.01);
    assert_eq!(sim.enemies[1].attack_interval, 2.0);
    sim.ticks = 30 * 60 - 1;
    for _ in 0..50 {
        assert_eq!(
            sim.choose_enemy(sim.elapsed() / 60.0, false).unwrap().id,
            600
        );
    }
    sim.ticks = 30 * 60;
    let ids: Vec<_> = (0..100)
        .map(|_| sim.choose_enemy(0.5, false).unwrap().id)
        .collect();
    assert!(ids.contains(&600) && ids.contains(&601));
    assert!(ids.iter().all(|id| *id == 600 || *id == 601));
    sim.ticks = 209 * 60;
    assert!(sim.choose_enemy(sim.elapsed() / 60.0, true).is_none());
    sim.ticks = 210 * 60;
    assert_eq!(sim.choose_enemy(3.5, true).unwrap().id, 609);
}

#[test]
fn extracted_traits_have_real_effects_and_legendary_applies_two_rank_steps_once() {
    let mut sim = Simulation::new(5);
    begin_stationary(&mut sim);
    let id = SkillId::Fireball;
    let choice = sim.describe_traits(
        UpgradeKind::Skill(id),
        UpgradeRarity::Legendary,
        &[UpgradeTrait::Damage, UpgradeTrait::Targets],
    );
    assert_eq!((choice.current_level, choice.next_level), (1, 3));
    assert_eq!(choice.trait_effects.len(), 2);
    let preview = choice.preview.clone().unwrap();
    assert_eq!(preview.target_count, 3);
    let expected_damage = 50.5 * 1.4 * 1.65 * 1.04 * (1.0 + 0.04 / 1.125);
    assert!((preview.damage - expected_damage).abs() < 0.0001);
    sim.phase = Phase::LevelUp;
    sim.offer_revision = 17;
    sim.offer = Some(UpgradeOffer {
        revision: 17,
        choices: vec![choice],
    });
    sim.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: 17,
    })
    .unwrap();
    assert_eq!(sim.skill(id).level, 3);
    assert_eq!(sim.skill(id).target_count, preview.target_count);
    assert_eq!(sim.skill(id).damage, preview.damage);
    let hash = sim.state_hash();
    assert!(sim
        .command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: 17
        })
        .is_err());
    assert_eq!(sim.state_hash(), hash);
    sim.skill_levels[id.index()] = 40;
    sim.roll_offer();
    assert!(sim
        .offer
        .as_ref()
        .unwrap()
        .choices
        .iter()
        .all(|choice| choice.kind != UpgradeKind::Heal));
    let rare_new =
        sim.describe_with_rarity(UpgradeKind::Skill(SkillId::Frostbolt), UpgradeRarity::Rare);
    assert!((rare_new.preview.as_ref().unwrap().damage - 36.5 * 1.4 * 1.25).abs() < 0.0001);
    assert!(rare_new.trait_effects.is_empty());
}

#[test]
fn original_player_level_gain_restores_health_and_regeneration_stops_when_paused() {
    let mut sim = Simulation::with_config(
        17,
        Config {
            max_enemies: 0,
            bosses: vec![],
            ..Config::default()
        },
    );
    begin_stationary(&mut sim);
    sim.hp = 100.0;
    for _ in 0..15 {
        sim.step(FIXED_DT);
    }
    assert!((sim.hp - 100.2).abs() < 0.001);
    sim.command(Command::TogglePause).unwrap();
    let hp = sim.hp;
    sim.step(0.25);
    assert_eq!(sim.hp, hp);
    sim.command(Command::TogglePause).unwrap();
    sim.gems.push(Gem {
        id: 900,
        position: sim.position,
        xp: 5.0 / (sim.config.xp_rate * (1.0 + sim.bonuses().experience)),
        pulled: true,
        spawned_tick: 0,
        arrival_tick: Some(0),
    });
    sim.step(FIXED_DT);
    assert_eq!(sim.level, 2);
    assert_eq!(sim.max_hp(), 224.0);
    assert!((sim.hp - (100.2 + 0.8 / 60.0 + 224.0 * 0.2)).abs() < 0.001);
    assert!((sim.skill(SkillId::Fireball).damage - 50.5 * 1.4 * 1.03).abs() < 0.001);
}

#[test]
fn ranged_enemy_cast_uses_the_rule_clock_and_leaving_range_prevents_release_damage() {
    let mut sim = Simulation::with_config(
        17,
        Config {
            max_enemies: 0,
            bosses: vec![],
            ..Config::default()
        },
    );
    begin_stationary(&mut sim);
    sim.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    let spec = EnemyArchetype {
        attack_interval: 0.4,
        speed: 0.0,
        ranged: Some(RangedAttack {
            spell_id: 133,
            range: 18.0,
            cast_time: 0.2,
        }),
        ..EnemyArchetype::default()
    };
    sim.add_enemy(Vec2::new(12.0, 0.0), &spec);
    for _ in 0..15 {
        sim.step(FIXED_DT);
    }
    assert!(sim.snapshot().enemies[0].casting.is_some());
    let readied = sim.snapshot();
    sim.command(Command::TogglePause).unwrap();
    for _ in 0..20 {
        sim.step(0.25);
    }
    assert_eq!(sim.snapshot().enemies, readied.enemies);
    sim.command(Command::TogglePause).unwrap();
    sim.position = Vec2::new(-20.0, 0.0);
    sim.drain_events();
    for _ in 0..20 {
        sim.step(FIXED_DT);
    }
    assert!(!sim
        .drain_events()
        .iter()
        .any(|event| matches!(event, Event::EnemyAttack { .. })));
    sim.position = Vec2::ZERO;
    for _ in 0..40 {
        sim.step(FIXED_DT);
    }
    assert!(sim
        .drain_events()
        .iter()
        .any(|event| matches!(event, Event::EnemyAttack { .. })));
}
