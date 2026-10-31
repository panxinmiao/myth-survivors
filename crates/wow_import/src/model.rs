//! Read-only vanilla M2/BLP conversion to self-contained glTF 2.0.
//!
//! M2 decoding remains in the community's `benilla-*` crates. This adapter changes
//! axes to Myth, resolves creature display skins, and bakes the M2 parent flags.
//! NPC characters retain their hierarchy to preserve inherited nonuniform scale;
//! the playable actor keeps independent joints for layered source animation.
//! Generated Blizzard art belongs in the local cache.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

use anyhow::{bail, ensure, Context, Result};
use benilla_formats::{
    load_creature_catalog, load_m2_mesh_skinned, load_object_model, parse_m2_animations,
    parse_m2_global_sequence_bones, parse_m2_playable_animation_lookup, parse_m2_skeleton, Chain,
    GlobalSeqBone, ModelAnimation, ModelBlend, ParentArm, ParentBasis, RenderSubmesh, Skeleton,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use image::ImageEncoder;
use serde_json::{json, Value};

#[path = "model/character.rs"]
mod character;
#[path = "model/class_outfits.rs"]
pub mod class_outfits;
#[path = "model/native.rs"]
mod native;
#[path = "model/supplemental.rs"]
mod supplemental;
pub use menilla_assets::{
    DecodedBone, DecodedBoneTrack, DecodedClip, DecodedModel, DecodedTexture,
};
pub use supplemental::{SupplementalSource, SUPPLEMENTAL_ASSET_PATHS};

const SAMPLE_HZ: f32 = 30.0;
use crate::region_actors::REGION_ACTOR_DISPLAYS;

// Recovered from the original executable's 104-byte boss records at file
// offset 0x6cb4a00 (SHA0258b8a4...). These are display IDs, not boss IDs690..694.
pub const BOSS_DISPLAYS: [(&str, u32, u32, f32); 5] = [
    ("hogger", 690, 384, 3.5),
    ("mother_fang", 691, 7536, 0.83),
    ("rhahk_zor", 692, 14403, 2.98),
    ("mr_smite", 693, 2026, 4.46),
    ("edwin_van_cleef", 694, 2029, 8.24),
];
pub const ENEMY_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("enemy_600", 600, 26, 0.9),
    ("enemy_601", 601, 165, 0.7),
    ("enemy_602", 602, 31, 1.0),
    ("enemy_603", 603, 163, 1.0),
    ("enemy_604", 604, 2323, 1.0),
    ("enemy_605", 605, 175, 1.1),
    ("enemy_606", 606, 644, 1.3),
    ("enemy_607", 607, 2315, 1.0),
    ("enemy_608", 608, 2324, 1.25),
    ("enemy_609", 609, 163, 2.03),
    ("enemy_610", 610, 246, 1.62),
    ("enemy_611", 611, 377, 2.97),
];
// Literal Duskwood roster from pinned SHA0258 zone row0x6cbf9f8.
// Actors remain independently selectable; menu loading need not decode both maps.
pub const DUSKWOOD_BOSS_DISPLAYS: [(&str, u32, u32, f32); 5] = [
    ("naraxis", 790, 1091, 2.8),
    ("mor_ladim", 791, 200, 5.0),
    ("stitches", 792, 1061, 2.83),
    ("lupos", 793, 1236, 6.2),
    ("morbent_fel", 794, 16309, 2.86),
];
pub const DUSKWOOD_ENEMY_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("enemy_700", 700, 158, 1.0),
    ("enemy_701", 701, 137, 1.0),
    ("enemy_702", 702, 1091, 0.6),
    ("enemy_703", 703, 203, 1.0),
    ("enemy_704", 704, 1201, 1.1),
    ("enemy_705", 705, 202, 1.0),
    ("enemy_706", 706, 388, 0.35),
    ("enemy_707", 707, 146, 1.0),
    ("enemy_708", 708, 414, 1.5),
    ("enemy_709", 709, 523, 1.2),
    ("enemy_710", 710, 366, 1.7),
    ("enemy_711", 711, 15961, 0.6),
];
pub const AUX_DISPLAYS: [(&str, u32, u32, f32); 12] = [
    ("sheep", 0, 856, 1.0),
    ("enemy_9600", 9600, 10056, 0.7),
    ("enemy_9601", 9601, 4589, 1.4),
    ("enemy_9602", 9602, 1529, 1.6),
    ("enemy_9603", 9603, 2030, 1.6),
    ("enemy_9604", 9604, 4588, 1.4),
    ("enemy_9605", 9605, 9832, 0.2),
    ("enemy_9606", 9606, 16135, 1.0),
    ("enemy_9608", 9608, 16111, 1.2),
    // Source summon table VA146cc35e8, rows7/9 (SHA0258): Web Cocoon / Restless Spirit.
    ("enemy_9607", 9607, 16213, 1.0),
    ("enemy_9609", 9609, 1825, 1.2),
    ("water_elemental", 0, 110, 0.55),
];

/// Export the playable mage and original Elwynn encounter actors.
pub fn export_models(chain: &mut Chain, out: &Path) -> Result<Value> {
    export_selected_models(chain, out, None)
}
/// Incremental actor export does not touch terrain, existing actors, or player saves.
pub fn export_selected_models(
    chain: &mut Chain,
    out: &Path,
    only: Option<&[&str]>,
) -> Result<Value> {
    export_selected_models_inner(chain, out, only, None, None, None)
}

/// Export the same animated human Mage rig with an authoritative display loadout.
/// Separate cache directories keep the original source fixture untouched.
pub(crate) fn export_mage_loadout(
    chain: &mut Chain,
    out: &Path,
    displays: [u32; 10],
    sheathed: bool,
    show_helmet: bool,
) -> Result<Value> {
    let mut models = export_selected_models_inner(
        chain,
        out,
        Some(&["mage"]),
        Some((
            crate::CharacterAppearanceRequest::from(crate::MageAppearanceRequest {
                display_ids: displays,
                weapon_sheathed: sheathed,
                show_helmet,
            }),
            8,
        )),
        None,
        None,
    )?;
    Ok(models["mage"].take())
}

