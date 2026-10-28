use super::*;
fn sim(class: ClassId) -> Simulation {
    let mut config = Config::for_content(class, RegionId::Elwynn);
    config.max_enemies = 0;
    config.bosses.clear();
    config.obstacles.clear();
    config.victory_seconds = 20000.;
    let mut sim = Simulation::with_config(72, config);
    sim.command(Command::Start).unwrap();
    sim.command(Command::Move(Vec2::new(1., 0.))).unwrap();
    sim.command(Command::Move(Vec2::ZERO)).unwrap();
    sim
}
fn enemy(s: &mut Simulation, p: Vec2, hp: f32) -> EntityId {
    s.add_enemy(
        p,
        &EnemyArchetype {
            hp,
            speed: 0.,
            damage: 0.,
            ..EnemyArchetype::default()
        },
    );
    let enemy = s.enemies.last_mut().unwrap();
    // The helper fixes HP after source regional spawn scaling.
    enemy.hp = hp;
    enemy.max_hp = hp;
    enemy.id
}
fn learn(s: &mut Simulation, id: SkillId) {
    s.skill_levels[id.index()] = 1;
    if !s.skill_order.contains(&id) {
        s.skill_order.push(id)
    }
}
fn hit(skill: SkillId, target: EntityId, damage: f32) -> Hit {
    Hit {
        skill,
        target,
        damage,
        critical: false,
        attack_id: None,
    }
}

#[test]
fn faerie_fire_fixed_steps_mark_and_arc_without_a_fake_cast_cooldown() {
    let mut s = sim(ClassId::Druid);
    s.position = Vec2::ZERO;
    learn(&mut s, SkillId::FaerieFire);
    let marked = enemy(&mut s, Vec2::new(0., -8.), 10000.);
    let neighbour = enemy(&mut s, Vec2::new(2., -8.), 10000.);
    let unused_timer = s.cooldowns[SkillId::FaerieFire.index()];
    for _ in 0..120 {
        s.step(FIXED_DT);
        assert_eq!(s.skill(SkillId::FaerieFire).cooldown_remaining, 0.);
    }
    assert_eq!(s.cooldowns[SkillId::FaerieFire.index()], unused_timer);
    assert_eq!(
        s.snapshot().class_marks,
        vec![ClassMarkSnapshot {
            skill: SkillId::FaerieFire,
            target: marked,
        }]
    );
    assert!(
        s.events.iter().any(|event| matches!(event,
            Event::Hit { skill: SkillId::FaerieFire, target, damage, .. }
                if *target == neighbour && *damage > 0.
        )),
        "ordinary Wrath hits must drive real neighbouring damage"
    );
    assert!(
        s.events
            .iter()
            .any(|event| matches!(event, Event::SourceSpellVisual { spell_id: 8921, .. })),
        "source 1459514bf uses Moonfire art for the arc hit"
    );
    assert!(
        !s.events.iter().any(|event| matches!(
            event,
            Event::Cast {
                skill: SkillId::FaerieFire,
                ..
            }
        )),
        "reactive marks are not a repeating direct cast"
    );
    assert!(s.enemies.iter().find(|e| e.id == neighbour).unwrap().hp < 10000.);
    s.command(Command::Restart).unwrap();
    assert!(s.snapshot().class_marks.is_empty());
}

#[test]
fn faerie_fire_preserves_equal_marks_but_preempts_them_for_elites_and_bosses() {
    let mut s = sim(ClassId::Druid);
    s.position = Vec2::ZERO;
    learn(&mut s, SkillId::FaerieFire);
    let ordinary = enemy(&mut s, Vec2::new(0., -8.), 10000.);
    s.tick_class_reactives(&mut vec![]);
    let closer = enemy(&mut s, Vec2::new(0., -3.), 10000.);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, ordinary);
    s.enemies.iter_mut().find(|e| e.id == closer).unwrap().elite = true;
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, closer);
    let boss = enemy(&mut s, Vec2::new(0., -12.), 10000.);
    s.enemies.iter_mut().find(|e| e.id == boss).unwrap().boss = true;
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, boss);
    // The readback must stop the State kit even in the tick before mark cleanup.
    s.enemies.iter_mut().find(|e| e.id == boss).unwrap().hp = 0.;
    assert!(s.snapshot().class_marks.is_empty());
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, closer);
}

#[test]
fn faerie_fire_retargets_awakened_guardians_and_releases_distant_marks() {
    let mut s = sim(ClassId::Druid);
    s.config.max_enemies = 32;
    learn(&mut s, SkillId::FaerieFire);
    s.ticks = seconds_to_ticks(20.);
    s.tick_guardians();
    let lair = s.guardian_snapshot().lairs[0].clone();
    let guardian = lair.entity_id.unwrap();
    s.position = lair.position + Vec2::new(25., 0.);
    let nearby = s.position + Vec2::new(0., -3.);
    let ordinary = enemy(&mut s, nearby, 10000.);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, ordinary);
    s.position = lair.position + Vec2::new(19., 0.);
    s.tick_guardians();
    assert_eq!(s.guardian_status(guardian), Some(GuardianStatus::Awake));
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, guardian);

    // A mark has the source 1.5x retention radius, not the ordinary acquisition radius.
    let range = s.skill(SkillId::FaerieFire).range;
    s.enemies
        .iter_mut()
        .find(|e| e.id == guardian)
        .unwrap()
        .position = s.position + Vec2::new(range * 1.4, 0.);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, guardian);
    s.enemies
        .iter_mut()
        .find(|e| e.id == guardian)
        .unwrap()
        .position = s.position + Vec2::new(range * 1.5 + 0.01, 0.);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.snapshot().class_marks[0].target, ordinary);
}

