use super::*;

#[test]
fn every_region_boss_drop_row_is_class_scoped_and_final_weapons_roll_separately() {
    for region in RegionId::ALL {
        for class in ClassId::ALL {
            let config = Config::for_content(class, region);
            for (stage, boss) in config.bosses.iter().enumerate() {
                let drops = region.gear_drops_for_boss(class, boss.id);
                let expected_slots = if stage == 4 {
                    (8..class.gear_slot_count()).collect::<Vec<_>>()
                } else {
                    vec![region.gear_drop_slots()[stage]]
                };
                assert_eq!(drops.len(), expected_slots.len());
                for ((gear, chance), slot) in drops.into_iter().zip(expected_slots) {
                    assert_eq!(
                        gear,
                        GearId::from_parts_for_class(class, slot, region.gear_quality()).unwrap()
                    );
                    assert_eq!(chance, region.gear_drop_chance());
                }
            }
            for foreign in RegionId::ALL.into_iter().filter(|other| *other != region) {
                let boss = Config::for_content(class, foreign).bosses[4].id;
                assert!(region.gear_drops_for_boss(class, boss).is_empty());
            }
        }
    }
}

fn fixture(region: RegionId) -> (Simulation, EntityId) {
    let mut config = Config::for_content(ClassId::Mage, region);
    config.max_enemies = 0;
    let spec = config.bosses[0].clone();
    config.bosses.clear();
    let mut sim = Simulation::with_config(71, config);
    sim.phase = Phase::Playing;
    sim.waiting_for_movement = false;
    let id = sim.add_boss(Vec2::new(10., 0.), &spec);
    sim.tick_boss_hordes();
    sim.events.clear();
    (sim, id)
}

#[test]
fn every_zone_has_source_bosses_guardians_and_finite_or_explicit_disabled_spawn_times() {
    for region in RegionId::ALL {
        let config = Config::for_content(ClassId::Mage, region);
        assert_eq!(config.bosses.len(), 5);
        // Literal source timelines: later tiers run 18 and 20 minutes.
        let expected = match region.raw() {
            0..=3 => vec![180, 360, 540, 720, 960],
            4..=7 => vec![240, 420, 660, 840, 1080],
            _ => vec![240, 480, 720, 960, 1200],
        };
        assert_eq!(config.victory_seconds, *expected.last().unwrap() as f32);
        assert_eq!(
            config
                .bosses
                .iter()
                .map(|b| b.spawn_seconds as u32)
                .collect::<Vec<_>>(),
            expected
        );
        for boss in config.bosses {
            assert!(!content_abilities(boss.id).is_empty(), "{}", boss.id.key());
            assert!(!boss.id.name_zh().is_empty());
        }
        for entry in region.guardian_entries() {
            assert!(config.enemy_types.iter().any(|e| e.id == entry));
            if region.raw() >= 2 {
                assert!(!all_region_guardian_abilities(entry).is_empty(), "{entry}");
            }
        }
        assert!(config.enemy_types.iter().all(|e| !e.first_seconds.is_nan()));
    }
}

#[test]
fn all_new_source_actions_and_phases_produce_valid_state() {
    for region in RegionId::ALL.into_iter().skip(2) {
        for spec in crate::encounter::region_bosses(region) {
            let (mut sim, owner) = fixture(region);
            sim.enemies[0].boss_id = Some(spec.id);
            sim.boss_horde.bosses[0].boss_id = spec.id;
            let mut state = std::mem::take(&mut sim.boss_horde);
            let actions = content_abilities(spec.id)
                .into_iter()
                .map(|a| a.action)
                .chain(content_phases(spec.id).into_iter().map(|p| p.action));
            for action in actions {
                sim.perform_boss_action(&mut state, owner, action);
            }
            for h in &state.hazards {
                assert!(h.snapshot.position.x.is_finite() && h.snapshot.position.z.is_finite());
                assert!(h.snapshot.damage.is_finite());
                assert!(h.next <= h.end);
            }
            assert!(!sim.events.is_empty(), "{}", spec.id.key());
        }
    }
}

