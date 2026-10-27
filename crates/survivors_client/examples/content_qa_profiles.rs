//! Isolated QA fixtures only; never reads or writes the player's profile.
//! Usage: cargo run --release -p survivors_client --example content_qa_profiles -- <new-output-directory>
//! The output directory must not exist, and its parent must already exist.
use serde_json::{json, Map, Value};
use std::{fs, io::Write, path::Path};
use survivors_core::{
    talents_for_class, ClassId, ClassProgress, ClassProgressSnapshot, Command, Config, GearProfile,
    RegionId, Simulation, Snapshot, TalentProfile, TalentProfileSnapshot, Vec2, FIXED_DT,
    SOURCE_PETS,
};

struct Role {
    key: &'static str,
    class: ClassId,
    talents: &'static [&'static str],
    expected_form: Option<u32>,
    source_permanent_displays: &'static [u32],
    sample_seconds: u32,
}

fn incompatible(a: &str, b: &str) -> bool {
    [
        ("soul_devourer", "soul_link"),
        ("pact_of_the_annihilan", "butcher"),
        ("leader_of_pack", "cat_form"),
    ]
    .iter()
    .any(|&(x, y)| (a == x && b == y) || (a == y && b == x))
}

fn profile_for(class: ClassId, keys: &[&str]) -> TalentProfile {
    let mut snapshot = TalentProfileSnapshot::for_class(class);
    snapshot.total_xp = 1_000_000;
    let mut profile = TalentProfile::from_snapshot(snapshot).unwrap();
    let nodes = talents_for_class(class);
    for key in keys {
        let target = nodes
            .iter()
            .find(|node| node.key == *key)
            .expect("exact source talent key");
        while profile.ranks()[target.index] < target.max_rank {
            if profile.learn(target.index).is_ok() {
                continue;
            }
            let next = nodes
                .iter()
                .find(|node| {
                    node.tree == target.tree
                        && node.row < target.row
                        && !keys.iter().any(|key| incompatible(node.key, key))
                        && profile.can_learn(node.index).is_ok()
                })
                .unwrap_or_else(|| panic!("no legal route for {}/{key}", class.key()));
            profile.learn(next.index).unwrap();
        }
    }
    assert!(profile.spent_points() <= 51);
    assert!(TalentProfile::from_snapshot(profile.snapshot()).is_ok());
    profile
}

fn talent_json(profile: &TalentProfile) -> Value {
    let saved = profile.snapshot();
    let loadouts = saved
        .loadouts
        .iter()
        .map(|ranks| {
            talents_for_class(profile.class_id())
                .iter()
                .filter(|node| ranks[node.index] > 0)
                .map(|node| (node.key.to_owned(), json!(ranks[node.index])))
                .collect::<Map<String, Value>>()
        })
        .collect::<Vec<_>>();
    json!({"total_xp":saved.total_xp,"active_loadout":saved.active_loadout,"loadouts":loadouts})
}