#[test]
fn reactive_hud_reads_real_trigger_timers_and_freezes_during_pause() {
    let mut s = sim(ClassId::Shaman);
    learn(&mut s, SkillId::CallOfFlame);
    assert_eq!(s.skill(SkillId::CallOfFlame).cooldown_remaining, 0.);
    let p = s.position + Vec2::new(2., 0.);
    enemy(&mut s, p, 10000.);
    s.class_totem_expired(s.position, &mut vec![]);
    let cooldown = s.skill(SkillId::CallOfFlame).cooldown;
    assert!((s.skill(SkillId::CallOfFlame).cooldown_remaining - cooldown).abs() <= FIXED_DT);
    s.step(FIXED_DT);
    let remaining = s.skill(SkillId::CallOfFlame).cooldown_remaining;
    assert!(remaining < cooldown && remaining > 0.2);
    s.phase = Phase::Paused;
    s.step(1.);
    assert_eq!(s.skill(SkillId::CallOfFlame).cooldown_remaining, remaining);
    s.phase = Phase::Playing;
    s.ticks += seconds_to_ticks(cooldown);
    assert_eq!(s.skill(SkillId::CallOfFlame).cooldown_remaining, 0.);
}
#[test]
fn mind_flay_uses_source_immediate_cone_and_center_range() {
    let mut s = sim(ClassId::Priest);
    learn(&mut s, SkillId::MindFlay);
    s.position = Vec2::ZERO;
    s.locomotion.facing = 0.;
    let range = s.skill(SkillId::MindFlay).range;
    let front = enemy(&mut s, Vec2::new(0., -range * 0.8), 10000.);
    let side = enemy(&mut s, Vec2::new(range * 0.8, 0.), 10000.);
    let back = enemy(&mut s, Vec2::new(0., range * 0.8), 10000.);
    let outside = enemy(&mut s, Vec2::new(0., -range - 0.01), 10000.);
    let same_center = enemy(&mut s, Vec2::ZERO, 10000.);
    let mut hits = vec![];
    assert!(s.cast_class_skill(SkillId::MindFlay, &mut hits));
    assert_eq!(
        hits.iter().map(|h| h.target).collect::<Vec<_>>(),
        vec![front]
    );
    s.apply_queued_hits(hits);
    assert!(s.enemies.iter().find(|e| e.id == front).unwrap().hp < 10000.);
    for id in [side, back, outside, same_center] {
        assert_eq!(s.enemies.iter().find(|e| e.id == id).unwrap().hp, 10000.);
    }
    assert!(s.classes.dots.is_empty());
    assert!(s.projectiles.is_empty());
}
#[test]
fn source_dot_layers_preserve_old_ticks_and_fill_only_eligible_targets() {
    let mut s = sim(ClassId::Warlock);
    learn(&mut s, SkillId::Corruption);
    s.position = Vec2::ZERO;
    let a = enemy(&mut s, Vec2::new(0., -2.), 100000.);
    let b = enemy(&mut s, Vec2::new(0., -3.), 100000.);
    for (level, cap) in [(1, 1), (14, 1), (15, 2), (30, 3), (45, 4), (100, 4)] {
        s.level = level;
        assert_eq!(s.dot_stack_limit(), cap);
    }
    s.level = 30;
    assert!(s.cast_class_skill(SkillId::Corruption, &mut vec![]));
    assert_eq!(s.classes.dots[0].target, a);
    assert_eq!(s.classes.dots[1].target, b);
    assert_eq!(s.skill(SkillId::Corruption).target_count, 2);
    s.classes.dots[0].remaining = 2;
    let c = enemy(&mut s, Vec2::new(0., -4.), 100000.);
    assert!(s.cast_class_skill(SkillId::Corruption, &mut vec![]));
    assert_eq!(
        s.classes.dots[2].target, c,
        "unaffected ordinary enemies are preferred"
    );
    for _ in 0..3 {
        assert!(s.cast_class_skill(SkillId::Corruption, &mut vec![]));
    }
    assert_eq!(s.classes.dots.len(), 9);
    assert!(s.dot_effects().iter().all(|dot| dot.stacks == 3));
    assert!(
        !s.cast_class_skill(SkillId::Corruption, &mut vec![]),
        "full layers reject a normal recast"
    );
    assert_eq!(
        s.classes.dots[0].remaining, 2,
        "a new layer must not refresh an old layer"
    );
    // Pending simultaneous arrivals can exceed the selection-time cap. Source
    // apply removes only the least remaining layer when the payload arrives.
    s.class_dot(SkillId::Corruption, a, 100., 5., 1., false);
    assert_eq!(s.classes.dots.iter().filter(|d| d.target == a).count(), 3);
    assert!(
        !s.classes
            .dots
            .iter()
            .any(|d| d.target == a && d.remaining == 2)
    );
    let skill = s.skill(SkillId::Corruption);
    let original = SkillId::Corruption.definition();
    let expected = original.damage * 1.4 * 1.4 * (1. + 0.03 * 29. + s.bonuses().damage);
    assert!((skill.damage * skill.periodic_ticks as f32 - expected).abs() < 0.001);
}
#[test]
fn shadowform_affected_target_death_still_fires_on_the_last_dot_tick() {
    let mut s = game_with_talent(ClassId::Priest, "shadowform");
    let victim = enemy(&mut s, Vec2::new(0., -2.), 1000.);
    let neighbor = enemy(&mut s, Vec2::new(0., -3.), 1000.);
    s.enemies.iter_mut().find(|e| e.id == victim).unwrap().hp = 1.;
    s.class_dot(SkillId::ShadowWordPain, victim, 2., 1., 1., false);
    s.ticks += 1;
    s.events.clear();
    s.tick_classes(&mut vec![]);
    assert!(s.enemies.iter().all(|e| e.id != victim));
    assert!(s.enemies.iter().find(|e| e.id == neighbor).unwrap().hp < 1000.);
    assert!(s.events.iter().any(|e| matches!(
        e,
        Event::SourceSpellVisual {
            spell_id: 17616,
            ..
        }
    )));
    assert!(s.classes.dots.iter().all(|d| d.target != victim));
}
#[test]
fn serpent_sting_applies_at_missile_arrival_and_pending_state_restarts_cleanly() {
    let mut s = sim(ClassId::Hunter);
    learn(&mut s, SkillId::SerpentSting);
    s.position = Vec2::ZERO;
    let target = enemy(&mut s, Vec2::new(0., -20.), 100000.);
    assert!(s.cast_class_skill(SkillId::SerpentSting, &mut vec![]));
    assert!(s.classes.dots.is_empty());
    assert_eq!(s.classes.pending_dots.len(), 1);
    assert!(
        !s.events
            .iter()
            .any(|e| matches!(e, Event::DotApplied { .. }))
    );
    assert!(s.events.iter().any(|e| matches!(e, Event::MissileVisual {
        skill: SkillId::SerpentSting, target: t, duration, ..
    } if *t == target && (*duration - 0.5).abs() < 0.0001)));
    let due = s.classes.pending_dots[0].due;
    s.ticks = due - 1;
    s.tick_classes(&mut vec![]);
    assert!(s.classes.dots.is_empty());
    s.ticks = due;
    s.tick_classes(&mut vec![]);
    assert_eq!(s.classes.dots.len(), 1);
    assert!(s.events.iter().any(|e| matches!(e, Event::DotApplied { skill: SkillId::SerpentSting, target: id, .. } if *id == target)));
    assert_eq!(s.snapshot().dot_effects[0].skill, SkillId::SerpentSting);
    assert_eq!(s.snapshot().dot_effects[0].stacks, 1);
    s.ticks += 1;
    let mut hits = vec![];
    s.events.clear();
    s.tick_classes(&mut hits);
    assert!(
        !s.events
            .iter()
            .any(|e| matches!(e, Event::DotApplied { .. }))
    );
    assert!(s.events.iter().any(|e| matches!(
        e,
        Event::PeriodicHit {
            skill: SkillId::SerpentSting,
            ..
        }
    )));
    assert!(!s.events.iter().any(|e| matches!(
        e,
        Event::Hit {
            skill: SkillId::SerpentSting,
            ..
        }
    )));
    s.apply_queued_hits(hits);
    assert!(s.enemies[0].hp < 100000.);
    s.classes.dots.clear();
    assert!(s.cast_class_skill(SkillId::SerpentSting, &mut vec![]));
    s.command(Command::Restart).unwrap();
    assert!(s.classes.dots.is_empty() && s.classes.pending_dots.is_empty());
    assert!(s.snapshot().dot_effects.is_empty());
}
#[test]
fn chain_lightning_damage_uses_source_eighty_millisecond_hops() {
    let mut s = sim(ClassId::Shaman);
    learn(&mut s, SkillId::ChainLightning);
    s.position = Vec2::ZERO;
    let first = enemy(&mut s, Vec2::new(0., -2.), 100000.);
    let second = enemy(&mut s, Vec2::new(0., -3.), 100000.);
    let third = enemy(&mut s, Vec2::new(0., -4.), 100000.);
    let mut hits = vec![];
    assert!(s.cast_class_skill(SkillId::ChainLightning, &mut hits));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, first);
    assert_eq!(s.classes.pending_hits.len(), 2);
    let expected = [
        (second, seconds_to_ticks(0.08)),
        (third, seconds_to_ticks(0.16)),
    ];
    for (target, due) in expected {
        s.ticks = due - 1;
        let mut hits = vec![];
        s.tick_classes(&mut hits);
        assert!(
            hits.iter()
                .all(|h| h.target != target || h.skill != SkillId::ChainLightning)
        );
        s.ticks = due;
        s.tick_classes(&mut hits);
        assert!(
            hits.iter()
                .any(|h| h.target == target && h.skill == SkillId::ChainLightning)
        );
    }
    assert!(s.classes.pending_hits.is_empty());
}
#[test]
fn all_nine_classes_have_disjoint_source_skills_gear_and_starting_spells() {
    let mut ids = std::collections::BTreeSet::new();
    let mut gear = std::collections::BTreeSet::new();
    for class in ClassId::ALL {
        let s = sim(class);
        assert_eq!(s.skill_order[0], class.initial_skill());
        assert_eq!(s.config.hero_hp, class.base_hp());
        for id in class.skills() {
            assert!(ids.insert(id.index()));
            assert_eq!(id.class_id(), class);
            assert!(id.definition().damage.is_finite());
        }
        let all = GearId::for_class(class);
        assert_eq!(all.len(), class.gear_slot_count() * 6);
        for id in all {
            assert!(gear.insert(id.raw()));
            assert_eq!(GearId::from_raw(id.raw()), Some(id));
            assert_eq!(id.class_id(), class);
        }
    }
    assert_eq!(ids.len(), 103);
    assert_eq!(gear.len(), 498);
}
#[test]
fn status_damage_haste_and_health_thresholds_are_source_distinct() {
    let mut rogue = sim(ClassId::Rogue);
    learn(&mut rogue, SkillId::SliceAndDice);
    let before = rogue.bonuses();
    assert!(rogue.cast_class_skill(SkillId::SliceAndDice, &mut vec![]));
    assert!(rogue.bonuses().damage > before.damage);
    assert_eq!(rogue.bonuses().cooldown_haste, before.cooldown_haste);
    learn(&mut rogue, SkillId::AdrenalineRush);
    assert!(rogue.cast_class_skill(SkillId::AdrenalineRush, &mut vec![]));
    assert!(rogue.bonuses().cooldown_haste > before.cooldown_haste);
    assert_eq!(rogue.snapshot().class_buffs.len(), 2);
    let mut paladin = sim(ClassId::Paladin);
    learn(&mut paladin, SkillId::HolyLight);
    learn(&mut paladin, SkillId::DivineShield);
    paladin.hp = paladin.max_hp() * 0.9;
    assert!(!paladin.cast_class_skill(SkillId::HolyLight, &mut vec![]));
    assert!(!paladin.cast_class_skill(SkillId::DivineShield, &mut vec![]));
    paladin.hp = paladin.max_hp() * 0.3;
    assert!(paladin.cast_class_skill(SkillId::DivineShield, &mut vec![]));
    assert_eq!(paladin.class_incoming_multiplier(99), 0.);
}
#[test]
fn shield_snapshot_expires_with_actual_absorb_state() {
    let mut s = sim(ClassId::Priest);
    learn(&mut s, SkillId::PowerWordShield);
    assert!(s.cast_class_skill(SkillId::PowerWordShield, &mut vec![]));
    assert!(s.hero_shield > 0.);
    assert_eq!(s.class_buffs()[0].skill, SkillId::PowerWordShield);
    s.ticks += seconds_to_ticks(s.skill(SkillId::PowerWordShield).duration);
    s.tick_class_buffs(&mut vec![]);
    s.tick_classes(&mut vec![]);
    assert_eq!(s.hero_shield, 0.);
    assert!(s.class_buffs().is_empty());
}
#[test]
fn seal_fate_requires_five_rate_limited_points_and_targets_priority() {
    let mut s = sim(ClassId::Rogue);
    learn(&mut s, SkillId::SealFate);
    let ordinary = enemy(&mut s, Vec2::new(0., -3.), 1000.);
    let elite = enemy(&mut s, Vec2::new(0., -5.), 1000.);
    s.enemies.last_mut().unwrap().elite = true;
    s.classes.combo_tokens = 4.;
    for _ in 0..10 {
        s.class_reactive_hit(
            hit(SkillId::SinisterStrike, ordinary, 1.),
            Vec2::ZERO,
            false,
            &mut vec![],
        )
    }
    assert_eq!(s.classes.combo, 4);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.classes.combo, 4);
    s.classes.combo_tokens = 1.;
    s.class_reactive_hit(
        hit(SkillId::SinisterStrike, ordinary, 1.),
        Vec2::ZERO,
        false,
        &mut vec![],
    );
    let mut hits = vec![];
    s.tick_class_reactives(&mut hits);
    assert_eq!(s.classes.combo, 0);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].target, elite);
    assert_eq!(hits[0].skill, SkillId::SealFate);
}
#[test]
fn soul_fire_shards_respect_cooldown_and_create_a_traveling_projectile() {
    let mut s = sim(ClassId::Warlock);
    learn(&mut s, SkillId::SoulFire);
    let target = enemy(&mut s, Vec2::new(0., -10.), 10000.);
    for _ in 0..20 {
        s.class_reactive_hit(
            hit(SkillId::ShadowBolt, 99, 1.),
            Vec2::ZERO,
            true,
            &mut vec![],
        )
    }
    assert_eq!(s.classes.shards, 1);
    for _ in 0..4 {
        s.ticks = s.classes.shard_next;
        s.class_reactive_hit(
            hit(SkillId::ShadowBolt, 99, 1.),
            Vec2::ZERO,
            true,
            &mut vec![],
        )
    }
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.classes.shards, 0);
    assert_eq!(s.projectiles.len(), 1);
    assert_eq!(s.projectiles[0].target, target);
    assert!((s.projectiles[0].total - 10. / 24.).abs() < 0.001);
}
#[test]
fn marks_modify_real_damage_and_faerie_arcs_are_bounded() {
    let mut hunter = sim(ClassId::Hunter);
    learn(&mut hunter, SkillId::HuntersMark);
    let small = enemy(&mut hunter, Vec2::new(0., -3.), 1000.);
    let large = enemy(&mut hunter, Vec2::new(0., -5.), 5000.);
    hunter.tick_class_reactives(&mut vec![]);
    assert!(hunter.classes.marks.iter().any(|(_, id, _)| *id == large));
    assert!(
        (hunter
            .class_adjust_hit(hit(SkillId::AutoShot, large, 100.))
            .damage
            - 120.)
            .abs()
            < 0.01
    );
    assert_eq!(
        hunter
            .class_adjust_hit(hit(SkillId::AutoShot, small, 100.))
            .damage,
        100.
    );
    let mut druid = sim(ClassId::Druid);
    learn(&mut druid, SkillId::FaerieFire);
    let target = enemy(&mut druid, Vec2::new(0., -3.), 5000.);
    enemy(&mut druid, Vec2::new(1., -3.), 5000.);
    enemy(&mut druid, Vec2::new(-1., -3.), 5000.);
    druid.tick_class_reactives(&mut vec![]);
    let mut hits = vec![];
    for _ in 0..20 {
        druid.class_reactive_hit(
            hit(SkillId::Wrath, target, 100.),
            Vec2::new(0., -3.),
            false,
            &mut hits,
        );
    }
    assert_eq!(hits.len(), 8);
    assert!(
        hits.iter()
            .all(|h| h.target != target && (h.damage - 80.).abs() < 0.01)
    );
}
#[test]
fn lightwell_is_stationary_pulses_and_supports_multiple_instances() {
    let mut s = sim(ClassId::Priest);
    learn(&mut s, SkillId::Lightwell);
    enemy(&mut s, Vec2::new(0., -6.), 10000.);
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.classes.summons.len(), 1);
    let at = s.classes.summons[0].snapshot.position;
    s.position = Vec2::new(6., 0.);
    s.ticks += 60;
    let mut hits = vec![];
    s.tick_class_summons(&mut hits);
    assert_eq!(s.classes.summons[0].snapshot.position, at);
    assert!(
        hits.is_empty(),
        "summon damage settles through its own event"
    );
    assert!(s.enemies[0].hp < 10000.);
    assert_eq!(
        s.events
            .iter()
            .filter(|event| matches!(event,
        Event::SummonHit {spell_id:25912,damage,..} if *damage>0.))
            .count(),
        1
    );
    s.classes.reactive_ready.clear();
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.classes.summons.len(), 2);
}
#[test]
fn call_of_flame_fires_at_totem_expiry_not_each_totem_pulse() {
    let mut s = sim(ClassId::Shaman);
    learn(&mut s, SkillId::MagmaTotem);
    learn(&mut s, SkillId::CallOfFlame);
    enemy(&mut s, Vec2::new(0., -3.), 100000.);
    assert!(s.cast_class_skill(SkillId::MagmaTotem, &mut vec![]));
    let expires = s.classes.summons[0].until;
    s.ticks += 1;
    let mut hits = vec![];
    s.tick_class_summons(&mut hits);
    assert!(hits.iter().all(|h| h.skill != SkillId::CallOfFlame));
    s.ticks = expires;
    hits.clear();
    s.tick_class_summons(&mut hits);
    assert_eq!(
        hits.iter()
            .filter(|h| h.skill == SkillId::CallOfFlame)
            .count(),
        1
    );
    assert!(s.classes.summons.is_empty());
}
#[test]
fn redemption_queue_can_chain_only_once_and_is_limited_to_two_per_second() {
    let mut s = sim(ClassId::Paladin);
    learn(&mut s, SkillId::Redemption);
    enemy(&mut s, Vec2::new(0., -3.), 100000.);
    s.classes.redemption.push((Vec2::ZERO, 1));
    s.classes.redemption.push((Vec2::ZERO, 2));
    s.tick_class_reactives(&mut vec![]);
    assert_eq!(s.classes.redemption.len(), 1);
    for _ in 0..29 {
        s.ticks += 1;
        s.tick_class_reactives(&mut vec![])
    }
    assert_eq!(s.classes.redemption.len(), 1);
    s.ticks += 1;
    s.tick_class_reactives(&mut vec![]);
    assert!(s.classes.redemption.is_empty());
    s.classes.redemption_depth = 2;
    for _ in 0..100 {
        s.class_reactive_hit(
            hit(SkillId::Redemption, 99, 1.),
            Vec2::ZERO,
            true,
            &mut vec![],
        )
    }
    assert!(s.classes.redemption.is_empty());
}
#[test]
fn source_behavior_filter_distinguishes_dot_buff_and_totem() {
    let mut e = SourceEffect {
        tag: 37,
        words: [0; 16],
        skills: &[],
        strings: &[],
    };
    e.words[2] = 0x604;
    assert!(e.matches(2, SkillId::Corruption));
    assert!(!e.matches(2, SkillId::MagmaTotem));
    e.words[2] = 0xa04;
    assert!(e.matches(2, SkillId::MagmaTotem));
    assert!(!e.matches(2, SkillId::Corruption));
    e.words[2] = 0x904;
    assert!(e.matches(2, SkillId::HolyLight));
    assert!(!e.matches(2, SkillId::HolyFire));
}

