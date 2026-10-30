//! Read-only independent-bundle evidence for the live material owner. This is
//! CPU publication/scene integration, not a GPU or visual acceptance claim.
use super::*;
use anyhow::{Context, Result};
use benilla_formats::{parse_m2_render_submeshes, Chain};
use myth::SceneExt;
use myth_wow_assets::{publish_model_scoped, surface_material::uses_source_surface, WowSource};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io::Read, path::Path};

const TIMES: [f32; 10] = [0.0, 0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
const SCAN_LIMIT: usize = 8192;
const INVENTORY_LIMIT: usize = 8 * 1024 * 1024;

fn open_bundle(data: &Path) -> Result<WowSource> {
    let source = WowSource::open(data)?;
    ensure!(
        !source.provenance["asset_bundle"].is_null(),
        "fixture requires an independent bundle"
    );
    ensure!(
        source.provenance["supplemental_base"].is_null(),
        "external recovery is forbidden"
    );
    Ok(source)
}

fn changes(mesh: &RenderSubmesh) -> (bool, bool) {
    let alpha = |t: f32| {
        mesh.alpha_anim
            .as_ref()
            .map_or(1.0, |a| a.sample(None, t, f64::from(t)))
    };
    let uv = |t| mesh.uv_anim.as_ref().map_or([0.0; 2], |a| a.sample(t));
    (
        TIMES.iter().any(|&t| alpha(t) != alpha(0.0)),
        TIMES.iter().any(|&t| uv(t) != uv(0.0)),
    )
}

fn roots_bindings(
    scene: &Scene,
    root: NodeHandle,
) -> Vec<(usize, NodeHandle, MaterialHandle, MaterialHandle)> {
    scene
        .behavior_instances()
        .filter_map(|behavior| {
            (behavior.logic() as &dyn std::any::Any).downcast_ref::<LiveMaterials>()
        })
        .find(|live| live.root == root)
        .map(|live| {
            live.bound
                .batches
                .iter()
                .map(|b| (b.batch, b.node, b.steady, b.fading))
                .collect()
        })
        .unwrap_or_default()
}

fn value(assets: &AssetServer, scene: &Scene, node: NodeHandle) -> [f32; 3] {
    let material = assets
        .materials
        .get(scene.mesh(node).unwrap().material)
        .unwrap();
    let material = material.as_custom::<WowSurfaceMaterial>().unwrap();
    [
        material.instance().w,
        material.uv_offset().x,
        material.uv_offset().y,
    ]
}

fn exercise(data: &Path, path: &str, kind: ModelAnimationKind) -> Result<Value> {
    // static_model caches decoded geometry/textures. Keep that cache local to
    // one fixture, including failed publication attempts during the scan.
    let source = open_bundle(data).context("fixture source")?;
    let model = source.static_model(path).context("fixture decode")?;
    let assets = AssetServer::new();
    let published = publish_model_scoped(&assets, &model).context("fixture publication")?;
    let prefab = assets
        .prefabs
        .get(published.handle)
        .context("published native prefab")?;
    let mut scene = Scene::new();
    let first = scene.instantiate(&prefab);
    let second = scene.instantiate(&prefab);
    let a_clock = SceneClock::default();
    let b_clock = SceneClock::default();
    ensure!(
        install(&mut scene, &assets, first, &model, &a_clock, kind)? > 0,
        "no eligible native bindings"
    );
    ensure!(
        install(&mut scene, &assets, second, &model, &b_clock, kind)? > 0,
        "second instance unbound"
    );
    let a = roots_bindings(&scene, first);
    let b = roots_bindings(&scene, second);
    ensure!(a.len() == b.len(), "instance binding count differs");
    let originals: Vec<_> = scene
        .behavior_instances()
        .filter_map(|behavior| {
            (behavior.logic() as &dyn std::any::Any).downcast_ref::<LiveMaterials>()
        })
        .find(|live| live.root == first)
        .unwrap()
        .bound
        .batches
        .iter()
        .map(|batch| batch.original)
        .collect();
    let original_values: Vec<_> = originals
        .iter()
        .map(|&handle| {
            let material = assets.materials.get(handle).unwrap();
            let material = material.as_custom::<WowSurfaceMaterial>().unwrap();
            (material.instance(), material.uv_offset())
        })
        .collect();
    scene.update(&Input::default(), 0.0);
    let b_initial: Vec<_> = b
        .iter()
        .map(|(_, node, _, _)| value(&assets, &scene, *node))
        .collect();
    let mut samples = Vec::new();
    let mut previous = 0.0;
    let mut alpha_changed = false;
    let mut uv_changed = false;
    let first_values: Vec<_> = a
        .iter()
        .map(|(_, node, _, _)| value(&assets, &scene, *node))
        .collect();
    let mut expected_uv_values: Vec<_> = a
        .iter()
        .map(|(batch, _, _, _)| {
            model.meshes[*batch]
                .uv_anim
                .as_ref()
                .map_or([0.0; 2], |anim| anim.sample(0.0))
        })
        .collect();
    for time in TIMES {
        a_clock.advance(time - previous);
        previous = time;
        scene.update(&Input::default(), 0.0);
        let mut values = Vec::new();
        for (index, &(batch, node, _, _)) in a.iter().enumerate() {
            let actual = value(&assets, &scene, node);
            let mesh = &model.meshes[batch];
            // Independent oracle reads the original decoded tracks directly;
            // it does not call MaterialAnimation or the material owner.
            let expected_alpha = mesh
                .alpha_anim
                .as_ref()
                .map_or(1.0, |anim| anim.sample(None, time, f64::from(time)));
            let expected_visible = expected_alpha > 0.0;
            // Alpha runs before visibility; source UV registries retain their
            // previous value while hidden. The oracle retains raw-track state,
            // never a value read back from the production material owner.
            let expected_uv = mesh.uv_anim.as_ref().map_or([0.0; 2], |anim| {
                let seed = anim.sample(0.0);
                let sample = anim.sample(time);
                std::array::from_fn(|lane| {
                    if !expected_visible {
                        expected_uv_values[index][lane]
                    } else if anim.period > 0.0 {
                        seed[lane] + ((sample[lane] * 4096.0).round() / 4096.0 - seed[lane])
                    } else {
                        seed[lane]
                    }
                })
            });
            expected_uv_values[index] = expected_uv;
            let expected = [expected_alpha, expected_uv[0], expected_uv[1]];
            ensure!(
                actual == expected,
                "{path} batch {batch} t={time}: {actual:?} != raw-track {expected:?}"
            );
            ensure!(
                scene.node(node).unwrap().visible == expected_visible,
                "{path} batch {batch} t={time}: visibility disagrees with raw alpha"
            );
            alpha_changed |= actual[0] != first_values[index][0];
            uv_changed |= actual[1..] != first_values[index][1..];
            values.push(
                json!({"batch":batch,"actual":actual,"raw_track_expected":expected,
                "visible":scene.node(node).unwrap().visible}),
            );
        }
        ensure!(
            b.iter()
                .map(|(_, node, _, _)| value(&assets, &scene, *node))
                .collect::<Vec<_>>()
                == b_initial,
            "another instance changed while its own clock was held"
        );
        for (&handle, &(instance, uv)) in originals.iter().zip(&original_values) {
            let material = assets.materials.get(handle).unwrap();
            let material = material.as_custom::<WowSurfaceMaterial>().unwrap();
            ensure!(
                material.instance() == instance && material.uv_offset() == uv,
                "shared prefab material mutated"
            );
        }
        samples.push(json!({"seconds":time,"values":values}));
    }
    ensure!(
        alpha_changed || uv_changed,
        "decoded source tracks did not change in live owner"
    );
    scene.remove_node(first);
    ensure!(
        a.iter().all(
            |(_, _, steady, fade)| assets.materials.get(*steady).is_none()
                && assets.materials.get(*fade).is_none()
        ),
        "first owner leaked material clones"
    );
    ensure!(
        b.iter().all(
            |(_, _, steady, fade)| assets.materials.get(*steady).is_some()
                && assets.materials.get(*fade).is_some()
        ),
        "removing first owner invalidated second"
    );
    scene.remove_node(second);
    ensure!(
        b.iter().all(
            |(_, _, steady, fade)| assets.materials.get(*steady).is_none()
                && assets.materials.get(*fade).is_none()
        ),
        "second owner leaked material clones"
    );
    ensure!(
        originals.iter().all(|&h| assets.materials.get(h).is_some()),
        "original handle released before prefab lease"
    );
    drop(prefab);
    drop(published);
    ensure!(
        originals.iter().all(|&h| assets.materials.get(h).is_none()),
        "prefab lease did not release original materials"
    );
    Ok(
        json!({"path":path,"kind":format!("{kind:?}"),"batch_count":model.meshes.len(),
        "bound_batches":a.len(),"alpha_changed":alpha_changed,"uv_changed":uv_changed,
        "two_instance_isolation":true,"owner_release":true,"prefab_release":true,"samples":samples}),
    )
}

#[test]
#[ignore = "requires MYTH_WOW_DATA pointing to the standalone MPQ; scans real equipment/doodad tracks"]
fn standalone_mpq_material_animation_changes_and_instance_lifetimes() -> Result<()> {
    let data = std::env::var_os("MYTH_WOW_DATA")
        .context("set MYTH_WOW_DATA explicitly; no installed-client fallback")?;
    let source_provenance = open_bundle(Path::new(&data))?.provenance;
    let chain = Chain::open(Path::new(&data))?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let inventory_path = root.join("artifacts/benilla-alpha-key/materials.json");
    let mut inventory = Vec::new();
    std::fs::File::open(&inventory_path)
        .context("previous material inventory required")?
        .take((INVENTORY_LIMIT + 1) as u64)
        .read_to_end(&mut inventory)?;
    ensure!(
        inventory.len() <= INVENTORY_LIMIT,
        "inventory exceeds bounded JSON input"
    );
    let inventory_sha256 = format!("{:x}", Sha256::digest(&inventory));
    let parsed: Value = serde_json::from_slice(&inventory)?;
    drop(inventory);
    let mut paths = BTreeSet::new();
    for category in parsed["categories"]
        .as_array()
        .context("inventory categories")?
    {
        for row in category["rows"].as_array().context("inventory rows")? {
            if let Some(path) = row["path"].as_str() {
                if path.to_ascii_lowercase().ends_with(".m2") {
                    paths.insert(path.to_ascii_lowercase());
                }
            }
        }
    }
    drop(parsed);
    // The AlphaKey report deliberately searched only vegetation among world
    // models. Include current bundle's named doodads to find authored UV loops.
    for entry in chain.list()? {
        let path = entry.name.replace('/', "\\").to_ascii_lowercase();
        if path.starts_with("world\\") && path.ends_with(".m2") {
            paths.insert(path);
        }
    }
    let candidate_count = paths.len();
    let mut paths: Vec<_> = paths.into_iter().collect();
    paths.sort_by_key(|path| {
        (
            !path.contains("torch")
                && !path.contains("bonfire")
                && !path.contains("candle")
                && !path.contains("lava"),
            !path.starts_with("item\\"),
            path.clone(),
        )
    });
    let mut scanned = 0;
    let mut unreadable_models = 0;
    let mut unparseable_models = 0;
    let mut dynamic_fullbright_candidates = 0;
    let mut failures = Vec::new();
    let mut validation_failures = 0;
    let mut fixtures = Vec::new();
    let mut covered = (false, false);
    for path in paths.iter().take(SCAN_LIMIT) {
        scanned += 1;
        let bytes = match chain.read(path) {
            Ok(bytes) => bytes,
            Err(_) => {
                unreadable_models += 1;
                continue;
            }
        };
        let directory = path.rsplit_once('\\').map_or("", |(dir, _)| dir);
        let meshes = match parse_m2_render_submeshes(&bytes, directory, &[]) {
            Ok(meshes) => meshes,
            Err(_) => {
                unparseable_models += 1;
                continue;
            }
        };
        let varying = meshes.iter().filter(|mesh| uses_source_surface(mesh)).fold(
            (false, false),
            |acc, mesh| {
                let change = changes(mesh);
                (acc.0 || change.0, acc.1 || change.1)
            },
        );
        if !varying.0 && !varying.1 {
            continue;
        }
        dynamic_fullbright_candidates += 1;
        if fixtures.len() >= 2 && (!varying.0 || covered.0) && (!varying.1 || covered.1) {
            continue;
        }
        let source_bytes = bytes.len();
        let source_sha256 = format!("{:x}", Sha256::digest(&bytes));
        drop(meshes);
        drop(bytes);
        let kind = if path.starts_with("item\\") {
            ModelAnimationKind::Equipment
        } else {
            ModelAnimationKind::PlacedDoodad
        };
        match exercise(Path::new(&data), path, kind) {
            Ok(mut fixture) => {
                fixture["source_sha256"] = json!(source_sha256);
                fixture["source_bytes"] = json!(source_bytes);
                covered.0 |= fixture["alpha_changed"] == true;
                covered.1 |= fixture["uv_changed"] == true;
                fixtures.push(fixture);
                if covered.0 && covered.1 {
                    break;
                }
            }
            Err(error) => {
                let validation_failure = !matches!(
                    error.to_string().as_str(),
                    "fixture decode" | "fixture publication"
                );
                validation_failures += usize::from(validation_failure);
                failures.push(json!({"path":path,"error":format!("{error:#}"),"validation_failure":validation_failure}));
            }
        }
    }
    let output = root.join("artifacts/benilla-material-animation");
    std::fs::create_dir_all(&output)?;
    let report = json!({"source":source_provenance,"inventory_sha256":inventory_sha256,
        "scope":"real MPQ -> decoder -> production publisher -> two live scene material owners; CPU uniforms/lifetime, no GPU rendering",
        "candidate_count":candidate_count,"scan_limit":SCAN_LIMIT,"scanned":scanned,
        "complete_scan":scanned==candidate_count,"dynamic_fullbright_candidates":dynamic_fullbright_candidates,
        "unreadable_models":unreadable_models,"unparseable_models":unparseable_models,
        "alpha_change_observed":covered.0,"uv_change_observed":covered.1,
        "fixtures":fixtures,"failures":failures,"validation_failures":validation_failures});
    std::fs::write(
        output.join("live-mpq.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    eprintln!(
        "real material fixtures={} scanned={scanned}/{candidate_count} alpha={} uv={} report={}",
        fixtures.len(),
        covered.0,
        covered.1,
        output.join("live-mpq.json").display()
    );
    ensure!(
        validation_failures == 0,
        "live source validation failed; see live-mpq.json"
    );
    ensure!(
        covered.0 && covered.1,
        "both live alpha and UV changes are required; exact scan/absence recorded in live-mpq.json"
    );
    Ok(())
}
