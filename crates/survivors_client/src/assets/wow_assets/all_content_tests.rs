use super::*;
use myth::SceneExt;

#[test]
#[ignore = "requires original read-only MPQs; decodes and publishes all twelve regions"]
fn all_region_native_models_and_rigs_publish_without_exports() {
    let data =
        std::env::var_os("MYTH_WOW_DATA").unwrap_or_else(|| r"Data".into());
    let menu = WowPackage::load_menu(Path::new(&data)).unwrap();
    let assets = AssetServer::new();
    let mut effects = crate::presentation::benilla_effects::BenillaEffects::load_with_source(
        Path::new(&data),
        &menu.source,
    )
    .unwrap();
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for region in RegionId::ALL {
        let now = Instant::now();
        let attempt = (|| -> Result<Value> {
            let package = menu.load_region_for(region, |_| {})?;
            effects.load_region_doodads(
                &package.source,
                &package.manifest,
                package.surface_ground.clone(),
            )?;
            let mut published = 0;
            let mut rigs = 0;
            for (key, model) in &package.models {
                require(
                    model.metadata["source_missing"] != true,
                    &format!("source actor replaced by a proxy: {key}"),
                )?;
                let lease = package.prefab_lease(&assets, key)?;
                let prefab = assets
                    .prefabs
                    .get(lease.handle)
                    .ok_or_else(|| invalid(&format!("unpublished {key}")))?;
                let mut scene = myth::scene::Scene::new();
                let root = scene.instantiate(&prefab);
                if !model.clips.is_empty() {
                    let mixer = scene
                        .animation_mixers
                        .get(root)
                        .ok_or_else(|| invalid(&format!("unbound rig {key}")))?;
                    for (_, action) in mixer.actions() {
                        require(
                            action.clip_binding.bindings.len() == action.clip().tracks.len(),
                            &format!("unbound native channels {key}"),
                        )?;
                    }
                    rigs += 1;
                }
                published += 1;
            }
            require(
                package
                    .ground
                    .sample(package.config.start_position)
                    .is_some(),
                "no real start floor",
            )?;
            Ok(
                json!({"ok":true,"region":region.key(),"published_models":published,"rigs":rigs,
                "start":[package.config.start_position.x,package.config.start_position.z],
                "terrain_source":package.manifest["region"]["terrain_source"],"seconds":now.elapsed().as_secs_f64()}),
            )
        })();
        let row = match attempt {
            Ok(row) => row,
            Err(error) => {
                let error = format!("{error:#}");
                failures.push(format!("{}: {error}", region.key()));
                json!({"ok":false,"region":region.key(),"error":error})
            }
        };
        eprintln!("{row}");
        rows.push(row);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/all-content");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("all-region-native-publication.json"),
        serde_json::to_vec_pretty(&rows).unwrap(),
    )
    .unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