fn export_selected_models_inner(
    chain: &mut Chain,
    out: &Path,
    only: Option<&[&str]>,
    wardrobe: Option<(crate::CharacterAppearanceRequest, u8)>,
    mut decoded: Option<&mut BTreeMap<String, DecodedModel>>,
    supplemental: Option<&SupplementalSource>,
) -> Result<Value> {
    if decoded.is_none() {
        fs::create_dir_all(out)?;
    }
    let automatic;
    let supplemental = if let Some(snapshot) = supplemental {
        snapshot
    } else {
        automatic = if only.is_none_or(|roles| {
            roles
                .iter()
                .any(|r| matches!(*r, "enemy_9600" | "enemy_9605" | "enemy_9607"))
        }) {
            SupplementalSource::from_environment(chain)?
        } else {
            SupplementalSource::default()
        };
        &automatic
    };
    let catalog = load_creature_catalog(chain)?;
    let create = benilla_formats::CharCreateCatalog::load(chain)?;
    if let Some((request, _)) = wardrobe {
        request.validate(&create)?;
    }
    let (race, sex) = wardrobe.map_or((character::RACE, character::SEX), |(request, _)| {
        (request.race_id, request.sex)
    });
    let mage_display = create
        .body_display(race, sex)
        .context("Character ChrRaces display is missing")?;
    let mut result = serde_json::Map::new();
    let mut actors = vec![
        (
            "mage",
            mage_display,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                // Pinned benilla creature_anim/select.rs: two-handed swords,
                // axes and maces use Attack2H 18; loose-grip staves use 19.
                (
                    "melee",
                    wardrobe.map_or(18, |(request, class)| {
                        crate::class_attack_animation(class, request.display_ids[8])
                    }),
                ),
                ("cast", 52),
                ("jump_start", 37),
                ("jump", 38),
                ("jump_end", 39),
                ("jump_land_run", 187),
                ("fall", 40),
                ("death", 1),
            ],
        ),
        (
            "monster",
            165,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                ("death", 1),
            ],
        ),
    ];
    for (name, _, display, _) in REGION_ACTOR_DISPLAYS.iter().copied().chain(AUX_DISPLAYS) {
        actors.push((
            name,
            display,
            vec![
                ("idle", 0),
                ("walk", 4),
                ("run", 5),
                ("attack", 16),
                ("death", 1),
            ],
        ));
    }
    if let Some(names) = only {
        for &name in names {
            if let Some(display) = name
                .strip_prefix("display_")
                .and_then(|s| s.parse::<u32>().ok())
            {
                let mut clips = vec![
                    ("idle", 0),
                    ("walk", 4),
                    ("run", 5),
                    ("attack", 16),
                    ("death", 1),
                ];
                if matches!(display, 2281 | 892) {
                    clips.extend([
                        ("walk_backwards", 13),
                        ("jump_start", 37),
                        ("jump", 38),
                        ("jump_end", 39),
                        ("jump_land_run", 187),
                        ("fall", 40),
                    ]);
                }
                actors.push((name, display, clips));
            }
        }
    }
    for (name, display, mut required) in actors {
        if only.is_some_and(|names| !names.contains(&name)) {
            continue;
        }
        if name == "mage" {
            // Pinned creature_anim/select.rs: backward dominates; sideways uses
            // the ordinary Walk/Run gait, and only stationary turns use Shuffle.
            required.extend([
                ("walk_backwards", 13),
                ("shuffle_left", 11),
                ("shuffle_right", 12),
                ("sprint", 143),
            ]);
        }
        let creature = catalog
            .model(display)
            .context("required creature display missing")?;
        let source = model_path(&creature.model_path);
        let recovered = if matches!(name, "enemy_9600" | "enemy_9605" | "enemy_9607") {
            supplemental::recover(chain, &source, &creature.textures, supplemental)?
        } else {
            None
        };
        if matches!(name, "enemy_9600" | "enemy_9607")
            && !chain.contains(&source)
            && !chain.contains(&creature.model_path)
            && recovered.is_none()
        {
            let (_, entry, _, scale) = AUX_DISPLAYS
                .iter()
                .find(|(role, _, _, _)| *role == name)
                .unwrap();
            if let Some(sink) = decoded.as_deref_mut() {
                let proxy = native::missing_egg(&source, name, *entry, display, *scale)?;
                result.insert(name.into(), proxy.metadata.clone());
                sink.insert(name.into(), proxy);
            } else {
                result.insert(
                    name.into(),
                    missing_egg_proxy(out, &source, name, *entry, display, *scale)?,
                );
            }
            eprintln!(
                "Source resource absent: {source}; explicit egg/cocoon proxy constructed (display{display})"
            );
            continue;
        }
        let bytes = if let Some(recovered) = &recovered {
            recovered.bytes.clone()
        } else {
            chain.read(&source)?
        };
        let skeleton = parse_m2_skeleton(&bytes)?;
        ensure!(!skeleton.bones.is_empty(), "{source}: missing skeleton");
        let all = parse_m2_animations(&bytes);
        let playable = parse_m2_playable_animation_lookup(&bytes)?;
        let mut selected = Vec::new();
        let mut bindings = serde_json::Map::new();
        for (clip, id) in required {
            // M2's own substitute takes precedence even when the requested id
            // exists: pinned benilla ModelAnimations::resolve, PATH 1 (0x711bf0).
            let (resolved, direction) = playable
                .get(id as usize)
                .map_or((id, 0), |row| (row.resolved_id, row.dir_flags));
            ensure!(
                direction == 0,
                "{source}: {clip} id {id} has unsupported playback direction {direction}"
            );
            let animation = all.iter().find(|a| a.anim_id == resolved).with_context(|| {
                format!("{source}: required {clip} AnimationData id {id} resolved to absent {resolved}")
            })?;
            bindings.insert(clip.into(), json!({"requested_id":id,"resolved_id":resolved,"direction_flags":direction,"sequence_index":animation.seq_index,"duration":animation.duration,"blend_time":animation.blend_time,"move_speed":animation.move_speed,"looping":animation.looping}));
            selected.push((clip, animation.clone()));
        }
        let mut meshes = if let Some(recovered) = &recovered {
            recovered.meshes.clone()
        } else {
            load_m2_mesh_skinned(chain, &source, &creature.textures)?
        };
        let dressed = if name == "mage" {
            Some(if let Some((request, class_id)) = wardrobe {
                character::dress_loadout(chain, &bytes, request, class_id, &mut meshes)?
            } else {
                character::dress(chain, &create, &mut meshes)?
            })
        } else if let Some(appearance) = &creature.npc_appearance {
            Some(character::dress_npc(chain, appearance, &mut meshes)?)
        } else {
            None
        };
        if let Some(id) = dressed
            .as_ref()
            .and_then(|d| d.provenance["ranged_weapon_visual"]["cast_animation"].as_u64())
        {
            let id = u16::try_from(id).context("Ranged cast animation outside u16")?;
            let (resolved, direction) = playable
                .get(id as usize)
                .map_or((id, 0), |row| (row.resolved_id, row.dir_flags));
            ensure!(
                direction == 0,
                "{source}: ranged release has unsupported direction {direction}"
            );
            let animation = all
                .iter()
                .find(|a| a.anim_id == resolved)
                .with_context(|| {
                    format!("{source}: ranged release {id} resolves to absent {resolved}")
                })?;
            bindings.insert("ranged".into(), json!({"requested_id":id,"resolved_id":resolved,"direction_flags":direction,
                "sequence_index":animation.seq_index,"duration":animation.duration,"blend_time":animation.blend_time,
                "move_speed":animation.move_speed,"looping":animation.looping}));
            selected.push(("ranged", animation.clone()));
        }
        ensure!(
            meshes.iter().all(|m| m.char_slot.is_none()),
            "{source}: unresolved character appearance"
        );
        let live_palette = requires_live_palette(&skeleton);
        let rig = Rig {
            skeleton,
            globals: parse_m2_global_sequence_bones(&bytes),
            clips: selected,
            // Duskwood beasts/undead inherit nonuniform parent scale. Preserve
            // their hierarchy rather than flattening it into an inexact TRS.
            // Existing Elwynn/player paths stay fixed.
            hierarchical: live_palette
                || creature.npc_appearance.is_some()
                || REGION_ACTOR_DISPLAYS
                    .iter()
                    .filter(|(_, entry, _, _)| !(600..=694).contains(entry))
                    .any(|(key, _, _, _)| *key == name),
        };
        let filename = format!("{name}.glb");
        let mut textures = dressed
            .as_ref()
            .map(|d| &d.textures)
            .cloned()
            .unwrap_or_default();
        if let Some(recovered) = &recovered {
            textures.extend(recovered.textures.clone());
        }
        let mut native_model = if decoded.is_some() {
            Some(
                native::decode(chain, &meshes, Some(&rig), &textures, Some(&all))
                    .with_context(|| format!("actor {name} source {source}"))?,
            )
        } else {
            None
        };
        let mut info = if let Some(model) = &native_model {
            model.metadata.clone()
        } else {
            write_model_with_textures(chain, &meshes, Some(&rig), &out.join(&filename), &textures)?
        };
        info["idle_bounds"] = posed_bounds(&meshes, &rig)?;
        if let Some(dressed) = dressed {
            info["appearance"] = dressed.provenance;
        }
        if decoded.is_none() {
            info["glb"] = json!(filename);
        }
        info["source_m2"] = json!(source);
        info["source_archive"] = json!(chain
            .find_file_archive(&source)
            .map(|p| p.display().to_string()));
        if let Some(recovered) = &recovered {
            info["source_missing"] = json!(false);
            info["source_archive"] = recovered.provenance["source_archive"].clone();
            info["supplemental_recovery"] = recovered.provenance.clone();
            // These overrides carry decoded source bytes, not composited art.
            if let Some(textures) = info["textures"].as_array_mut() {
                for texture in textures {
                    if let Some(dep) = recovered.provenance["dependencies"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|d| d["path"] == texture["source_blp"])
                    {
                        texture["source_archive"] = dep["archive"].clone();
                        texture["source_bytes"] = dep["bytes"].clone();
                        texture["composited"] = json!(false);
                    }
                }
            }
        }
        info["display_id"] = json!(display);
        info["display_scale"] = json!(creature.scale);
        info["skin_variations"] = json!(creature.textures);
        info["source_bytes"] = json!(bytes.len());
        info["animation_bindings"] = Value::Object(bindings);
        info["source_skeleton"] = skeleton_provenance(&rig.skeleton);
        info["source_skeleton"]["flat_bake"] = json!(decoded.is_none() && !rig.hierarchical);
        info["source_skeleton"]["hierarchy_preserved"] =
            json!(decoded.is_some() || rig.hierarchical);
        if let Some(object) = info.as_object_mut() {
            object.extend(
                menilla_assets::decoded::model_lighting_metadata(&bytes, &rig.skeleton)
                    .as_object()
                    .expect("source model light metadata")
                    .clone(),
            );
        }
        menilla_assets::source_model_bounds::publish(
            &mut info,
            menilla_assets::source_model_bounds::source_bound(&all, &playable, &meshes),
        );
        info["rigid_billboards"] = json!(meshes.iter().enumerate().filter_map(|(batch,mesh)| mesh.billboard.as_ref().map(|card| json!({"batch":batch,"bone":card.bone,"kind":format!("{:?}",card.kind),"pivot_wow":card.pivot,"runtime":"Myth source-pivot rigid card, faced AfterAnimation"}))).collect::<Vec<_>>());
        info["palette_billboards"] = json!({"active":live_palette,"parent_arm_bones":rig.skeleton.bones.iter().filter(|bone|bone.parent_arm.is_some()).count(),"welded_batches":meshes.iter().filter(|mesh|mesh.welded_billboard).count(),"runtime":"source hierarchy and weights retained; exact local affine palette replacement AfterAnimation"});
        info["identity"] = json!(name);
        if let Some((_, boss_id, _, scale)) = REGION_ACTOR_DISPLAYS
            .iter()
            .filter(|(key, _, _, _)| !key.starts_with("enemy_"))
            .find(|(key, _, _, _)| *key == name)
        {
            info["original_boss_id"] = json!(boss_id);
            info["world_scale"] = json!(scale);
            info["identity_source"] =
                json!("Original SHA0258 all12 zone boss tables, stride104, ID+64, display+68");
        }
        if let Some((_, id, _, scale)) = REGION_ACTOR_DISPLAYS
            .iter()
            .filter(|(key, _, _, _)| key.starts_with("enemy_"))
            .find(|(key, _, _, _)| *key == name)
        {
            info["original_enemy_id"] = json!(id);
            info["world_scale"] = json!(scale);
            info["identity_source"] = json!(
                "Original SHA0258 all12 zone enemy tables, stride80; all-regions-source.json"
            );
        }
        if let Some((_, id, _, scale)) = AUX_DISPLAYS.iter().find(|(key, _, _, _)| *key == name) {
            info["world_scale"] = json!(scale);
            info["original_enemy_id"] = json!(id);
            info["identity_source"] = json!(if name == "sheep" {
                "Original polymorph aura: display856; presentation role preserves enemy archetype"
            } else if name == "water_elemental" {
                "Original mage water_elemental talent: display110, scale0.55"
            } else {
                "Original SHA0258 summon table VA146cc35e8; entry/display/scale retained verbatim"
            });
        }
        if let Some(model) = native_model.as_mut() {
            model.metadata = info.clone();
            menilla_assets::source_creature_animation::publish_animation_selection_metadata(
                chain, &bytes, &all, model,
            )?;
            native::preserve_equipment_palettes(chain, model)?;
            info = model.metadata.clone();
        }
        if let (Some(sink), Some(model)) = (decoded.as_deref_mut(), native_model) {
            sink.insert(name.into(), model);
        }
        result.insert(name.into(), info);
    }
    Ok(Value::Object(result))
}

