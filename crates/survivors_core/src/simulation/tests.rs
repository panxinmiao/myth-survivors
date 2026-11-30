use super::*;

fn test_boss(spawn_seconds: f32, hp: f32) -> BossEncounter {
    BossEncounter {
        spawn_seconds,
        hp,
        speed: 0.0,
        damage: 0.0,
        final_boss: true,
        ..elwynn_bosses().remove(0)
    }
}

fn empty_config() -> Config {
    Config {
        max_enemies: 0,
        bosses: vec![],
        victory_seconds: 20_000.0,
        obstacles: vec![],
        ..Config::default()
    }
}

/// These floor-query fixtures used clockwise X/Z faces, since the old height
/// sampler ignored winding. Publish their intended upward faces to the mover.
fn with_body_floor(mut config: Config) -> Config {
    use menilla_movement::{BodyAudience, BodyGeometry, BodyMesh, BodyShape};
    config.body_geometry = Arc::new(BodyGeometry {
        liquids: Default::default(),
        meshes: vec![BodyMesh {
            source_id: 0,
            audience: BodyAudience::Terrain,
            shape: BodyShape::Triangles(Arc::new(
                config
                    .ground_triangles
                    .iter()
                    .map(|t| [t[0], t[2], t[1]])
                    .collect(),
            )),
        }],
        resident: true,
        resident_bounds: None,
        terrain_tiles: None,
        world_origin_wow: [0.; 2],
    });
    config
}

fn with_box_obstacles(mut config: Config) -> Config {
    use menilla_movement::{BodyAudience, BodyMesh, BodyShape};
    let geometry = Arc::make_mut(&mut config.body_geometry);
    for obstacle in &config.obstacles {
        let x = [
            obstacle.center.x - obstacle.half_size.x,
            obstacle.center.x + obstacle.half_size.x,
        ];
        let z = [
            obstacle.center.z - obstacle.half_size.z,
            obstacle.center.z + obstacle.half_size.z,
        ];
        geometry.meshes.push(BodyMesh {
            source_id: geometry.meshes.len() as u64,
            audience: BodyAudience::M2,
            shape: BodyShape::ConvexHull(Arc::new(
                x.into_iter()
                    .flat_map(|x| {
                        [0., 10.]
                            .into_iter()
                            .flat_map(move |y| z.into_iter().map(move |z| [x, y, z]))
                    })
                    .collect(),
            )),
        });
    }
    config
}

fn capsule_support(sim: &Simulation) -> menilla_movement::collision::BodyHit {
    use menilla_movement::{mover, Vec3};
    let center = Vec3::new(
        sim.position.x,
        sim.feet_y + mover::CAPSULE_HEIGHT * 0.5,
        sim.position.z,
    );
    let hit = sim
        .body_world
        .cast_mover(
            &sim.capsule,
            center,
            Vec3::NEG_Y * mover::GROUND_PROBE,
            mover::SKIN_WIDTH,
        )
        .expect("the settled capsule must have actual geometric support");
    assert!(hit.face_normal.y >= mover::GROUND_COS);
    assert_eq!(
        hit.distance, 0.,
        "the capsule must rest within source skin, not hover above its floor"
    );
    hit
}

#[test]
fn pitch_handoff_survives_subfixed_input_then_consumes_once_and_pause_cancels() {
    use menilla_movement::swim::Control;
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::SwimControl(Control {
        mouse_pitch: Some(0.7),
        right_mouse: true,
        ..Default::default()
    }))
    .unwrap();
    s.step(FIXED_DT * 0.25);
    assert_eq!(s.mover.mover_pitch, 0.);
    s.command(Command::SwimControl(Control {
        right_mouse: true,
        ..Default::default()
    }))
    .unwrap();
    s.step(FIXED_DT * 0.75);
    assert_eq!(s.mover.mover_pitch, 0.7);
    assert_eq!(s.swim_control.mouse_pitch, None);
    // A later independent writer must not be overwritten by a held mouse.
    s.mover.mover_pitch = -0.25;
    s.command(Command::SwimControl(Control::default())).unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.mover.mover_pitch, -0.25);
    for pitch in [0.4, 0.6] {
        s.command(Command::SwimControl(Control {
            mouse_pitch: Some(pitch),
            ..Default::default()
        }))
        .unwrap();
    }
    s.step(FIXED_DT);
    assert_eq!(s.mover.mover_pitch, 0.6);
    s.command(Command::SwimControl(Control {
        mouse_pitch: Some(1.1),
        ..Default::default()
    }))
    .unwrap();
    s.command(Command::CancelPitchHandoff).unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.mover.mover_pitch, 0.6);
    s.command(Command::SwimControl(Control {
        mouse_pitch: Some(1.1),
        ..Default::default()
    }))
    .unwrap();
    s.command(Command::TogglePause).unwrap();
    s.command(Command::TogglePause).unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.mover.mover_pitch, 0.6);
    assert_eq!(s.swim_control.mouse_pitch, None);
}

#[test]
fn ordinary_npc_level_is_captured_at_spawn_and_survives_player_level_changes() {
    let mut s = Simulation::with_config(42, empty_config());
    let spec = s.config.enemy_types[0].clone();
    s.level = 7;
    let first = s.add_enemy(Vec2::ZERO, &spec);
    s.level = 9;
    let second = s.add_enemy(Vec2::new(3., 0.), &spec);
    let snapshot = s.snapshot();
    assert_eq!(snapshot.hero.level, 9);
    assert_eq!(
        snapshot
            .enemies
            .iter()
            .find(|e| e.id == first)
            .unwrap()
            .level,
        7
    );
    assert_eq!(
        snapshot
            .enemies
            .iter()
            .find(|e| e.id == second)
            .unwrap()
            .level,
        9
    );
}

#[test]
fn extracted_spell_and_xp_reference_points_are_preserved() {
    assert_eq!(xp_to_next(1), 5.0);
    assert_eq!(xp_to_next(2), 9.0);
    assert_eq!(xp_to_next(20), 207.0);
    assert_eq!(xp_to_next(40), 693.0);
    let mut s = Simulation::new(42);
    s.skill_levels = [0; crate::SKILL_STORAGE_COUNT];
    for (skill, rank) in [
        (SkillId::Frostbolt, 2),
        (SkillId::FrostNova, 3),
        (SkillId::Blizzard, 4),
        (SkillId::Fireball, 1),
    ] {
        s.skill_levels[skill.index()] = rank;
    }
    assert!((s.skill(SkillId::Frostbolt).damage - 51.1).abs() < 1e-5);
    assert!((s.skill(SkillId::Frostbolt).cooldown - 2.1).abs() < 1e-5);
    assert!((s.skill(SkillId::FrostNova).radius - 10.0).abs() < 1e-5);
    assert!((s.skill(SkillId::Blizzard).duration - 9.8).abs() < 1e-5);
}

#[test]
fn same_seed_and_input_replay_identically_and_render_events_do_not_change_rules() {
    let mut a = Simulation::new(0x1234);
    let mut b = Simulation::new(0x1234);
    a.command(Command::Start).unwrap();
    a.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    a.command(Command::Move(Vec2::ZERO)).unwrap();
    b.command(Command::Start).unwrap();
    b.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    b.command(Command::Move(Vec2::ZERO)).unwrap();
    for frame in 0..3600 {
        for s in [&mut a, &mut b] {
            if s.phase == Phase::LevelUp {
                let offer = s.offer.as_ref().unwrap();
                s.command(Command::ChooseUpgrade {
                    index: frame % offer.choices.len(),
                    offer_revision: offer.revision,
                })
                .unwrap();
            }
            let t = frame as f32 * FIXED_DT;
            s.command(Command::Move(Vec2::new(t.cos(), t.sin())))
                .unwrap();
            s.step(FIXED_DT);
        }
        a.drain_events();
        assert_eq!(a.state_hash(), b.state_hash(), "frame {frame}");
        if frame % 120 == 0 {
            assert_eq!(a.snapshot(), b.snapshot());
        }
    }
}