#[test]
fn encounter_only_templates_remain_disabled_after_config_validation() {
    let config = Config::for_content(ClassId::Mage, RegionId::Naxxramas);
    let disabled: Vec<_> = config
        .enemy_types
        .iter()
        .filter(|e| e.first_seconds == f32::INFINITY)
        .map(|e| e.id)
        .collect();
    assert!(!disabled.is_empty());
    let sim = Simulation::with_config(1, config);
    for id in disabled {
        assert_eq!(
            sim.config
                .enemy_types
                .iter()
                .find(|e| e.id == id)
                .unwrap()
                .first_seconds,
            f32::INFINITY
        );
    }
}

#[test]
fn safe_towers_resolve_as_a_union_and_only_damage_once() {
    let (mut sim, id) = fixture(RegionId::AlteracValley);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::SafeCircles {
            spell: 10,
            count: 3,
            radius: 2.,
            spread: 8.,
            cast: 1.,
            mult: 1.,
        }),
    );
    let safe = state.hazards[1].snapshot.position;
    let hp = sim.hp;
    sim.position = safe;
    sim.ticks += 60;
    sim.tick_enemy_hazards(&mut state);
    assert_eq!(sim.hp, hp);
    assert!(state.hazards.is_empty());
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::SafeCircles {
            spell: 10,
            count: 3,
            radius: 2.,
            spread: 8.,
            cast: 1.,
            mult: 1.,
        }),
    );
    let damage = state.hazards[0].snapshot.damage;
    sim.position = Vec2::new(100., 100.);
    sim.ticks += 60;
    sim.tick_enemy_hazards(&mut state);
    assert!((sim.hp - (hp - damage)).abs() < 0.001);
}

#[test]
fn stand_still_locks_after_grace_and_crystal_overrides_shield() {
    let (mut sim, id) = fixture(RegionId::AhnQiraj);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::StandStill {
            spell: 1,
            cast: 3.,
            mult: 1.,
        }),
    );
    sim.position = Vec2::new(5., 5.);
    sim.ticks = 30;
    sim.tick_enemy_hazards(&mut state);
    assert_eq!(state.hazards[0].snapshot.position, sim.position);
    let hp = sim.hp;
    sim.ticks = 60;
    sim.position += Vec2::new(4., 0.);
    sim.tick_enemy_hazards(&mut state);
    assert!(sim.hp < hp);
    assert!(
        state.hazards.is_empty(),
        "moving resolves the warning only once"
    );
    let after = sim.hp;
    sim.ticks += 1;
    sim.tick_enemy_hazards(&mut state);
    assert_eq!(sim.hp, after);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::Shield {
            spell: 1,
            duration: 20.,
        }),
    );
    sim.boss_horde = state;
    assert_eq!(sim.ward_adjusted_damage(id, 100.), 25.);
    let auras = sim.snapshot().enemy_auras;
    assert_eq!(auras.len(), 1);
    assert_eq!((auras[0].owner, auras[0].spell_id), (id, 1));
    assert!((auras[0].remaining - 20.).abs() < 0.00001);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::WeakeningCrystals {
            spell: 1,
            count: 1,
            radius: 3.,
            spread: 0.,
            cast: 1.,
            duration: 5.,
        }),
    );
    sim.ticks += 60;
    sim.tick_enemy_hazards(&mut state);
    sim.boss_horde = state;
    assert_eq!(sim.ward_adjusted_damage(id, 100.), 150.);
    assert!(
        sim.snapshot().enemy_auras.is_empty(),
        "crystal removes the source shield aura"
    );
    sim.ticks += 300;
    assert_eq!(sim.ward_adjusted_damage(id, 100.), 100.);
}

