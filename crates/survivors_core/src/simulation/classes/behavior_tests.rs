//! Pinned pre-migration behavior regression, covering accepted casts as well as
//! empty/rejected casts, queue order, critical RNG, necklace procs and legal trees.
use super::*;

fn fixture(class: ClassId, tree: usize, skill: SkillId) -> Simulation {
    let mut config = Config::for_content(class, RegionId::Elwynn);
    config.max_enemies = 0;
    config.bosses.clear();
    config.obstacles.clear();
    let mut sim = Simulation::with_config(9100 + tree as u64, config);
    if tree < 3 {
        let mut profile = TalentProfileSnapshot::for_class(class);
        profile.total_xp = 1_000_000;
        let mut profile = TalentProfile::from_snapshot(profile).unwrap();
        // Real learn validation builds three distinct legal tree configurations.
        while let Some(node) = talents_for_class(class)
            .iter()
            .find(|node| node.tree == tree && profile.can_learn(node.index).is_ok())
        {
            profile.learn(node.index).unwrap();
        }
        sim.talents = profile;
    }
    sim.begin();
    sim.phase = Phase::Playing;
    sim.waiting_for_movement = false;
    sim.level = 30;
    sim.position = Vec2::ZERO;
    sim.skill_levels[skill.index()] = 1;
    sim.skill_target_count[skill.index()] = 5;
    if !sim.skill_order.contains(&skill) {
        sim.skill_order.push(skill);
    }
    if tree < 3 {
        if let Some(item) = JewelryId::ALL.into_iter().find(|id| {
            id.spell_amulet()
                .is_some_and(|amulet| amulet.skill == skill)
        }) {
            let revision = sim
                .equipment
                .open_offer(EquipmentSource::Cache, &[(item, 4)])
                .unwrap()
                .revision;
            sim.equipment.choose(0, revision).unwrap();
        }
        sim.hp = sim.max_hp() * 0.2;
    }
    for (i, position) in [
        Vec2::new(0., -2.),
        Vec2::new(0., -8.),
        Vec2::new(1., -8.),
        Vec2::new(-1., -8.),
        Vec2::new(0., 6.),
        Vec2::new(7., 0.),
        Vec2::new(0., -25.),
        Vec2::new(0., -30.01),
    ]
    .into_iter()
    .enumerate()
    {
        sim.add_enemy(
            position,
            &EnemyArchetype {
                hp: 10000.,
                speed: 0.,
                damage: 0.,
                ..EnemyArchetype::default()
            },
        );
        let target = sim.enemies.last_mut().unwrap();
        target.max_hp = 10000.;
        target.hp = if i == 1 { 2000. } else { 10000. };
        target.elite = i == 2;
        target.boss = i == 6;
    }
    sim.events.clear();
    sim
}