#[test]
fn upgrade_pauses_time_and_stale_or_duplicate_commands_cannot_apply_twice() {
    let mut s = Simulation::with_config(7, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.gems.push(Gem {
        id: 99,
        position: Vec2::ZERO,
        xp: 20.0,
        pulled: true,
        spawned_tick: 0,
        arrival_tick: Some(0),
    });
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::LevelUp);
    assert_eq!(s.level, 3);
    let frozen = s.snapshot();
    for _ in 0..300 {
        s.step(0.25);
    }
    assert_eq!(s.snapshot(), frozen);
    let revision = s.offer.as_ref().unwrap().revision;
    let before = s.state_hash();
    assert_eq!(
        s.command(Command::ChooseUpgrade {
            index: 99,
            offer_revision: revision
        }),
        Err(CommandError::InvalidChoice)
    );
    assert_eq!(s.state_hash(), before);
    s.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: revision,
    })
    .unwrap();
    assert_eq!(
        s.phase,
        Phase::LevelUp,
        "second banked level still requires a pick"
    );
    let after = s.state_hash();
    assert_eq!(
        s.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: revision
        }),
        Err(CommandError::StaleOffer)
    );
    assert_eq!(s.state_hash(), after);
    let revision = s.offer.as_ref().unwrap().revision;
    s.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: revision,
    })
    .unwrap();
    assert_eq!(s.phase, Phase::Playing);
    let elapsed = s.elapsed();
    s.step(FIXED_DT);
    assert!(
        (s.elapsed() - elapsed - FIXED_DT).abs() < 1e-6,
        "no accumulated level-up time"
    );
}

#[test]
fn pause_discards_time_and_invalid_input_is_rejected_without_mutation() {
    let mut s = Simulation::with_config(7, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.step(0.1);
    s.command(Command::TogglePause).unwrap();
    let paused = s.snapshot();
    for _ in 0..100 {
        s.step(0.25);
    }
    assert_eq!(s.snapshot(), paused);
    let hash = s.state_hash();
    assert_eq!(
        s.command(Command::Move(Vec2::new(f32::NAN, 0.0))),
        Err(CommandError::InvalidMovement)
    );
    assert_eq!(hash, s.state_hash());
    s.command(Command::TogglePause).unwrap();
    s.step(FIXED_DT);
    assert!((s.elapsed() - paused.elapsed - FIXED_DT).abs() < 1e-6);
    assert_eq!(
        s.position, paused.hero.position,
        "pause releases held movement"
    );
}

#[test]
fn due_projectiles_hit_once_and_death_drops_once_even_with_duplicate_targets() {
    let mut s = Simulation::with_config(3, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.cooldowns = [999.0; crate::SKILL_STORAGE_COUNT];
    let id = s.add_enemy(Vec2::new(10.0, 0.0), &EnemyArchetype::default());
    s.enemies[0].hp = 1.0;
    for serial in 100..102 {
        s.projectiles.push(Projectile {
            caster: ProjectileCaster::Hero,
            released: true,
            id: serial,
            skill: SkillId::Frostbolt,
            radius: 0.0,
            target: id,
            origin: Vec2::ZERO,
            target_position: Vec2::new(10.0, 0.0),
            remaining: FIXED_DT * 2.0,
            total: FIXED_DT * 2.0,
            damage: 12.0,
            critical: false,
        });
    }
    s.drain_events();
    s.step(FIXED_DT);
    assert_eq!(s.kills, 0, "travel time is gameplay, not a visual callback");
    s.step(FIXED_DT);
    assert_eq!(s.kills, 1);
    assert_eq!(s.damage_done, 12.0);
    assert_eq!(s.gems.len(), 1);
    assert_eq!(
        s.drain_events()
            .iter()
            .filter(|e| matches!(e, Event::EnemyDied { .. }))
            .count(),
        1
    );
    for _ in 0..30 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.kills, 1);
    assert!(s.projectiles.is_empty());
}

#[test]
fn victory_requires_final_boss_death_and_the_clock_alone_cannot_win() {
    let config = Config {
        victory_seconds: 0.5,
        bosses: vec![test_boss(0.1, 1.0)],
        spawn_radius: 2.0,

        max_enemies: 0,
        obstacles: vec![],
        ..Config::default()
    };
    let mut s = Simulation::with_config(3, config);
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    for _ in 0..120 {
        if let Some(offer) = s.offer.as_ref() {
            s.command(Command::ChooseUpgrade {
                index: 0,
                offer_revision: offer.revision,
            })
            .unwrap();
        }
        s.step(FIXED_DT);
    }
    assert_eq!(s.phase, Phase::Won);
    let result = s.result.as_ref().unwrap();
    assert!(result.won && result.boss_defeated);
    assert!(result.elapsed >= 0.1 && result.elapsed < 0.5);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::RunEnded { .. }))
            .count(),
        1
    );

    let mut held = Simulation::with_config(
        3,
        Config {
            victory_seconds: 0.25,
            bosses: vec![test_boss(0.1, 1e9)],
            spawn_radius: 2.0,

            max_enemies: 0,
            ..empty_config()
        },
    );
    held.command(Command::Start).unwrap();
    held.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    held.command(Command::Move(Vec2::ZERO)).unwrap();
    for _ in 0..60 {
        held.step(FIXED_DT);
    }
    assert_eq!(
        held.phase,
        Phase::Playing,
        "the bell alone must not bypass a living boss"
    );
    let target = held.enemies[0].id;
    held.apply_hit(Hit {
        attack_id: None,
        target,
        skill: SkillId::Frostbolt,
        damage: 1e10,
        critical: false,
    });
    held.step(FIXED_DT);
    assert_eq!(held.phase, Phase::Won);
}

#[test]
fn normal_damage_can_lose_and_restart_resets_the_run_without_reusing_ids() {
    let config = Config {
        hero_hp: 1.0,
        enemy_types: vec![EnemyArchetype {
            hp: 1e8,
            damage: 100.0,
            speed: 0.0,
            ..EnemyArchetype::default()
        }],
        spawn_radius: 1.0,
        max_enemies: 1,
        obstacles: vec![],
        ..Config::default()
    };
    let mut s = Simulation::with_config(11, config);
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    let first_run = s.run_id;
    for _ in 0..180 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.phase, Phase::Lost);
    assert_eq!(s.hp, 0.0);
    let used_id = s.next_id;
    let stale_offer = s.offer_revision;
    s.command(Command::Restart).unwrap();
    assert_eq!(s.run_id, first_run + 1);
    assert_eq!(s.phase, Phase::Playing);
    assert_eq!(s.hp, 1.0);
    assert_eq!(s.level, 1);
    assert_eq!(s.kills, 0);
    assert_eq!(s.elapsed(), 0.0);
    assert!(
        s.enemies.is_empty() && s.gems.is_empty() && s.projectiles.is_empty() && s.areas.is_empty()
    );
    assert!(s.result.is_none());
    assert!(s.next_id >= used_id);
    assert_eq!(
        s.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: stale_offer
        }),
        Err(CommandError::StaleOffer)
    );
}

