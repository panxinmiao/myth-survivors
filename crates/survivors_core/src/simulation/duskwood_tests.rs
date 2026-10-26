use super::*;

#[test]
fn source_cocoon_entry_and_guardian_hatching_use_region_roster_without_boss_only_unwrap() {
    let (mut s, owner) = fixture(BossId::Naraxis);
    let cocoon = content_abilities(BossId::Naraxis)
        .into_iter()
        .find(|a| matches!(a.action, Action::Eggs { .. }))
        .unwrap()
        .action;
    action(&mut s, owner, cocoon);
    assert_eq!(
        s.enemies.iter().filter(|e| e.archetype_id == 9607).count(),
        2
    );
    // Guardian710 has no BossId; the common hatch path must still work.
    s.enemies
        .iter_mut()
        .find(|e| e.id == owner)
        .unwrap()
        .boss_id = None;
    s.ticks = 600;
    let mut state = std::mem::take(&mut s.boss_horde);
    s.tick_eggs(&mut state);
    assert_eq!(
        s.enemies.iter().filter(|e| e.archetype_id == 700).count(),
        4
    );
    assert!(!s
        .enemies
        .iter()
        .any(|e| [9600, 9607].contains(&e.archetype_id)));
}

fn fixture(boss: BossId) -> (Simulation, EntityId) {
    let mut config = Config::for_content(ClassId::Warrior, RegionId::Duskwood);
    let spec = config.bosses.iter().find(|b| b.id == boss).unwrap().clone();
    config.bosses.clear();
    config.obstacles.clear();
    config.max_enemies = 200;
    config.hero_hp = 10000.;
    let mut s = Simulation::with_config(81, config);
    s.phase = Phase::Playing;
    s.waiting_for_movement = false;
    s.skill_levels.fill(0);
    let id = s.add_boss(Vec2::new(15., 0.), &spec);
    s.tick_boss_hordes();
    s.events.clear();
    (s, id)
}
fn action(s: &mut Simulation, id: EntityId, a: Action) {
    let mut state = std::mem::take(&mut s.boss_horde);
    s.perform_boss_action(&mut state, id, a);
    s.boss_horde = state;
}
fn hazards_tick(s: &mut Simulation, tick: u64) {
    s.ticks = tick;
    let mut state = std::mem::take(&mut s.boss_horde);
    s.tick_enemy_hazards(&mut state);
    s.boss_horde = state;
}
#[test]
fn duskwood_tables_dispatch_every_boss_and_guardian_without_empty_fallbacks() {
    for boss in BossId::DUSKWOOD {
        assert!(!content_abilities(boss).is_empty(), "{boss:?}");
    }
    for id in 709..=711 {
        assert_eq!(duskwood_guardian_abilities(id).len(), 3);
    }
    assert_eq!(content_phases(BossId::MorbentFel).len(), 1);
    let (mut s, id) = fixture(BossId::MorbentFel);
    s.enemies.iter_mut().find(|e| e.id == id).unwrap().hp = 1.;
    s.tick_boss_hordes();
    let phases = s
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::BossAction {
                    kind: BossActionKind::Phase,
                    ..
                }
            )
        })
        .count();
    assert_eq!(phases, 1);
    for _ in 0..30 {
        s.ticks += 1;
        s.tick_boss_hordes();
    }
    assert_eq!(
        s.enemies.iter().filter(|e| e.archetype_id == 9609).count(),
        2
    );
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(
                e,
                Event::BossAction {
                    kind: BossActionKind::Phase,
                    ..
                }
            ))
            .count(),
        1
    );
    assert!(s
        .enemies
        .iter()
        .all(|e| !(600..=611).contains(&e.archetype_id)));
}
#[test]
fn expanding_rings_preserve_annuli_and_staggered_source_deadlines() {
    let (mut s, id) = fixture(BossId::Stitches);
    action(
        &mut s,
        id,
        Action::ExpandingRings {
            spell: 6524,
            count: 4,
            step: 5.,
            cast: 1.6,
            spacing: 0.8,
            mult: 1.6,
        },
    );
    assert_eq!(
        s.boss_horde
            .hazards
            .iter()
            .map(|h| h.first)
            .collect::<Vec<_>>(),
        vec![96, 144, 192, 240]
    );
    assert!(matches!(
        s.boss_horde.hazards[0].snapshot.shape,
        HazardShape::Circle { radius: 5. }
    ));
    for (i, h) in s.boss_horde.hazards.iter().enumerate().skip(1) {
        assert_eq!(
            h.snapshot.shape,
            HazardShape::Ring {
                inner: i as f32 * 5.,
                outer: (i + 1) as f32 * 5.
            }
        );
    }
    for tick in [96, 144, 192, 240] {
        hazards_tick(&mut s, tick);
    }
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::EnemyHazardTriggered { spell_id: 6524, .. }))
            .count(),
        4
    );
}
#[test]
fn chasing_orb_starts_after_warning_and_drain_beam_breaks_permanently_out_of_range() {
    let (mut s, id) = fixture(BossId::MorLadim);
    action(
        &mut s,
        id,
        Action::ChaseOrbs {
            spell: 27810,
            count: 1,
            radius: 3.,
            speed: 4.2,
            duration: 7.,
            mult: 0.5,
        },
    );
    let p = s.boss_horde.hazards[0].snapshot.position;
    hazards_tick(&mut s, 59);
    assert_eq!(s.boss_horde.hazards[0].snapshot.position, p);
    hazards_tick(&mut s, 60);
    assert!(
        s.boss_horde.hazards[0]
            .snapshot
            .position
            .distance(s.position)
            < p.distance(s.position)
    );
    let (mut s, id) = fixture(BossId::MorbentFel);
    let before = s.hp;
    action(
        &mut s,
        id,
        Action::DrainBeam {
            spell: 689,
            range: 16.,
            cast: 1.5,
            duration: 5.,
            mult: 0.3,
            heal_fraction: 0.,
        },
    );
    hazards_tick(&mut s, 89);
    assert_eq!(s.hp, before);
    hazards_tick(&mut s, 90);
    assert!(s.hp < before);
    let after = s.hp;
    s.position = Vec2::new(-3., 0.);
    hazards_tick(&mut s, 91);
    assert!(s.boss_horde.hazards.is_empty());
    s.position = Vec2::ZERO;
    hazards_tick(&mut s, 120);
    assert_eq!(s.hp, after);
}
#[test]
fn spirit_wards_are_attackable_capped_lifetime_and_reduce_only_their_living_owner() {
    let (mut s, id) = fixture(BossId::MorbentFel);
    let hp = s.enemies.iter().find(|e| e.id == id).unwrap().hp;
    action(
        &mut s,
        id,
        Action::Wards {
            count: 2,
            hp_fraction: 0.03,
            lifetime: 15.,
            radius: 6.,
        },
    );
    assert_eq!(s.boss_horde.wards.len(), 2);
    for w in &s.boss_horde.wards {
        let e = s.enemies.iter().find(|e| e.id == w.id).unwrap();
        assert!((e.max_hp - hp * 0.03).abs() < 0.01);
        assert_eq!(e.speed, 0.);
        assert_eq!(s.ward_adjusted_damage(e.id, 100.), 100.);
    }
    assert_eq!(s.ward_adjusted_damage(id, 100.), 25.);
    assert_eq!(s.ward_adjusted_damage(id, 0.5), 1.);
    s.apply_hit(Hit {
        attack_id: None,
        target: id,
        skill: SkillId::Cleave,
        damage: 100.,
        critical: false,
    });
    assert_eq!(s.enemies.iter().find(|e| e.id == id).unwrap().hp, hp - 25.);
    let wards: Vec<_> = s.boss_horde.wards.iter().map(|w| w.id).collect();
    for w in wards {
        s.apply_hit(Hit {
            attack_id: None,
            target: w,
            skill: SkillId::Cleave,
            damage: 1e9,
            critical: false,
        });
    }
    assert_eq!(s.ward_adjusted_damage(id, 100.), 100.);
    action(
        &mut s,
        id,
        Action::Wards {
            count: 2,
            hp_fraction: 0.03,
            lifetime: 15.,
            radius: 6.,
        },
    );
    s.ticks = 900;
    let mut state = std::mem::take(&mut s.boss_horde);
    s.tick_wards(&mut state);
    assert!(state.wards.is_empty());
    s.boss_horde = state;
    action(
        &mut s,
        id,
        Action::Wards {
            count: 2,
            hp_fraction: 0.03,
            lifetime: 15.,
            radius: 6.,
        },
    );
    s.enemies.retain(|e| e.id != id);
    s.tick_boss_hordes();
    assert!(!s.enemies.iter().any(|e| e.archetype_id == 9609));
}
#[test]
fn pull_is_delayed_in_range_and_volley_has_seven_independent_impact_points() {
    let (mut s, id) = fixture(BossId::MorbentFel);
    let origin = s.position;
    action(
        &mut s,
        id,
        Action::Pull {
            spell: 21147,
            cast: 1.2,
        },
    );
    s.ticks = 71;
    s.tick_boss_hordes();
    assert_eq!(s.position, origin);
    s.ticks = 72;
    s.tick_boss_hordes();
    assert!(s.position.distance(Vec2::new(15., 0.)) < 10.);
    s.position = Vec2::new(-30., 0.);
    action(
        &mut s,
        id,
        Action::Pull {
            spell: 21147,
            cast: 1.2,
        },
    );
    assert!(!s
        .boss_horde
        .actions
        .iter()
        .any(|a| matches!(a.action, Action::PullLand)));
    s.position = Vec2::ZERO;
    action(
        &mut s,
        id,
        Action::Volley {
            spell: 686,
            count: 7,
        },
    );
    let h = &s.boss_horde.hazards;
    assert_eq!(h.len(), 7);
    assert_eq!(h[0].snapshot.position, Vec2::ZERO);
    for hazard in &h[1..] {
        let distance = hazard.snapshot.position.length();
        assert!((2. ..6.).contains(&distance));
        assert!(hazard.first >= s.ticks + 36);
    }
}