fn equip_spell_amulet(s: &mut Simulation, skill: SkillId) {
    let id = JewelryId::ALL
        .into_iter()
        .find(|id| id.spell_amulet().is_some_and(|a| a.skill == skill))
        .unwrap();
    let revision = s
        .equipment
        .open_offer(EquipmentSource::Cache, &[(id, 4)])
        .unwrap()
        .revision;
    s.equipment.choose(0, revision).unwrap();
}

fn talent_profile_for(class: ClassId, key: &str) -> TalentProfile {
    let definitions = talents_for_class(class);
    let target = definitions.iter().find(|t| t.key == key).unwrap();
    let mut snapshot = TalentProfileSnapshot::for_class(class);
    snapshot.total_xp = 1_000_000;
    let mut profile = TalentProfile::from_snapshot(snapshot).unwrap();
    fn incompatible(a: &str, b: &str) -> bool {
        [
            ("soul_devourer", "soul_link"),
            ("pact_of_the_annihilan", "butcher"),
            ("leader_of_pack", "cat_form"),
        ]
        .iter()
        .any(|&(x, y)| (a == x && b == y) || (a == y && b == x))
    }
    while profile.ranks()[target.index] < target.max_rank {
        if profile.learn(target.index).is_ok() {
            continue;
        }
        // Add one legal prerequisite point at a time, stopping as soon as the
        // actual target can be learned. Never fabricate an invalid all-max tree.
        let next = definitions
            .iter()
            .filter(|t| {
                t.tree == target.tree && t.row < target.row && !incompatible(t.key, target.key)
            })
            .find(|t| profile.can_learn(t.index).is_ok())
            .unwrap_or_else(|| panic!("no legal path to {class:?}/{key}"));
        profile.learn(next.index).unwrap();
    }
    assert!(profile.spent_points() <= MAX_TALENT_POINTS);
    assert!(TalentProfile::from_snapshot(profile.snapshot()).is_ok());
    profile
}

fn game_with_talent(class: ClassId, key: &str) -> Simulation {
    let mut s = sim(class);
    s.talents = talent_profile_for(class, key);
    s.begin();
    s.waiting_for_movement = false;
    s
}

#[test]
fn every_source_talent_has_a_legal_loadout_and_resolves_its_real_runtime_dependencies() {
    let mut count = 0;
    let mut tags = std::collections::BTreeSet::new();
    for class in ClassId::ALL {
        for node in talents_for_class(class) {
            let s = game_with_talent(class, node.key);
            assert_eq!(s.talents.ranks()[node.index], node.max_rank);
            for (_, effect, _) in active_effects(&s.talents) {
                tags.insert(effect.tag);
                if matches!(effect.tag, 26..=28) {
                    assert!(
                        effect.skill(8).is_some(),
                        "unresolved talent spell {class:?}/{}",
                        node.key
                    );
                }
                if effect.tag == 29 {
                    let va = effect.words[2] as u64 | ((effect.words[3] as u64) << 32);
                    assert!(
                        SOURCE_PETS.iter().any(|pet| pet.source_va == va),
                        "unresolved talent pet"
                    );
                }
            }
            for skill in SkillId::RUNTIME
                .into_iter()
                .filter(|id| id.class_id() == class)
            {
                let projection = s.skill_at_bonus(skill, 1, 0.);
                assert!(projection.damage.is_finite() && projection.cooldown > 0.);
            }
            count += 1;
        }
    }
    assert_eq!(count, 355);
    assert!(tags.contains(&35) && tags.contains(&37));
}