#[test]
fn movement_is_normalized_and_respects_boundaries_and_solid_obstacles() {
    let mut config = empty_config();
    config.arena_half_size = 8.0;
    config.obstacles.push(Obstacle {
        center: Vec2::new(3.0, 0.0),
        half_size: Vec2::new(1.0, 2.0),
    });
    let mut s = Simulation::with_config(1, with_box_obstacles(config));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(100.0, 0.0))).unwrap();
    for _ in 0..120 {
        s.step(FIXED_DT);
    }
    assert!(
        (2. - s.position.x) >= menilla_movement::mover::CAPSULE_RADIUS
            && (2. - s.position.x)
                <= menilla_movement::mover::CAPSULE_RADIUS + menilla_movement::mover::SKIN_WIDTH,
        "solid wall must stop hero: {:?}",
        s.position
    );
    s.command(Command::Move(Vec2::new(-1.0, -1.0))).unwrap();
    let before = s.position;
    s.step(FIXED_DT);
    assert!((s.position.distance(before) - s.hero_speed() * FIXED_DT).abs() < 1e-5);
    for _ in 0..1000 {
        s.step(FIXED_DT);
    }
    assert!(s.position.x >= -7.5001 && s.position.z >= -7.5001);
}

#[test]
fn fixed_steps_are_equivalent_across_two_normal_frame_rates() {
    let mut a = Simulation::with_config(1, empty_config());
    let mut b = Simulation::with_config(1, empty_config());
    a.command(Command::Start).unwrap();
    a.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    a.command(Command::Move(Vec2::ZERO)).unwrap();
    b.command(Command::Start).unwrap();
    b.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    b.command(Command::Move(Vec2::ZERO)).unwrap();
    a.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    b.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    for _ in 0..60 {
        a.step(FIXED_DT);
    }
    for _ in 0..30 {
        b.step(FIXED_DT * 2.0);
    }
    assert_eq!(a.snapshot(), b.snapshot());
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn level_spawn_is_authoritative_and_restored_on_restart() {
    let mut config = empty_config();
    config.start_position = Vec2::new(-14.0, -18.0);
    let mut simulation = Simulation::with_config(42, config.clone());
    assert_eq!(simulation.snapshot().hero.position, config.start_position);
    simulation.command(Command::Start).unwrap();
    simulation
        .command(Command::Move(Vec2::new(1.0, 0.0)))
        .unwrap();
    simulation.command(Command::Move(Vec2::ZERO)).unwrap();
    simulation
        .command(Command::Move(Vec2::new(1.0, 0.0)))
        .unwrap();
    simulation.step(0.2);
    assert_ne!(simulation.snapshot().hero.position, config.start_position);
    simulation.command(Command::Restart).unwrap();
    assert_eq!(simulation.snapshot().hero.position, config.start_position);
    config.start_position.x = f32::NAN;
    let sanitized = Simulation::with_config(42, config);
    assert_eq!(sanitized.snapshot().hero.position, Vec2::ZERO);
}

#[test]
fn source_jump_arc_has_correct_apex_landing_and_single_edges() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.drain_events();
    s.command(Command::Jump).unwrap();
    assert!(
        !s.snapshot().hero.jump.airborne,
        "a press waits for the fixed tick"
    );
    let mut peak = 0.0_f32;
    for tick in 1..=50 {
        s.step(FIXED_DT);
        let jump = s.snapshot().hero.jump;
        if tick < 50 {
            let t = tick as f32 * FIXED_DT;
            let exact = JUMP_SPEED * t - 0.5 * GRAVITY * t * t;
            assert!((jump.height - exact).abs() < 2e-5, "tick {tick}");
            assert!(jump.airborne);
        }
        peak = peak.max(jump.height);
    }
    assert!((peak - JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY)).abs() < 0.001);
    assert!(!s.jump.airborne);
    assert_eq!(s.jump.height, 0.0);
    assert_eq!(s.jump.vertical_speed, 0.0);
    assert_eq!(s.jump.sequence, 1);
    let events = s.drain_events();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Jumped { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Landed { .. }))
            .count(),
        1
    );
}

#[test]
fn moving_jump_keeps_world_momentum_through_key_release_turn_and_pause() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..10 {
        s.step(FIXED_DT);
    }
    s.command(Command::Move(Vec2::new(-1., 0.))).unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.jump.horizontal_velocity, Vec2::new(7.0, 0.));
    s.command(Command::TogglePause).unwrap();
    let paused = s.snapshot();
    for _ in 0..20 {
        s.step(0.25);
    }
    assert_eq!(paused, s.snapshot());
    s.command(Command::TogglePause).unwrap();
    assert_eq!(s.movement, Vec2::ZERO);
    let x = s.position.x;
    s.step(FIXED_DT);
    assert!((s.position.x - x - 7.0 * FIXED_DT).abs() < 1e-5);
    assert!(s.jump.airborne);
}

#[test]
fn a_standing_jump_accepts_only_one_walk_speed_air_nudge() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..8 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.position, Vec2::ZERO);
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.step(FIXED_DT);
    let expected = Vec2::new(2.5, 0.);
    assert_eq!(s.jump.horizontal_velocity, expected);
    s.command(Command::Move(Vec2::new(0., 1.))).unwrap();
    for _ in 0..10 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.jump.horizontal_velocity, expected);
    assert_eq!(s.position.z, 0.);
    assert!(s.position.x > 0.);
}

#[test]
fn jump_presses_cannot_double_jump_or_buffer_through_a_pause() {
    let mut s = Simulation::with_config(42, empty_config());
    assert_eq!(s.command(Command::Jump), Err(CommandError::WrongPhase));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Jump).unwrap();
    let queued = s.state_hash();
    assert_eq!(s.command(Command::Jump), Err(CommandError::AlreadyAirborne));
    assert_eq!(s.state_hash(), queued);
    s.command(Command::TogglePause).unwrap();
    s.command(Command::TogglePause).unwrap();
    s.step(FIXED_DT);
    assert!(
        !s.jump.airborne,
        "opening a modal drops an unconsumed press"
    );
    s.command(Command::Jump).unwrap();
    s.step(FIXED_DT);
    let airborne = s.state_hash();
    assert_eq!(s.command(Command::Jump), Err(CommandError::AlreadyAirborne));
    assert_eq!(s.state_hash(), airborne);
    for _ in 0..50 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.jump.sequence, 1, "holding/rejected input never auto-hops");
    s.command(Command::Jump).unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.jump.sequence, 2);
}

fn slope_config(slope: f32) -> Config {
    let a = [-20., -20. * slope, -20.];
    let b = [20., 20. * slope, -20.];
    let c = [20., 20. * slope, 20.];
    let d = [-20., -20. * slope, 20.];
    with_body_floor(Config {
        ground_triangles: vec![[a, b, c], [a, c, d]],
        ..empty_config()
    })
}

#[test]
fn uphill_jump_is_ballistic_in_world_y_and_lands_on_exact_triangle() {
    let mut s = Simulation::with_config(42, slope_config(0.2));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    for tick in 1..=20 {
        s.step(FIXED_DT);
        let hero = s.snapshot().hero;
        let t = tick as f32 * FIXED_DT;
        let expected_y = JUMP_SPEED * t - 0.5 * GRAVITY * t * t;
        assert!((hero.ground_y - hero.position.x * 0.2).abs() < 1e-5);
        assert!(
            (hero.ground_y + hero.jump.height - expected_y).abs() < 2e-5,
            "the trajectory must not be bent upward by adding a flat jump to each new floor"
        );
    }
    for _ in 0..40 {
        s.step(FIXED_DT);
    }
    assert!(!s.jump.airborne);
    let support = capsule_support(&s);
    assert!((support.point1.y - support.point1.x * 0.2).abs() < 1e-5);
}