/// Original display10056 is referenced by the EXE/DBC but absent from the
/// supplied MPQs. Keep this visible, destructible entity explicit; never swap
/// in an unrelated creature or label this simple ellipsoid as original art.
fn missing_egg_proxy(
    out: &Path,
    requested: &str,
    role: &str,
    entry: u32,
    display: u32,
    scale: f32,
) -> Result<Value> {
    let mut glb = Glb::default();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for row in 0..=16 {
        let latitude = row as f32 / 16. * std::f32::consts::PI;
        for col in 0..=24 {
            let longitude = col as f32 / 24. * std::f32::consts::TAU;
            let n = Vec3::new(
                latitude.sin() * longitude.cos(),
                latitude.cos(),
                latitude.sin() * longitude.sin(),
            );
            positions.push([n.x * 0.8, n.y * 1.2 + 1.2, n.z * 0.8]);
            normals.push(
                Vec3::new(n.x / 0.8, n.y / 1.2, n.z / 0.8)
                    .normalize()
                    .to_array(),
            );
        }
    }
    for row in 0..16 {
        for col in 0..24 {
            let a = row * 25 + col;
            indices.extend([a, a + 1, a + 25, a + 1, a + 26, a + 25]);
        }
    }
    let p = glb.f32(&positions, "VEC3", Some(34962), true)?;
    let n = glb.f32(&normals, "VEC3", Some(34962), false)?;
    let i = glb.u32(&indices);
    glb.materials.push(json!({"name":"Missing source EggCreature: explicit proxy","doubleSided":true,"pbrMetallicRoughness":{"baseColorFactor":[0.72,0.65,0.38,1.0],"metallicFactor":0.0,"roughnessFactor":0.9}}));
    glb.meshes.push(
        json!({"primitives":[{"attributes":{"POSITION":p,"NORMAL":n},"indices":i,"material":0}]}),
    );
    glb.nodes
        .push(json!({"name":"Source display10056 unavailable: egg-sac proxy","mesh":0}));
    let filename = format!("{role}.glb");
    glb.save(&out.join(&filename))?;
    Ok(
        json!({"identity":role,"original_enemy_id":entry,"display_id":display,"world_scale":scale,
        "source_m2":requested,"source_missing":true,"presentation_fallback":"Untextured egg ellipsoid; original source file absent from user MPQ chain",
        "glb":filename,"bounds":{"min":[-0.8,0.0,-0.8],"max":[0.8,2.4,0.8]},"clips":{},
        "validation":{"vertices":positions.len(),"triangles":indices.len()/3,"bones":0,"finite_geometry":true,"indices_in_range":true,"animations":[]}}),
    )
}

fn skeleton_provenance(skeleton: &Skeleton) -> Value {
    let upper_root = skeleton
        .bones
        .iter()
        .position(|b| b.key_bone == 4)
        .or_else(|| skeleton.bones.iter().position(|b| b.key_bone == 6));
    let bones: Vec<_> = skeleton.bones.iter().enumerate().map(|(i, b)| {
        json!({"index":i,"parent":b.parent,"key_bone":b.key_bone,"pivot_wow_xyz":b.pivot,
            "billboard":b.billboard.map(|kind|format!("{kind:?}")),
            "flat_joint":format!("m2_bone_{i}"),"parent_arm":b.parent_arm.map(|a|json!({"ignore_translate":a.ignore_translate,"basis":format!("{:?}",a.basis)}))})
    }).collect();
    json!({"space":"original M2 coordinates; GLB flat joints use Myth axes [-y,z,-x]",
        "flat_bake":true,"upper_body_root":upper_root,
        "upper_body_rule":"KeyBoneID 4 (SpineLow), else 6 (Head); source-parent descendants only",
        "bones":bones})
}

/// Shared static prop adapter for the region importer. The first idle frame is
/// baked into M2 geometry, including the source's unusual parent transforms.
fn prepare_static_meshes(chain: &mut Chain, source: &str) -> Result<Vec<RenderSubmesh>> {
    let mut meshes = load_object_model(chain, source)?;
    let normalized = model_path(source);
    if normalized.to_ascii_lowercase().ends_with(".m2") {
        let bytes = chain.read(&normalized)?;
        let skeleton = parse_m2_skeleton(&bytes)?;
        let animations = parse_m2_animations(&bytes);
        let globals = parse_m2_global_sequence_bones(&bytes);
        if let Some(idle) = animations
            .iter()
            .find(|a| a.anim_id == 0)
            .or_else(|| animations.first())
        {
            let pose = sample_pose(&skeleton, &globals, idle, 0.0)?;
            for mesh in &mut meshes {
                if mesh.joints.len() != mesh.positions.len()
                    || mesh.weights.len() != mesh.positions.len()
                {
                    continue;
                }
                for i in 0..mesh.positions.len() {
                    let p = Vec3::from(mesh.positions[i]);
                    let n = mesh
                        .normals
                        .get(i)
                        .copied()
                        .map(Vec3::from)
                        .unwrap_or(Vec3::Z);
                    let mut vp = Vec3::ZERO;
                    let mut vn = Vec3::ZERO;
                    for k in 0..4 {
                        let j = usize::from(mesh.joints[i][k]);
                        if let Some(mat) = pose.get(j) {
                            let skin =
                                *mat * Mat4::from_translation(-Vec3::from(skeleton.bones[j].pivot));
                            vp += skin.transform_point3(p) * mesh.weights[i][k];
                            vn += skin.transform_vector3(n) * mesh.weights[i][k];
                        }
                    }
                    mesh.positions[i] = vp.to_array();
                    if let Some(normal) = mesh.normals.get_mut(i) {
                        *normal = vn.normalize_or_zero().to_array();
                    }
                }
                mesh.joints.clear();
                mesh.weights.clear();
            }
        }
    }
    Ok(meshes)
}