#[test]
fn impact_summons_even_when_dodged_and_healing_object_ticks_once_per_second() {
    let (mut sim, id) = fixture(RegionId::WarsongGulch);
    sim.config.max_enemies = 100;
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::SummonImpacts {
            spell: 5740,
            enemy_index: 0,
            count: 1,
            radius: 3.,
            spread: 8.,
            cast: 1.,
            mult: 1.,
        }),
    );
    sim.position = Vec2::new(100., 100.);
    sim.ticks += 60;
    let count = sim.enemies.len();
    sim.tick_enemy_hazards(&mut state);
    assert_eq!(sim.enemies.len(), count + 1);
    sim.enemies[0].hp = sim.enemies[0].max_hp * 0.5;
    let hp = sim.enemies[0].hp;
    let max = sim.enemies[0].max_hp;
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::Objects {
            entry: 9601,
            count: 1,
            hp_fraction: 0.03,
            lifetime: 10.,
            radius: 4.,
            heal_fraction: 0.0015,
        }),
    );
    sim.ticks += 59;
    sim.tick_wards(&mut state);
    assert_eq!(sim.enemies[0].hp, hp);
    sim.ticks += 1;
    sim.tick_wards(&mut state);
    assert!((sim.enemies[0].hp - hp - max * 0.0015).abs() < 0.01);
}

#[test]
fn bomb_enemy_damage_respects_shield_and_reports_an_environment_hit() {
    let (mut sim, id) = fixture(RegionId::BlackrockMountain);
    sim.position = sim.enemies[0].position;
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::Shield {
            spell: 1,
            duration: 10.,
        }),
    );
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::HeroBomb {
            spell: 20475,
            radius: 5.,
            cast: 2.,
            mult: 0.,
            enemy_mult: 2.,
        }),
    );
    let hp = sim.enemies[0].hp;
    let expected = sim.enemies[0].damage * 2. * 0.25;
    sim.events.clear();
    sim.ticks += 120;
    sim.tick_enemy_hazards(&mut state);
    assert!((hp - sim.enemies[0].hp - expected).abs() < 0.01);
    assert!(sim.events.iter().any(|event| matches!(event,
        Event::EnemyHazardHit { target, spell_id: 20475, damage, .. }
            if *target == id && (*damage - expected).abs() < 0.01)));
    assert!(!sim.events.iter().any(|e| matches!(e, Event::Hit { .. })));
}

#[test]
fn rotating_beam_announces_windup_but_locks_movement_through_channel() {
    let (mut sim, id) = fixture(RegionId::BlackrockMountain);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::RotatingBeam {
            spell: 23316,
            length: 50.,
            width: 5.,
            cast: 2.,
            duration: 6.,
            mult: 1.,
        }),
    );
    assert!(sim.events.iter().any(|event| matches!(event,
        Event::BossAction { spell_id: 23316, cast_time, .. } if *cast_time == 2.)));
    assert_eq!(state.bosses[0].move_until, seconds_to_ticks(8.));
    sim.ticks = seconds_to_ticks(2.);
    sim.tick_enemy_hazards(&mut state);
    assert_eq!(state.hazards.len(), 1);
    assert_eq!(state.hazards[0].end, seconds_to_ticks(8.));
    let hazard_id = state.hazards[0].snapshot.id;
    assert!(sim.events.iter().any(|event| matches!(event,
        Event::EnemyHazardTriggered { id, shape: HazardShape::Line { length: 50., width: 5. }, active_remaining, .. }
            if *id == hazard_id && (*active_remaining - 6.).abs() < 0.001)));
    sim.boss_horde = state;
    let snapshot = sim.enemy_hazard_snapshots();
    assert_eq!(
        snapshot[0].remaining, 0.,
        "the windup countdown must stay zero"
    );
    assert!((snapshot[0].active_remaining - 6.).abs() < 0.001);
    sim.ticks += seconds_to_ticks(0.25);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.tick_enemy_hazards(&mut state);
    sim.boss_horde = state;
    let rotated = sim.enemy_hazard_snapshots();
    assert!((rotated[0].active_remaining - 5.75).abs() < 0.001);
    assert_ne!(rotated[0].direction, snapshot[0].direction);
    assert!(
        sim.encounter_cast_snapshot(id).is_none(),
        "the active beam does not extend the completed source windup"
    );
}