#[test]
fn airborne_movement_respects_walls_and_missing_ground() {
    let mut config = empty_config();
    config.obstacles.push(Obstacle {
        center: Vec2::new(2., 0.),
        half_size: Vec2::new(0.5, 4.),
    });
    let mut s = Simulation::with_config(42, with_box_obstacles(config));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..50 {
        s.step(FIXED_DT);
    }
    assert!(
        s.position.x < 1.2,
        "the actual source capsule cannot pass through an authored solid wall"
    );
    let mut config = empty_config();
    config.ground_triangles = vec![
        [[-2., 3., -2.], [2., 3., -2.], [2., 3., 2.]],
        [[-2., 3., -2.], [2., 3., 2.], [-2., 3., 2.]],
    ];
    let mut config = with_body_floor(config);
    Arc::make_mut(&mut config.body_geometry).resident_bounds = Some([[-2., -2.], [2., 2.]]);
    let mut s = Simulation::with_config(42, config);
    assert_eq!(s.snapshot().hero.ground_y, 3.);
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..90 {
        s.step(FIXED_DT);
    }
    assert!(
        s.position.x <= 2.0001,
        "unloaded/missing ground cannot be fabricated"
    );
    assert!(s.feet_y >= 3.);
    assert!(
        s.jump.airborne,
        "a refused airborne source query keeps FALLING"
    );
    let held = s.jump;
    for _ in 0..30 {
        s.step(FIXED_DT);
    }
    assert_eq!(
        s.jump, held,
        "missing terrain must hold the arc and its clock"
    );
}

#[test]
fn upgrade_holds_the_arc_and_terminal_outcome_settles_without_combat_or_teleport() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..10 {
        s.step(FIXED_DT);
    }
    s.gems.push(Gem {
        id: 99,
        position: s.position,
        xp: 5.,
        pulled: true,
        spawned_tick: 0,
        arrival_tick: Some(0),
    });
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::LevelUp);
    let held = s.snapshot();
    s.step(0.25);
    assert_eq!(held, s.snapshot());
    s.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: held.offer.unwrap().revision,
    })
    .unwrap();
    s.hp = 0.;
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::Lost);
    let death = s.snapshot();
    assert!(
        death.hero.jump.height > 0.0,
        "death cannot teleport to terrain"
    );
    assert!(death.hero.jump.airborne);
    assert_eq!(death.hero.jump.horizontal_velocity, Vec2::ZERO);
    for _ in 0..30 {
        s.step(FIXED_DT * 2.);
    }
    assert!(!s.jump.airborne);
    assert_eq!(s.position, death.hero.position);
    assert_eq!(s.snapshot().elapsed, death.elapsed);
    assert_eq!(s.kills, death.kills);
    assert_eq!(s.result, death.result);
    s.command(Command::Restart).unwrap();
    assert_eq!(s.jump, JumpSnapshot::default());
    assert_eq!(s.feet_y, s.ground_y);
}

#[test]
fn jump_replay_is_identical_at_thirty_and_sixty_hz() {
    let mut a = Simulation::with_config(42, slope_config(-0.2));
    let mut b = Simulation::with_config(42, slope_config(-0.2));
    for s in [&mut a, &mut b] {
        s.command(Command::Start).unwrap();
        s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        s.command(Command::Move(Vec2::ZERO)).unwrap();
        s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
        s.command(Command::Jump).unwrap();
    }
    for _ in 0..35 {
        a.step(FIXED_DT);
        a.step(FIXED_DT);
        b.step(FIXED_DT * 2.);
        a.drain_events();
        assert_eq!(a.snapshot(), b.snapshot());
        assert_eq!(a.state_hash(), b.state_hash());
    }
}

fn local_move(s: &mut Simulation, forward: f32, strafe: f32, turn: f32, walking: bool) {
    s.command(Command::Locomotion(MovementInput {
        forward,
        strafe,
        turn,
        walking,
        facing: None,
    }))
    .unwrap();
}

fn near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 2e-5,
        "actual {actual}, expected {expected}"
    );
}

#[test]
fn local_axes_preserve_facing_and_use_source_gait_speed_order() {
    for (forward, strafe, walking, expected, ratio) in [
        (1., 0., false, Vec2::new(0., -1.), 1.),
        (0., 1., false, Vec2::new(1., 0.), 1.),
        (-1., 0., false, Vec2::new(0., 1.), RUN_BACK_RATIO),
        (
            -1.,
            1.,
            false,
            Vec2::new(1., 1.).normalized(),
            RUN_BACK_RATIO,
        ),
        (1., 1., false, Vec2::new(1., -1.).normalized(), 1.),
        (-1., 1., true, Vec2::new(1., 1.).normalized(), WALK_RATIO),
        // Source axes are direction flags, not analog throttle values.
        (0.01, 0., true, Vec2::new(0., -1.), WALK_RATIO),
    ] {
        let mut s = Simulation::with_config(42, empty_config());
        s.command(Command::Start).unwrap();
        s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        s.command(Command::Move(Vec2::ZERO)).unwrap();
        local_move(&mut s, forward, strafe, 0., walking);
        s.step(FIXED_DT);
        let hero = s.snapshot().hero;
        let distance = s.hero_speed() * ratio * FIXED_DT;
        near(hero.position.x, expected.x * distance);
        near(hero.position.z, expected.z * distance);
        near(hero.locomotion.speed, s.hero_speed() * ratio);
        assert_eq!(hero.locomotion.facing, 0.);
        assert!(hero.locomotion.active);
    }
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Locomotion(MovementInput {
        forward: 1.,
        facing: Some(std::f32::consts::FRAC_PI_2),
        ..Default::default()
    }))
    .unwrap();
    s.step(FIXED_DT);
    near(s.position.x, -s.hero_speed() * FIXED_DT);
    near(s.position.z, 0.);
}

#[test]
fn facing_setter_is_once_and_keyboard_turn_uses_source_rates() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Locomotion(MovementInput {
        turn: 1.,
        facing: Some(0.5),
        ..Default::default()
    }))
    .unwrap();
    for _ in 0..3 {
        s.step(FIXED_DT);
    }
    near(s.locomotion.facing, 0.5 + 3. * TURN_RATE * FIXED_DT);
    assert_eq!(s.position, Vec2::ZERO);
    assert!(s.locomotion.turning);
    local_move(&mut s, 1., 0., -1., false);
    let before = s.locomotion.facing;
    s.step(FIXED_DT);
    near(
        s.locomotion.facing,
        before - TURN_RATE * TURN_RATE_MOVING * FIXED_DT,
    );
    local_move(&mut s, 0., 0., 0., false);
    s.command(Command::Jump).unwrap();
    s.step(FIXED_DT);
    local_move(&mut s, 0., 0., 1., false);
    let before = s.locomotion.facing;
    s.step(FIXED_DT);
    near(
        s.locomotion.facing,
        before + TURN_RATE * TURN_RATE_MOVING * FIXED_DT,
    );
    assert_eq!(s.jump.horizontal_velocity, Vec2::ZERO);
    s.command(Command::Locomotion(MovementInput {
        facing: Some(8. * std::f32::consts::TAU + 0.25),
        ..Default::default()
    }))
    .unwrap();
    near(s.locomotion.facing, 0.25);
    assert!(
        s.locomotion.turning,
        "mouse steering may hold a stationary yaw"
    );
    local_move(&mut s, 0., 0., 0., false);
    assert!(!s.locomotion.turning);
}