pub fn export_static_model(chain: &mut Chain, source: &str, destination: &Path) -> Result<Value> {
    let meshes = prepare_static_meshes(chain, source)?;
    let mut value = export_submeshes(chain, &meshes, destination)?;
    value["source"] = json!(source);
    Ok(value)
}

/// Export raw WoW-space static submeshes with embedded decoded textures.
pub(crate) fn export_submeshes(
    chain: &mut Chain,
    meshes: &[RenderSubmesh],
    destination: &Path,
) -> Result<Value> {
    write_model(chain, meshes, None, destination)
}

/// Parent-arm replacement can produce a genuinely sheared local matrix even
/// without a billboard (e.g. Lasher). Keep authored local TRS tracks and defer
/// both mechanisms to the same live affine palette instead of decomposing the
/// replaced parent frame back into a lossy TRS.
fn requires_live_palette(skeleton: &Skeleton) -> bool {
    skeleton
        .bones
        .iter()
        .any(|bone| bone.billboard.is_some() || bone.parent_arm.is_some())
}

struct Rig {
    skeleton: Skeleton,
    globals: Vec<GlobalSeqBone>,
    clips: Vec<(&'static str, ModelAnimation)>,
    // NPC character rigs retain their parent hierarchy, so inherited
    // non-uniform scale does not become unrepresentable model-space shear.
    hierarchical: bool,
}

fn posed_bounds(meshes: &[RenderSubmesh], rig: &Rig) -> Result<Value> {
    let idle = &rig
        .clips
        .iter()
        .find(|(name, _)| *name == "idle")
        .context("actor idle missing")?
        .1;
    let pose = sample_pose(&rig.skeleton, &rig.globals, idle, 0.)?;
    let palette: Vec<_> = pose
        .iter()
        .zip(&rig.skeleton.bones)
        .map(|(matrix, bone)| *matrix * Mat4::from_translation(-Vec3::from(bone.pivot)))
        .collect();
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for mesh in meshes {
        for (i, position) in mesh.positions.iter().enumerate() {
            let original = Vec3::from(*position);
            let point =
                if let (Some(joints), Some(weights)) = (mesh.joints.get(i), mesh.weights.get(i)) {
                    (0..4).fold(Vec3::ZERO, |sum, k| {
                        sum + palette[joints[k] as usize].transform_point3(original) * weights[k]
                    })
                } else {
                    original
                };
            let point = Vec3::from(axes(point.to_array()));
            min = min.min(point);
            max = max.max(point);
        }
    }
    ensure!(min.is_finite() && max.is_finite(), "nonfinite posed bounds");
    Ok(
        json!({"min":min.to_array(),"max":max.to_array(),"clip":"idle","time":0,"source":"skinned M2 pose including authored bone scale"}),
    )
}

fn axes(v: [f32; 3]) -> [f32; 3] {
    [-v[1], v[2], -v[0]]
}

fn model_path(source: &str) -> String {
    let path = source.replace('/', "\\");
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mdx") || lower.ends_with(".mdl") {
        format!("{}.m2", &path[..path.len() - 4])
    } else {
        path
    }
}

fn basis() -> Mat4 {
    Mat4::from_cols_array(&[
        0., 0., -1., 0., -1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 1.,
    ])
}

#[derive(Default)]
struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    samplers: Vec<Value>,
    materials: Vec<Value>,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    skins: Vec<Value>,
    animations: Vec<Value>,
}

impl Glb {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut v = json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()});
        if let Some(target) = target {
            v["target"] = json!(target);
        }
        let id = self.views.len();
        self.views.push(v);
        id
    }

    fn f32<const N: usize>(
        &mut self,
        values: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
        bounds: bool,
    ) -> Result<usize> {
        ensure!(!values.is_empty(), "empty {kind} accessor");
        ensure!(
            values.iter().flatten().all(|v| v.is_finite()),
            "non-finite {kind} accessor"
        );
        let bytes: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = self.view(&bytes, target);
        let mut acc =
            json!({"bufferView":view,"componentType":5126,"count":values.len(),"type":kind});
        if bounds {
            let mut min = vec![f32::INFINITY; N];
            let mut max = vec![f32::NEG_INFINITY; N];
            for value in values {
                for k in 0..N {
                    min[k] = min[k].min(value[k]);
                    max[k] = max[k].max(value[k]);
                }
            }
            acc["min"] = json!(min);
            acc["max"] = json!(max);
        }
        let id = self.accessors.len();
        self.accessors.push(acc);
        Ok(id)
    }

    fn u32(&mut self, values: &[u32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34963));
        let id = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":5125,"count":values.len(),"type":"SCALAR"}),
        );
        id
    }

    fn joints(&mut self, values: &[[u16; 4]]) -> usize {
        let bytes: Vec<u8> = values
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = self.view(&bytes, Some(34962));
        let id = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":5123,"count":values.len(),"type":"VEC4"}),
        );
        id
    }

    fn save(&mut self, destination: &Path) -> Result<()> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut document = json!({
            "asset":{"version":"2.0","generator":"Myth local WoW adapter; benilla-formats parsers"},
            "scene":0,"scenes":[{"nodes":[0]}],"nodes":self.nodes,"meshes":self.meshes,
            "materials":self.materials,"images":self.images,"textures":self.textures,"samplers":self.samplers,
            "buffers":[{"byteLength":self.bin.len()}],"bufferViews":self.views,"accessors":self.accessors,
            "extras":{"coordinate_system":"WoW(x,y,z) to Myth(-y,z,-x)","asset_origin":"local client archives; no art redistribution"}
        });
        if !self.skins.is_empty() {
            document["skins"] = json!(self.skins);
        }
        if !self.animations.is_empty() {
            document["animations"] = json!(self.animations);
        }
        if self.materials.iter().any(|m| m["extensions"].is_object()) {
            document["extensionsUsed"] = json!(["KHR_materials_unlit"]);
        }
        let mut json_bytes = serde_json::to_vec(&document)?;
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let length = 12 + 8 + json_bytes.len() + 8 + self.bin.len();
        ensure!(length <= u32::MAX as usize, "GLB too large");
        let mut output = Vec::with_capacity(length);
        output.extend_from_slice(b"glTF");
        output.extend_from_slice(&2u32.to_le_bytes());
        output.extend_from_slice(&(length as u32).to_le_bytes());
        output.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        output.extend_from_slice(b"JSON");
        output.extend_from_slice(&json_bytes);
        output.extend_from_slice(&(self.bin.len() as u32).to_le_bytes());
        output.extend_from_slice(b"BIN\0");
        output.extend_from_slice(&self.bin);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(destination, output)?;
        Ok(())
    }
}

fn write_model(
    chain: &mut Chain,
    meshes: &[RenderSubmesh],
    rig: Option<&Rig>,
    destination: &Path,
) -> Result<Value> {
    write_model_with_textures(chain, meshes, rig, destination, &HashMap::new())
}