#[test]
fn penance_is_a_timed_three_bolt_auxiliary_spell_not_an_upgrade_choice() {
    let mut s = game_with_talent(ClassId::Priest, "penance");
    assert!(!ClassId::Priest.skills().contains(&SkillId::Penance));
    assert!(!SkillId::ALL.contains(&SkillId::Penance));
    assert_eq!(SkillId::RUNTIME[103], SkillId::Penance);
    for i in 0..4 {
        enemy(&mut s, Vec2::new(i as f32, -3.), 100000.);
    }
    let due = *s
        .classes
        .ready
        .iter()
        .find(|(key, _)| **key == 12 * 16)
        .unwrap()
        .1;
    assert!(due >= seconds_to_ticks(2.) && due <= seconds_to_ticks(3.1));
    s.ticks = due - 1;
    let mut hits = vec![];
    s.tick_classes(&mut hits);
    assert!(hits.iter().all(|h| h.skill != SkillId::Penance));
    s.ticks += 1;
    s.tick_classes(&mut hits);
    let bolts: Vec<_> = hits
        .iter()
        .filter(|h| h.skill == SkillId::Penance)
        .collect();
    assert_eq!(bolts.len(), 3);
    assert!(bolts.iter().all(|h| h.damage > 50.5));
    assert_eq!(s.skill_levels[SkillId::Penance.index()], 0);
    s.apply_queued_hits(hits);
    assert_eq!(s.enemies.iter().filter(|e| e.hp < 100000.).count(), 3);
}

#[test]
fn controlled_target_bonus_is_not_buff_strength_and_cheat_death_has_real_immunity() {
    let mut s = game_with_talent(ClassId::Rogue, "dirty_deeds");
    let target = enemy(&mut s, Vec2::new(0., -2.), 10000.);
    assert_eq!(s.talents.bonuses().stats.buff_strength, 0.);
    let base = s
        .class_adjust_hit(hit(SkillId::SinisterStrike, target, 100.))
        .damage;
    s.talent_stun(target, 2.);
    let controlled = s
        .class_adjust_hit(hit(SkillId::SinisterStrike, target, 100.))
        .damage;
    assert!((controlled / base - 1.24).abs() < 0.001);
    let mut s = game_with_talent(ClassId::Rogue, "cheat_death");
    assert!(s.class_prevent_death());
    assert!((s.hp / s.max_hp() - 0.25).abs() < 0.001);
    assert_eq!(s.class_incoming_multiplier(999), 0.);
    s.ticks += seconds_to_ticks(3.);
    assert_eq!(s.class_incoming_multiplier(999), 1.);
    assert!(!s.class_prevent_death());
}

#[test]
fn paladin_necklace_burst_requires_live_buff_and_obeys_source_sliding_rate_cap() {
    for skill in [SkillId::DivineShield, SkillId::HolyShield] {
        let mut s = sim(ClassId::Paladin);
        let target = enemy(&mut s, Vec2::new(0., -2.), 100000.);
        let nearby = enemy(&mut s, Vec2::new(1., -2.), 100000.);
        equip_spell_amulet(&mut s, skill);
        s.class_on_hit(
            hit(SkillId::Exorcism, target, 100.),
            Vec2::new(0., -2.),
            100000.,
            false,
        );
        assert_eq!(
            s.enemies.iter().find(|e| e.id == nearby).unwrap().hp,
            100000.
        );
        learn(&mut s, skill);
        s.hp = s.max_hp() * 0.2;
        assert!(s.cast_class_skill(skill, &mut vec![]));
        for _ in 0..3 {
            s.class_on_hit(
                hit(SkillId::Exorcism, target, 100.),
                Vec2::new(0., -2.),
                100000.,
                false,
            );
        }
        let loss = 100000. - s.enemies.iter().find(|e| e.id == nearby).unwrap().hp;
        assert!(
            (loss - 40.).abs() < 0.01,
            "{skill:?}: two 20% bursts, actual {loss}"
        );
        s.ticks += seconds_to_ticks(1.);
        s.class_on_hit(
            hit(SkillId::Exorcism, target, 100.),
            Vec2::new(0., -2.),
            100000.,
            false,
        );
        assert!(
            (100000. - s.enemies.iter().find(|e| e.id == nearby).unwrap().hp - 60.).abs() < 0.01
        );
        assert!(s.events.iter().any(|event| matches!(
            event,
            Event::SourceSpellVisual {
                spell_id: 15237,
                ..
            }
        )));
        s.classes.buffs.clear();
        s.ticks += seconds_to_ticks(1.);
        s.class_on_hit(
            hit(SkillId::Exorcism, target, 100.),
            Vec2::new(0., -2.),
            100000.,
            false,
        );
        assert!(
            (100000. - s.enemies.iter().find(|e| e.id == nearby).unwrap().hp - 60.).abs() < 0.01
        );
    }
}

#[test]
fn reactive_thorns_control_triggers_on_incoming_melee_only_while_active() {
    let mut s = sim(ClassId::Druid);
    let target = enemy(&mut s, Vec2::new(0., -2.), 100000.);
    equip_spell_amulet(&mut s, SkillId::Thorns);
    learn(&mut s, SkillId::Thorns);
    for _ in 0..100 {
        s.class_received_damage(target, 0., 0.);
    }
    assert!(
        !s.talent_stunned(target),
        "an inactive Thorns buff cannot stun attackers"
    );
    assert!(s.cast_class_skill(SkillId::Thorns, &mut vec![]));
    for _ in 0..100 {
        s.class_on_hit(
            hit(SkillId::Wrath, target, 1.),
            Vec2::new(0., -2.),
            100000.,
            false,
        );
    }
    assert!(
        !s.talent_stunned(target),
        "outgoing spell hits are not incoming melee events"
    );
    for _ in 0..100 {
        s.class_received_damage(target, 0., 0.);
    }
    assert!(s.talent_stunned(target));
}

#[test]
fn pet_traits_forms_totems_and_heal_conversions_execute_from_legal_talents() {
    let mut bear = game_with_talent(ClassId::Druid, "leader_of_pack");
    assert_eq!(bear.class_power_type(), 1);
    assert_eq!(bear.classes.form, Some(9634));
    assert!(!bear.skill_order.contains(&SkillId::Wrath));
    assert!(bear.skill_order.contains(&SkillId::Shred));
    let target = enemy(&mut bear, Vec2::new(0., -2.), 100000.);
    bear.hp = bear.max_hp() * 0.5;
    let hp = bear.hp;
    bear.apply_hit(hit(SkillId::Swipe, target, 10.));
    assert!(bear.hp > hp, "bear Swipe heals on a real hit");
    let mut tree = game_with_talent(ClassId::Druid, "tree_of_life");
    tree.hp = tree.max_hp();
    tree.class_heal(tree.max_hp(), &mut vec![]);
    assert!((tree.hero_shield / tree.max_hp() - 0.2).abs() < 0.001);
    let mut healer = game_with_talent(ClassId::Druid, "tranquility");
    enemy(&mut healer, Vec2::new(0., -2.), 100000.);
    healer.hp = healer.max_hp() * 0.25;
    let mut hits = vec![];
    healer.class_heal(10., &mut hits);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].damage >= 30.);
    let mut shaman = game_with_talent(ClassId::Shaman, "twin_totems");
    enemy(&mut shaman, Vec2::new(0., -3.), 100000.);
    assert!(shaman.cast_class_skill(SkillId::SearingTotem, &mut vec![]));
    assert_eq!(
        shaman
            .classes
            .summons
            .iter()
            .filter(|p| p.snapshot.kind == SummonKind::Totem)
            .count(),
        2
    );
    assert_ne!(
        shaman.classes.summons[0].snapshot.position,
        shaman.classes.summons[1].snapshot.position
    );
    let mut hunter = game_with_talent(ClassId::Hunter, "tame_beast");
    enemy(&mut hunter, Vec2::new(1., -2.), 100000.);
    assert_eq!(hunter.classes.summons.len(), 1);
    hunter.ticks = 120;
    hunter.tick_class_summons(&mut vec![]);
    assert!(hunter.enemies.iter().any(|e| e.hp < 100000.));
    assert!(
        hunter
            .events
            .iter()
            .any(|e| matches!(e, Event::SummonAttack { spell_id: 0, .. }))
    );
}

#[test]
fn infernal_rank_uses_constructor_multiplier_and_special_tooltips_match() {
    let mut s = game_with_talent(ClassId::Warlock, "summon_infernal");
    enemy(&mut s, Vec2::new(0., -2.), 100000.);
    for _ in 0..300 {
        assert!(s.cast_class_skill(SkillId::ShadowBolt, &mut vec![]));
    }
    let infernal = SOURCE_PETS.iter().find(|p| p.kind == 6).unwrap();
    let summoned = s
        .classes
        .summons
        .iter()
        .find(|p| p.snapshot.display_id == infernal.display_id)
        .unwrap();
    assert!((summoned.damage_scale - 1.4).abs() < 0.001);
    let node = talents_for_class(ClassId::Warlock)
        .iter()
        .find(|n| n.key == "summon_infernal")
        .unwrap();
    assert!(node.description(1).contains("100%"));
    assert!(node.description(2).contains("120%"));
    assert!(node.description(3).contains("140%"));
    let before = s.enemies[0].hp;
    s.tick_infernal_pulses();
    assert!(s.enemies[0].hp < before);
}