#[test]
fn local_jump_keeps_launch_gait_and_world_momentum_while_facing_changes() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    local_move(&mut s, -1., 1., 0., false);
    s.command(Command::Jump).unwrap();
    s.step(FIXED_DT);
    let momentum = s.jump.horizontal_velocity;
    near(momentum.length(), s.hero_speed() * RUN_BACK_RATIO);
    s.command(Command::Locomotion(MovementInput {
        forward: 1.,
        facing: Some(std::f32::consts::FRAC_PI_2),
        walking: true,
        ..Default::default()
    }))
    .unwrap();
    for _ in 0..10 {
        let previous = s.position;
        s.step(FIXED_DT);
        assert_eq!(s.jump.horizontal_velocity, momentum);
        near(s.position.x - previous.x, momentum.x * FIXED_DT);
        near(s.position.z - previous.z, momentum.z * FIXED_DT);
    }
    assert_eq!(
        s.locomotion.forward, 1.,
        "live axes remain separate from the arc"
    );
    near(s.locomotion.facing, std::f32::consts::FRAC_PI_2);
    s.command(Command::Restart).unwrap();
    s.command(Command::Jump).unwrap();
    s.step(FIXED_DT);
    s.command(Command::Locomotion(MovementInput {
        forward: -1.,
        facing: Some(std::f32::consts::FRAC_PI_2),
        ..Default::default()
    }))
    .unwrap();
    s.step(FIXED_DT);
    near(s.jump.horizontal_velocity.x, s.hero_speed() * WALK_RATIO);
    near(s.jump.horizontal_velocity.z, 0.);
    local_move(&mut s, 0., -1., 1., false);
    let nudge = s.jump.horizontal_velocity;
    s.step(FIXED_DT);
    assert_eq!(
        s.jump.horizontal_velocity, nudge,
        "a nudge cannot steer twice"
    );
}

#[test]
fn local_movement_reports_collision_resolved_velocity() {
    let mut config = empty_config();
    config.obstacles.push(Obstacle {
        center: Vec2::new(2., 0.),
        half_size: Vec2::new(0.5, 4.),
    });
    let mut s = Simulation::with_config(42, with_box_obstacles(config));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    local_move(&mut s, 0., 1., 0., false);
    for _ in 0..20 {
        s.step(FIXED_DT);
    }
    let clearance = 1.5 - s.position.x;
    assert!(clearance >= menilla_movement::mover::CAPSULE_RADIUS);
    assert!(
        clearance <= menilla_movement::mover::CAPSULE_RADIUS + menilla_movement::mover::SKIN_WIDTH
    );
    assert_eq!(s.locomotion.velocity, Vec2::ZERO);
    assert_eq!(s.locomotion.speed, 0.);
    assert_eq!(s.locomotion.strafe, 1., "intent survives collision");
    assert_eq!(s.locomotion.facing, 0., "wall contact cannot turn the hero");
}

#[test]
fn pause_upgrade_and_outcome_clear_local_controls_without_resetting_facing() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Locomotion(MovementInput {
        forward: 1.,
        turn: 1.,
        facing: Some(0.75),
        walking: true,
        ..Default::default()
    }))
    .unwrap();
    s.step(FIXED_DT);
    let yaw = s.locomotion.facing;
    s.command(Command::TogglePause).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap(); // Existing native focus-loss bridge.
    local_move(&mut s, 1., 1., 1., false);
    assert!(s.locomotion.active);
    assert!(s.locomotion.walking);
    assert_eq!(s.locomotion.facing, yaw);
    s.command(Command::TogglePause).unwrap();
    let position = s.position;
    s.step(FIXED_DT);
    assert_eq!(s.position, position);
    assert_eq!(s.locomotion.facing, yaw);
    assert_eq!(s.locomotion.turn, 0.);
    assert!(!s.locomotion.turning);
    local_move(&mut s, 1., 0., 1., false);
    s.gems.push(Gem {
        id: 99,
        position: s.position,
        xp: 5.,
        pulled: true,
        spawned_tick: 0,
        arrival_tick: Some(0),
    });
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::LevelUp);
    let yaw = s.locomotion.facing;
    let position = s.position;
    s.command(Command::Locomotion(MovementInput {
        forward: 1.,
        facing: Some(-2.),
        ..Default::default()
    }))
    .unwrap();
    s.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: s.offer_revision,
    })
    .unwrap();
    s.step(FIXED_DT);
    assert_eq!(s.position, position);
    assert_eq!(s.locomotion.facing, yaw);
    local_move(&mut s, 1., 1., 1., false);
    s.hp = 0.;
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::Lost);
    let held = s.snapshot();
    s.step(0.25);
    assert_eq!(held, s.snapshot());
    assert_eq!(s.locomotion.forward, 0.);
    assert_eq!(s.locomotion.turn, 0.);
    assert_eq!(s.locomotion.velocity, Vec2::ZERO);
    s.command(Command::Restart).unwrap();
    assert_eq!(s.locomotion, LocomotionSnapshot::default());
}

#[test]
fn invalid_local_controls_are_atomic_and_scripted_move_remains_analog_world_space() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    local_move(&mut s, -1., 0., 1., true);
    s.step(FIXED_DT);
    for input in [
        MovementInput {
            forward: f32::NAN,
            ..Default::default()
        },
        MovementInput {
            strafe: f32::INFINITY,
            ..Default::default()
        },
        MovementInput {
            turn: f32::NEG_INFINITY,
            ..Default::default()
        },
        MovementInput {
            facing: Some(f32::NAN),
            ..Default::default()
        },
    ] {
        let hash = s.state_hash();
        assert_eq!(
            s.command(Command::Locomotion(input)),
            Err(CommandError::InvalidMovement)
        );
        assert_eq!(s.state_hash(), hash);
    }
    let before = s.position;
    let yaw = s.locomotion.facing;
    s.command(Command::Move(Vec2::new(0.25, 0.))).unwrap();
    s.step(FIXED_DT);
    assert_eq!(
        s.position,
        before + Vec2::new(0.25, 0.) * (s.hero_speed() * FIXED_DT)
    );
    assert_eq!(s.locomotion.facing, yaw);
    assert!(!s.locomotion.active);
    assert!(!s.locomotion.turning);
    near(s.locomotion.speed, s.hero_speed() * 0.25);
}

#[test]
fn local_turn_and_jump_replay_match_at_thirty_and_sixty_hz() {
    let mut a = Simulation::with_config(42, empty_config());
    let mut b = Simulation::with_config(42, empty_config());
    a.command(Command::Start).unwrap();
    a.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    a.command(Command::Move(Vec2::ZERO)).unwrap();
    b.command(Command::Start).unwrap();
    b.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    b.command(Command::Move(Vec2::ZERO)).unwrap();
    for frame in 0..120 {
        for s in [&mut a, &mut b] {
            let input = MovementInput {
                forward: if frame < 60 { 1. } else { -1. },
                strafe: if frame % 4 == 0 { 1. } else { 0. },
                turn: if frame % 20 < 10 { 1. } else { -1. },
                walking: frame > 80,
                facing: (frame == 60).then_some(-0.3),
            };
            s.command(Command::Locomotion(input)).unwrap();
            if frame == 5 || frame == 65 {
                s.command(Command::Jump).unwrap();
            }
        }
        a.step(FIXED_DT);
        a.step(FIXED_DT);
        b.step(FIXED_DT * 2.);
        a.drain_events();
        assert_eq!(a.snapshot(), b.snapshot(), "frame {frame}");
        assert_eq!(a.state_hash(), b.state_hash(), "frame {frame}");
    }
}