fn write_model_with_textures(
    chain: &mut Chain,
    meshes: &[RenderSubmesh],
    rig: Option<&Rig>,
    destination: &Path,
    overrides: &HashMap<String, benilla_formats::BlpMipChain>,
) -> Result<Value> {
    ensure!(!meshes.is_empty(), "no source geometry");
    let mut glb = Glb::default();
    glb.nodes.push(json!({"name":"model_root","children":[]}));
    let mut children = Vec::new();
    let mut texture_cache = HashMap::<String, usize>::new();
    let mut provenance = Vec::new();
    let mut primitives = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut vertex_count = 0usize;
    let mut triangle_count = 0usize;
    let mut max_weight_error = 0.0f32;
    for (batch, mesh) in meshes.iter().enumerate() {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        ensure!(
            mesh.indices.len() % 3 == 0
                && mesh
                    .indices
                    .iter()
                    .all(|i| (*i as usize) < mesh.positions.len()),
            "batch {batch}: invalid triangle lookup"
        );
        ensure!(
            mesh.uvs.len() == mesh.positions.len(),
            "batch {batch}: mismatched UV count"
        );
        ensure!(
            mesh.texture.is_some(),
            "batch {batch}: unfilled texture slot {:?}",
            mesh.skin_slot
        );
        let positions: Vec<_> = mesh.positions.iter().copied().map(axes).collect();
        for p in &positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let mut attributes = json!({
            "POSITION": glb.f32(&positions, "VEC3", Some(34962), true)?,
            "TEXCOORD_0": glb.f32(&mesh.uvs, "VEC2", Some(34962), false)?
        });
        if mesh.normals.len() == positions.len() {
            let normals: Vec<_> = mesh.normals.iter().copied().map(axes).collect();
            attributes["NORMAL"] = json!(glb.f32(&normals, "VEC3", Some(34962), false)?);
        }
        if mesh.vertex_colors.len() == positions.len() {
            attributes["COLOR_0"] =
                json!(glb.f32(&mesh.vertex_colors, "VEC4", Some(34962), false)?);
        }
        if let Some(rig) = rig {
            ensure!(
                mesh.joints.len() == positions.len() && mesh.weights.len() == positions.len(),
                "batch {batch}: missing skin weights"
            );
            let mut weights = mesh.weights.clone();
            for (joints, weights) in mesh.joints.iter().zip(weights.iter_mut()) {
                for (joint, weight) in joints.iter().zip(weights.iter()) {
                    ensure!(
                        (*joint as usize) < rig.skeleton.bones.len() || *weight == 0.,
                        "invalid joint index {joint}"
                    );
                    ensure!(weight.is_finite() && *weight >= 0., "invalid weight");
                }
                let sum: f32 = weights.iter().sum();
                ensure!(sum > 0., "weightless vertex");
                for w in weights.iter_mut() {
                    *w /= sum;
                }
                max_weight_error = max_weight_error.max((weights.iter().sum::<f32>() - 1.).abs());
            }
            // Unused lanes must also contain valid joint indices for strict loaders.
            let joints: Vec<_> = mesh
                .joints
                .iter()
                .map(|j| {
                    j.map(|x| {
                        if (x as usize) < rig.skeleton.bones.len() {
                            x
                        } else {
                            0
                        }
                    })
                })
                .collect();
            attributes["JOINTS_0"] = json!(glb.joints(&joints));
            attributes["WEIGHTS_0"] = json!(glb.f32(&weights, "VEC4", Some(34962), false)?);
        }
        let source_texture = mesh.texture.as_ref().unwrap();
        let key = format!(
            "{}:additive={}",
            source_texture.to_ascii_lowercase(),
            mesh.additive
        );
        let image_id = if let Some(id) = texture_cache.get(&key) {
            *id
        } else {
            let (width, height, mut rgba, source_bytes, source_archive) =
                if let Some(texture) = overrides.get(source_texture) {
                    let texture = texture.clone().into_rgba8();
                    (
                        texture.width,
                        texture.height,
                        texture
                            .mips
                            .first()
                            .context("composite missing level zero")?
                            .clone(),
                        None,
                        None,
                    )
                } else {
                    let blp = chain
                        .read(source_texture)
                        .with_context(|| format!("decoding {source_texture}"))?;
                    let decoded = benilla_blp::decode(&blp)?;
                    let mip = decoded.mips.first().context("BLP missing level zero")?;
                    (
                        decoded.width,
                        decoded.height,
                        mip.rgba.clone(),
                        Some(blp.len()),
                        chain
                            .find_file_archive(source_texture)
                            .map(|p| p.display().to_string()),
                    )
                };
            if mesh.additive {
                // glTF's ordinary BLEND cannot express WoW Add. Preserve the
                // glow's colour contribution while giving its black background
                // zero opacity; the darkening difference is recorded below.
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    let value = pixel[0].max(pixel[1]).max(pixel[2]) as u32;
                    pixel[3] = ((pixel[3] as u32 * value + 127) / 255) as u8;
                    for c in &mut pixel[..3] {
                        *c = (*c as u32 * 255 + value / 2)
                            .checked_div(value)
                            .unwrap_or(0)
                            .min(255) as u8;
                    }
                }
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png).write_image(
                &rgba,
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )?;
            let view = glb.view(&png, None);
            let id = glb.images.len();
            glb.images
                .push(json!({"name":source_texture,"bufferView":view,"mimeType":"image/png"}));
            provenance.push(json!({"source_blp":source_texture,"source_archive":source_archive,"source_bytes":source_bytes,"width":width,"height":height,"embedded_png_bytes":png.len(),"composited":overrides.contains_key(source_texture)}));
            texture_cache.insert(key, id);
            id
        };
        let sampler_id = glb.samplers.len();
        glb.samplers.push(json!({"magFilter":9729,"minFilter":9987,"wrapS":if mesh.wrap_x {10497}else{33071},"wrapT":if mesh.wrap_y {10497}else{33071}}));
        let texture_id = glb.textures.len();
        glb.textures
            .push(json!({"source":image_id,"sampler":sampler_id}));
        let mut material = json!({"name":format!("batch_{batch}_geoset_{}",mesh.geoset_id),"pbrMetallicRoughness":{"baseColorTexture":{"index":texture_id},"metallicFactor":0.,"roughnessFactor":1.},"doubleSided":mesh.two_sided,
            "alphaMode":match mesh.blend {ModelBlend::Opaque=>"OPAQUE",ModelBlend::AlphaTest=>"MASK",_=>"BLEND"},
            "extras":{"source_blend":format!("{:?}",mesh.blend),"source_additive":mesh.additive,"geoset_id":mesh.geoset_id}});
        if mesh.blend == ModelBlend::AlphaTest {
            material["alphaCutoff"] = json!(0.5);
        }
        if mesh.emissive {
            material["extensions"] = json!({"KHR_materials_unlit":{}});
        }
        let material_id = glb.materials.len();
        glb.materials.push(material);
        primitives.push(json!({"attributes":attributes,"indices":glb.u32(&mesh.indices),"material":material_id,"mode":4}));
        vertex_count += positions.len();
        triangle_count += mesh.indices.len() / 3;
    }
    ensure!(!primitives.is_empty(), "no nonempty primitive");
    glb.meshes
        .push(json!({"name":"imported_geometry","primitives":primitives}));
    let mesh_node = glb.nodes.len();
    let mut node = json!({"name":"skinned_mesh","mesh":0});
    if rig.is_some() {
        node["skin"] = json!(0);
    }
    glb.nodes.push(node);
    children.push(mesh_node);
    let mut clips = serde_json::Map::new();
    let mut animation_checks = Vec::new();
    if let Some(rig) = rig {
        let mut joint_nodes = Vec::new();
        for (i, bone) in rig.skeleton.bones.iter().enumerate() {
            let index = glb.nodes.len();
            joint_nodes.push(index);
            if !rig.hierarchical || bone.parent < 0 {
                children.push(index);
            }
            let pivot = Vec3::from(bone.pivot)
                - if rig.hierarchical && bone.parent >= 0 {
                    Vec3::from(rig.skeleton.bones[bone.parent as usize].pivot)
                } else {
                    Vec3::ZERO
                };
            glb.nodes.push(json!({"name":format!("m2_bone_{i}"),"translation":axes(pivot.to_array()),"extras":{"m2_parent":bone.parent,"m2_key_bone":bone.key_bone,"baked_model_space":!rig.hierarchical}}));
        }
        if rig.hierarchical {
            for (i, bone) in rig.skeleton.bones.iter().enumerate() {
                if bone.parent >= 0 {
                    let parent = joint_nodes[bone.parent as usize];
                    if glb.nodes[parent]["children"].is_null() {
                        glb.nodes[parent]["children"] = json!([]);
                    }
                    glb.nodes[parent]["children"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(joint_nodes[i]));
                }
            }
        }
        let inverse: Vec<_> = rig
            .skeleton
            .bones
            .iter()
            .map(|b| Mat4::from_translation(-Vec3::from(axes(b.pivot))).to_cols_array())
            .collect();
        let inverse_accessor = glb.f32(&inverse, "MAT4", None, false)?;
        glb.skins.push(json!({"name":"M2_flat_baked_rig","joints":joint_nodes,"inverseBindMatrices":inverse_accessor,"skeleton":0}));
        for (name, animation) in &rig.clips {
            animation_checks.push(export_animation(
                &mut glb,
                rig,
                name,
                animation,
                &joint_nodes,
            )?);
            clips.insert((*name).into(), json!(name));
        }
    }
    glb.nodes[0]["children"] = json!(children);
    glb.save(destination)?;
    Ok(
        json!({"glb":destination.file_name().and_then(|s|s.to_str()),"bounds":{"min":min,"max":max},"clips":clips,
        "textures":provenance,"validation":{"vertices":vertex_count,"triangles":triangle_count,"primitives":glb.materials.len(),"bones":rig.map(|r|r.skeleton.bones.len()).unwrap_or(0),"max_normalized_weight_error":max_weight_error,"indices_in_range":true,"finite_geometry":true,"animations":animation_checks},
        "limitations":{"additive_materials_approximated_as_alpha_blend":meshes.iter().filter(|m|m.additive).count(),"animated_uv_or_tint_batches":meshes.iter().filter(|m|m.uv_anim.is_some()||m.rgb_anim.is_some()||m.alpha_anim.is_some()).count()}}),
    )
}