fn cast_digest(class: ClassId, tree: usize) -> u64 {
    let mut digest = 0xcbf29ce484222325_u64;
    for skill in SkillId::RUNTIME
        .into_iter()
        .filter(|id| id.class_id() == class)
    {
        let mut sim = fixture(class, tree, skill);
        let mut hits = Vec::new();
        let accepted = sim.cast_class_skill(skill, &mut hits);
        let pending = format!(
            "{skill:?}:{accepted}:{}:{hits:?}:{:?}",
            cast_contract_hash(&sim, skill),
            sim.events
        );
        sim.apply_queued_hits(hits);
        let applied = format!(
            "{}:{:?}:{}",
            cast_contract_hash(&sim, skill),
            sim.events,
            pre_race_snapshot_debug(&sim.snapshot())
        );
        // A repeated cast exercises shield rejection, retained DoT layers and
        // source target/proc sequencing without advancing the rules clock.
        let mut repeated = Vec::new();
        let accepted = sim.cast_class_skill(skill, &mut repeated);
        let repeat = format!(
            "{accepted}:{}:{repeated:?}:{:?}",
            cast_contract_hash(&sim, skill),
            sim.events
        );
        for byte in pending.bytes().chain(applied.bytes()).chain(repeat.bytes()) {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    digest
}

fn cast_contract_hash(sim: &Simulation, skill: SkillId) -> u64 {
    let snapshot = sim.snapshot();
    // The direct fixture never runs pet AI, enemy level changes or timed ticks.
    // Check the new producer identities at all three cast observation points,
    // including the active barrier and its rejected repeated cast.
    assert_eq!(
        snapshot.hero.absorb_aura_spell_id,
        (skill == SkillId::IceBarrier && snapshot.hero.shield > 0.)
            .then_some(SkillId::IceBarrier.definition().spell_id),
        "{skill:?}: occupied absorb identity"
    );
    assert!(snapshot.enemies.iter().all(|enemy| enemy.level == 30));
    assert!(snapshot
        .projectiles
        .iter()
        .all(|projectile| { projectile.caster == ProjectileCaster::Hero }));
    sim.cast_contract_hash()
}

// The golden predates these producer readbacks. Their semantics are asserted
// independently above; retain every original snapshot field and cast golden.
fn pre_race_snapshot_debug(snapshot: &Snapshot) -> String {
    assert_eq!(snapshot.race_id, RaceId::Human);
    assert_eq!(snapshot.racial.race_id, RaceId::Human);
    assert_eq!(snapshot.racial.definition, HUMAN_PERCEPTION);
    assert_eq!(snapshot.racial.shield_remaining, 0.);
    assert!(!snapshot.racial.immune);
    // This direct-cast fixture does not run reactive queues. Preserve its
    // historical cast goldens while projecting only the corrected idle HUD
    // readback (formerly the unused initial 0.15 s ordinary-cast timer).
    // Active reactive timers/marks are asserted by fixed-step runtime tests.
    assert!(snapshot.class_marks.is_empty());
    let mut snapshot = snapshot.clone();
    for skill in &mut snapshot.skills {
        if skill.id.definition().behavior == SpellBehavior::Reactive {
            assert_eq!(skill.cooldown_remaining, 0.);
            skill.cooldown_remaining = 0.15;
        }
    }
    let mut text = format!("{snapshot:?}");
    // These cast oracles have no liquid or pitch input. Keep that absence
    // explicit while preserving their pre-migration combat snapshot bytes.
    assert_eq!(snapshot.hero.swim, SwimSnapshot::default());
    let swim = format!("swim: {:?}, ", snapshot.hero.swim);
    assert_eq!(text.matches(&swim).count(), 1);
    text = text.replace(&swim, "");
    // Write receipts are UI delivery metadata; the timer values and all rules
    // remain in this original oracle. Their write/expiry behavior has separate
    // actual normal/reactive/racial contracts.
    let mut revisions = std::collections::BTreeMap::<u64, usize>::new();
    for revision in snapshot
        .skills
        .iter()
        .map(|skill| skill.cooldown_revision)
        .chain(std::iter::once(snapshot.racial.cooldown_revision))
    {
        *revisions.entry(revision).or_default() += 1;
    }
    for (revision, count) in revisions {
        let field = format!("cooldown_revision: {revision}, ");
        assert_eq!(text.matches(&field).count(), count);
        text = text.replace(&field, "");
    }
    let absorb = format!(
        "absorb_aura_spell_id: {:?}, ",
        snapshot.hero.absorb_aura_spell_id
    );
    assert_eq!(text.matches(&absorb).count(), 1);
    text = text.replace(&absorb, "");
    for enemy in &snapshot.enemies {
        let current = format!(
            "EnemySnapshot {{ id: {}, level: {}, ",
            enemy.id, enemy.level
        );
        let original = format!("EnemySnapshot {{ id: {}, ", enemy.id);
        assert_eq!(text.matches(&current).count(), 1);
        text = text.replace(&current, &original);
    }
    assert_eq!(
        text.matches("caster: Hero, ").count(),
        snapshot.projectiles.len()
    );
    text = text.replace("caster: Hero, ", "");
    // The debuff UI readback was added after the cast goldens. Its spell,
    // target and lifetime are checked in the per-class control tests.
    let debuffs = format!("class_debuffs: {:?}, ", snapshot.class_debuffs);
    assert_eq!(text.matches(&debuffs).count(), 1);
    text = text.replace(&debuffs, "");
    assert_eq!(text.matches("class_marks: [], ").count(), 1);
    text = text.replace("class_marks: [], ", "");
    assert_eq!(text.matches("race_id: Human, ").count(), 2);
    text = text.replace("race_id: Human, ", "");
    let added_catalog =
        ", effect: DamageBuff, status_tag: 8, amount: 0.15, base_damage: 0.0, radius: 0.0";
    assert_eq!(text.matches(added_catalog).count(), 1);
    text = text.replace(added_catalog, "");
    let added_runtime = ", shield_remaining: 0.0, immune: false";
    assert_eq!(text.matches(added_runtime).count(), 1);
    text.replace(added_runtime, "")
}

#[test]
fn all_class_behavior_contracts_match_pre_migration_casts() {
    // Captured from commit 489e40d using this identical fixture, before replacing
    // its three dispatchers. Tree index 3 means no talents and no necklace.
    let expected = [
        [
            0x80cbe1856c79f108_u64,
            0x17a17ebd0c657802_u64,
            0x4089c6540fb98d28_u64,
            0x3e5994e26ac29a44_u64,
        ],
        [
            0x437112d8d51146ab_u64,
            0xfd9cad1268ff3fb8_u64,
            0x5387df55f0ec2285_u64,
            0x826a941cdd292bb8_u64,
        ],
        [
            0xaf901eeebf8ab154_u64,
            0xcbe72aea3007d365_u64,
            0x8a66181f80e19060_u64,
            0xf2e0c8d970167cd5_u64,
        ],
        [
            0x6caae4192ae4b4dc_u64,
            0xc3ba751b54e20c05_u64,
            0x16c0e4a9478cde56_u64,
            0xc4219172e689c760_u64,
        ],
        [
            0x50b8b3f0e1f0cd74_u64,
            0x68e08031a95a1979_u64,
            0x0cf43e2ddf9719a0_u64,
            0x1e71d9fd4c7be064_u64,
        ],
        [
            0x50f161a6b64a7eb1_u64,
            0x062d1f7ae6f9f769_u64,
            0xa3ff8fbe6c004cdf_u64,
            0x36daf20ee08d44c2_u64,
        ],
        [
            0xceb16be1c61762b0_u64,
            0x42bee5fc75b82414_u64,
            0x483a16a6dcb76cf4_u64,
            0xd798adf5d6b68f29_u64,
        ],
        [
            0x23ceeb7e8feb557e_u64,
            0xa8d59c9ed941d5fc_u64,
            0xa7254d279afc2deb_u64,
            0xf88420f6637d812f_u64,
        ],
        [
            0x1d84e5814c4f2a23_u64,
            0x23fecdba396f5890_u64,
            0x266ad9b2f8693a83_u64,
            0x09dee63e1479935c_u64,
        ],
    ];
    for (class, expected) in ClassId::ALL.into_iter().zip(expected) {
        for (tree, expected) in expected.into_iter().enumerate() {
            assert_eq!(cast_digest(class, tree), expected, "{class:?}/{tree}");
        }
    }
}