fn platform_config(height: f32) -> Config {
    let mut config = empty_config();
    config.start_position = Vec2::new(-0.25, 0.);
    // Lower terrain first: the layered query must still select the top.
    config.ground_triangles = vec![
        [[-28., 0., -28.], [28., 0., -28.], [28., 0., 28.]],
        [[-28., 0., -28.], [28., 0., 28.], [-28., 0., 28.]],
        [[-4., height, -4.], [0., height, -4.], [0., height, 4.]],
        [[-4., height, -4.], [0., height, 4.], [-4., height, 4.]],
    ];
    with_body_floor(config)
}

#[test]
fn walking_off_twenty_yard_platform_starts_real_zero_speed_arc_and_lands_once() {
    let mut s = Simulation::with_config(42, platform_config(20.));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    assert_eq!(
        s.feet_y, 20.,
        "highest layered support wins over insertion order"
    );
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    let mut launch_y = s.feet_y;
    for _ in 0..12 {
        launch_y = s.feet_y;
        s.step(FIXED_DT);
        if s.jump.airborne {
            break;
        }
    }
    assert!(
        s.jump.airborne,
        "the actual capsule must leave the platform lip"
    );
    assert_eq!(s.jump.launch_speed, 0.);
    assert_eq!(s.jump.launch_y, launch_y);
    assert_eq!(s.ground_y, 0.);
    near(s.feet_y, launch_y - 0.5 * GRAVITY * FIXED_DT * FIXED_DT);
    let events = s.drain_events();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Fell { .. }))
            .count(),
        1
    );
    assert!(!events.iter().any(|e| matches!(e, Event::Jumped { .. })));
    let momentum = s.jump.horizontal_velocity;
    near(momentum.x, s.hero_speed());
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    for _ in 1..30 {
        s.step(FIXED_DT);
    }
    assert!(
        !s.jump.falling_far,
        "first airborne frame starts the source clock at zero"
    );
    s.step(FIXED_DT);
    assert!(
        s.jump.falling_far,
        "step-offs latch after 500ms, not from a small drop"
    );
    assert_eq!(s.jump.horizontal_velocity, momentum);
    let paused = s.snapshot().hero;
    s.command(Command::TogglePause).unwrap();
    s.step(0.25);
    assert_eq!(s.jump, paused.jump);
    s.command(Command::TogglePause).unwrap();
    while s.jump.airborne {
        s.step(FIXED_DT);
    }
    assert_eq!(capsule_support(&s).point1.y, 0.);
    assert!(!s.jump.falling_far);
    let events = s.drain_events();
    let lands: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Landed {
                falling_far,
                air_time,
                impact_speed,
                ..
            } => Some((*falling_far, *air_time, *impact_speed)),
            _ => None,
        })
        .collect();
    assert_eq!(lands.len(), 1);
    assert!(lands[0].0, "landing event carries the prior far latch");
    assert!((1.4..1.5).contains(&lands[0].1));
    assert!((27.0..28.5).contains(&lands[0].2));
    for _ in 0..10 {
        s.step(FIXED_DT);
    }
    assert!(!s
        .drain_events()
        .iter()
        .any(|e| matches!(e, Event::Landed { .. })));
    s.command(Command::Restart).unwrap();
    assert_eq!(s.jump, JumpSnapshot::default());
    assert_eq!(s.feet_y, 20.);
}

#[test]
fn jump_far_latches_below_true_launch_and_flat_jump_never_becomes_far() {
    let mut s = Simulation::with_config(42, platform_config(20.));
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::Jump).unwrap();
    loop {
        s.step(FIXED_DT);
        assert!(s.jump.airborne);
        if s.jump.falling_far {
            assert!(s.feet_y <= 20. - FALL_FAR_DROP);
            assert!(s.feet_y > 19.6);
            break;
        }
        assert!(s.feet_y > 20. - FALL_FAR_DROP);
    }
    let mut flat = Simulation::with_config(42, empty_config());
    flat.command(Command::Start).unwrap();
    flat.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    flat.command(Command::Move(Vec2::ZERO)).unwrap();
    flat.command(Command::Jump).unwrap();
    for _ in 0..60 {
        flat.step(FIXED_DT);
        assert!(!flat.jump.falling_far);
    }
    assert!(flat.drain_events().iter().any(|e| matches!(
        e,
        Event::Landed {
            falling_far: false,
            ..
        }
    )));
}

#[test]
fn snap_reach_and_unknown_geometry_keep_their_boundaries() {
    let mut short = Simulation::with_config(42, platform_config(0.1));
    short.command(Command::Start).unwrap();
    short.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    short.command(Command::Move(Vec2::ZERO)).unwrap();
    short.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    for _ in 0..60 {
        short.step(FIXED_DT);
    }
    assert!(
        !short.jump.airborne,
        "a drop within source slope snap follows the ground"
    );
    assert_eq!(capsule_support(&short).point1.y, 0.);
    assert_eq!(short.jump.sequence, 0);
    let mut unknown_config = platform_config(20.);
    unknown_config.ground_triangles.drain(..2);
    let mut unknown_config = with_body_floor(unknown_config);
    Arc::make_mut(&mut unknown_config.body_geometry).resident_bounds = Some([[-4., -4.], [0., 4.]]);
    let mut unknown = Simulation::with_config(42, unknown_config);
    unknown.command(Command::Start).unwrap();
    unknown.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    unknown.command(Command::Move(Vec2::ZERO)).unwrap();
    unknown.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    for _ in 0..60 {
        unknown.step(FIXED_DT);
    }
    assert!(unknown.position.x <= 0.00001);
    assert_eq!(unknown.feet_y, 20.);
    assert!(
        !unknown.jump.airborne,
        "unknown lower geometry is not an infinite void"
    );
}

#[test]
fn layered_support_and_fall_do_not_depend_on_triangle_insertion_order() {
    let mut reordered = platform_config(20.);
    reordered.ground_triangles.rotate_left(2);
    let reordered = with_body_floor(reordered);
    let mut a = Simulation::with_config(42, platform_config(20.));
    let mut b = Simulation::with_config(42, reordered);
    for sim in [&mut a, &mut b] {
        sim.command(Command::Start).unwrap();
        sim.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        sim.command(Command::Move(Vec2::ZERO)).unwrap();
        assert_eq!(sim.feet_y, 20.);
        sim.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    }
    for _ in 0..120 {
        a.step(FIXED_DT);
        b.step(FIXED_DT);
        assert_eq!(a.snapshot(), b.snapshot());
        assert_eq!(a.drain_events(), b.drain_events());
    }
    assert_eq!(capsule_support(&a).point1.y, 0.);
    assert_eq!(a.jump.sequence, 1, "the ledge must create a real arc");
}

#[test]
fn long_fall_replay_and_terminal_settle_remain_deterministic() {
    let mut a = Simulation::with_config(42, platform_config(20.));
    let mut b = Simulation::with_config(42, platform_config(20.));
    for s in [&mut a, &mut b] {
        s.command(Command::Start).unwrap();
        s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        s.command(Command::Move(Vec2::ZERO)).unwrap();
        s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    }
    for frame in 0..60 {
        if frame == 20 {
            a.hp = 0.;
            b.hp = 0.;
        }
        a.step(FIXED_DT);
        a.step(FIXED_DT);
        b.step(FIXED_DT * 2.);
        // A terminal transition deliberately discards remaining wall time. Align
        // that one transition frame before comparing ordinary frame-rate replay.
        if frame == 20 {
            b.step(FIXED_DT);
        }
        assert_eq!(a.snapshot(), b.snapshot());
        assert_eq!(a.state_hash(), b.state_hash());
    }
    assert_eq!(a.phase, Phase::Lost);
    assert_eq!(capsule_support(&a).point1.y, 0.);
    assert!(!a.jump.airborne);
}