fn export_animation(
    glb: &mut Glb,
    rig: &Rig,
    name: &str,
    animation: &ModelAnimation,
    joints: &[usize],
) -> Result<Value> {
    let steps = (animation.duration * SAMPLE_HZ).ceil().max(1.) as usize;
    let times: Vec<[f32; 1]> = (0..=steps)
        .map(|i| [animation.duration * i as f32 / steps as f32])
        .collect();
    let input = glb.f32(&times, "SCALAR", None, true)?;
    let mut translations = vec![Vec::<[f32; 3]>::new(); joints.len()];
    let mut rotations = vec![Vec::<[f32; 4]>::new(); joints.len()];
    let mut scales = vec![Vec::<[f32; 3]>::new(); joints.len()];
    let mut max_residual = 0.0f32;
    let c = basis();
    let ci = c.inverse();
    for time in &times {
        let pose = sample_pose(&rig.skeleton, &rig.globals, animation, time[0])?;
        for (i, mat) in pose.iter().enumerate() {
            let parent = rig.skeleton.bones[i].parent;
            let local = if rig.hierarchical && parent >= 0 {
                pose[parent as usize].inverse() * *mat
            } else {
                *mat
            };
            let converted = c * local * ci;
            let previous = rotations[i].last().copied().map(Quat::from_array);
            let (scale, mut rotation, translation) = decompose_safe(converted, previous);
            rotation = rotation.normalize();
            ensure!(
                scale.is_finite() && rotation.is_finite() && translation.is_finite(),
                "nonfinite {name} bone {i}"
            );
            if let Some(previous) = rotations[i].last() {
                if rotation.dot(Quat::from_array(*previous)) < 0. {
                    rotation = -rotation;
                }
            }
            let rebuilt = Mat4::from_scale_rotation_translation(scale, rotation, translation);
            let residual = rebuilt
                .to_cols_array()
                .iter()
                .zip(converted.to_cols_array())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            max_residual = max_residual.max(residual);
            translations[i].push(translation.to_array());
            rotations[i].push(rotation.to_array());
            scales[i].push(scale.to_array());
        }
    }
    ensure!(
        max_residual < 0.002,
        "{name}: unsupported affine shear residual {max_residual}"
    );
    let changed = translations
        .iter()
        .zip(&rotations)
        .zip(&scales)
        .filter(|((t, r), s)| {
            let middle = t.len() / 2;
            t[0].iter()
                .zip(t[middle])
                .any(|(a, b)| (a - b).abs() > 1e-4)
                || Quat::from_array(r[0])
                    .dot(Quat::from_array(r[middle]))
                    .abs()
                    < 0.99999
                || s[0]
                    .iter()
                    .zip(s[middle])
                    .any(|(a, b)| (a - b).abs() > 1e-4)
        })
        .count();
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for i in 0..joints.len() {
        for (path, output) in [
            (
                "translation",
                glb.f32(&translations[i], "VEC3", None, false)?,
            ),
            ("rotation", glb.f32(&rotations[i], "VEC4", None, false)?),
            ("scale", glb.f32(&scales[i], "VEC3", None, false)?),
        ] {
            let sampler = samplers.len();
            samplers.push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
            channels.push(json!({"sampler":sampler,"target":{"node":joints[i],"path":path}}));
        }
    }
    glb.animations.push(json!({"name":name,"samplers":samplers,"channels":channels,"extras":{"m2_animation_id":animation.anim_id,"m2_sequence_index":animation.seq_index,"move_speed":animation.move_speed,"blend_time":animation.blend_time,"looping":animation.looping,"sample_hz":SAMPLE_HZ}}));
    Ok(
        json!({"name":name,"animation_id":animation.anim_id,"sequence_index":animation.seq_index,"move_speed":animation.move_speed,"blend_time":animation.blend_time,"looping":animation.looping,"duration":animation.duration,"samples":times.len(),"channels":joints.len()*3,"midpoint_changed_bones":changed,"max_trs_reconstruction_residual":max_residual}),
    )
}

// Eyelid and hidden attachment tracks deliberately author zero scale. glam's
// regular decomposition divides by it; reconstruct the missing frame axis from
// the remaining axes (or the previous orientation when the whole frame vanishes).
fn decompose_safe(mat: Mat4, previous: Option<Quat>) -> (Vec3, Quat, Vec3) {
    let cols = [
        mat.x_axis.truncate(),
        mat.y_axis.truncate(),
        mat.z_axis.truncate(),
    ];
    let mut scales = [cols[0].length(), cols[1].length(), cols[2].length()];
    if scales.iter().all(|s| *s > 1e-8) {
        return mat.to_scale_rotation_translation();
    }
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let present: Vec<_> = (0..3).filter(|i| scales[*i] > 1e-8).collect();
    for &i in &present {
        axes[i] = cols[i] / scales[i];
    }
    let rotation = match present.as_slice() {
        [] => previous.unwrap_or(Quat::IDENTITY),
        [a, b] => {
            let missing = 3 - a - b;
            axes[missing] = match missing {
                0 => axes[1].cross(axes[2]),
                1 => axes[2].cross(axes[0]),
                _ => axes[0].cross(axes[1]),
            }
            .normalize_or_zero();
            Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize()
        }
        [a] => {
            let before = Mat3::from_quat(previous.unwrap_or(Quat::IDENTITY));
            let next = (a + 1) % 3;
            let last = (a + 2) % 3;
            let candidate = before.col(next);
            let projected = candidate - axes[*a] * candidate.dot(axes[*a]);
            axes[next] = if projected.length_squared() > 1e-8 {
                projected.normalize()
            } else {
                axes[*a].any_orthonormal_vector()
            };
            axes[last] = axes[*a].cross(axes[next]).normalize();
            Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize()
        }
        _ => unreachable!(),
    };
    for s in &mut scales {
        if *s < 1e-8 {
            *s = 0.;
        }
    }
    (Vec3::from(scales), rotation, mat.w_axis.truncate())
}

fn sample_vec(keys: &[(f32, [f32; 3])], time: f32, fallback: Vec3) -> Vec3 {
    if keys.is_empty() {
        return fallback;
    }
    if keys.len() == 1 || time <= keys[0].0 {
        return Vec3::from(keys[0].1);
    }
    let end = keys.partition_point(|(t, _)| *t <= time);
    if end >= keys.len() {
        return Vec3::from(keys[keys.len() - 1].1);
    }
    let (a, b) = (&keys[end - 1], &keys[end]);
    Vec3::from(a.1).lerp(
        Vec3::from(b.1),
        ((time - a.0) / (b.0 - a.0).max(1e-8)).clamp(0., 1.),
    )
}

fn sample_quat(keys: &[(f32, [f32; 4])], time: f32) -> Quat {
    if keys.is_empty() {
        return Quat::IDENTITY;
    }
    let q = |a: [f32; 4]| {
        let q = Quat::from_array(a);
        if q.length_squared() < 1e-10 {
            Quat::IDENTITY
        } else {
            q.normalize()
        }
    };
    if keys.len() == 1 || time <= keys[0].0 {
        return q(keys[0].1);
    }
    let end = keys.partition_point(|(t, _)| *t <= time);
    if end >= keys.len() {
        return q(keys[keys.len() - 1].1);
    }
    let (a, b) = (&keys[end - 1], &keys[end]);
    q(a.1).slerp(q(b.1), ((time - a.0) / (b.0 - a.0).max(1e-8)).clamp(0., 1.))
}