fn state_json(state: &Snapshot) -> Value {
    let summons = state
        .summons
        .iter()
        .map(|pet| {
            let source = SOURCE_PETS
                .iter()
                .find(|definition| definition.display_id == pet.display_id);
            json!({"id":pet.id,"display_id":pet.display_id,"kind":format!("{:?}",pet.kind),
            "source_name":source.map(|source|source.name),
            "source_creature_id":source.map(|source|source.creature_id),
            "position":[pet.position.x,pet.position.z],"scale":pet.scale,"remaining":pet.remaining})
        })
        .collect::<Vec<_>>();
    json!({"phase":format!("{:?}",state.phase),"elapsed":state.elapsed,
        "form_spell_id":state.hero.form_spell_id,"power_type":state.hero.power_type,
        "health":state.hero.hp,"max_health":state.hero.max_hp,
        "skills":state.skills.iter().map(|skill|skill.id.definition().key).collect::<Vec<_>>(),
        "summons":summons})
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    output.write_all(bytes)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let directory = arguments
        .next()
        .ok_or("usage: content_qa_profiles <new-output-directory>")?;
    if directory.is_empty() || arguments.next().is_some() {
        return Err("provide exactly one nonempty output directory".into());
    }
    let output = std::env::current_dir()?.join(directory);
    match fs::symlink_metadata(&output) {
        Ok(_) => return Err(format!("refusing existing output path: {}", output.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let roles = [
        Role {
            key: "druid-treants",
            class: ClassId::Druid,
            talents: &["force_of_nature"],
            expected_form: None,
            source_permanent_displays: &[2078, 2078],
            sample_seconds: 0,
        },
        Role {
            key: "shaman-spirit-wolves",
            class: ClassId::Shaman,
            talents: &["stormstrike"],
            expected_form: None,
            source_permanent_displays: &[776, 776],
            sample_seconds: 0,
        },
        Role {
            key: "druid-bear",
            class: ClassId::Druid,
            talents: &["leader_of_pack"],
            expected_form: Some(9634),
            source_permanent_displays: &[],
            sample_seconds: 0,
        },
        Role {
            key: "druid-cat",
            class: ClassId::Druid,
            talents: &["cat_form"],
            expected_form: Some(768),
            source_permanent_displays: &[],
            sample_seconds: 0,
        },
        Role {
            key: "priest-shadow",
            class: ClassId::Priest,
            talents: &["shadowform"],
            expected_form: Some(15473),
            source_permanent_displays: &[],
            sample_seconds: 0,
        },
        Role {
            key: "hunter-wolf",
            class: ClassId::Hunter,
            talents: &["tame_beast"],
            expected_form: None,
            source_permanent_displays: &[165],
            sample_seconds: 0,
        },
        Role {
            key: "hunter-wolf-raptor",
            class: ClassId::Hunter,
            talents: &["bestial_wrath"],
            expected_form: None,
            source_permanent_displays: &[165, 1959],
            sample_seconds: 0,
        },
        Role {
            key: "warlock-imp",
            class: ClassId::Warlock,
            talents: &["demonic_familiar"],
            expected_form: None,
            source_permanent_displays: &[4449],
            sample_seconds: 0,
        },
        Role {
            key: "warlock-felhunter",
            class: ClassId::Warlock,
            talents: &["soul_devourer"],
            expected_form: None,
            source_permanent_displays: &[4449, 850],
            sample_seconds: 0,
        },
        Role {
            key: "warlock-voidwalker",
            class: ClassId::Warlock,
            talents: &["soul_link"],
            expected_form: None,
            source_permanent_displays: &[4449, 1130],
            sample_seconds: 0,
        },
        Role {
            key: "warlock-legion",
            class: ClassId::Warlock,
            talents: &["legion_gate"],
            expected_form: None,
            source_permanent_displays: &[4449, 850],
            sample_seconds: 5,
        },
        Role {
            key: "warlock-infernal-doomguard",
            class: ClassId::Warlock,
            talents: &["demonic_supremacy", "summon_infernal", "summon_doomguard"],
            expected_form: None,
            source_permanent_displays: &[169, 433],
            sample_seconds: 0,
        },
    ];
    let mut fixtures = Vec::new();
    let mut manifest = Vec::new();
    for role in roles {
        let profile = profile_for(role.class, role.talents);
        let mut simulation =
            Simulation::with_config(42, Config::for_content(role.class, RegionId::Elwynn));
        simulation
            .restore_gear(GearProfile::default().snapshot())
            .unwrap();
        simulation.restore_talents(profile.snapshot()).unwrap();
        simulation.command(Command::Start).unwrap();
        let start = simulation.snapshot();
        assert_eq!(
            start.hero.form_spell_id, role.expected_form,
            "{} actual core form",
            role.key
        );
        let mut actual = start
            .summons
            .iter()
            .map(|pet| pet.display_id)
            .collect::<Vec<_>>();
        let mut expected = role.source_permanent_displays.to_vec();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(
            actual, expected,
            "{} actual permanent pet occurrences differ from source",
            role.key
        );
        let source_counts_match = actual == expected;
        println!(
            "{}: form={:?} permanent displays actual={actual:?} source={expected:?} points={}",
            role.key,
            start.hero.form_spell_id,
            profile.spent_points()
        );
        let start_json = state_json(&start);
        if role.sample_seconds > 0 {
            simulation
                .command(Command::Move(Vec2::new(1., 0.)))
                .unwrap();
            simulation.command(Command::Move(Vec2::ZERO)).unwrap();
            for _ in 0..role.sample_seconds * 60 {
                simulation.step(FIXED_DT);
            }
        }
        let mut classes = Map::new();
        for class in ClassId::ALL {
            let empty = profile_for(class, &[]);
            let talents = if class == role.class {
                &profile
            } else {
                &empty
            };
            ClassProgress::from_snapshot(ClassProgressSnapshot {
                class_id: class,
                unlocked_count: 12,
                completed: vec![],
            })
            .unwrap();
            classes.insert(class.raw().to_string(),json!({
                "owned":[],"equipped":[null,null,null,null,null,null,null,null,null,null],
                "talents":talent_json(talents),
                "appearance":{"race_id":1,"sex":1,"skin":0,"face":0,"hair_style":0,
                    "hair_color":0,"facial_hair":0,"visual_overrides":[null,null,null,null,null,null,null,null,null,null]},
                "progress":{"unlocked_count":12,"completed":[]}
            }));
        }
        let account = json!({"format":"myth-survivors-equipment","version":4,"classes":classes,
            "discovered_jewelry":[],"qa_fixture":{"role":role.key,
                "purpose":"Artificial isolated QA preconditions; not earned player progression",
                "all_class_test_xp":1000000,"all_regions_unlocked":true,"no_completed_regions":true}});
        let path = output.join(role.key).join("equipment-v1.json");
        manifest.push(json!({"role":role.key,"class_id":role.class.raw(),"class_key":role.class.key(),
            "profile_directory":path.parent().unwrap().to_string_lossy(),
            "profile_path":path.to_string_lossy(),"requested_talent_keys":role.talents,
            "legal_talent_points":profile.spent_points(),"available_points":profile.available_points(),
            "talent_profile_legal":true,"learned_talents":talent_json(&profile)["loadouts"][0],
            "source_expected_permanent_displays":expected,"actual_permanent_displays":actual,
            "source_permanent_counts_match":source_counts_match,
            "start":start_json,"sample_seconds":role.sample_seconds,"sample":state_json(&simulation.snapshot())}));
        fixtures.push((path, serde_json::to_vec_pretty(&account)?));
    }
    // Finish validation of every public TalentProfile / Simulation before writing
    // any account. Never replace an existing QA or user-owned profile.
    let manifest_bytes = serde_json::to_vec_pretty(&json!({
        "evidence_layer":"Current compiled survivors_core public API + artificial isolated profile files; no GPU/OS input claim",
        "all_profiles_legal":true,"artificial_preconditions":true,"does_not_modify_player_profiles":true,
        "seed":42,"core_config":"Config::for_content(class, Elwynn), source stats unchanged",
        "source_counts_all_match":manifest.iter().all(|row|row["source_permanent_counts_match"]==true),
        "profiles":manifest
    }))?;
    assert_eq!(
        fixtures.len(),
        12,
        "all source QA configurations must be validated before writing"
    );
    // Atomic directory creation closes the existence-check race and refuses
    // existing directories, files, or links. Do not create parent directories.
    fs::create_dir(&output)?;
    for (path, bytes) in fixtures {
        write_new(&path, &bytes)?;
    }
    write_new(&output.join("manifest.json"), &manifest_bytes)?;
    println!(
        "Wrote 12 isolated v4 QA accounts and manifest under {}",
        output.display()
    );
    Ok(())
}
