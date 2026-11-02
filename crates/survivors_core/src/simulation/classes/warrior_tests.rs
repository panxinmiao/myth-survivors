use super::*;

#[test]
fn queued_cleave_and_nested_free_whirlwinds_keep_separate_attack_contacts() {
    let mut s = fixture(SkillId::Cleave);
    talent_ranks(&mut s, &[(13, 5), (14, 5), (17, 1)]);
    let victim = target(&mut s, Vec2::new(2., 0.));
    let survivor = target(&mut s, Vec2::new(3., 0.));
    let mut queued = Vec::new();
    s.cast_class_skill(SkillId::Cleave, &mut queued); // attack 1, outer queue
    s.warrior_free_cast(SkillId::Whirlwind); // attack 2, local queue first
    assert!(s.melee.attack_outcomes[&1].1.is_empty());
    assert_eq!(s.melee.attack_outcomes[&2].1.len(), 2);
    s.enemies.iter_mut().find(|e| e.id == victim).unwrap().hp = 1.;
    s.warrior.rampage_kills = 6; // attack 1's kill triggers attack 3 inside apply_hit
    s.apply_queued_hits(queued);
    let result: Vec<_> = s
        .events
        .iter()
        .filter_map(|e| match e {
            Event::MeleeAttackResolved {
                attack_id,
                skill,
                hits,
            } => Some((
                *attack_id,
                *skill,
                hits.iter().map(|h| h.target).collect::<Vec<_>>(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        result,
        vec![
            (1, SkillId::Cleave, vec![victim, survivor]),
            (2, SkillId::Whirlwind, vec![victim, survivor]),
            (3, SkillId::Whirlwind, vec![survivor])
        ]
    );
    assert!(s.melee.attack_outcomes.is_empty());
}

#[test]
fn melee_presentation_retains_direct_killing_contacts_without_including_procs() {
    let mut s = fixture(SkillId::Cleave);
    equip(&mut s, "legendary:cleave");
    let victim = target(&mut s, Vec2::new(2., 0.));
    let neighbor = target(&mut s, Vec2::new(3., 0.));
    s.enemies[0].hp = 1.;
    let source_id = s.enemies[0].archetype_id;
    let mut hits = Vec::new();
    assert!(s.cast_class_skill(SkillId::Cleave, &mut hits));
    let direct = hits.len();
    let start = s
        .events
        .iter()
        .position(|e| matches!(e, Event::MeleeAttackStarted { .. }))
        .unwrap();
    assert!(matches!(
        s.events[start + 1],
        Event::Cast {
            skill: SkillId::Cleave,
            ..
        }
    ));
    hits[0].critical = true;
    s.apply_queued_hits(hits);
    let resolved = s
        .events
        .iter()
        .find_map(|e| match e {
            Event::MeleeAttackResolved {
                attack_id, hits, ..
            } => Some((*attack_id, hits)),
            _ => None,
        })
        .unwrap();
    assert_eq!(resolved.0, 1);
    assert_eq!(resolved.1.len(), direct);
    let h = resolved.1.iter().find(|h| h.target == victim).unwrap();
    assert!(h.critical);
    assert_eq!(h.creature_source_id, source_id);
    assert!(!s.enemies.iter().any(|e| e.id == victim));
    assert!(resolved.1.iter().any(|h| h.target == neighbor));
    assert!(s.melee.attack_outcomes.is_empty());
}

#[test]
fn periodic_warrior_hits_do_not_start_or_resolve_an_animation_attack() {
    let mut s = fixture(SkillId::Rend);
    target(&mut s, Vec2::new(2., 0.));
    let mut hits = Vec::new();
    s.cast_class_skill(SkillId::Rend, &mut hits);
    s.ticks += 1;
    s.tick_warrior(&mut hits);
    s.apply_queued_hits(hits);
    assert!(s.events.iter().any(|e| matches!(
        e,
        Event::PeriodicHit {
            skill: SkillId::Rend,
            ..
        }
    )));
    assert!(!s.events.iter().any(|e| matches!(
        e,
        Event::MeleeAttackStarted { .. } | Event::MeleeAttackResolved { .. }
    )));
}

#[test]
fn rend_uses_source_level_layer_cap_and_snapshot_aura() {
    let mut s = fixture(SkillId::Rend);
    let target = target(&mut s, Vec2::new(2., 0.));
    s.level = 30;
    for _ in 0..3 {
        assert!(s.cast_class_skill(SkillId::Rend, &mut vec![]));
    }
    assert!(!s.cast_class_skill(SkillId::Rend, &mut vec![]));
    assert_eq!(s.warrior.bleeds.len(), 3);
    let rows = s.snapshot().dot_effects;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].target, target);
    assert_eq!(rows[0].stacks, 3);
    assert!(rows[0].remaining > 0.);
    s.command(Command::Restart).unwrap();
    assert!(s.snapshot().dot_effects.is_empty());
}

#[test]
fn applied_demoralizing_shout_exports_the_same_active_rule_deadline() {
    let mut sim = fixture(SkillId::DemoralizingShout);
    let victim = target(&mut sim, Vec2::new(2., 0.));
    let mut hits = Vec::new();
    assert!(sim.cast_class_skill(SkillId::DemoralizingShout, &mut hits));
    sim.apply_queued_hits(hits);
    assert!(sim.warrior_enemy_multiplier(victim) < 1.);
    let aura = sim.snapshot().class_debuffs[0];
    assert_eq!(
        (aura.target, aura.spell_id),
        (victim, SkillId::DemoralizingShout.definition().spell_id)
    );
    near(
        aura.remaining,
        sim.skill(SkillId::DemoralizingShout).status_duration,
    );
    sim.ticks += seconds_to_ticks(aura.remaining);
    assert_eq!(sim.warrior_enemy_multiplier(victim), 1.);
    assert!(sim.snapshot().class_debuffs.is_empty());
}

fn fixture(skill: SkillId) -> Simulation {
    let mut c = Config::for_content(ClassId::Warrior, RegionId::Elwynn);
    c.max_enemies = 0;
    c.bosses.clear();
    c.obstacles.clear();
    let mut s = Simulation::with_config(81, c);
    s.phase = Phase::Playing;
    s.waiting_for_movement = false;
    s.cooldowns.fill(0.);
    s.skill_levels.fill(0);
    s.skill_levels[skill.index()] = 1;
    s.skill_order = vec![skill];
    s
}
fn target(s: &mut Simulation, p: Vec2) -> EntityId {
    let id = s.add_enemy(
        p,
        &EnemyArchetype {
            hp: 10000.,
            damage: 0.,
            speed: 0.,
            ..EnemyArchetype::default()
        },
    );
    let e = s.enemies.last_mut().unwrap();
    e.hp = 10000.;
    e.max_hp = 10000.;
    id
}
fn near(a: f32, b: f32) {
    assert!(
        (a - b).abs() < 0.002 + a.abs().max(b.abs()) * 0.000001,
        "{a} != {b}"
    );
}
fn equip(s: &mut Simulation, key: &str) {
    let id = JewelryId::from_key(key).unwrap();
    let revision = s
        .equipment
        .open_offer(EquipmentSource::Guardian, &[(id, 4)])
        .unwrap()
        .revision;
    s.equipment.choose(0, revision).unwrap();
}
fn talent_ranks(s: &mut Simulation, ranks: &[(usize, u8)]) {
    let mut p = TalentProfileSnapshot::for_class(ClassId::Warrior);
    p.total_xp = 100_000;
    for &(i, n) in ranks {
        p.loadouts[0][i] = n;
    }
    s.talents = TalentProfile::from_snapshot(p).expect("valid source-gated test loadout");
}
fn health(s: &Simulation, id: EntityId) -> f32 {
    s.enemies.iter().find(|e| e.id == id).map_or(0., |e| e.hp)
}

#[test]
fn legendary_execute_splashes_without_recursion_and_resets_only_on_kill_with_half_second_gate() {
    let mut s = fixture(SkillId::Execute);
    equip(&mut s, "legendary:execute");
    let victim = target(&mut s, Vec2::new(2., 0.));
    let neighbor = target(&mut s, Vec2::new(3., 0.));
    s.enemies[0].hp = 1.;
    s.cooldowns[SkillId::Execute.index()] = 5.;
    s.apply_hit(Hit {
        attack_id: None,
        target: victim,
        skill: SkillId::Execute,
        damage: 10.,
        critical: false,
    });
    near(s.cooldowns[SkillId::Execute.index()], 0.);
    near(health(&s, neighbor), 9990.); // execute doubles below30%, then50% splash
    let victim2 = target(&mut s, Vec2::new(2., 0.));
    s.enemies.last_mut().unwrap().hp = 1.;
    s.cooldowns[SkillId::Execute.index()] = 5.;
    s.apply_hit(Hit {
        attack_id: None,
        target: victim2,
        skill: SkillId::Execute,
        damage: 10.,
        critical: false,
    });
    near(s.cooldowns[SkillId::Execute.index()], 5.);
    let victim3 = target(&mut s, Vec2::new(2., 0.));
    s.enemies.last_mut().unwrap().hp = 1.;
    s.ticks = 30;
    s.apply_hit(Hit {
        attack_id: None,
        target: victim3,
        skill: SkillId::Execute,
        damage: 10.,
        critical: false,
    });
    near(s.cooldowns[SkillId::Execute.index()], 0.);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::AmuletHit { .. }))
            .count(),
        3
    );
}
#[test]
fn legendary_bloodthirst_first_hit_is_per_cast_including_echo_and_never_shrinks_other_shields() {
    let mut s = fixture(SkillId::Bloodthirst);
    equip(&mut s, "legendary:bloodthirst");
    for x in [1., 2., 3., 4., 5.] {
        target(&mut s, Vec2::new(x, 0.));
    }
    let mut hits = vec![];
    s.cast_once(SkillId::Bloodthirst, &mut hits);
    s.cast_once(SkillId::Bloodthirst, &mut hits);
    assert_eq!(hits.len(), 10);
    for (i, h) in hits.into_iter().enumerate() {
        s.apply_hit(h);
        if i == 0 || i == 5 {
            near(s.hero_shield, s.max_hp() * 0.3);
            s.hero_shield = 0.;
        } else {
            near(s.hero_shield, 0.);
        }
    }
    s.hero_shield = s.max_hp() * 0.8;
    let mut hits = vec![];
    s.cast_once(SkillId::Bloodthirst, &mut hits);
    s.apply_hit(hits[0]);
    near(s.hero_shield, s.max_hp() * 0.8);
    assert!(s.events.iter().any(|e| matches!(
        e,
        Event::Hit {
            skill: SkillId::Bloodthirst,
            ..
        }
    )));
}
#[test]
fn legendary_melee_bleeds_have_six_ticks_and_survive_neck_swap() {
    for (skill, key) in [
        (SkillId::Cleave, "legendary:cleave"),
        (SkillId::MortalStrike, "legendary:mortal_strike"),
        (SkillId::Bloodthirst, "legendary:bloodthirst"),
    ] {
        let mut s = fixture(skill);
        equip(&mut s, key);
        let id = target(&mut s, Vec2::new(2., 0.));
        s.apply_hit(Hit {
            attack_id: None,
            target: id,
            skill,
            damage: 100.,
            critical: false,
        });
        equip(&mut s, "mark_of_fordring");
        for tick in [1, 61, 121, 181, 241, 301] {
            s.ticks = tick;
            s.step_amulets();
        }
        near(health(&s, id), 9820.);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(
                    e,
                    Event::AmuletHit {
                        spell_id: 12721,
                        ..
                    }
                ))
                .count(),
            6
        );
    }
}
#[test]
fn legendary_rend_explodes_on_bleeding_death_including_final_tick_and_caps_at_two_per_second() {
    let mut s = fixture(SkillId::Rend);
    equip(&mut s, "legendary:rend");
    let ids: Vec<_> = (0..4)
        .map(|i| target(&mut s, Vec2::new(2. + i as f32, 0.)))
        .collect();
    s.cast_once(SkillId::Rend, &mut vec![]);
    for id in &ids[..3] {
        s.enemies.iter_mut().find(|e| e.id == *id).unwrap().hp = 1.;
        s.apply_hit(Hit {
            attack_id: None,
            target: *id,
            skill: SkillId::Cleave,
            damage: 2.,
            critical: false,
        });
    }
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::AmuletBurst { spell_id: 772, .. }))
            .count(),
        2
    );
    let mut s = fixture(SkillId::Rend);
    equip(&mut s, "legendary:rend");
    let id = target(&mut s, Vec2::new(2., 0.));
    target(&mut s, Vec2::new(3., 0.));
    s.cast_once(SkillId::Rend, &mut vec![]);
    let damage = s.skill(SkillId::Rend).damage;
    let b = s
        .warrior
        .bleeds
        .iter_mut()
        .find(|b| b.target == id)
        .unwrap();
    b.remaining = 1;
    s.enemies.iter_mut().find(|e| e.id == id).unwrap().hp = damage * 0.5;
    s.ticks = 1;
    s.tick_warrior(&mut vec![]);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::AmuletBurst { spell_id: 772, .. }))
            .count(),
        1
    );
}
#[test]
fn all_eleven_necklaces_modify_only_their_spell_and_stun_shouts_and_shields_are_live() {
    for skill in SkillId::WARRIOR {
        let mut s = fixture(skill);
        let base = s.skill(skill);
        equip(&mut s, &format!("legendary:{}", skill.definition().key));
        let upgraded = s.skill(skill);
        assert!(
            upgraded.damage > base.damage
                || upgraded.duration > base.duration
                || upgraded.target_count > base.target_count
                || upgraded.status_amount > base.status_amount,
            "{skill:?}"
        );
        assert_eq!(
            s.equipment.spell_bonuses(SkillId::Fireball),
            SpellAmuletBonuses::default()
        );
    }
    for skill in [
        SkillId::Whirlwind,
        SkillId::ThunderClap,
        SkillId::DemoralizingShout,
    ] {
        let mut s = fixture(skill);
        equip(&mut s, &format!("legendary:{}", skill.definition().key));
        let id = target(&mut s, Vec2::new(2., 0.));
        let mut hits = vec![];
        s.cast_once(skill, &mut hits);
        for h in hits {
            s.apply_hit(h);
        }
        assert!(s.talent_stunned(id));
    }
    let mut s = fixture(SkillId::BattleShout);
    equip(&mut s, "legendary:battle_shout");
    s.cast_once(SkillId::BattleShout, &mut vec![]);
    near(s.warrior.shout_strength, 0.8);
    near(s.warrior_buff_remaining(), 22.4);
}
#[test]
fn warrior_deep_wounds_and_flurry_do_not_recursively_proc() {
    let mut s = fixture(SkillId::Cleave);
    talent_ranks(&mut s, &[(0, 5), (1, 5), (4, 1)]);
    let id = target(&mut s, Vec2::new(2., 0.));
    s.apply_hit(Hit {
        attack_id: None,
        target: id,
        skill: SkillId::Cleave,
        damage: 100.,
        critical: true,
    });
    for _ in 0..361 {
        s.ticks += 1;
        s.tick_warrior(&mut vec![]);
    }
    near(health(&s, id), 9820.);
    assert!(s.warrior.bleeds.is_empty());
    let mut s = fixture(SkillId::Bloodthirst);
    talent_ranks(
        &mut s,
        &[
            (13, 5),
            (14, 5),
            (15, 5),
            (16, 3),
            (17, 1),
            (18, 1),
            (21, 1),
        ],
    );
    let id = target(&mut s, Vec2::new(2., 0.));
    s.apply_hit(Hit {
        attack_id: None,
        target: id,
        skill: SkillId::Bloodthirst,
        damage: 100.,
        critical: false,
    });
    near(health(&s, id), 9860.);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::Hit { .. }))
            .count(),
        2
    );
}
#[test]
fn warrior_shield_mastery_contributes_absorb_then_fortified_caps_without_reducing_it() {
    let mut s = fixture(SkillId::ShieldSlam);
    talent_ranks(
        &mut s,
        &[
            (26, 5),
            (27, 5),
            (28, 3),
            (29, 5),
            (30, 1),
            (31, 1),
            (35, 3),
            (36, 1),
        ],
    );
    target(&mut s, Vec2::new(2., 0.));
    s.cast_once(SkillId::ShieldSlam, &mut vec![]);
    near(s.hero_shield, s.max_hp() * 0.22);
    s.cast_once(SkillId::ShieldSlam, &mut vec![]);
    near(s.hero_shield, s.max_hp() * 0.34);
    s.cast_once(SkillId::ShieldSlam, &mut vec![]);
    near(s.hero_shield, s.max_hp() * 0.42);
    let damage = s.bonuses().damage;
    s.hero_shield = 0.;
    near(damage - s.bonuses().damage, 0.2);
}
#[test]
fn cleave_is_melee_hits_three_in_reach_and_never_creates_missiles() {
    let mut s = fixture(SkillId::Cleave);
    for x in [2., 3., 4., 5., 15.] {
        target(&mut s, Vec2::new(x, 0.));
    }
    let mut hits = vec![];
    assert!(s.cast_once(SkillId::Cleave, &mut hits));
    assert_eq!(hits.len(), 3);
    assert!(s.projectiles.is_empty());
    for h in hits {
        s.apply_hit(h);
    }
    assert_eq!(s.enemies.iter().filter(|e| e.hp < e.max_hp).count(), 3);
    s.enemies
        .iter_mut()
        .for_each(|e| e.position = Vec2::new(20., 0.));
    assert!(!s.cast_once(SkillId::Cleave, &mut vec![]));
}
#[test]
fn execute_prioritizes_elite_and_doubles_only_below_thirty_percent() {
    let mut s = fixture(SkillId::Execute);
    let low = target(&mut s, Vec2::new(2., 0.));
    let elite = target(&mut s, Vec2::new(4., 0.));
    s.enemies[0].hp = 1.;
    s.enemies[1].elite = true;
    let mut hits = vec![];
    s.cast_once(SkillId::Execute, &mut hits);
    assert_eq!(hits[0].target, elite);
    let h = Hit {
        attack_id: None,
        target: elite,
        skill: SkillId::Execute,
        damage: 10.,
        critical: false,
    };
    near(s.warrior_adjust_hit(h).damage, 10.);
    s.enemies[1].hp = s.enemies[1].max_hp * 0.29;
    near(s.warrior_adjust_hit(h).damage, 20.);
    assert_ne!(low, elite);
}
#[test]
fn rend_is_attached_dot_and_haste_adds_ticks_without_shortening_duration() {
    let mut s = fixture(SkillId::Rend);
    let id = target(&mut s, Vec2::new(3., 0.));
    let skill = s.skill(SkillId::Rend);
    near(skill.duration, 7.);
    assert_eq!(skill.periodic_ticks, 7);
    assert!(s.cast_once(SkillId::Rend, &mut vec![]));
    s.position = Vec2::new(30., 30.);
    let before = s.enemies[0].hp;
    for _ in 0..420 {
        s.ticks += 1;
        s.tick_warrior(&mut vec![]);
    }
    near(before - s.enemies[0].hp, skill.damage * 7.);
    assert_eq!(s.enemies[0].id, id);
    assert!(s.warrior.bleeds.is_empty());
    let j = JewelryId::from_key("seal_damned").unwrap();
    {
        let revision = s
            .equipment
            .open_offer(EquipmentSource::Cache, &[(j, 0)])
            .unwrap()
            .revision;
        s.equipment.choose(0, revision).unwrap();
        let faster = s.skill(SkillId::Rend);
        near(faster.duration, 7.);
        assert!(faster.periodic_ticks > skill.periodic_ticks);
    }
}
#[test]
fn battle_shout_and_demoralizing_shout_change_real_combat_then_expire() {
    let mut s = fixture(SkillId::BattleShout);
    let base = s.bonuses().damage;
    s.cast_once(SkillId::BattleShout, &mut vec![]);
    near(s.bonuses().damage - base, 0.4);
    assert!(s.snapshot().hero.battle_shout_remaining > 11.);
    s.skill_levels[SkillId::DemoralizingShout.index()] = 1;
    let target = target(&mut s, Vec2::new(3., 0.));
    s.cast_once(SkillId::DemoralizingShout, &mut vec![]);
    let hp = s.hp;
    s.receive_damage(20., target);
    near(hp - s.hp, 13.);
    s.ticks = 700;
    s.tick_warrior(&mut vec![]);
    near(s.bonuses().damage, base);
    near(s.warrior_enemy_multiplier(target), 1.);
}
#[test]
fn bloodrage_uses_bounded_hit_tokens_and_requires_full_rage_not_timer_alone() {
    let mut s = fixture(SkillId::Bloodrage);
    let target = target(&mut s, Vec2::new(3., 0.));
    for _ in 0..600 {
        s.ticks += 1;
        s.tick_warrior(&mut vec![]);
    }
    near(s.warrior.rage, 0.);
    assert!(!s.events.iter().any(|e| matches!(
        e,
        Event::Cast {
            skill: SkillId::Bloodrage,
            ..
        }
    )));
    s.warrior.tokens = 2.;
    for _ in 0..100 {
        s.warrior_on_hit(
            Hit {
                attack_id: None,
                target,
                skill: SkillId::Cleave,
                damage: 1.,
                critical: false,
            },
            Vec2::new(3., 0.),
            10000.,
            false,
        );
    }
    near(s.warrior.rage, 2.);
    s.warrior.rage = 100.;
    let hp = s.enemies[0].hp;
    s.tick_warrior(&mut vec![]);
    near(s.warrior.rage, 0.);
    assert!(s.enemies[0].hp < hp);
    assert!(s.cooldowns[SkillId::Bloodrage.index()] > 10.);
    s.warrior.rage = 30.;
    s.warrior.last_hit = s.ticks;
    s.ticks += 181;
    for _ in 0..60 {
        s.tick_warrior(&mut vec![]);
    }
    near(s.warrior.rage, 15.);
}
#[test]
fn class_pool_and_profile_validation_are_isolated_and_restart_clears_rage() {
    for class in ClassId::ALL {
        let mut s = Simulation::with_config(13, Config::for_content(class, RegionId::Elwynn));
        assert_eq!(s.snapshot().skills[0].id, class.initial_skill());
        let other = if class == ClassId::Mage {
            ClassId::Warrior
        } else {
            ClassId::Mage
        };
        let before = s.state_hash();
        assert!(s
            .restore_talents(TalentProfileSnapshot::for_class(other))
            .is_err());
        assert_eq!(s.state_hash(), before);
        let gear = GearId::from_parts_for_class(other, 0, 0).unwrap();
        assert!(s
            .restore_gear(GearProfileSnapshot {
                owned: vec![gear],
                equipped: [None; crate::GEAR_SLOT_COUNT]
            })
            .is_err());
        s.phase = Phase::Playing;
        s.roll_offer();
        for c in &s.offer.as_ref().unwrap().choices {
            if let UpgradeKind::Skill(skill) = c.kind {
                assert_eq!(skill.class_id(), class);
            }
        }
    }
    let mut s = fixture(SkillId::Bloodrage);
    s.warrior.rage = 78.;
    s.warrior.shout_until = 900;
    s.command(Command::Restart).unwrap();
    near(s.snapshot().hero.power, 0.);
    near(s.snapshot().hero.battle_shout_remaining, 0.);
    assert_eq!(s.snapshot().skills[0].id, SkillId::Cleave);
}
#[test]
fn all_content_combinations_replay_and_duskwood_never_spawns_elwynn_guardians() {
    for class in ClassId::ALL {
        for region in RegionId::ALL {
            let mut config = Config::for_content(class, region);
            config.hero_hp = 1e9;
            config.xp_rate = 0.;
            config.enemy_density = 0.;
            config.obstacles.clear();
            let final_seconds = config.victory_seconds;
            let mut a = Simulation::with_config(919, config.clone());
            let mut b = Simulation::with_config(919, config);
            a.command(Command::Start).unwrap();
            b.command(Command::Start).unwrap();
            a.command(Command::Move(Vec2::new(1., 0.))).unwrap();
            b.command(Command::Move(Vec2::new(1., 0.))).unwrap();
            a.skill_levels.fill(0);
            b.skill_levels.fill(0);
            a.step(1. / 60.);
            b.step(1. / 60.);
            a.command(Command::Move(Vec2::ZERO)).unwrap();
            b.command(Command::Move(Vec2::ZERO)).unwrap();
            // New regions run 18/20 minutes. Environmental hazards can also
            // defeat a guardian and grant a direct level despite xp_rate=0.
            // Resolve the same public choices on each render boundary so a
            // real reward modal cannot silently stop this clock replay.
            for _ in 0..((final_seconds + 5.) * 30.) as usize + 1024 {
                a.step(1. / 30.);
                b.step(1. / 60.);
                b.step(1. / 60.);
                for sim in [&mut a, &mut b] {
                    for _ in 0..64 {
                        let command = if let Some(offer) = &sim.offer {
                            Command::ChooseUpgrade {
                                index: 0,
                                offer_revision: offer.revision,
                            }
                        } else if let Some(offer) = sim.equipment.snapshot().offer {
                            Command::ChooseEquipment {
                                index: 0,
                                revision: offer.revision,
                            }
                        } else {
                            break;
                        };
                        sim.command(command).unwrap();
                        sim.skill_levels.fill(0);
                    }
                }
                if a.elapsed() >= final_seconds + 5. || matches!(a.phase, Phase::Won | Phase::Lost)
                {
                    break;
                }
            }
            assert_eq!(a.state_hash(), b.state_hash(), "{class:?} {region:?}");
            assert!(
                a.elapsed() >= final_seconds,
                "{class:?} {region:?}: elapsed={} phase={:?} hp={} guardians={} pending_levels={} equipment_offer={:?}",
                a.elapsed(),
                a.phase,
                a.hp,
                a.guardians.kills,
                a.pending_levels,
                a.snapshot().equipment.offer
            );
            assert_eq!(a.bosses.iter().filter(|b| b.spawned).count(), 5);
            if region == RegionId::Duskwood {
                assert!(a
                    .guardian_snapshot()
                    .lairs
                    .iter()
                    .all(|l| (709..=711).contains(&l.archetype_id)));
                assert!(a
                    .enemies
                    .iter()
                    .all(|e| (700..=711).contains(&e.archetype_id)
                        || (790..=794).contains(&e.archetype_id)
                        || [9600, 9607, 9609].contains(&e.archetype_id)));
            }
        }
    }
}