#[test]
fn pet_missiles_use_source_travel_time_and_distinct_impact_without_hero_procs() {
    for (spell_id, speed) in [(116, 28.), (133, 24.), (686, 20.)] {
        let mut s = sim(ClassId::Warlock);
        let pet = *SOURCE_PETS.iter().find(|p| p.spell_id == spell_id).unwrap();
        let target = enemy(&mut s, Vec2::new(0., -20.), 100000.);
        s.class_spawn_pet(pet, u64::MAX);
        s.ticks = s.classes.summons[0].next;
        s.events.clear();
        s.tick_class_summons(&mut vec![]);
        assert_eq!(s.enemies[0].hp, 100000., "launch is not impact");
        let (owner, duration) = s
            .events
            .iter()
            .find_map(|event| match event {
                Event::SummonMissile {
                    summon,
                    spell_id: visual,
                    origin,
                    target_position,
                    duration,
                    ..
                } => {
                    assert_eq!(*visual, spell_id);
                    assert!((*duration - origin.distance(*target_position) / speed).abs() < 0.0001);
                    Some((*summon, *duration))
                }
                _ => None,
            })
            .unwrap();
        assert!(duration > 0.5);
        assert!(
            !s.events
                .iter()
                .any(|e| matches!(e, Event::Hit { .. } | Event::SourceSpellVisual { .. }))
        );
        let due = s.classes.missiles[0].due;
        s.phase = Phase::Playing;
        s.command(Command::TogglePause).unwrap();
        let tick = s.ticks;
        s.step(1.);
        assert_eq!(s.ticks, tick);
        assert_eq!(s.classes.missiles[0].due, due);
        s.command(Command::TogglePause).unwrap();
        // An already launched projectile does not vanish with its owner.
        s.classes.summons.clear();
        s.ticks = due - 1;
        s.tick_class_summons(&mut vec![]);
        assert_eq!(s.enemies[0].hp, 100000.);
        s.ticks = due;
        s.tick_class_summons(&mut vec![]);
        assert!(s.enemies[0].hp < 100000.);
        assert!(s.events.iter().any(|e| matches!(e,
            Event::SummonHit { summon, target: id, spell_id: visual, damage, .. }
                if *summon == owner && *id == target && *visual == spell_id && *damage > 0.)));
        assert!(!s.events.iter().any(|e| matches!(e, Event::Hit { .. })));
        s.class_spawn_pet(pet, u64::MAX);
        s.ticks = s.classes.summons[0].next;
        s.tick_class_summons(&mut vec![]);
        assert!(!s.classes.missiles.is_empty());
        s.command(Command::Restart).unwrap();
        assert!(s.classes.missiles.is_empty());
    }
    assert_eq!(
        source_pet_missile_speed(5676),
        0.,
        "Searing Pain is immediate in source table"
    );
    let mut s = sim(ClassId::Warlock);
    let pit_lord = *SOURCE_PETS.iter().find(|p| p.kind == 8).unwrap();
    s.class_spawn_pet(pit_lord, u64::MAX);
    for x in [-1., 0., 1.] {
        enemy(&mut s, Vec2::new(x, -10.), 100000.);
    }
    s.ticks = s.classes.summons[0].next;
    s.events.clear();
    s.tick_class_summons(&mut vec![]);
    assert_eq!(s.enemies.iter().filter(|e| e.hp < 100000.).count(), 1);
    let mut due: Vec<_> = s.classes.missiles.iter().map(|m| m.due - s.ticks).collect();
    due.sort_unstable();
    assert_eq!(due, vec![seconds_to_ticks(0.12), seconds_to_ticks(0.24)]);
    assert!(
        !s.events
            .iter()
            .any(|e| matches!(e, Event::SummonMissile { .. })),
        "instant Searing Pain must not invent a flying bolt"
    );
}

#[test]
fn source_healing_strength_uses_damage_modifiers_and_shield_burst_uses_absorbed_amount() {
    let mut base = sim(ClassId::Priest);
    learn(&mut base, SkillId::Renew);
    let upgraded = base.skill_at_bonus(SkillId::Renew, 1, 1.);
    let ordinary = base.skill(SkillId::Renew);
    assert!((upgraded.status_amount / ordinary.status_amount - 2_f32.sqrt()).abs() < 0.0001);
    assert!((ordinary.status_amount - 0.36 * 1.4).abs() < 0.0001);
    let mut talented = game_with_talent(ClassId::Priest, "spiritual_healing");
    learn(&mut talented, SkillId::Renew);
    assert!(talented.skill(SkillId::Renew).status_amount > ordinary.status_amount);
    let target = enemy(&mut base, Vec2::new(0., -2.), 100000.);
    equip_spell_amulet(&mut base, SkillId::PowerWordShield);
    // A deliberately small actual shield verifies this is not a max-HP burst.
    base.hero_shield = 20.;
    base.classes.buffs.clear();
    base.receive_damage(5., target);
    assert_eq!(base.enemies[0].hp, 100000.);
    let rest = base.hero_shield;
    base.receive_damage(rest + 1., target);
    let loss = 100000. - base.enemies[0].hp;
    assert!(
        loss > 0. && loss <= 20.,
        "burst from20 absorption, got{loss}"
    );
    assert_eq!(base.classes.shield_absorbed, 0.);
    assert_eq!(base.classes.shield_peak, 0.);
}

#[test]
fn totem_and_lightwell_pulses_use_source_attack_spells_and_timing() {
    let mut s = sim(ClassId::Shaman);
    learn(&mut s, SkillId::SearingTotem);
    let target = enemy(&mut s, Vec2::new(0., -19.), 100000.);
    let skill = s.skill(SkillId::SearingTotem);
    s.class_place_totem(SkillId::SearingTotem, &skill, &mut vec![]);
    s.ticks += 1;
    s.events.clear();
    s.tick_class_summons(&mut vec![]);
    assert_eq!(s.enemies[0].hp, 100000.);
    assert!(s.events.iter().any(|e| matches!(e, Event::SummonMissile { spell_id:3606, target:id, duration, .. } if *id==target && (*duration-1.).abs()<0.001)));
    assert!(
        !s.events
            .iter()
            .any(|e| matches!(e, Event::SourceSpellVisual { spell_id: 3599, .. }))
    );
    s.ticks = s.classes.missiles[0].due;
    s.tick_class_summons(&mut vec![]);
    assert!(s.enemies[0].hp < 100000.);
    // Duration may exceed cooldown; original retains overlapping totems and
    // only removes the oldest once the same-skill instance count reaches40.
    for _ in 0..45 {
        s.class_place_totem(SkillId::SearingTotem, &skill, &mut vec![]);
    }
    assert_eq!(
        s.classes
            .summons
            .iter()
            .filter(|p| p.snapshot.skill == SkillId::SearingTotem)
            .count(),
        40
    );
    learn(&mut s, SkillId::MagmaTotem);
    enemy(&mut s, Vec2::new(0., -2.), 100000.);
    let magma = s.skill(SkillId::MagmaTotem);
    s.class_place_totem(SkillId::MagmaTotem, &magma, &mut vec![]);
    s.ticks += 1;
    s.events.clear();
    s.tick_class_summons(&mut vec![]);
    assert_eq!(
        s.events
            .iter()
            .filter(|e| matches!(e, Event::SourceSpellVisual { spell_id: 8187, .. }))
            .count(),
        1
    );
    assert!(
        s.events
            .iter()
            .any(|e| matches!(e, Event::SummonHit { spell_id: 8187, .. }))
    );
    let mut priest = sim(ClassId::Priest);
    learn(&mut priest, SkillId::Lightwell);
    enemy(&mut priest, Vec2::new(0., -2.), 100000.);
    priest.tick_class_reactives(&mut vec![]);
    priest.ticks = priest.classes.summons[0].next;
    priest.events.clear();
    priest.tick_class_summons(&mut vec![]);
    assert!(priest.events.iter().any(|e| matches!(
        e,
        Event::SourceSpellVisual {
            spell_id: 25912,
            ..
        }
    )));
    assert!(priest.events.iter().any(|e| matches!(
        e,
        Event::SummonHit {
            spell_id: 25912,
            ..
        }
    )));
    assert!(priest.classes.missiles.is_empty());
}

#[test]
fn equipment_reward_gates_follow_all_class_spell_behaviors() {
    for class in ClassId::ALL {
        let mut s = sim(class);
        s.skill_order.clear();
        s.skill_levels.fill(0);
        assert!(!s.equipment_context().has_periodic_damage);
        assert!(!s.equipment_context().has_buffs);
        for &id in class.skills() {
            s.skill_order.clear();
            s.skill_levels.fill(0);
            learn(&mut s, id);
            let context = s.equipment_context();
            assert_eq!(
                context.has_periodic_damage,
                id.definition().behavior == SpellBehavior::TargetDot,
                "{}",
                id.name()
            );
            assert_eq!(
                context.has_buffs,
                matches!(
                    id.definition().behavior,
                    SpellBehavior::Buff | SpellBehavior::Barrier
                ),
                "{}",
                id.name()
            );
            let candidates = s.equipment.candidates(context);
            assert_eq!(
                candidates
                    .iter()
                    .any(|c| c.id.definition().effect == JewelryEffect::DotHaste),
                context.has_periodic_damage,
                "{}",
                id.name()
            );
            assert_eq!(
                candidates
                    .iter()
                    .any(|c| c.id.definition().effect == JewelryEffect::BuffStrength),
                context.has_buffs,
                "{}",
                id.name()
            );
        }
    }
}