fn global_vec(
    channel: &benilla_formats::GlobalSeqChannel<[f32; 3]>,
    time: f32,
    fallback: Vec3,
) -> Vec3 {
    let keys: Vec<_> = channel
        .keys
        .iter()
        .map(|(t, v)| (*t as f32 / 1000., *v))
        .collect();
    sample_vec(
        &keys,
        time.rem_euclid(channel.period_ms as f32 / 1000.),
        fallback,
    )
}

fn parent_override(arm: ParentArm, parent: Mat4, pivot: Vec3) -> Mat4 {
    let p = Mat3::from_mat4(parent);
    let cols = [p.x_axis, p.y_axis, p.z_axis];
    let m = match arm.basis {
        ParentBasis::Keep => p,
        ParentBasis::UnitNormalize => Mat3::from_cols(
            cols[0].normalize_or_zero(),
            cols[1].normalize_or_zero(),
            cols[2].normalize_or_zero(),
        ),
        ParentBasis::RootDirection => Mat3::from_diagonal(Vec3::new(
            cols[0].length(),
            cols[1].length(),
            cols[2].length(),
        )),
        ParentBasis::RootBasis => Mat3::IDENTITY,
    };
    let t = if arm.ignore_translate {
        Vec3::ZERO
    } else {
        parent.transform_point3(pivot) - m * pivot
    };
    Mat4::from_cols(
        m.x_axis.extend(0.),
        m.y_axis.extend(0.),
        m.z_axis.extend(0.),
        t.extend(1.),
    )
}

/// M2 joints are pivot frames: local translation is pivot-parentPivot+track.
/// ParentArm rebuilds the parent before multiplying that local TRS, as in the
/// community renderer's `RigPose::compose` / `parent_arm_matrix`.
fn sample_pose(
    skeleton: &Skeleton,
    globals: &[GlobalSeqBone],
    animation: &ModelAnimation,
    time: f32,
) -> Result<Vec<Mat4>> {
    sample_pose_with_parent_arms(skeleton, globals, animation, time, true)
}

fn sample_pose_with_parent_arms(
    skeleton: &Skeleton,
    globals: &[GlobalSeqBone],
    animation: &ModelAnimation,
    time: f32,
    apply_parent_arms: bool,
) -> Result<Vec<Mat4>> {
    let mut pose = Vec::with_capacity(skeleton.bones.len());
    for (i, bone) in skeleton.bones.iter().enumerate() {
        let parent_idx = usize::try_from(bone.parent).ok().filter(|p| *p < i);
        let parent_pivot = parent_idx
            .map(|p| Vec3::from(skeleton.bones[p].pivot))
            .unwrap_or(Vec3::ZERO);
        let bind = Vec3::from(bone.pivot) - parent_pivot;
        let mut t = Vec3::ZERO;
        let mut r = Quat::IDENTITY;
        let mut s = Vec3::ONE;
        if let Some(track) = animation.bones.iter().find(|b| b.bone as usize == i) {
            t = sample_vec(&track.translation, time, Vec3::ZERO);
            r = sample_quat(&track.rotation, time);
            s = sample_vec(&track.scale, time, Vec3::ONE);
        }
        if let Some(global) = globals.iter().find(|g| g.bone as usize == i) {
            if let Some(ch) = &global.translation {
                t = global_vec(ch, time, t);
            }
            if let Some(ch) = &global.scale {
                s = global_vec(ch, time, s);
            }
            if let Some(ch) = &global.rotation {
                let keys: Vec<_> = ch
                    .keys
                    .iter()
                    .map(|(t, v)| (*t as f32 / 1000., *v))
                    .collect();
                r = sample_quat(&keys, time.rem_euclid(ch.period_ms as f32 / 1000.));
            }
        }
        let parent = parent_idx.map(|p| pose[p]).unwrap_or(Mat4::IDENTITY);
        let parent = bone
            .parent_arm
            .filter(|_| apply_parent_arms)
            .map(|a| parent_override(a, parent, bind))
            .unwrap_or(parent);
        let mat = parent * Mat4::from_scale_rotation_translation(s, r, bind + t);
        if !mat.is_finite() {
            bail!("nonfinite bone {i} pose");
        }
        pose.push(mat);
    }
    Ok(pose)
}

/// Exact installed-client pickup identity: GameObject entry9005, display259, scale1.
pub fn export_pickup_models(chain: &mut Chain, out: &Path) -> Result<Value> {
    let catalog = benilla_formats::load_gameobject_catalog(chain)?;
    let source = catalog
        .model_path(259)
        .context("GameObjectDisplayInfo 259 missing")?
        .to_owned();
    ensure!(
        source.to_ascii_lowercase().contains("treasurechest01"),
        "Unexpected source chest model: {source}"
    );
    let mut info = export_static_model(chain, &source, &out.join("treasure_chest.glb"))?;
    info["glb"] = json!("treasure_chest.glb");
    info["source_m2"] = json!(model_path(&source));
    info["source_archive"] = json!(chain
        .find_file_archive(&model_path(&source))
        .map(|p| p.display().to_string()));
    info["gameobject_display_id"] = json!(259);
    info["gameobject_entry"] = json!(9005);
    info["world_scale"] = json!(1.0);
    info["identity_source"] =
        json!("AzerothSurvivors SHA0258b8a4 VA1459543a0 + source GameObjectDisplayInfo.dbc row259");
    Ok(json!({"cache":info}))
}

/// Decode from MPQ directly into renderer-independent native buffers. No export or file IO.
pub fn decode_selected_models(
    chain: &mut Chain,
    only: Option<&[&str]>,
) -> Result<BTreeMap<String, DecodedModel>> {
    let mut result = BTreeMap::new();
    export_selected_models_inner(chain, Path::new("."), only, None, Some(&mut result), None)?;
    Ok(result)
}
/// Same decode using the caller's immutable optional-source policy and bytes.
pub fn decode_selected_models_with_supplemental(
    chain: &mut Chain,
    only: Option<&[&str]>,
    supplemental: &SupplementalSource,
) -> Result<BTreeMap<String, DecodedModel>> {
    let mut result = BTreeMap::new();
    export_selected_models_inner(
        chain,
        Path::new("."),
        only,
        None,
        Some(&mut result),
        Some(supplemental),
    )?;
    Ok(result)
}
pub fn decode_mage_appearance(
    chain: &mut Chain,
    request: crate::MageAppearanceRequest,
) -> Result<DecodedModel> {
    decode_character_appearance(chain, 8, request)
}
pub fn decode_character_appearance(
    chain: &mut Chain,
    class_id: u8,
    request: crate::MageAppearanceRequest,
) -> Result<DecodedModel> {
    decode_character_appearance_with_identity(chain, class_id, request.into())
}
/// Decode an explicit race, sex and customization using the same native parser
/// as the legacy Human female entry point. Does not grant playable content.
pub fn decode_character_appearance_with_identity(
    chain: &mut Chain,
    class_id: u8,
    request: crate::CharacterAppearanceRequest,
) -> Result<DecodedModel> {
    ensure!(
        matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
        "Unsupported character class {class_id}"
    );
    let mut result = BTreeMap::new();
    export_selected_models_inner(
        chain,
        Path::new("."),
        Some(&["mage"]),
        Some((request, class_id)),
        Some(&mut result),
        None,
    )?;
    result.remove("mage").context("decoded mage missing")
}
pub fn decode_static_model(chain: &mut Chain, source: &str) -> Result<DecodedModel> {
    let meshes = prepare_static_meshes(chain, source)?;
    let mut result = native::decode(chain, &meshes, None, &HashMap::new(), None)?;
    result.metadata["source"] = json!(source);
    if model_path(source).to_ascii_lowercase().ends_with(".m2") {
        let bytes = chain.read(&model_path(source))?;
        let skeleton = parse_m2_skeleton(&bytes)?;
        result
            .metadata
            .as_object_mut()
            .expect("model metadata")
            .extend(
                menilla_assets::decoded::model_lighting_metadata(&bytes, &skeleton)
                    .as_object()
                    .expect("source light metadata")
                    .clone(),
            );
        menilla_assets::source_model_bounds::publish(
            &mut result.metadata,
            menilla_assets::source_model_bounds::source_bound(
                &parse_m2_animations(&bytes),
                &parse_m2_playable_animation_lookup(&bytes)?,
                &meshes,
            ),
        );
    } else {
        menilla_assets::source_model_bounds::publish(
            &mut result.metadata,
            menilla_assets::source_model_bounds::source_bound(&[], &[], &meshes),
        );
    }
    result.metadata["source_archive"] = json!(chain
        .find_file_archive(&model_path(source))
        .map(|p| p.display().to_string()));
    Ok(result)
}

