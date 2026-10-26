use super::*;

fn store(label: &str) -> ProfileStore {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/profile-tests");
    fs::create_dir_all(&root).unwrap();
    loop {
        let n = SAVE_SERIAL.fetch_add(1, Ordering::Relaxed);
        let directory = root.join(format!("{label}-{}-{n}", std::process::id()));
        match fs::create_dir(&directory) {
            Ok(()) => return ProfileStore::in_directory(&directory),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("profile test directory: {error}"),
        }
    }
}
fn gear_for(class_id: ClassId, quality: u8) -> GearProfileSnapshot {
    let mut profile = GearProfile::default();
    let id = GearId::from_parts_for_class(class_id, 0, quality).unwrap();
    profile.grant(id);
    profile.equip(id).unwrap();
    profile.snapshot()
}
fn talent_fixture(class_id: ClassId, xp: u32) -> TalentProfileSnapshot {
    let mut value = TalentProfileSnapshot::for_class(class_id);
    value.total_xp = xp;
    value
}
fn legacy_fixture(
    version: u64,
    gear: &GearProfileSnapshot,
    talents: &TalentProfileSnapshot,
) -> Value {
    // The real legacy wire shape is frozen at 39, independently of core size.
    let rows = talents
        .loadouts
        .iter()
        .map(|ranks| {
            LEGACY_MAGE_TALENT_KEYS
                .iter()
                .map(|key| {
                    let node = talents_for_class(ClassId::Mage)
                        .iter()
                        .find(|node| node.key == *key)
                        .unwrap();
                    ranks[node.index]
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut value = json!({"format":FORMAT,"version":version,"class_id":8,
        "content_source_sha256":"different-original-build-does-not-reset-progress",
        "owned":gear.owned.iter().map(|id|id.raw()).collect::<Vec<_>>(),
        "equipped":gear.equipped.map(|id|id.map(GearId::raw)),
        "talents":{"total_xp":talents.total_xp,"active_loadout":talents.active_loadout,"loadouts":rows}});
    if version == 1 {
        value.as_object_mut().unwrap().remove("talents");
    }
    value
}
fn write_json(store: &ProfileStore, value: &Value) -> Vec<u8> {
    let bytes = serde_json::to_vec_pretty(value).unwrap();
    fs::write(store.path(), &bytes).unwrap();
    bytes
}
fn json_at(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn legacy_v2_mage_progress_migrates_without_requiring_an_executable_hash() {
    let s = store("v2-account");
    let gear = gear_for(ClassId::Mage, 2);
    let mut talents = TalentProfile::from_snapshot(talent_fixture(ClassId::Mage, 10_000)).unwrap();
    talents.learn(0).unwrap();
    talents.select_loadout(1).unwrap();
    talents.learn(13).unwrap();
    talents.select_loadout(2).unwrap();
    talents.learn(26).unwrap();
    let talents = talents.snapshot();
    let mut fixture = legacy_fixture(2, &gear, &talents);
    fixture["discovered_jewelry"] = json!(["accuria", "legendary:fireball"]);
    let original = write_json(&s, &fixture);
    let mage = s.load().unwrap();
    assert!(mage.migrated_from_legacy);
    assert!(!mage.recovered_from_backup);
    assert_eq!(mage.profile, gear);
    assert_eq!(mage.talents, talents);
    assert_eq!(fs::read(s.path()).unwrap(), original, "load is read-only");
    let warrior = s.load_for_class(ClassId::Warrior).unwrap();
    assert!(warrior.profile.owned.is_empty());
    assert_eq!(
        warrior.talents,
        TalentProfileSnapshot::for_class(ClassId::Warrior)
    );
    assert_eq!(warrior.discovered_jewelry, mage.discovered_jewelry);
    // Saving a different class is allowed to perform the first migration.
    s.save_for_class(
        ClassId::Warrior,
        &gear_for(ClassId::Warrior, 0),
        &warrior.talents,
        &warrior.appearance,
        &[],
    )
    .unwrap();
    assert_eq!(
        fs::read(s.backup()).unwrap(),
        original,
        "exact previous bytes remain recoverable"
    );
    let mage_after = s.load().unwrap();
    assert!(!mage_after.migrated_from_legacy);
    assert_eq!(mage_after.profile, gear);
    assert_eq!(mage_after.talents, talents);
    assert_eq!(mage_after.discovered_jewelry, mage.discovered_jewelry);
    let persisted = json_at(s.path());
    assert_eq!(persisted["version"], 3);
    assert_eq!(
        persisted["classes"]["8"]["talents"]["loadouts"][1]["imp_fireball"],
        1
    );
    assert!(persisted["classes"]["8"]["talents"]["loadouts"][0].is_object());
    assert_eq!(
        persisted["migration"]["legacy_content_source_sha256"],
        fixture["content_source_sha256"]
    );
}

#[test]
fn legacy_v1_gear_migrates_with_zero_talents_and_unchanged_cosmetics() {
    let s = store("v1-account");
    let gear = gear_for(ClassId::Mage, 0);
    let before = write_json(
        &s,
        &legacy_fixture(1, &gear, &TalentProfileSnapshot::default()),
    );
    let loaded = s.load().unwrap();
    assert_eq!(loaded.profile, gear);
    assert_eq!(loaded.talents, TalentProfileSnapshot::default());
    assert_eq!(loaded.appearance, AppearanceProfile::default());
    s.save(&loaded.profile).unwrap();
    assert_eq!(fs::read(s.backup()).unwrap(), before);
    assert_eq!(s.load().unwrap().profile, gear);
    assert_eq!(json_at(s.path())["version"], 3);
}

#[test]
fn alternating_class_saves_preserve_both_loadouts_cosmetics_and_shared_discoveries() {
    let s = store("class-isolation");
    let mage_gear = gear_for(ClassId::Mage, 1);
    let warrior_gear = gear_for(ClassId::Warrior, 2);
    let mut mage_appearance = AppearanceProfile {
        hair_style: 3,
        ..Default::default()
    };
    mage_appearance.visual_overrides[0] = mage_gear.equipped[0];
    let warrior_appearance = AppearanceProfile {
        hair_color: 4,
        ..Default::default()
    };
    let mage_talents = talent_fixture(ClassId::Mage, 175);
    let warrior_talents = talent_fixture(ClassId::Warrior, 425);
    let ring = JewelryId::from_key("accuria").unwrap();
    let fireball = JewelryId::from_key("legendary:fireball").unwrap();
    s.save_for_class(
        ClassId::Mage,
        &mage_gear,
        &mage_talents,
        &mage_appearance,
        &[ring],
    )
    .unwrap();
    // Simulate a previously opened UI holding a stale discovery snapshot.
    let stale_mage = s.load().unwrap();
    s.save_for_class(
        ClassId::Warrior,
        &warrior_gear,
        &warrior_talents,
        &warrior_appearance,
        &[fireball],
    )
    .unwrap();
    s.save_full_with_discoveries(
        &stale_mage.profile,
        &stale_mage.talents,
        &stale_mage.discovered_jewelry,
    )
    .unwrap();
    let mage = s.load_for_class(ClassId::Mage).unwrap();
    let warrior = s.load_for_class(ClassId::Warrior).unwrap();
    assert_eq!(mage.profile, mage_gear);
    assert_eq!(mage.talents, mage_talents);
    assert_eq!(
        mage.appearance, mage_appearance,
        "Mage wrapper does not erase cosmetics"
    );
    assert_eq!(warrior.profile, warrior_gear);
    assert_eq!(warrior.talents, warrior_talents);
    assert_eq!(warrior.appearance, warrior_appearance);
    assert_eq!(mage.discovered_jewelry, vec![ring, fireball]);
    assert_eq!(warrior.discovered_jewelry, mage.discovered_jewelry);
}

#[test]
fn rejects_cross_class_gear_talents_and_unowned_cosmetics_without_overwriting() {
    let s = store("class-validation");
    let mage = gear_for(ClassId::Mage, 0);
    let warrior = gear_for(ClassId::Warrior, 0);
    let talents = TalentProfileSnapshot::default();
    s.save(&mage).unwrap();
    let before = fs::read(s.path()).unwrap();
    assert!(s
        .save_for_class(
            ClassId::Warrior,
            &mage,
            &TalentProfileSnapshot::for_class(ClassId::Warrior),
            &AppearanceProfile::default(),
            &[]
        )
        .is_err());
    assert!(s
        .save_for_class(
            ClassId::Warrior,
            &warrior,
            &talents,
            &AppearanceProfile::default(),
            &[]
        )
        .is_err());
    let mut appearance = AppearanceProfile::default();
    appearance.visual_overrides[0] = GearId::from_parts_for_class(ClassId::Mage, 0, 5);
    assert!(s
        .save_for_class(ClassId::Mage, &mage, &talents, &appearance, &[])
        .is_err());
    let mut bad_gear = GearProfileSnapshot::default();
    bad_gear.equipped[0] = mage.equipped[0];
    assert!(s.save(&bad_gear).is_err());
    let mut bad_talents = talents.clone();
    bad_talents.loadouts[0][0] = 1;
    assert!(s.save_full(&mage, &bad_talents).is_err());
    assert_eq!(fs::read(s.path()).unwrap(), before);
}

#[test]
fn corrupt_or_future_account_refuses_overwrite_and_recovers_all_classes_together() {
    let s = store("account-recovery");
    s.save(&gear_for(ClassId::Mage, 0)).unwrap();
    let warrior_gear = gear_for(ClassId::Warrior, 1);
    s.save_for_class(
        ClassId::Warrior,
        &warrior_gear,
        &TalentProfileSnapshot::for_class(ClassId::Warrior),
        &AppearanceProfile::default(),
        &[],
    )
    .unwrap();
    s.save(&gear_for(ClassId::Mage, 0)).unwrap(); // backup now contains both classes
    let mut bad = json_at(s.path());
    bad["classes"]["1"]["talents"]["loadouts"][0]["unknown_talent"] = json!(1);
    let bytes = write_json(&s, &bad);
    let mage = s.load().unwrap();
    let warrior = s.load_for_class(ClassId::Warrior).unwrap();
    assert!(mage.recovered_from_backup && warrior.recovered_from_backup);
    assert_eq!(warrior.profile, warrior_gear);
    assert!(s.save(&mage.profile).is_err());
    assert_eq!(fs::read(s.path()).unwrap(), bytes);
    fs::write(s.path(), br#"{"version":99}"#).unwrap();
    assert!(matches!(
        s.load(),
        Err(ProfileError::UnsupportedVersion(99))
    ));
    assert!(s.save(&mage.profile).is_err());
}

#[test]
fn forged_shared_discovery_is_rejected_and_backup_stays_usable() {
    let s = store("shared-invalid");
    let gear = GearProfileSnapshot::default();
    s.save(&gear).unwrap();
    s.save(&gear).unwrap();
    let mut bad = json_at(s.path());
    bad["discovered_jewelry"] = json!(["legendary:unknown"]);
    let bytes = write_json(&s, &bad);
    let recovered = s.load().unwrap();
    assert!(recovered.recovered_from_backup);
    assert!(s
        .save_full_with_discoveries(&gear, &TalentProfileSnapshot::default(), &[])
        .is_err());
    assert_eq!(fs::read(s.path()).unwrap(), bytes);
}

#[test]
fn windows_atomic_replace_keeps_exact_prior_account_and_writer_lock_blocks_lost_updates() {
    let s = store("account-windows");
    let first = gear_for(ClassId::Mage, 0);
    s.save(&first).unwrap();
    let before = fs::read(s.path()).unwrap();
    let lock_path = s.path.with_extension("json.lock");
    let lock = WriteLock::acquire(lock_path.clone()).unwrap();
    assert!(s.save(&gear_for(ClassId::Mage, 1)).is_err());
    assert_eq!(fs::read(s.path()).unwrap(), before);
    drop(lock);
    assert!(lock_path.exists(), "stable lock path must not be unlinked");
    let second = gear_for(ClassId::Mage, 1);
    s.save(&second).unwrap();
    assert_eq!(s.load().unwrap().profile, second);
    assert_eq!(fs::read(s.backup()).unwrap(), before);
    assert!(WriteLock::acquire(lock_path).is_ok());
    assert!(!fs::read_dir(s.path.parent().unwrap()).unwrap().any(|e| e
        .unwrap()
        .path()
        .extension()
        .is_some_and(|e| e == "tmp")));
}

#[test]
fn writer_process_exit_releases_os_lock_without_requiring_lock_file_deletion() {
    let s = store("writer-exit");
    let first = gear_for(ClassId::Mage, 0);
    s.save(&first).unwrap();
    let before = fs::read(s.path()).unwrap();
    let lock_path = s.path.with_extension("json.lock");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "equipment_profile::tests::writer_process_exit_helper",
            "--ignored",
        ])
        .env("MYTH_PROFILE_LOCK_EXIT_FIXTURE", &lock_path)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(lock_path.exists());
    assert_eq!(fs::read(s.path()).unwrap(), before);
    let second = gear_for(ClassId::Mage, 1);
    s.save(&second).unwrap();
    assert_eq!(s.load().unwrap().profile, second);
    assert_eq!(fs::read(s.backup()).unwrap(), before);
}

#[test]
#[ignore = "subprocess fixture used by writer_process_exit_releases_os_lock"]
fn writer_process_exit_helper() {
    let Some(path) = std::env::var_os("MYTH_PROFILE_LOCK_EXIT_FIXTURE") else {
        return;
    };
    let _lock = WriteLock::acquire(PathBuf::from(path)).unwrap();
    // Deliberately skip Rust destructors: only OS handle cleanup can release it.
    std::process::exit(0);
}

#[test]
fn missing_primary_can_read_backup_but_cannot_erase_other_class_during_save() {
    let s = store("missing-primary");
    s.save(&gear_for(ClassId::Mage, 0)).unwrap();
    s.save(&gear_for(ClassId::Mage, 0)).unwrap();
    let backup = fs::read(s.backup()).unwrap();
    fs::remove_file(s.path()).unwrap();
    assert!(s.load().unwrap().recovered_from_backup);
    assert!(s
        .save_for_class(
            ClassId::Warrior,
            &gear_for(ClassId::Warrior, 0),
            &TalentProfileSnapshot::for_class(ClassId::Warrior),
            &AppearanceProfile::default(),
            &[]
        )
        .is_err());
    assert!(!s.path().exists());
    assert_eq!(fs::read(s.backup()).unwrap(), backup);
}

#[test]
fn missing_account_defaults_are_class_specific_without_creating_files() {
    let s = store("empty-account");
    let mage = s.load().unwrap();
    let warrior = s.load_for_class(ClassId::Warrior).unwrap();
    assert_eq!(mage.class_id, ClassId::Mage);
    assert_eq!(warrior.class_id, ClassId::Warrior);
    assert_eq!(mage.talents.class_id, ClassId::Mage);
    assert_eq!(warrior.talents.class_id, ClassId::Warrior);
    assert!(mage.profile.owned.is_empty() && warrior.profile.owned.is_empty());
    assert!(!s.path().exists());
}

#[test]
fn saving_known_class_preserves_opaque_classes_and_additive_extension_fields() {
    let s = store("opaque-account");
    let mage = gear_for(ClassId::Mage, 0);
    s.save(&mage).unwrap();
    let mut document = json_at(s.path());
    let other =
        json!({"owned":["future-class-item"],"talents":{"future-format":[7]},"opaque":{"x":true}});
    document["classes"]["9"] = other.clone();
    document["account_extension"] = json!({"last_menu":"custom"});
    document["classes"]["8"]["appearance"]["future_option"] = json!("keep");
    document["classes"]["8"]["talents"]["future_field"] = json!({"must":"survive"});
    write_json(&s, &document);
    let current = s.load().unwrap();
    assert!(!current.recovered_from_backup);
    s.save_full_with_discoveries(
        &current.profile,
        &current.talents,
        &current.discovered_jewelry,
    )
    .unwrap();
    let saved = json_at(s.path());
    assert_eq!(saved["classes"]["9"], other);
    assert_eq!(saved["account_extension"], document["account_extension"]);
    assert_eq!(saved["classes"]["8"]["appearance"]["future_option"], "keep");
    assert_eq!(
        saved["classes"]["8"]["talents"]["future_field"],
        document["classes"]["8"]["talents"]["future_field"]
    );
}

#[test]
fn class_cosmetic_overrides_drive_render_ids_without_changing_equipment_stats() {
    let s = store("visual-equipment");
    for class in ClassId::ALL {
        let mut gear = GearProfile::default();
        let equipped = GearId::from_parts_for_class(class, 0, 2).unwrap();
        let cosmetic = GearId::from_parts_for_class(class, 0, 0).unwrap();
        gear.grant(equipped);
        gear.grant(cosmetic);
        gear.equip(equipped).unwrap();
        let original = gear.snapshot();
        let mut appearance = AppearanceProfile::default();
        appearance.visual_overrides[0] = Some(cosmetic);
        s.save_for_class(
            class,
            &original,
            &TalentProfileSnapshot::for_class(class),
            &appearance,
            &[],
        )
        .unwrap();
        let restored = s.load_for_class(class).unwrap();
        let rendered = restored
            .appearance
            .visual_equipped(&restored.profile.equipped);
        assert_eq!(rendered[0], Some(cosmetic));
        assert_eq!(restored.profile, original);
        assert_eq!(restored.profile.equipped[0], Some(equipped));
        assert_eq!(rendered[1..], original.equipped[1..]);
    }
}

#[test]
fn warrior_fortieth_talent_roundtrips_by_stable_key_in_all_three_loadouts() {
    let s = store("warrior-titan");
    let mut talents =
        TalentProfile::from_snapshot(talent_fixture(ClassId::Warrior, 1_000_000)).unwrap();
    for loadout in 0..3 {
        talents.select_loadout(loadout).unwrap();
        for node in talents_for_class(ClassId::Warrior)
            .iter()
            .filter(|node| node.tree == 2)
        {
            while talents.can_learn(node.index).is_ok() {
                talents.learn(node.index).unwrap();
            }
        }
        assert_eq!(
            talents.ranks()[39],
            1,
            "source Protection capstone is the fortieth node"
        );
    }
    let expected = talents.snapshot();
    s.save_for_class(
        ClassId::Warrior,
        &GearProfileSnapshot::default(),
        &expected,
        &AppearanceProfile::default(),
        &[],
    )
    .unwrap();
    for row in json_at(s.path())["classes"]["1"]["talents"]["loadouts"]
        .as_array()
        .unwrap()
    {
        assert_eq!(row["titan"], 1);
        assert!(
            row.get("39").is_none(),
            "indices must never be the disk identity"
        );
    }
    assert_eq!(
        s.load_for_class(ClassId::Warrior).unwrap().talents,
        expected
    );
    assert_eq!(
        s.load_for_class(ClassId::Mage).unwrap().talents.loadouts,
        [[0; survivors_core::TALENT_COUNT]; 3]
    );
}