// Every spell executes its real rule path against controlled, non-moving targets.
// This table intentionally covers the old Mage/Warrior paths as well as the new
// dispatcher: an ID appearing in the registry alone cannot satisfy this test.
#[test]
fn all_103_spells_execute_effects_upgrade_and_reset_without_presentation() {
    let mut exercised = std::collections::BTreeSet::new();
    for id in SkillId::ALL {
        let mut s = sim(id.class_id());
        s.skill_levels.fill(0);
        s.cooldowns.fill(0.);
        s.skill_order.clear();
        learn(&mut s, id);
        s.hp = s.max_hp() * 0.2;
        s.locomotion.facing = 0.;
        let target = enemy(&mut s, Vec2::new(0., -2.), 1_000_000.);
        enemy(&mut s, Vec2::new(1., -2.), 1_000_000.);
        enemy(&mut s, Vec2::new(-1., -2.), 1_000_000.);
        let before = s.skill(id);
        let hp_before = s.hp;
        let mut hits = Vec::new();
        match id {
            SkillId::Polymorph => {
                for _ in 0..300 {
                    s.try_polymorph(target);
                }
                assert!(
                    s.enemies[0].polymorph_until > s.ticks,
                    "{} never transformed",
                    id.name()
                );
            }
            SkillId::Bloodrage => {
                for _ in 0..3000 {
                    s.ticks += 1;
                    s.tick_warrior(&mut hits);
                    s.warrior_on_hit(
                        hit(SkillId::Cleave, target, 1.),
                        Vec2::new(0., -2.),
                        1_000_000.,
                        false,
                    );
                    if s.enemies[0].hp < 1_000_000. {
                        break;
                    }
                }
                assert!(
                    s.enemies[0].hp < 1_000_000.,
                    "Bloodrage must consume hit-generated rage"
                );
            }
            SkillId::Redemption => {
                for _ in 0..200 {
                    let victim = enemy(&mut s, Vec2::new(0., -2.), 1.);
                    s.apply_hit(hit(SkillId::Exorcism, victim, 2.));
                    s.tick_class_reactives(&mut hits);
                    s.ticks += 30;
                    if s.enemies.iter().find(|e| e.id == target).unwrap().hp < 1_000_000. {
                        break;
                    }
                }
                assert!(
                    s.enemies.iter().find(|e| e.id == target).unwrap().hp < 1_000_000.,
                    "Redemption must proc from actual kills"
                );
            }
            SkillId::HuntersMark => {
                s.tick_class_reactives(&mut hits);
                let marked = s.classes.marks[0].1;
                let original = s.enemies.iter().find(|e| e.id == marked).unwrap().hp;
                s.apply_hit(hit(SkillId::AutoShot, marked, 100.));
                let lost = original - s.enemies.iter().find(|e| e.id == marked).unwrap().hp;
                assert!((lost - 120.).abs() < 0.1, "actual marked damage {lost}");
            }
            SkillId::FaerieFire => {
                s.tick_class_reactives(&mut hits);
                let marked = s.classes.marks[0].1;
                s.apply_hit(hit(SkillId::Wrath, marked, 100.));
                assert!(
                    s.enemies.iter().filter(|e| e.hp < 1_000_000.).count() >= 3,
                    "Faerie Fire arcs must damage two nearby enemies"
                );
            }
            SkillId::SealFate => {
                for _ in 0..3000 {
                    s.ticks += 1;
                    s.tick_class_reactives(&mut hits);
                    s.class_reactive_hit(
                        hit(SkillId::SinisterStrike, target, 1.),
                        Vec2::new(0., -2.),
                        false,
                        &mut hits,
                    );
                    if hits.iter().any(|h| h.skill == id) {
                        break;
                    }
                }
                assert!(
                    hits.iter().any(|h| h.skill == id),
                    "Seal Fate must finish from actual hit tokens"
                );
            }
            SkillId::SoulFire => {
                for _ in 0..5 {
                    s.ticks = s.classes.shard_next;
                    let victim = enemy(&mut s, Vec2::new(0., -2.), 1.);
                    s.apply_hit(hit(SkillId::ShadowBolt, victim, 2.));
                }
                s.tick_class_reactives(&mut hits);
                assert!(
                    !s.projectiles.is_empty(),
                    "Soul Fire must consume kill-generated shards"
                );
            }
            SkillId::Lightwell => {
                s.tick_class_reactives(&mut hits);
                assert_eq!(s.classes.summons[0].snapshot.kind, SummonKind::GameObject);
            }
            SkillId::CallOfFlame => {
                learn(&mut s, SkillId::MagmaTotem);
                assert!(s.cast_once(SkillId::MagmaTotem, &mut hits));
                s.ticks = s.classes.summons[0].until;
                s.tick_class_summons(&mut hits);
                assert!(
                    hits.iter().any(|h| h.skill == id),
                    "Call of Flame must fire on the actual totem expiry"
                );
            }
            _ => assert!(
                s.cast_once(id, &mut hits),
                "{} rejected valid cast",
                id.name()
            ),
        }
        s.apply_queued_hits(hits);
        for _ in 0..180 {
            s.ticks += 1;
            let mut hits = Vec::new();
            s.tick_projectiles(&mut hits);
            s.tick_areas(&mut hits);
            s.tick_class_buffs(&mut hits);
            s.tick_classes(&mut hits);
            s.tick_warrior(&mut hits);
            s.apply_queued_hits(hits);
        }
        if id.definition().damage > 0. && id != SkillId::Polymorph {
            assert!(
                s.enemies.iter().any(|e| e.hp < 1_000_000.),
                "{} created no damage",
                id.name()
            );
        } else {
            match id.definition().status {
                6 => assert!(s.hp > hp_before, "{} did not heal", id.name()),
                7 => assert!(s.hero_shield > 0., "{} did not absorb", id.name()),
                8 => assert!(
                    s.bonuses().damage > 0.,
                    "{} did not increase damage",
                    id.name()
                ),
                9 => assert!(
                    s.bonuses().cooldown_haste > 0.,
                    "{} did not increase haste",
                    id.name()
                ),
                10 => assert!(
                    s.class_buffs()
                        .iter()
                        .any(|b| b.skill == id && b.strength > 0.),
                    "pet empowerment state"
                ),
                12 => assert_eq!(
                    s.class_incoming_multiplier(target),
                    0.,
                    "Divine Shield must prevent damage"
                ),
                13 => {
                    let before = s.enemies[0].hp;
                    s.receive_damage(10., target);
                    assert!(s.enemies[0].hp < before, "{} did not reflect", id.name());
                }
                _ => {}
            }
        }
        // Upgrade inputs are the same fields written by actual card selection;
        // inspect resulting rule projection rather than duplicating its formula.
        s.skill_damage_bonus[id.index()] = 1.;
        s.skill_cooldown_mult[id.index()] = 0.7;
        let upgraded = s.skill(id);
        assert!(
            upgraded.cooldown <= before.cooldown,
            "{} cooldown got worse",
            id.name()
        );
        if before.damage > 0. {
            assert!(
                upgraded.damage > before.damage,
                "{} damage upgrade ignored",
                id.name()
            );
        }
        if before.absorb > 0. {
            assert!(
                upgraded.absorb > before.absorb,
                "{} shield upgrade ignored",
                id.name()
            );
        }
        s.phase = Phase::Playing;
        s.command(Command::TogglePause).unwrap();
        let paused = s.snapshot();
        s.step(1.);
        assert_eq!(
            s.snapshot(),
            paused,
            "{} progressed while paused",
            id.name()
        );
        s.command(Command::Restart).unwrap();
        assert!(
            s.classes.dots.is_empty()
                && s.classes.pending_dots.is_empty()
                && s.classes.pending_hits.is_empty()
                && s.classes.buffs.is_empty()
                && s.classes.summons.is_empty()
                && s.classes.missiles.is_empty()
        );
        assert!(
            s.classes.marks.is_empty()
                && s.classes.redemption.is_empty()
                && s.classes.pet_focus.is_empty()
                && s.classes.pet_motion.is_empty()
        );
        assert_eq!(s.classes.combo, 0);
        assert_eq!(s.classes.shards, 0);
        assert!(s.projectiles.is_empty() && s.areas.is_empty());
        assert_eq!(s.hero_shield, 0.);
        assert_eq!(s.warrior.rage, 0.);
        assert!(exercised.insert(id.index()));
    }
    assert_eq!(exercised.len(), 103);
}