/// Placed M2s share the viewer's live source rig and material preparation. WMO
/// group geometry remains static; collision continues to use its authored hull.
pub fn decode_placed_model(chain: &mut Chain, source: &str) -> Result<DecodedModel> {
    if !model_path(source).to_ascii_lowercase().ends_with(".m2") {
        return decode_static_model(chain, source);
    }
    let source_m2 = model_path(source);
    let mut model = menilla_assets::decode_model(chain, &source_m2, &[], true)?;
    // The canonical typed source_rig already owns skeleton and curves. Keep only
    // the small lookup directory in metadata, never a second JSON curve payload.
    if let Some(animation) = model
        .metadata
        .as_object_mut()
        .and_then(|metadata| metadata.remove("source_doodad_animation"))
    {
        model.metadata["source_doodad_playable_lookup"] = animation["playable_lookup"].clone();
    }
    model.metadata["source"] = json!(source);
    model.metadata["source_m2"] = json!(source_m2);
    model.metadata["placed_model_live"] = json!(true);
    Ok(model)
}
pub fn decode_pickup_models(chain: &mut Chain) -> Result<BTreeMap<String, DecodedModel>> {
    let catalog = benilla_formats::load_gameobject_catalog(chain)?;
    let source = catalog
        .model_path(259)
        .context("GameObjectDisplayInfo 259 missing")?
        .to_owned();
    ensure!(
        source.to_ascii_lowercase().contains("treasurechest01"),
        "Unexpected chest source {source}"
    );
    let mut model = decode_static_model(chain, &source)?;
    model.metadata["source_m2"] = json!(model_path(&source));
    model.metadata["gameobject_display_id"] = json!(259);
    model.metadata["gameobject_entry"] = json!(9005);
    model.metadata["world_scale"] = json!(1.0);
    model.metadata["identity_source"] =
        json!("AzerothSurvivors SHA0258b8a4 VA1459543a0 + source GameObjectDisplayInfo.dbc row259");
    Ok(BTreeMap::from([("cache".into(), model)]))
}

/// Optional offline diagnostic export of a decoded static model. Runtime never calls this.
pub fn export_decoded_static_model(
    chain: &mut Chain,
    model: &DecodedModel,
    destination: &Path,
) -> Result<Value> {
    ensure!(
        model.bones.is_empty(),
        "static diagnostic exporter does not accept animated models"
    );
    let mut meshes = model.meshes.clone();
    for mesh in &mut meshes {
        for p in &mut mesh.positions {
            *p = [-p[2], -p[0], p[1]];
        }
        for n in &mut mesh.normals {
            *n = [-n[2], -n[0], n[1]];
        }
    }
    let overrides = model
        .textures
        .iter()
        .map(|(name, texture)| {
            (
                name.clone(),
                benilla_formats::BlpMipChain {
                    width: texture.width,
                    height: texture.height,
                    texels: benilla_formats::BlpTexels::Rgba8Unorm,
                    mips: texture.mips.clone(),
                },
            )
        })
        .collect();
    write_model_with_textures(chain, &meshes, None, destination, &overrides)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parent_frame_flags_require_live_affine_even_without_billboards() {
        let mut skeleton = Skeleton {
            bones: vec![benilla_formats::SkeletonBone {
                parent: -1,
                pivot: [0.; 3],
                key_bone: -1,
                billboard: None,
                parent_arm: None,
            }],
        };
        assert!(!requires_live_palette(&skeleton));
        for flags in 1..8 {
            skeleton.bones[0].parent_arm = ParentArm::from_bone_flags(flags);
            assert!(requires_live_palette(&skeleton), "source flags {flags}");
        }
        skeleton.bones[0].parent_arm = None;
        skeleton.bones[0].billboard = Some(benilla_formats::BillboardKind::Spherical);
        assert!(requires_live_palette(&skeleton));
    }

    #[test]
    fn axes_preserve_handedness_and_animation_pivots() {
        let c = basis();
        assert!((c.determinant() - 1.).abs() < 1e-6);
        assert_eq!(axes([1., 2., 3.]), [-2., 3., -1.]);
        let pivot = Vec3::new(2., 3., 4.);
        let local = Mat4::from_translation(pivot) * Mat4::from_quat(Quat::from_rotation_z(0.7));
        let skin = local * Mat4::from_translation(-pivot);
        assert!(skin.transform_point3(pivot).abs_diff_eq(pivot, 1e-5));
        let imported =
            c * local * c.inverse() * Mat4::from_translation(-Vec3::from(axes(pivot.to_array())));
        let p = Vec3::new(3., 2., 1.);
        assert!(imported
            .transform_point3(c.transform_point3(p))
            .abs_diff_eq(c.transform_point3(skin.transform_point3(p)), 1e-5));
    }

    #[test]
    fn authored_zero_scale_keeps_finite_skin_frames() {
        let rotation = Quat::from_euler(glam::EulerRot::XYZ, 0.31, -0.72, 1.2);
        for scale in [
            Vec3::new(0., 1., 1.),
            Vec3::new(1., 0., 1.),
            Vec3::new(1., 1., 0.),
            Vec3::new(0., 0., 1.),
            Vec3::ZERO,
        ] {
            let source = Mat4::from_scale_rotation_translation(scale, rotation, Vec3::ONE);
            let (s, q, t) = decompose_safe(source, Some(rotation));
            assert!(s.is_finite() && q.is_finite() && t.is_finite());
            let rebuilt = Mat4::from_scale_rotation_translation(s, q, t);
            assert!(source.abs_diff_eq(rebuilt, 1e-5));
        }
    }

    #[test]
    #[ignore = "requires the local read-only Azeroth Survivors Data install"]
    fn real_human_mage_has_authored_running_landing_and_complete_locomotion() {
        let data = std::env::var_os("WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| r"Data".into());
        let mut chain = Chain::open(&data).unwrap();
        let catalog = load_creature_catalog(&mut chain).unwrap();
        let create = benilla_formats::CharCreateCatalog::load(&mut chain).unwrap();
        let display = create
            .body_display(character::RACE, character::SEX)
            .unwrap();
        assert_eq!(display, 50);
        let source = model_path(&catalog.model(display).unwrap().model_path);
        assert_eq!(source, r"Character\Human\Female\HumanFemale.m2");
        let bytes = chain.read(&source).unwrap();
        let playable = parse_m2_playable_animation_lookup(&bytes).unwrap();
        let clips = parse_m2_animations(&bytes);
        let skeleton = parse_m2_skeleton(&bytes).unwrap();
        let globals = parse_m2_global_sequence_bones(&bytes);
        // This playable body authors its own running-landing sequence and sprint;
        // retaining the removed NPC's Run fallback would lose their actual poses.
        for (requested, resolved) in [
            (37, 37),
            (38, 38),
            (39, 39),
            (187, 187),
            (40, 40),
            (13, 13),
            (11, 11),
            (12, 12),
            (143, 143),
        ] {
            assert_eq!(playable[requested].resolved_id, resolved);
            assert_eq!(playable[requested].dir_flags, 0);
            let clip = clips.iter().find(|a| a.anim_id == resolved).unwrap();
            assert!(clip.duration > 0. && clip.blend_time >= 0.);
            let pose = sample_pose(&skeleton, &globals, clip, clip.duration * 0.5).unwrap();
            assert_eq!(pose.len(), skeleton.bones.len());
            assert!(pose.iter().all(|m| m.is_finite()));
        }
        assert_eq!(
            clips.iter().find(|a| a.anim_id == 13).unwrap().move_speed,
            2.5
        );
        for id in [11, 12] {
            let clip = clips.iter().find(|a| a.anim_id == id).unwrap();
            assert!((clip.duration - 0.5).abs() < 1e-6);
        }
        let land = clips.iter().find(|a| a.anim_id == 187).unwrap();
        let run = clips.iter().find(|a| a.anim_id == 5).unwrap();
        assert_ne!(land.seq_index, run.seq_index);
        assert!(!land.looping && run.looping);
        assert!((land.duration - 0.833).abs() < 1e-5);
        assert_eq!(skeleton_provenance(&skeleton)["upper_body_root"], 21);
    }
}