#[test]
fn grid_waves_keep_their_warnings_after_the_real_cast_bar_ends() {
    let (mut sim, id) = fixture(RegionId::Naxxramas);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::GridWave {
            spell: 23183,
            rows: 3,
            columns: 4,
            radius: 3.,
            cast: 2.,
            spacing: 1.,
            mult: 1.,
        }),
    );
    // A simultaneously applied passive shield cannot replace the source cast.
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Region(RegionAction::Shield {
            spell: 642,
            duration: 4.,
        }),
    );
    sim.boss_horde = state;
    let cast = sim
        .snapshot()
        .enemies
        .iter()
        .find(|enemy| enemy.id == id)
        .unwrap()
        .casting
        .unwrap();
    assert_eq!((cast.spell_id, cast.total), (23183, 2.));
    assert!((cast.remaining - 2.).abs() < 0.00001);
    sim.ticks = seconds_to_ticks(2.);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.tick_enemy_hazards(&mut state);
    assert!(state.hazards.iter().any(|hazard| hazard.first > sim.ticks));
    let impacts = sim
        .events
        .iter()
        .filter_map(|event| match event {
            Event::EnemyHazardTriggered {
                id,
                shape,
                active_remaining,
                ..
            } => {
                assert_eq!(*active_remaining, 0.);
                assert!(matches!(shape, HazardShape::Circle { radius: 3. }));
                assert!(
                    state.hazards.iter().all(|hazard| hazard.snapshot.id != *id),
                    "instant cells are already gone but the event must retain their shape"
                );
                Some(id)
            }
            _ => None,
        })
        .count();
    assert!(impacts > 0);
    sim.boss_horde = state;
    assert!(sim
        .snapshot()
        .enemies
        .iter()
        .find(|enemy| enemy.id == id)
        .unwrap()
        .casting
        .is_none());
}

#[test]
fn instant_volley_does_not_consume_exclusive_recovery() {
    let (mut sim, id) = fixture(RegionId::Duskwood);
    let mut state = std::mem::take(&mut sim.boss_horde);
    sim.perform_boss_action(
        &mut state,
        id,
        Action::Volley {
            spell: 686,
            count: 3,
        },
    );
    assert_eq!(state.bosses[0].lock_until, 0);
    assert_eq!(state.bosses[0].move_until, 0);
    assert!(!sim.events.is_empty());
}

#[test]
fn indoor_spawns_use_real_floor_and_defer_when_no_actor_footprint_fits() {
    let mut config = Config::for_content(ClassId::Mage, RegionId::ScarletMonastery);
    // A small real floor island surrounded by holes, without synthetic blockers.
    config.ground_triangles = vec![
        [[-3., 0., -3.], [3., 0., -3.], [3., 0., 3.]],
        [[-3., 0., -3.], [3., 0., 3.], [-3., 0., 3.]],
    ];
    let mut sim = Simulation::with_config(47, config);
    for _ in 0..20 {
        let point = sim
            .spawn_position(0.7)
            .expect("small actor fits the real floor");
        assert!(point.x.abs() <= 2.3 && point.z.abs() <= 2.3);
        assert!(sim.floor(point).is_some());
    }
    assert!(
        sim.spawn_position(4.).is_none(),
        "never fabricate floor for a large actor"
    );
    let archetype = sim.config.enemy_types[0].id;
    let id = sim.boss_summon(archetype, Vec2::new(80., 80.)).unwrap();
    let actor = sim.enemies.iter().find(|e| e.id == id).unwrap();
    assert!(sim.can_place_actor(actor.position, actor.radius));
}