fn floor_fixture(
    class: ClassId,
    floors: Vec<[[f32; 3]; 3]>,
    obstacles: Vec<Obstacle>,
) -> Simulation {
    let mut config = Config::for_content(class, RegionId::Elwynn);
    config.ground_triangles = floors;
    config.obstacles = obstacles;
    config.start_position = Vec2::ZERO;
    config.bosses.clear();
    config.max_enemies = 0;
    let mut s = Simulation::with_config(72, config);
    s.command(Command::Start).unwrap();
    s
}
fn floor_rect(x0: f32, x1: f32, z0: f32, z1: f32) -> Vec<[[f32; 3]; 3]> {
    vec![
        [[x0, 0., z0], [x1, 0., z0], [x1, 0., z1]],
        [[x0, 0., z0], [x1, 0., z1], [x0, 0., z1]],
    ]
}
#[test]
fn summons_stay_on_real_floor_at_spawn_and_follow_without_consuming_rng() {
    let mut s = floor_fixture(ClassId::Warlock, floor_rect(-1., 1., -1., 1.), vec![]);
    let rng = s.rng.0;
    for &pet in SOURCE_PETS {
        assert!(s.class_spawn_pet(pet, u64::MAX));
        let p = s.classes.summons.last().unwrap();
        assert!(s.can_place_actor(
            p.snapshot.position,
            Simulation::class_summon_radius(pet.scale)
        ));
    }
    assert_eq!(s.rng.0, rng, "floor placement cannot consume combat RNG");
    s.position = Vec2::new(0.6, 0.6);
    for tick in 1..240 {
        s.ticks = tick;
        for i in 0..s.classes.summons.len() {
            s.class_move_pet(i);
            let pet = &s.classes.summons[i].snapshot;
            assert!(s.can_place_actor(pet.position, Simulation::class_summon_radius(pet.scale)));
        }
    }
    assert_eq!(s.rng.0, rng, "terrain-safe movement is deterministic");
    let mut shaman = floor_fixture(ClassId::Shaman, floor_rect(-1., 1., -1., 1.), vec![]);
    let skill = shaman.skill_at_bonus(SkillId::SearingTotem, 1, 0.);
    shaman.classes.proc_guard = true;
    shaman.class_place_totem(SkillId::SearingTotem, &skill, &mut vec![]);
    assert_eq!(shaman.classes.summons.len(), 1);
    assert!(shaman.can_place_actor(shaman.classes.summons[0].snapshot.position, 0.35));
    let mut priest = floor_fixture(ClassId::Priest, floor_rect(-1., 1., -1., 1.), vec![]);
    learn(&mut priest, SkillId::Lightwell);
    enemy(&mut priest, Vec2::new(0.5, 0.), 10000.);
    priest.tick_class_reactives(&mut vec![]);
    assert_eq!(priest.classes.summons.len(), 1);
    assert!(priest.can_place_actor(priest.classes.summons[0].snapshot.position, 0.35));
    // A valid hero floor can still be narrower than the summon footprint.
    let mut narrow = floor_fixture(
        ClassId::Warlock,
        floor_rect(-0.05, 0.05, -0.05, 0.05),
        vec![],
    );
    let rng = narrow.rng.0;
    let serial = narrow.next_id;
    assert!(!narrow.class_spawn_pet(SOURCE_PETS[0], u64::MAX));
    assert!(narrow.classes.summons.is_empty() && narrow.classes.pet_motion.is_empty());
    assert_eq!(narrow.rng.0, rng);
    assert_eq!(narrow.next_id, serial);
}
#[test]
fn summon_sweep_does_not_tunnel_between_floor_islands_or_through_solids() {
    let mut floor = floor_rect(-3., -1., -3., 3.);
    floor.extend(floor_rect(1., 3., -3., 3.));
    // Build with a valid starting island; no synthetic floor under the gap.
    let mut config = Config::for_content(ClassId::Warlock, RegionId::Elwynn);
    config.start_position = Vec2::new(-2., 0.);
    config.ground_triangles = floor;
    config.obstacles.clear();
    let s = Simulation::with_config(72, config);
    let point = s.class_summon_move(Vec2::new(-2., 0.), Vec2::new(2., 0.), 1.);
    assert!(point.x < -1.3 && s.can_place_actor(point, 0.35));
    let wall = Obstacle {
        center: Vec2::ZERO,
        half_size: Vec2::new(0.1, 3.),
    };
    let s = floor_fixture(ClassId::Warlock, floor_rect(-3., 3., -3., 3.), vec![wall]);
    let point = s.class_summon_move(Vec2::new(-2., 0.), Vec2::new(2., 0.), 1.);
    assert!(point.x <= -0.449 && s.can_place_actor(point, 0.35));
}
#[test]
fn melee_pet_chases_at_source_speed_and_only_attacks_inside_contact_range() {
    let mut s = sim(ClassId::Hunter);
    s.position = Vec2::ZERO;
    let wolf = *SOURCE_PETS.iter().find(|p| p.name == "Wolf").unwrap();
    s.class_spawn_pet(wolf, u64::MAX);
    let id = s.classes.summons[0].snapshot.id;
    s.classes.summons[0].snapshot.position = Vec2::ZERO;
    s.classes.summons[0].next = 0;
    s.classes.pet_motion.get_mut(&id).unwrap().goal = Vec2::ZERO;
    let target = enemy(&mut s, Vec2::new(10., 0.), 100000.);
    s.ticks = 1;
    s.tick_class_summons(&mut vec![]);
    assert!((s.classes.summons[0].snapshot.position.x - 16. * FIXED_DT).abs() < 0.0001);
    let decision = s.classes.pet_motion[&id].decision;
    assert_eq!(decision, 16);
    for tick in 2..25 {
        s.ticks = tick;
        s.tick_class_summons(&mut vec![]);
        assert_eq!(
            s.enemies.iter().find(|e| e.id == target).unwrap().hp,
            100000.
        );
    }
    s.ticks = 25;
    s.tick_class_summons(&mut vec![]);
    assert!(s.enemies.iter().find(|e| e.id == target).unwrap().hp < 100000.);
    assert!(
        s.classes.summons[0]
            .snapshot
            .position
            .distance(Vec2::new(10., 0.))
            <= 3.5
    );
    assert_eq!(
        s.classes.summons[0].next,
        25 + seconds_to_ticks(wolf.period)
    );
    s.command(Command::TogglePause).unwrap();
    let fingerprint = s.state_hash();
    s.step(1.);
    assert_eq!(s.state_hash(), fingerprint);
    s.command(Command::Restart).unwrap();
    assert!(s.classes.pet_motion.is_empty());
}
#[test]
fn hot_spends_remaining_pool_per_frame_and_overheal_does_not_preserve_it() {
    let mut s = sim(ClassId::Priest);
    learn(&mut s, SkillId::Renew);
    s.hp = 1.;
    let start = s.hp;
    let total = s.max_hp() * s.skill(SkillId::Renew).status_amount;
    assert!(s.cast_class_skill(SkillId::Renew, &mut vec![]));
    assert_eq!(s.hp, start, "no immediate whole tick on cast");
    let expiry = s.classes.buffs[0].until;
    s.ticks = 1;
    s.tick_class_buffs(&mut vec![]);
    let first = total / (expiry - 1) as f32;
    assert!((s.hp - start - first).abs() < 0.0001);
    for tick in 2..=expiry {
        s.ticks = tick;
        s.tick_class_buffs(&mut vec![]);
    }
    assert!(
        (s.hp - start - total).abs() < 0.003,
        "last frame must settle the remaining pool"
    );
    assert!(s.classes.buffs.is_empty());
    s.hp = s.max_hp() * 0.85;
    assert!(
        s.cast_class_skill(SkillId::Renew, &mut vec![]),
        "exact85% is accepted"
    );
    s.hp = s.max_hp();
    let before = s.classes.buffs[0].strength;
    s.ticks += 1;
    s.tick_class_buffs(&mut vec![]);
    assert!(
        s.classes.buffs[0].strength < before,
        "overhealing still spends the pool"
    );
    assert_eq!(s.hp, s.max_hp());
}
#[test]
fn infernal_checks_only_successful_non_echo_casts_and_skips_existing_pet_rng() {
    let mut s = game_with_talent(ClassId::Warlock, "summon_infernal");
    s.classes.summons.clear();
    let target = enemy(&mut s, Vec2::new(0., -2.), 100000.);
    let rng = s.rng.0;
    for _ in 0..100 {
        s.class_special_hit(
            hit(SkillId::ShadowBolt, target, 1.),
            Vec2::ZERO,
            100000.,
            false,
            &mut vec![],
        );
    }
    assert_eq!(s.rng.0, rng, "hit dispatch must not roll cast-only summons");
    s.classes.proc_guard = true;
    s.class_cast_triggers(SkillId::ShadowBolt, &mut vec![]);
    assert_eq!(s.rng.0, rng, "echo/free casts must not roll");
    s.classes.proc_guard = false;
    s.class_cast_summoning(SkillId::Renew);
    s.class_cast_summoning(SkillId::PowerWordShield);
    s.class_cast_summoning(SkillId::SoulFire);
    assert_eq!(
        s.rng.0, rng,
        "healing, shield and reactive casts do not roll"
    );
    s.class_cast_summoning(SkillId::ShadowBolt);
    assert_ne!(
        s.rng.0, rng,
        "one eligible success consumes its probability roll"
    );
    let pet = *SOURCE_PETS.iter().find(|p| p.kind == 6).unwrap();
    if !s
        .classes
        .summons
        .iter()
        .any(|p| p.snapshot.display_id == pet.display_id)
    {
        s.class_spawn_pet(pet, u64::MAX);
    }
    let rng = s.rng.0;
    s.class_cast_summoning(SkillId::ShadowBolt);
    assert_eq!(s.rng.0, rng, "existing same pet is checked before RNG");
}
#[test]
fn succubus_coil_uses_actual_death_hero_range_random_target_and_pet_origin() {
    let mut s = sim(ClassId::Warlock);
    s.position = Vec2::ZERO;
    let pet = *SOURCE_PETS.iter().find(|p| p.kind == 4).unwrap();
    s.class_spawn_pet(pet, u64::MAX);
    let mut summon = s.classes.summons[0].clone();
    summon.snapshot.position = Vec2::new(20., 0.);
    let victim = enemy(&mut s, Vec2::new(20., 0.), 1.);
    let in_hero_range = enemy(&mut s, Vec2::new(-20., 0.), 100000.);
    let outside_hero_range = enemy(&mut s, Vec2::new(30., 0.), 100000.);
    s.events.clear();
    s.class_pet_contact(&summon, hit(summon.snapshot.skill, victim, 2.), 0., false);
    assert!(!s.enemies.iter().any(|e| e.id == victim));
    let m = s.classes.missiles.last().unwrap();
    assert_eq!(m.hit.target, in_hero_range);
    assert_eq!(m.hit.skill, SkillId::DeathCoil);
    assert!(
        !s.classes
            .missiles
            .iter()
            .any(|m| m.hit.target == outside_hero_range)
    );
    assert!(s.events.iter().any(
        |e| matches!(e,Event::SummonMissile{spell_id:6789,origin,duration,..}
        if *origin==summon.snapshot.position && (*duration-40./24.).abs()<0.0001)
    ));
    let count = s.classes.missiles.len();
    let victim = enemy(&mut s, Vec2::new(20., 0.), 1.);
    s.class_pet_contact(&summon, hit(summon.snapshot.skill, victim, 2.), 0., true);
    assert_eq!(
        s.classes.missiles.len(),
        count,
        "extra/echo kills must not chain a new coil"
    );
    let victim = enemy(&mut s, Vec2::new(20., 0.), 1000.);
    s.class_pet_contact(&summon, hit(summon.snapshot.skill, victim, 2.), 0., false);
    assert_eq!(
        s.classes.missiles.len(),
        count,
        "a surviving target must not proc"
    );
}