fn offer_one_level(s: &mut Simulation) {
    if s.waiting_for_movement {
        s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
        s.command(Command::Move(Vec2::ZERO)).unwrap();
    }
    s.gems.push(Gem {
        id: 99,
        position: s.position,
        xp: 5.,
        pulled: true,
        spawned_tick: 0,
        arrival_tick: Some(0),
    });
    s.step(FIXED_DT);
    assert_eq!(s.phase, Phase::LevelUp);
}

#[test]
fn rerolls_consume_exactly_three_and_reject_stale_or_exhausted_input_atomically() {
    let mut s = Simulation::with_config(42, empty_config());
    s.command(Command::Start).unwrap();
    s.command(Command::Move(Vec2::new(1.0, 0.0))).unwrap();
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    let before = s.state_hash();
    assert_eq!(
        s.command(Command::RerollUpgrade {
            offer_revision: s.offer_revision
        }),
        Err(CommandError::WrongPhase)
    );
    assert_eq!(s.state_hash(), before);
    offer_one_level(&mut s);
    let initial_choices = s.offer.as_ref().unwrap().choices.clone();
    let initial_hero = s.snapshot().hero;
    let pending = s.pending_levels;
    for remaining in (0..3).rev() {
        let old = s.offer_revision;
        s.command(Command::RerollUpgrade {
            offer_revision: old,
        })
        .unwrap();
        assert_eq!(s.rerolls_remaining, remaining);
        assert_ne!(s.offer_revision, old);
        assert_eq!(s.phase, Phase::LevelUp);
        assert_eq!(s.snapshot().hero, initial_hero);
        assert_eq!(s.pending_levels, pending);
        let before = s.state_hash();
        assert_eq!(
            s.command(Command::RerollUpgrade {
                offer_revision: old
            }),
            Err(CommandError::StaleOffer)
        );
        assert_eq!(
            s.command(Command::ChooseUpgrade {
                index: 0,
                offer_revision: old
            }),
            Err(CommandError::StaleOffer)
        );
        assert_eq!(s.state_hash(), before);
    }
    let before = s.state_hash();
    assert_eq!(
        s.command(Command::RerollUpgrade {
            offer_revision: s.offer_revision
        }),
        Err(CommandError::NoRerolls)
    );
    assert_eq!(s.state_hash(), before);
    let old = s.offer_revision;
    s.command(Command::ChooseUpgrade {
        index: 0,
        offer_revision: old,
    })
    .unwrap();
    assert_eq!(s.phase, Phase::Playing);
    assert_eq!(s.rerolls_remaining, 0);
    s.command(Command::Restart).unwrap();
    assert_eq!(s.rerolls_remaining, REROLLS_PER_RUN);
    assert_eq!(
        s.command(Command::RerollUpgrade {
            offer_revision: old
        }),
        Err(CommandError::StaleOffer)
    );
    offer_one_level(&mut s);
    assert_eq!(s.offer.as_ref().unwrap().choices, initial_choices);
}

#[test]
fn reroll_selection_replays_and_applies_the_displayed_bonus_once() {
    let mut a = Simulation::with_config(42, empty_config());
    let mut b = Simulation::with_config(42, empty_config());
    for s in [&mut a, &mut b] {
        s.command(Command::Start).unwrap();
        offer_one_level(s);
    }
    for _ in 0..3 {
        for s in [&mut a, &mut b] {
            s.command(Command::RerollUpgrade {
                offer_revision: s.offer_revision,
            })
            .unwrap();
        }
        a.drain_events();
        assert_eq!(a.snapshot(), b.snapshot());
        assert_eq!(a.state_hash(), b.state_hash());
    }
    let chosen = a.offer.as_ref().unwrap().choices[0].clone();
    let UpgradeKind::Skill(id) = chosen.kind else {
        panic!("spell offer expected")
    };
    let old = a.skill(id);
    let predicted = a.skill_at_bonus(id, old.level + 1, old.damage_bonus + chosen.damage_bonus);
    for s in [&mut a, &mut b] {
        s.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: s.offer_revision,
        })
        .unwrap();
    }
    assert_eq!(a.state_hash(), b.state_hash());
    let actual = a.skill(id);
    near(actual.damage, predicted.damage);
    near(actual.cooldown, predicted.cooldown);
    near(
        actual.damage_bonus,
        (1.0 + old.damage_bonus) * (1.0 + chosen.damage_bonus) - 1.0,
    );
    assert!(chosen
        .description_zh
        .contains(&format!("{:.1}", actual.damage)));
    let before = a.state_hash();
    assert_eq!(
        a.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: a.offer_revision - 1
        }),
        Err(CommandError::StaleOffer)
    );
    assert_eq!(a.state_hash(), before);
}

#[test]
fn every_quality_card_predicts_the_same_committed_rule_values() {
    for id in SkillId::ALL {
        for rarity in [
            UpgradeRarity::Common,
            UpgradeRarity::Uncommon,
            UpgradeRarity::Rare,
            UpgradeRarity::Epic,
            UpgradeRarity::Legendary,
        ] {
            let mut s = Simulation::with_config(42, empty_config());
            for have in [0, 1, 2, 7, 8, 20, 99, 500] {
                s.skill_levels[id.index()] = have;
                s.skill_order.retain(|&owned| owned != id);
                if have > 0 {
                    s.skill_order.push(id);
                }
                s.skill_damage_bonus[id.index()] = if have == 0 { 0.0 } else { 0.25 };
                s.skill_damage_traits[id.index()] = have.saturating_sub(1);
                let choice = s.describe_with_rarity(UpgradeKind::Skill(id), rarity);
                assert_eq!(
                    choice.action,
                    if have == 0 {
                        UpgradeAction::LearnSkill
                    } else {
                        UpgradeAction::EnhanceSkill
                    }
                );
                assert_eq!((choice.current_level, choice.next_level), (have, have + 1));
                let expected = choice.preview.clone().unwrap();
                s.phase = Phase::LevelUp;
                s.offer = Some(UpgradeOffer {
                    revision: s.offer_revision,
                    choices: vec![choice.clone()],
                });
                s.command(Command::ChooseUpgrade {
                    index: 0,
                    offer_revision: s.offer_revision,
                })
                .unwrap();
                near(s.skill(id).damage, expected.damage);
                near(s.skill(id).cooldown, expected.cooldown);
                near(s.skill(id).radius, expected.radius);
                near(s.skill(id).duration, expected.duration);
                near(s.skill(id).absorb, expected.absorb);
                let shown = match id {
                    SkillId::IceBarrier => format!("{:.0}", expected.absorb),
                    _ => format!("{:.1}", expected.damage),
                };
                assert!(
                    choice.description_zh.contains(&shown),
                    "{} missing {}",
                    id.name(),
                    shown
                );
                assert_eq!(
                    s.skill_rarities[id.index()],
                    rarity.max(UpgradeRarity::Common)
                );
            }
        }
    }
}