fn assert_source_pet_pair_lifecycle(class: ClassId, talent: &str, display: u32) {
    use std::collections::BTreeSet;
    // Learn the actual source talent through a legal prerequisite loadout.
    let mut s = game_with_talent(class, talent);
    let source_keys: BTreeSet<_> = s
        .class_effects()
        .into_iter()
        .filter_map(|(key, effect, _)| {
            if effect.tag != 29 {
                return None;
            }
            let address = u64::from(effect.words[2]) | (u64::from(effect.words[3]) << 32);
            SOURCE_PETS
                .iter()
                .any(|pet| pet.source_va == address && pet.display_id == display)
                .then_some(key)
        })
        .collect();
    assert_eq!(
        source_keys.len(),
        2,
        "source contains two distinct Tag29 occurrences"
    );
    let check = |s: &Simulation| {
        let pets: Vec<_> = s
            .classes
            .summons
            .iter()
            .filter(|pet| pet.snapshot.display_id == display)
            .collect();
        assert_eq!(
            pets.len(),
            2,
            "{class:?}/{talent} must keep both source records"
        );
        assert!(pets.iter().all(|pet| pet.until == u64::MAX));
        assert_eq!(
            pets.iter()
                .map(|pet| pet.snapshot.id)
                .collect::<BTreeSet<_>>()
                .len(),
            2
        );
        assert_eq!(
            pets.iter()
                .map(|pet| pet.initial_effect_key.unwrap())
                .collect::<BTreeSet<_>>(),
            source_keys
        );
        assert_eq!(
            s.snapshot()
                .summons
                .iter()
                .filter(|pet| pet.display_id == display)
                .count(),
            2
        );
    };
    check(&s);
    let before = s.state_hash();
    for _ in 0..3 {
        s.class_begin_pets();
    }
    check(&s);
    assert_eq!(
        s.state_hash(),
        before,
        "repeated initialization must not allocate extra actors, consume RNG or mutate source ownership"
    );
    // A complete class initialization and public restarts rebuild two actors,
    // never append another pair or retain old formation owners.
    s.begin_class_talents();
    check(&s);
    for _ in 0..2 {
        let run = s.snapshot().run_id;
        let old_ids: BTreeSet<_> = s
            .classes
            .summons
            .iter()
            .map(|pet| pet.snapshot.id)
            .collect();
        s.command(Command::Restart).unwrap();
        assert_ne!(s.snapshot().run_id, run);
        check(&s);
        assert!(
            s.classes
                .summons
                .iter()
                .all(|pet| !old_ids.contains(&pet.snapshot.id))
        );
        assert_eq!(s.classes.pet_motion.len(), s.classes.summons.len());
        s.class_begin_pets();
        check(&s);
    }
}

#[test]
fn force_of_nature_preserves_two_source_treants_across_initialization_and_restart() {
    assert_source_pet_pair_lifecycle(ClassId::Druid, "force_of_nature", 2078);
}

#[test]
fn stormstrike_preserves_two_source_wolves_across_initialization_and_restart() {
    assert_source_pet_pair_lifecycle(ClassId::Shaman, "stormstrike", 776);
}

#[test]
fn supremacy_initializes_only_owned_greater_demons_and_consumes_twelve_second_empowerment() {
    let mut s = game_with_talent(ClassId::Warlock, "summon_infernal");
    for key in ["demonic_supremacy", "legion_gate", "summon_doomguard"] {
        let node = talents_for_class(ClassId::Warlock)
            .iter()
            .find(|n| n.key == key)
            .unwrap();
        while s.talents.ranks()[node.index] < node.max_rank {
            s.talents.learn(node.index).unwrap();
        }
    }
    s.begin();
    assert_eq!(s.classes.summons.len(), 2);
    assert!(s.classes.summons.iter().all(|p| p.until == u64::MAX));
    assert!(s.classes.summons.iter().all(|s| {
        SOURCE_PETS
            .iter()
            .any(|p| matches!(p.kind, 6 | 7) && p.display_id == s.snapshot.display_id)
    }));
    let infernal = s
        .classes
        .summons
        .iter()
        .find(|s| s.snapshot.display_id == 169)
        .unwrap()
        .snapshot
        .id;
    let doomguard = s
        .classes
        .summons
        .iter()
        .find(|s| s.snapshot.display_id == 433)
        .unwrap()
        .snapshot
        .id;
    assert!(
        (s.classes
            .summons
            .iter()
            .find(|p| p.snapshot.id == infernal)
            .unwrap()
            .damage_scale
            - 1.4)
            .abs()
            < 0.0001
    );
    assert!(
        s.classes.pet_motion.values().all(|m| !m.empowered),
        "constructor starts with no bonus"
    );
    s.class_begin_pets();
    assert_eq!(
        s.classes.summons.len(),
        2,
        "refresh cannot duplicate permanent pets"
    );
    let rng = s.rng.0;
    s.class_cast_summoning(SkillId::ShadowBolt);
    assert_eq!(s.rng.0, rng, "Supremacy skips probability rolls");
    s.tick_class_summoning();
    assert!(
        s.classes.pet_motion[&infernal].empowered && s.classes.pet_motion[&doomguard].empowered
    );
    let timer = s
        .class_effects()
        .into_iter()
        .find(|(_, e, _)| e.tag == 32)
        .unwrap()
        .0;
    assert_eq!(s.classes.ready[&timer], s.ticks + 720);
    let target = enemy(&mut s, Vec2::new(0., -2.), 1_000_000.);
    let rng = s.rng.0;
    s.tick_infernal_pulses();
    let enhanced = 1_000_000. - s.enemies.iter().find(|e| e.id == target).unwrap().hp;
    assert!(!s.classes.pet_motion[&infernal].empowered);
    s.enemies.iter_mut().find(|e| e.id == target).unwrap().hp = 1_000_000.;
    s.classes.ready.insert(200000 + infernal as usize, 0);
    s.rng.0 = rng;
    s.tick_infernal_pulses();
    let normal = 1_000_000. - s.enemies.iter().find(|e| e.id == target).unwrap().hp;
    assert!(normal > 0. && (enhanced / normal - 1.5).abs() < 0.005);
    s.ticks = s
        .classes
        .summons
        .iter()
        .find(|p| p.snapshot.id == doomguard)
        .unwrap()
        .next;
    s.tick_class_summons(&mut vec![]);
    assert!(
        !s.classes.pet_motion[&doomguard].empowered,
        "next accepted Shadow Bolt consumes the charge"
    );
    s.ticks = 719;
    s.tick_class_summoning();
    assert!(!s.classes.pet_motion[&infernal].empowered);
    s.ticks = 720;
    s.tick_class_summoning();
    assert!(
        s.classes.pet_motion[&infernal].empowered && s.classes.pet_motion[&doomguard].empowered
    );
    assert_eq!(
        s.classes.summons.len(),
        2,
        "the twelve-second branch empowers, not respawns"
    );
}

#[test]
fn normal_echo_casts_keep_the_main_cast_proc_but_do_not_repeat_it() {
    let mut compared = 0;
    for seed in 1..=12 {
        let prepare = || {
            let mut s = game_with_talent(ClassId::Warlock, "summon_infernal");
            s.classes.summons.clear();
            s.classes.pet_motion.clear();
            s.skill_levels.fill(0);
            s.skill_levels[SkillId::ShadowBolt.index()] = 1;
            s.skill_order = vec![SkillId::ShadowBolt];
            // begin() deliberately arms a 150 ms opening cooldown. This test
            // enters the ready-to-cast update, not that startup grace period.
            s.cooldowns[SkillId::ShadowBolt.index()] = 0.;
            s.classes
                .stat_buffs
                .insert(usize::MAX, (13, u64::MAX, 1. - s.bonuses().double_cast));
            assert_eq!(s.bonuses().double_cast, 1.);
            enemy(&mut s, Vec2::new(0., -5.), 100000.);
            s.events.clear();
            s.rng = Rng(seed);
            s
        };
        let mut actual = prepare();
        let mut expected = prepare();
        assert!(expected.cast_once(SkillId::ShadowBolt, &mut vec![]));
        // Ensure this case would expose an erroneous second probability roll,
        // not merely skip it because the first cast already spawned a pet.
        if !expected.classes.summons.is_empty() {
            continue;
        }
        expected.classes.proc_guard = true;
        assert!(expected.cast_once(SkillId::ShadowBolt, &mut vec![]));
        expected.classes.proc_guard = false;
        expected.talent_after_cast(&mut vec![]);
        actual.cast_skills(&mut vec![]);
        assert_eq!(
            actual.rng.0, expected.rng.0,
            "echo must not re-dispatch cast triggers"
        );
        assert_eq!(actual.projectiles.len(), expected.projectiles.len());
        assert_eq!(
            actual.projectiles.len(),
            2,
            "the actual damage echo is still emitted"
        );
        assert!(
            !actual.classes.proc_guard,
            "guard is restored for future primary casts"
        );
        compared += 1;
    }
    assert!(compared >= 5);
}