#[test]
fn mage_waits_for_planar_input_with_one_fireball_and_restart_clears_build() {
    let mut s = Simulation::new(77);
    s.command(Command::Start).unwrap();
    let rng = s.rng.0;
    assert_eq!(s.snapshot().hero.hp, 215.0);
    assert_eq!(
        s.snapshot().skills.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![SkillId::Fireball]
    );
    s.command(Command::Move(Vec2::ZERO)).unwrap();
    s.command(Command::Locomotion(MovementInput {
        turn: 1.,
        ..MovementInput::default()
    }))
    .unwrap();
    s.command(Command::Jump).unwrap();
    for _ in 0..180 {
        s.step(FIXED_DT);
    }
    assert_eq!(s.elapsed(), 0.0);
    assert_eq!(s.rng.0, rng);
    assert!(s.enemies.is_empty() && s.projectiles.is_empty());
    assert!(s.snapshot().waiting_for_movement);
    assert!(s.locomotion.facing.abs() > 0.1);
    assert_eq!(s.jump.sequence, 1);
    s.command(Command::TogglePause).unwrap();
    s.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    s.command(Command::TogglePause).unwrap();
    assert!(s.waiting_for_movement, "paused input must not arm combat");
    s.command(Command::Locomotion(MovementInput {
        strafe: 1.,
        ..MovementInput::default()
    }))
    .unwrap();
    s.step(FIXED_DT);
    assert!(!s.waiting_for_movement);
    assert_eq!(s.elapsed(), FIXED_DT);
    assert!(!s.enemies.is_empty());
    s.skill_levels[0] = 5;
    s.skill_damage_bonus[0] = 1.;
    s.command(Command::Restart).unwrap();
    assert!(s.waiting_for_movement);
    assert_eq!(s.snapshot().skills.len(), 1);
    assert_eq!(s.skill_damage_bonus, [0.; crate::SKILL_STORAGE_COUNT]);
    assert_eq!(s.elapsed(), 0.);
}

#[test]
fn class_offers_learn_then_enhance_in_acquisition_order_and_cap_at_six() {
    let mut s = Simulation::with_config(11, empty_config());
    s.command(Command::Start).unwrap();
    let order = [
        SkillId::Fireball,
        SkillId::Flamestrike,
        SkillId::FrostNova,
        SkillId::FireBlast,
        SkillId::Blizzard,
        SkillId::Frostbolt,
    ];
    for id in order.into_iter().skip(1) {
        s.roll_offer();
        assert_eq!(s.offer.as_ref().unwrap().choices.len(), 3);
        for choice in &s.offer.as_ref().unwrap().choices {
            assert!(matches!(choice.kind, UpgradeKind::Skill(_)));
        }
        let choice = s.describe_with_rarity(UpgradeKind::Skill(id), UpgradeRarity::Rare);
        assert_eq!(choice.action, UpgradeAction::LearnSkill);
        s.phase = Phase::LevelUp;
        s.offer.as_mut().unwrap().choices = vec![choice];
        s.command(Command::ChooseUpgrade {
            index: 0,
            offer_revision: s.offer_revision,
        })
        .unwrap();
        assert_eq!(s.skill(id).level, 1);
        assert_eq!(
            s.describe_with_rarity(UpgradeKind::Skill(id), UpgradeRarity::Common)
                .action,
            UpgradeAction::EnhanceSkill
        );
    }
    assert_eq!(
        s.snapshot().skills.iter().map(|s| s.id).collect::<Vec<_>>(),
        order
    );
    assert_eq!(s.snapshot().skills.len(), MAX_SPELL_SLOTS);
    s.skill_levels = [MAX_SKILL_LEVEL; crate::SKILL_STORAGE_COUNT];
    s.roll_offer();
    assert_eq!(s.offer.as_ref().unwrap().choices.len(), 1);
    assert_eq!(s.offer.as_ref().unwrap().choices[0].kind, UpgradeKind::Heal);
}

#[test]
fn original_fireball_is_single_target_fire_blast_is_instant_and_fire_never_slows() {
    let mut s = Simulation::with_config(12, empty_config());
    s.command(Command::Start).unwrap();
    let first = s.add_enemy(Vec2::new(10., 0.), &EnemyArchetype::default());
    let second = s.add_enemy(Vec2::new(11., 0.), &EnemyArchetype::default());
    s.enemies.iter_mut().for_each(|e| {
        e.hp = 1000.;
        e.max_hp = 1000.;
    });
    s.cooldowns = [999.; crate::SKILL_STORAGE_COUNT];
    s.cooldowns[SkillId::Fireball.index()] = 0.;
    let mut hits = vec![];
    s.cast_skills(&mut hits);
    assert!(hits.is_empty());
    assert_eq!(s.projectiles.len(), 1);
    s.projectiles[0].remaining = FIXED_DT;
    s.tick_projectiles(&mut hits);
    assert_eq!(
        hits.iter().map(|h| h.target).collect::<Vec<_>>(),
        vec![first]
    );
    assert!(!hits.iter().any(|hit| hit.target == second));
    for hit in hits.drain(..) {
        s.apply_hit(hit);
    }
    assert!(s.projectiles.is_empty());
    assert!(s.enemies.iter().all(|e| e.slow == 0. && e.root == 0.));
    s.skill_levels[SkillId::FireBlast.index()] = 1;
    s.cooldowns[SkillId::FireBlast.index()] = 0.;
    s.cast_skills(&mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].skill, SkillId::FireBlast);
    assert!(s.projectiles.is_empty());
    s.skill_levels[SkillId::Flamestrike.index()] = 1;
    s.cooldowns[SkillId::Flamestrike.index()] = 0.;
    s.cast_skills(&mut hits);
    assert_eq!(s.areas.len(), 1);
    hits.clear();
    for _ in 0..16 {
        s.tick_areas(&mut hits);
    }
    assert!(hits.iter().all(|h| h.skill == SkillId::Flamestrike));
    assert_eq!(hits.len(), 2);
    for hit in hits {
        s.apply_hit(hit);
    }
    assert!(s.enemies.iter().all(|e| e.slow == 0. && e.root == 0.));
    s.apply_hit(Hit {
        attack_id: None,
        target: first,
        skill: SkillId::Frostbolt,
        damage: 1.,
        critical: false,
    });
    assert!(s.enemies.iter().find(|e| e.id == first).unwrap().slow > 0.);
}

#[test]
fn ground_areas_have_exact_pulses_and_expire_on_the_fixed_clock() {
    // Source 1.4 time scaling yields Flamestrike 4 pulses and Blizzard 10.
    // Damage-only ranks do not silently increase area duration.
    for (skill, rank, expected_lifetime, expected_pulses) in [
        (SkillId::Flamestrike, 1, 522, vec![16, 142, 268, 394]),
        (
            SkillId::Blizzard,
            1,
            606,
            vec![16, 75, 134, 193, 252, 310, 369, 428, 487, 546],
        ),
        (SkillId::Flamestrike, 2, 522, vec![16, 142, 268, 394]),
        (
            SkillId::Blizzard,
            2,
            606,
            vec![16, 75, 134, 193, 252, 310, 369, 428, 487, 546],
        ),
    ] {
        let mut s = Simulation::with_config(12, empty_config());
        s.command(Command::Start).unwrap();
        let target = s.add_enemy(Vec2::new(10., 0.), &EnemyArchetype::default());
        s.skill_levels[skill.index()] = rank;
        s.cooldowns = [999.; crate::SKILL_STORAGE_COUNT];
        s.cooldowns[skill.index()] = 0.;
        let mut hits = Vec::new();
        s.cast_skills(&mut hits);
        assert!(hits.is_empty());
        assert_eq!(s.areas.len(), 1);
        let mut pulse_ticks = Vec::new();
        for tick in 1..=expected_lifetime + 60 {
            hits.clear();
            s.tick_areas(&mut hits);
            if !hits.is_empty() {
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].target, target);
                assert_eq!(hits[0].skill, skill);
                pulse_ticks.push(tick);
            }
            assert_eq!(
                s.areas.is_empty(),
                tick >= expected_lifetime,
                "{skill:?} rank {rank} tick {tick}: exact lifetime"
            );
        }
        assert_eq!(
            pulse_ticks, expected_pulses,
            "{skill:?} rank {rank}: pulse count/timing"
        );
    }
}
