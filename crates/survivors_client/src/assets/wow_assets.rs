//! Validated, in-memory source assets and exact terrain sampling.
//! MPQ decoding publishes Myth Prefabs directly; the game never requires an
//! offline manifest, GLB or collision export. Ground and rendering share ADT data.

pub use crate::assets::content::native_region::RegionLoadProgress;
use crate::assets::content::WowSource;
use anyhow::Result;
use menilla_assets::{publish_model_scoped, DecodedModel, PublishedModel};
use myth::{
    assets::{AssetStorage, SharedPrefab},
    prelude::{AssetServer, PrefabHandle, Vec3},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io,
    path::Path,
    sync::{Arc, Mutex, Weak},
};
use survivors_core::{ClassId, Config, Obstacle, RegionId, Vec2 as CoreVec2};
use web_time::Instant;
#[cfg(test)]
#[path = "wow_assets/all_content_tests.rs"]
mod all_content_tests;
#[cfg(any(target_arch = "wasm32", test))]
mod worker;
#[cfg(target_arch = "wasm32")]
pub(super) use worker::{PackagePart, PackageReceiver};

pub struct WowPackage {
    pub manifest: Value,
    pub collision: Value,
    // Worker packages carry the exact validated triangles without duplicating
    // the source collision JSON and parsing it again on the browser UI thread.
    camera_solids: Option<Arc<Vec<[Vec3; 3]>>>,
    body_solids: Option<Arc<Vec<[Vec3; 3]>>>,
    pub source: Arc<WowSource>,
    pub models: BTreeMap<String, Arc<DecodedModel>>,
    pub terrain: Vec<Arc<benilla_formats::source_terrain::TerrainTile>>,
    pub environment: Option<Arc<benilla_formats::environment::RegionEnvironment>>,
    pub atmosphere: Option<Arc<menilla_assets::environment::atmosphere_assets::EnvironmentAssets>>,
    pub native_effects: Arc<menilla_world::effects::native::NativeEffectAssets>,
    pub lighting_catalog: Option<Arc<benilla_formats::LightCatalog>>,
    pub surface_ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    pub ground: Ground,
    pub config: Config,
    // The bounded map package retains the original query index from preparation
    // through simulation installation; BodyWorld's global cache stays weak.
    prepared_body_world: Option<Arc<menilla_movement::BodyWorld>>,
    // A package can be reused with a different AssetServer in verification.
    // Handles are scoped to the server's prefab storage, not just the source key.
    prefabs: Arc<Mutex<Vec<NativePrefabCache>>>,
    region_ready: bool,
}

struct NativePrefabCache {
    owner: Weak<AssetStorage<PrefabHandle, SharedPrefab>>,
    handles: BTreeMap<String, PublishedModel>,
}

/// Loader-thread cold dependencies for actual native emitter snapshots. Source
/// models and attachments share one definition per path, independently of actor
/// instances or placement count. No renderer performs an MPQ/HTTP recovery.
pub(crate) fn load_native_effects<'a>(
    source: &WowSource,
    models: impl IntoIterator<Item = &'a DecodedModel>,
) -> Result<Arc<menilla_world::effects::native::NativeEffectAssets>> {
    let mut paths = std::collections::BTreeSet::new();
    for model in models {
        if model.metadata["source_missing"] == true {
            continue;
        }
        if let Some(path) = model.metadata["source_m2"].as_str() {
            paths.insert(path.replace('/', "\\").to_ascii_lowercase());
        }
        if let Some(attachments) = model.metadata["appearance"]["attachments"].as_array() {
            for attachment in attachments {
                if let Some(path) = attachment["source_m2"].as_str() {
                    paths.insert(path.replace('/', "\\").to_ascii_lowercase());
                }
            }
        }
    }
    let paths = paths.into_iter().collect::<Vec<_>>();
    source.with_chain(|chain| {
        menilla_world::effects::native::load_native_effect_assets(chain, &paths).map(Arc::new)
    })
}

impl WowPackage {
    /// Small startup package: identities, character models and shared source only.
    /// No ADT is read, no terrain texture is baked and no combat ground is invented.
    pub fn load_menu(data: &Path) -> Result<Self> {
        let started = Instant::now();
        let source = Arc::new(WowSource::open(data)?);
        let mounted_at = started.elapsed();
        let actors = source.actors()?;
        let pickups = source.pickups()?;
        let mut models = BTreeMap::new();
        let mut actor_metadata = serde_json::Map::new();
        let mut pickup_metadata = serde_json::Map::new();
        for (role, model) in actors {
            let key = format!("actors/{role}");
            let mut metadata = model.metadata.clone();
            metadata["asset_key"] = json!(key);
            actor_metadata.insert(role, metadata);
            models.insert(key, model);
        }
        for (role, model) in pickups {
            let key = format!("pickups/{role}");
            let mut metadata = model.metadata.clone();
            metadata["asset_key"] = json!(key);
            pickup_metadata.insert(role, metadata);
            models.insert(key, model);
        }
        let native_effects = load_native_effects(&source, models.values().map(Arc::as_ref))?;
        let mut region = crate::assets::content::native_region::region_source_metadata(512.)?;
        region["loaded"] = json!(false);
        region["name"] = json!("Elwynn Forest — The Defias Uprising");
        region["start_local"] = json!([0., 0.]);
        region["instances"] = json!([]);
        region["obstacles"] = json!([]);
        region["chunks"] = json!([]);
        region["gameplay_bounds"] = json!({"shape":"circle","origin":[0.,0.],"radius":120.,"boundary_buffer":10.,"reentry_buffer":6.});
        let finished_at = started.elapsed();
        let manifest = json!({
            "schema_version": 2,
            "source": {
                "data": data,
                "client": "User-supplied Azeroth Survivors MPQ data; Vanilla-format parsers",
                "community_sha": "dd5e330d7dbdcd25e0989535d71c49198a31819b",
                "parser_sha": "03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3",
                "asset_pipeline": "MPQ -> decoded CPU model -> native Myth Prefab",
                "snapshot": source.provenance,
            },
            "models": actor_metadata,
            "pickups": pickup_metadata,
            "region": region,
            "native_loading": {
                "mode":"menu", "source_mount_ms":mounted_at.as_millis(),
                "actors_and_pickups_ms":(finished_at-mounted_at).as_millis(),
                "region_decode_ms":0,"validation_ms":0,"total_ms":finished_at.as_millis(),
                "cpu_models":models.len(),"offline_cache_reads":0,"generated_glb_files":0,
            },
        });
        Ok(Self {
            manifest,
            collision: json!({"schema":1,"ground":{"positions":[],"indices":[]},"static_meshes":[],"projected_blockers":[]}),
            camera_solids: None,
            body_solids: None,
            surface_ground: None,
            source,
            models,
            terrain: Vec::new(),
            environment: None,
            atmosphere: None,
            native_effects,
            lighting_catalog: None,
            ground: Ground::empty(),
            config: Config {
                arena_half_size: 140.,
                battlefield_radius: Some(120.),
                start_position: CoreVec2::ZERO,
                obstacles: Vec::new(),
                ground_triangles: Vec::new(),
                body_geometry: Arc::new(menilla_movement::BodyGeometry::default()),
                ..Config::default()
            },
            prefabs: Arc::new(Mutex::new(Vec::new())),
            prepared_body_world: None,
            region_ready: false,
        })
    }

    pub fn region_ready(&self) -> bool {
        self.region_ready
    }

    pub(crate) fn prepare_body_world(&self) -> Result<Arc<menilla_movement::BodyWorld>> {
        if let Some(world) = &self.prepared_body_world {
            return Ok(world.clone());
        }
        Ok(menilla_movement::BodyWorld::shared(
            &self.config.body_geometry,
        )?)
    }

    pub fn camera_solids(&self) -> Result<Arc<Vec<[Vec3; 3]>>> {
        if let Some(solids) = &self.camera_solids {
            return Ok(solids.clone());
        }
        Ok(Arc::new(camera_triangles(&self.collision)?))
    }

    /// Physical M2 hulls only; raw WMO walk faces are supplied by Menilla.
    pub fn body_solids(&self) -> Result<Arc<Vec<[Vec3; 3]>>> {
        if let Some(solids) = &self.body_solids {
            return Ok(solids.clone());
        }
        Ok(Arc::new(collision_triangles(&self.collision, true)?))
    }

    /// CPU-only work for a loading worker. Caller retains the completed Arc for
    /// retries/new runs; shared actor Arcs and published prefabs are reused.
    #[cfg(test)]
    pub fn load_region(&self, progress: impl FnMut(RegionLoadProgress)) -> Result<Self> {
        self.load_region_for(RegionId::Elwynn, progress)
    }

    pub fn load_region_for(
        &self,
        identity: RegionId,
        mut progress: impl FnMut(RegionLoadProgress),
    ) -> Result<Self> {
        let started = Instant::now();
        let source = self.source.clone();
        let native_region = source.with_chain(|chain| {
            crate::assets::content::native_region::decode_region_for_with_progress(
                chain,
                crate::assets::content_selection::native_region(identity),
                512.,
                &mut progress,
            )
        })?;
        let surface_ground = Some(native_region.surface_ground.clone());
        let terrain = native_region.terrain;
        let environment = Some(native_region.environment.clone());
        let atmosphere = Some(native_region.atmosphere.clone());
        let lighting_catalog = Some(native_region.lighting_catalog.clone());
        let region_at = started.elapsed();
        progress(RegionLoadProgress {
            stage: "region_validation",
            completed: 0,
            total: 1,
        });
        // A region package owns its catalog, rather than inheriting the previous map.
        let mut models = BTreeMap::new();
        let mut manifest = self.manifest.clone();
        let definitions = Config::for_content(ClassId::Mage, identity);
        let mut roles = vec![
            "mage".to_string(),
            "monster".to_string(),
            "sheep".to_string(),
            "water_elemental".to_string(),
            "enemy_9600".to_string(),
        ];
        roles.extend(
            crate::assets::content::region_actor_names(
                crate::assets::content_selection::native_region(identity),
            )
            .iter()
            .map(|name| (*name).to_owned()),
        );
        roles.extend(definitions.bosses.iter().map(|b| b.id.key().to_owned()));
        roles.extend(
            definitions
                .enemy_types
                .iter()
                .map(|e| format!("enemy_{}", e.id)),
        );
        roles.extend(
            survivors_core::SOURCE_PETS
                .iter()
                .map(|pet| format!("display_{}", pet.display_id)),
        );
        roles.extend([4587, 4589, 2281, 892].map(|display| format!("display_{display}")));
        roles.sort();
        roles.dedup();
        manifest["models"] = json!({});
        for role in roles {
            let model = source.actor(&role)?;
            let key = format!("actors/{role}");
            let mut metadata = model.metadata.clone();
            metadata["asset_key"] = json!(key);
            manifest["models"][&role] = metadata;
            models.insert(key, model);
        }
        for (role, model) in source.pickups()? {
            models.insert(format!("pickups/{role}"), model);
        }
        models.extend(native_region.models);
        let native_effects = load_native_effects(&source, models.values().map(Arc::as_ref))?;
        manifest["region"] = native_region.metadata;
        manifest["region"]["loaded"] = json!(true);
        let collision = native_region.collision;
        let region = &manifest["region"];
        require(
            region["center_wow"]
                .as_array()
                .is_some_and(|a| a.len() == 3),
            "region center_wow must have three coordinates",
        )?;
        for coordinate in region["center_wow"].as_array().unwrap() {
            finite(coordinate, "region center")?;
        }
        let half = finite(&region["half_size"], "region half_size")?;
        require(
            (8.0..=500.0).contains(&half),
            "region half_size is outside core limits",
        )?;
        let start = vec2(&region["start_local"], "region start_local")?;
        require(
            collision["schema"].as_u64() == Some(1),
            "unsupported collision schema",
        )?;
        let ground = Ground::from_json(&collision["ground"])?;
        let indoor = matches!(
            region["terrain_source"].as_str(),
            Some("wdt_global_wmo" | "adt_wmo")
        );
        let sparse_ground = indoor || region["terrain_source"].as_str() == Some("adt_sparse");
        require(
            indoor
                || (ground.min.x <= -half
                    && ground.min.z <= -half
                    && ground.max.x >= half
                    && ground.max.z >= half),
            "terrain does not bound the playable arena",
        )?;
        let battlefield_radius = finite(
            &region["gameplay_bounds"]["radius"],
            "original battlefield radius",
        )?;
        require(
            region["gameplay_bounds"]["shape"].as_str() == Some("circle")
                && vec2(&region["gameplay_bounds"]["origin"], "battlefield origin")?
                    == CoreVec2::ZERO
                && finite(
                    &region["gameplay_bounds"]["boundary_buffer"],
                    "battlefield boundary buffer",
                )? == 10.
                && finite(
                    &region["gameplay_bounds"]["reentry_buffer"],
                    "battlefield reentry buffer",
                )? == 6.
                && (battlefield_radius - identity.battlefield_radius()).abs() < 0.001
                && battlefield_radius + 10.5 <= half,
            "battlefield circle must match original boundary behavior and fit imported ground",
        )?;
        let mut config = Config {
            arena_half_size: half,
            battlefield_radius: Some(battlefield_radius),
            start_position: start,
            obstacles: Vec::new(),
            ground_triangles: ground.triangles_in_rect(
                CoreVec2::new(-half - 1., -half - 1.),
                CoreVec2::new(half + 1., half + 1.),
            ),
            body_geometry: Arc::new(prepare_body_geometry(
                environment.as_deref().expect("loaded source environment"),
                &region["center_wow"],
                &collision,
                region["terrain_source"].as_str() == Some("wdt_global_wmo"),
            )?),
            ..Config::for_content(ClassId::Mage, identity)
        };
        let obstacles = array(&region["obstacles"], "region obstacles")?;
        require(
            !obstacles.is_empty(),
            "region needs imported collision blockers",
        )?;
        for blocker in obstacles {
            let center = vec2(&blocker["center"], "obstacle center")?;
            let half_size = vec2(&blocker["half_size"], "obstacle half_size")?;
            require(
                half_size.x > 0.0
                    && half_size.z > 0.0
                    && half_size.x < half * 2.0
                    && half_size.z < half * 2.0,
                "invalid obstacle dimensions",
            )?;
            require(
                blocker_provenance(blocker),
                "obstacle lacks source placement or explicit source-floor derivation",
            )?;
            config.obstacles.push(Obstacle { center, half_size });
        }
        require(
            start.x.abs() < half - 0.5 && start.z.abs() < half - 0.5,
            "hero start is outside arena",
        )?;
        require(
            ground.sample(start).is_some(),
            "hero start has no imported terrain",
        )?;
        for b in &config.obstacles {
            require(
                !touches(start, b, 0.6),
                "hero start touches an imported blocker",
            )?;
        }
        let mut actor_models = vec![
            ("mage", &["idle", "walk", "attack", "cast", "death"][..]),
            ("monster", &["idle", "walk", "run", "attack", "death"][..]),
        ];
        for boss in config.bosses.iter().map(|b| b.id) {
            let model = boss.key();
            require(
                manifest["models"][model]["original_boss_id"].as_u64()
                    == Some(u64::from(boss.original_id())),
                "boss model identity mismatch; check source model mappings",
            )?;
            actor_models.push((model, &["idle", "walk", "run", "attack", "death"]));
        }
        let ordinary_roles: Vec<_> = config
            .enemy_types
            .iter()
            .map(|enemy| (format!("enemy_{}", enemy.id), enemy.id))
            .collect();
        for (role, id) in &ordinary_roles {
            require(
                manifest["models"][role]["original_enemy_id"].as_u64() == Some(u64::from(*id)),
                "ordinary enemy model identity mismatch; check source model mappings",
            )?;
            actor_models.push((role.as_str(), &["idle", "walk", "run", "attack", "death"]));
        }
        for (model, clips) in actor_models {
            let entry = &manifest["models"][model];
            require(
                entry["display_id"].as_u64().is_some_and(|v| v > 0),
                "model lacks creature display identity",
            )?;
            require(
                entry["source_m2"]
                    .as_str()
                    .is_some_and(|p| p.to_ascii_lowercase().ends_with(".m2")),
                "model is missing original M2 provenance",
            )?;
            let decoded = native_model(&models, text(&entry["asset_key"], "actor asset key")?)?;
            require(
                !decoded.bones.is_empty(),
                "native actor has no decoded skeleton",
            )?;
            let animations = &decoded.clips;
            for name in clips {
                require(
                    animations.iter().any(|v| v.name == *name),
                    &format!("{model} has no {name} animation"),
                )?;
            }
        }
        if terrain.is_empty() {
            // WDT/global-WMO and indoor floor packages keep their authored mesh.
            native_model(&models, text(&region["asset_key"], "floor asset key")?)?;
        } else {
            require(
                region["asset_key"].is_null(),
                "source terrain must not retain an atlas model",
            )?;
            let mut paths = std::collections::BTreeSet::new();
            for tile in &terrain {
                require(tile.validate(), "invalid source terrain tile")?;
                require(
                    paths.insert(tile.source_path.as_str()),
                    "duplicate source terrain tile",
                )?;
            }
        }
        let visual_half = finite(&region["render_half_size"], "visual terrain half size")?;
        require(
            (indoor && visual_half > 0.) || (visual_half >= 512.0 && visual_half > half),
            "visual terrain must extend beyond the combat region",
        )?;
        let instances = array(&region["instances"], "region instances")?;
        require(!instances.is_empty(), "region has no actual static models")?;
        let mut checked_static_models = std::collections::BTreeSet::new();
        for instance in instances {
            let model_path = text(&instance["asset_key"], "static model asset key")?;
            if checked_static_models.insert(model_path) {
                native_model(&models, model_path)?;
            }
            for key in ["position", "rotation"] {
                let values = array(&instance[key], key)?;
                require(
                    values.len() == if key == "position" { 3 } else { 4 },
                    "invalid static transform shape",
                )?;
                for v in values {
                    finite(v, "static transform")?;
                }
            }
            let q = array(&instance["rotation"], "static quaternion")?;
            let norm: f32 = q
                .iter()
                .map(|v| finite(v, "quaternion").unwrap().powi(2))
                .sum();
            require(
                (norm - 1.0).abs() < 0.01,
                "static quaternion is not normalized",
            )?;
            require(
                finite(&instance["scale"], "static scale")? > 0.0,
                "static model scale must be positive",
            )?;
        }
        // The current effect renderer reads Spell/SpellVisual and M2 tracks
        // directly from the source MPQs. No baked CPU-particle cache is needed.
        // A dense arena check is cheap at load time and rejects incomplete decoding,
        // accidental gray planes, holes, or a coordinate mismatch before play.
        let mut y_min = f32::INFINITY;
        let mut y_max = f32::NEG_INFINITY;
        for z in -(half.floor() as i32)..=half.floor() as i32 {
            for x in -(half.floor() as i32)..=half.floor() as i32 {
                // Native ADT cave holes outside the battlefield are not missing terrain.
                if (x as f32).hypot(z as f32) > battlefield_radius + 10. {
                    continue;
                }
                let Some(y) = ground.sample(CoreVec2::new(x as f32, z as f32)) else {
                    if sparse_ground
                        && config
                            .obstacles
                            .iter()
                            .any(|b| touches(CoreVec2::new(x as f32, z as f32), b, 0.05))
                    {
                        continue;
                    }
                    return Err(invalid(&format!("playable arena has an uncovered ground point at ({x}, {z}); sparse_ground={sparse_ground}")).into());
                };
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }
        require(
            y_min.is_finite() && y_max.is_finite(),
            "region has no source ground",
        )?;
        require(
            ground.sample(start).is_some(),
            "region start has no source floor",
        )?;
        // Flat authored floors (notably Gurubashi's arena) are valid source
        // geometry. Coverage, finite heights, original mesh identity and holes
        // have already been checked; Elwynn's relief is not a universal rule.
        let finished_at = started.elapsed();
        manifest["native_loading"] = json!({
            "mode":"region",
            "menu_loading":self.manifest["native_loading"],
            "source_mount_ms": 0,
            "actors_and_pickups_ms": 0,
            "region_decode_ms": region_at.as_millis(),
            "validation_ms": (finished_at - region_at).as_millis(),
            "source_ground_height_range": [y_min, y_max],
            "total_ms": finished_at.as_millis(),
            "cpu_models": models.len(),
            "terrain_tiles": terrain.len(),
            "terrain_texture_bytes": terrain.iter().map(|tile| tile.layer_array.bytes.len()
                + tile.alpha_array.bytes.len() + tile.shadow_array.bytes.len()).sum::<usize>(),
            "offline_cache_reads": 0,
            "generated_glb_files": 0,
        });
        progress(RegionLoadProgress {
            stage: "region_validation",
            completed: 1,
            total: 1,
        });
        // Native owns this work on its loader thread. Web prepares the same
        // index once, on receipt of complete geometry in the consuming instance.
        #[cfg(not(target_arch = "wasm32"))]
        let prepared_body_world = Some(menilla_movement::BodyWorld::shared(&config.body_geometry)?);
        #[cfg(target_arch = "wasm32")]
        let prepared_body_world = None;
        Ok(Self {
            manifest,
            collision,
            camera_solids: None,
            body_solids: None,
            surface_ground,
            source,
            models,
            terrain,
            environment,
            atmosphere,
            native_effects,
            lighting_catalog,
            ground,
            config,
            prepared_body_world,
            // The two-map CPU cache also bounds published GPU assets. A live
            // world retains its own package; other views retain model leases.
            prefabs: Arc::new(Mutex::new(Vec::new())),
            region_ready: true,
        })
    }

    /// Publish a decoded source model once per asset server. World, portraits and
    /// character previews then instantiate the same native asset handles.
    pub fn prefab(&self, assets: &AssetServer, key: &str) -> Result<PrefabHandle> {
        Ok(self.prefab_lease(assets, key)?.handle)
    }

    /// Offscreen views that can outlive a map must retain this model lease.
    pub fn prefab_lease(&self, assets: &AssetServer, key: &str) -> Result<PublishedModel> {
        let mut caches = self
            .prefabs
            .lock()
            .map_err(|_| invalid("native prefab cache lock poisoned"))?;
        caches.retain(|cache| cache.owner.strong_count() > 0);
        let index = caches
            .iter()
            .position(|cache| {
                cache
                    .owner
                    .upgrade()
                    .is_some_and(|owner| Arc::ptr_eq(&owner, &assets.prefabs))
            })
            .unwrap_or_else(|| {
                caches.push(NativePrefabCache {
                    owner: Arc::downgrade(&assets.prefabs),
                    handles: BTreeMap::new(),
                });
                caches.len() - 1
            });
        let cache = &mut caches[index].handles;
        // Source identity and region namespace prevent an A -> B -> A switch
        // from reusing a same-named model decoded for another source/region.
        let cache_key = format!(
            "{}:{}:{}",
            self.source.fingerprint,
            self.config.region_id.raw(),
            key
        );
        if let Some(handle) = cache.get(&cache_key) {
            return Ok(handle.clone());
        }
        let model = native_model(&self.models, key)?;
        let prefab = publish_model_scoped(assets, model)?;
        cache.insert(cache_key, prefab.clone());
        Ok(prefab)
    }
}

// Preserve the full M2/WMO camera hull, including overhangs and vertical faces.
// On Web this conversion runs once in the Worker, before bounded binary transfer.
fn camera_triangles(collision: &Value) -> Result<Vec<[Vec3; 3]>> {
    collision_triangles(collision, false)
}
fn is_m2_hull(mesh: &Value) -> bool {
    matches!(mesh["kind"].as_str(), Some("m2" | "wmo_doodad"))
        || mesh["source"].as_str().is_some_and(|p| {
            p.rsplit('.')
                .next()
                .is_some_and(|e| e.eq_ignore_ascii_case("m2") || e.eq_ignore_ascii_case("mdx"))
        })
}
#[cfg(target_arch = "wasm32")]
fn camera_body_flags(collision: &Value) -> Result<Vec<bool>> {
    let mut flags = Vec::new();
    for mesh in array(
        &collision["static_meshes"],
        "camera collision static meshes",
    )? {
        let indices = array(&mesh["indices"], "camera collision indices")?;
        require(
            indices.len().is_multiple_of(3),
            "camera collision indices not triangles",
        )?;
        flags.extend(std::iter::repeat_n(is_m2_hull(mesh), indices.len() / 3));
    }
    Ok(flags)
}
fn collision_triangles(collision: &Value, body_only: bool) -> Result<Vec<[Vec3; 3]>> {
    let meshes = array(
        &collision["static_meshes"],
        "camera collision static meshes",
    )?;
    let mut triangles = Vec::new();
    for mesh in meshes {
        if body_only && !is_m2_hull(mesh) {
            continue;
        }
        triangles.extend(collision_mesh_triangles(mesh)?);
    }
    Ok(triangles)
}
fn collision_mesh_triangles(mesh: &Value) -> Result<Vec<[Vec3; 3]>> {
    let mut triangles = Vec::new();
    let positions = array(&mesh["positions"], "camera collision positions")?;
    let points = positions
        .iter()
        .map(|value| {
            let p = Vec3::new(
                finite(&value[0], "camera collision x")?,
                finite(&value[1], "camera collision y")?,
                finite(&value[2], "camera collision z")?,
            );
            Ok(p)
        })
        .collect::<Result<Vec<_>>>()?;
    let indices = array(&mesh["indices"], "camera collision indices")?;
    require(
        indices.len().is_multiple_of(3),
        "camera collision indices not triangles",
    )?;
    for tri in indices.as_chunks::<3>().0 {
        let mut p = [Vec3::ZERO; 3];
        for i in 0..3 {
            let index = tri[i]
                .as_u64()
                .ok_or_else(|| invalid("camera collision index invalid"))?
                as usize;
            p[i] = *points
                .get(index)
                .ok_or_else(|| invalid("camera collision index out of range"))?;
        }
        triangles.push(p);
    }
    Ok(triangles)
}

fn prepare_body_geometry(
    environment: &benilla_formats::environment::RegionEnvironment,
    center: &Value,
    collision: &Value,
    one_object_map: bool,
) -> Result<menilla_movement::BodyGeometry> {
    let origin = menilla_assets::wow_to_myth([
        finite(&center[0], "body origin x")?,
        finite(&center[1], "body origin y")?,
        finite(&center[2], "body origin z")?,
    ]);
    let mut shapes = Vec::new();
    for mesh in array(&collision["static_meshes"], "source physical meshes")? {
        if is_m2_hull(mesh) {
            let triangles = collision_mesh_triangles(mesh)?
                .into_iter()
                .map(|tri| tri.map(|p| p.to_array()))
                .collect();
            shapes.push(menilla_movement::BodyShape::Triangles(Arc::new(triangles)));
        }
    }
    menilla_assets::scene::movement::prepare_geometry(
        environment,
        origin.to_array(),
        one_object_map,
        shapes,
    )
}

fn native_model<'a>(
    models: &'a BTreeMap<String, Arc<DecodedModel>>,
    key: &str,
) -> Result<&'a DecodedModel> {
    models
        .get(key)
        .map(AsRef::as_ref)
        .ok_or_else(|| invalid(&format!("missing native asset key: {key}")).into())
}

#[derive(Clone, Copy)]
#[cfg_attr(
    any(target_arch = "wasm32", test),
    derive(serde::Serialize, serde::Deserialize)
)]
struct Triangle {
    p: [[f32; 3]; 3],
    denominator: f32,
}

/// Original MPQ ADT fan triangles, indexed by four-yard spatial bins.
#[cfg_attr(
    any(target_arch = "wasm32", test),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Ground {
    triangles: Vec<Triangle>,
    bins: Vec<Vec<usize>>,
    #[cfg_attr(any(target_arch = "wasm32", test), serde(with = "worker_vec2"))]
    min: CoreVec2,
    #[cfg_attr(any(target_arch = "wasm32", test), serde(with = "worker_vec2"))]
    max: CoreVec2,
    columns: usize,
    rows: usize,
    cell: f32,
}

#[cfg(any(target_arch = "wasm32", test))]
mod worker_vec2 {
    use serde::{Deserialize, Serialize};
    pub fn serialize<S: serde::Serializer>(
        v: &survivors_core::Vec2,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        [v.x, v.z].serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<survivors_core::Vec2, D::Error> {
        let v = <[f32; 2]>::deserialize(d)?;
        Ok(survivors_core::Vec2::new(v[0], v[1]))
    }
}

impl Ground {
    /// No terrain exists before a region is loaded. This is not a flat gameplay plane.
    fn empty() -> Self {
        Self {
            triangles: Vec::new(),
            bins: vec![Vec::new()],
            min: CoreVec2::ZERO,
            max: CoreVec2::ZERO,
            columns: 1,
            rows: 1,
            cell: 4.,
        }
    }

    fn from_json(data: &Value) -> Result<Self> {
        let positions = array(&data["positions"], "ground positions")?;
        let indices = array(&data["indices"], "ground indices")?;
        require(
            (3..=1_000_000).contains(&positions.len())
                && !indices.is_empty()
                && indices.len() % 3 == 0
                && indices.len() <= 6_000_000,
            "invalid ground mesh counts",
        )?;
        let mut points = Vec::with_capacity(positions.len());
        let mut min = CoreVec2::new(f32::INFINITY, f32::INFINITY);
        let mut max = CoreVec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for point in positions {
            let values = array(point, "ground vertex")?;
            require(values.len() == 3, "ground vertex must be XYZ")?;
            let p = [
                finite(&values[0], "ground x")?,
                finite(&values[1], "ground y")?,
                finite(&values[2], "ground z")?,
            ];
            require(
                p.iter().all(|v| v.abs() <= 10_000.0),
                "ground coordinate too large",
            )?;
            min.x = min.x.min(p[0]);
            min.z = min.z.min(p[2]);
            max.x = max.x.max(p[0]);
            max.z = max.z.max(p[2]);
            points.push(p);
        }
        require(
            max.x > min.x && max.z > min.z,
            "ground has no planar extent",
        )?;
        let cell = 4.0;
        let columns = ((max.x - min.x) / cell).ceil().max(1.0) as usize;
        let rows = ((max.z - min.z) / cell).ceil().max(1.0) as usize;
        require(
            columns * rows <= 1_000_000,
            "ground spatial index too large",
        )?;
        let mut result = Self {
            triangles: Vec::with_capacity(indices.len() / 3),
            bins: vec![vec![]; columns * rows],
            min,
            max,
            columns,
            rows,
            cell,
        };
        for t in indices.as_chunks::<3>().0 {
            let mut p = [[0.0; 3]; 3];
            for i in 0..3 {
                let index = t[i]
                    .as_u64()
                    .ok_or_else(|| invalid("non-integer ground index"))?
                    as usize;
                p[i] = *points
                    .get(index)
                    .ok_or_else(|| invalid("ground index out of range"))?;
            }
            let denominator = (p[1][2] - p[2][2]) * (p[0][0] - p[2][0])
                + (p[2][0] - p[1][0]) * (p[0][2] - p[2][2]);
            require(
                denominator.abs() > 1.0e-9,
                "ground contains a vertical or degenerate triangle",
            )?;
            let id = result.triangles.len();
            result.triangles.push(Triangle { p, denominator });
            let lo = CoreVec2::new(
                p.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min),
                p.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min),
            );
            let hi = CoreVec2::new(
                p.iter().map(|v| v[0]).fold(f32::NEG_INFINITY, f32::max),
                p.iter().map(|v| v[2]).fold(f32::NEG_INFINITY, f32::max),
            );
            let (x0, z0) = result.bin(lo);
            let (x1, z1) = result.bin(hi);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    result.bins[z * columns + x].push(id);
                }
            }
        }
        Ok(result)
    }

    fn bin(&self, p: CoreVec2) -> (usize, usize) {
        (
            ((p.x - self.min.x) / self.cell)
                .floor()
                .max(0.0)
                .min((self.columns - 1) as f32) as usize,
            ((p.z - self.min.z) / self.cell)
                .floor()
                .max(0.0)
                .min((self.rows - 1) as f32) as usize,
        )
    }

    /// Original receiver triangles for ground effects. Keep ADT holes and slope
    /// geometry intact; spatial bins only narrow the candidates, never resample.
    pub fn triangles_in_rect(&self, min: CoreVec2, max: CoreVec2) -> Vec<[[f32; 3]; 3]> {
        if ![min.x, min.z, max.x, max.z].iter().all(|v| v.is_finite())
            || min.x > max.x
            || min.z > max.z
            || max.x < self.min.x
            || max.z < self.min.z
            || min.x > self.max.x
            || min.z > self.max.z
        {
            return Vec::new();
        }
        let (x0, z0) = self.bin(min);
        let (x1, z1) = self.bin(max);
        let mut candidates = Vec::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                candidates.extend_from_slice(&self.bins[z * self.columns + x]);
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates
            .into_iter()
            .filter_map(|id| {
                let p = self.triangles[id].p;
                let outside = p.iter().all(|p| p[0] < min.x)
                    || p.iter().all(|p| p[0] > max.x)
                    || p.iter().all(|p| p[2] < min.z)
                    || p.iter().all(|p| p[2] > max.z);
                (!outside).then_some(p)
            })
            .collect()
    }

    /// Exact triangle interpolation. Off the imported mesh or inside an ADT hole
    /// returns None; the heightfield preview is never substituted for geometry.
    pub fn sample(&self, point: CoreVec2) -> Option<f32> {
        if !point.x.is_finite()
            || !point.z.is_finite()
            || point.x < self.min.x
            || point.x > self.max.x
            || point.z < self.min.z
            || point.z > self.max.z
        {
            return None;
        }
        let (x, z) = self.bin(point);
        self.bins[z * self.columns + x]
            .iter()
            .filter_map(|&i| self.triangles[i].height(point))
            .max_by(f32::total_cmp)
    }

    /// Presentation-only edge handling for effects and geometry outside the arena.
    /// Clamp to the exported bounds; if that column is a real hole, use the closest
    /// surviving triangle edge. This never changes an actor's authoritative XZ.
    pub fn sample_visual(&self, point: CoreVec2) -> f32 {
        // Menu presentation has no world terrain; no gameplay uses this fallback.
        if self.triangles.is_empty() {
            return 0.;
        }
        let p = if point.x.is_finite() && point.z.is_finite() {
            CoreVec2::new(
                point.x.clamp(self.min.x, self.max.x),
                point.z.clamp(self.min.z, self.max.z),
            )
        } else {
            CoreVec2::ZERO
        };
        if let Some(y) = self.sample(p) {
            return y;
        }
        let mut nearest = (f32::INFINITY, self.triangles[0].p[0][1]);
        for t in &self.triangles {
            for edge in [(0, 1), (1, 2), (2, 0)] {
                let a = t.p[edge.0];
                let b = t.p[edge.1];
                let dx = b[0] - a[0];
                let dz = b[2] - a[2];
                let denominator = dx * dx + dz * dz;
                let u = if denominator > 0.0 {
                    ((p.x - a[0]) * dx + (p.z - a[2]) * dz) / denominator
                } else {
                    0.0
                }
                .clamp(0.0, 1.0);
                let distance = (p.x - (a[0] + u * dx)).powi(2) + (p.z - (a[2] + u * dz)).powi(2);
                if distance < nearest.0 {
                    nearest = (distance, a[1] + u * (b[1] - a[1]));
                }
            }
        }
        nearest.1
    }
}

impl Triangle {
    fn height(&self, point: CoreVec2) -> Option<f32> {
        let [a, b, c] = self.p;
        let u = ((b[2] - c[2]) * (point.x - c[0]) + (c[0] - b[0]) * (point.z - c[2]))
            / self.denominator;
        let v = ((c[2] - a[2]) * (point.x - c[0]) + (a[0] - c[0]) * (point.z - c[2]))
            / self.denominator;
        let w = 1.0 - u - v;
        (u >= -1.0e-5 && v >= -1.0e-5 && w >= -1.0e-5).then_some(u * a[1] + v * b[1] + w * c[1])
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid(message).into())
    }
}
fn array<'a>(v: &'a Value, label: &str) -> Result<&'a Vec<Value>> {
    v.as_array()
        .ok_or_else(|| invalid(&format!("{label} must be an array")).into())
}
fn text<'a>(v: &'a Value, label: &str) -> Result<&'a str> {
    v.as_str()
        .ok_or_else(|| invalid(&format!("{label} must be text")).into())
}
fn finite(v: &Value, label: &str) -> Result<f32> {
    let n = v
        .as_f64()
        .ok_or_else(|| invalid(&format!("{label} must be a number")))? as f32;
    require(n.is_finite(), &format!("{label} must be finite"))?;
    Ok(n)
}
fn vec2(v: &Value, label: &str) -> Result<CoreVec2> {
    let a = array(v, label)?;
    require(a.len() == 2, &format!("{label} must contain X/Z"))?;
    Ok(CoreVec2::new(finite(&a[0], label)?, finite(&a[1], label)?))
}
fn blocker_provenance(blocker: &Value) -> bool {
    if blocker["source"].as_str().is_none_or(str::is_empty) {
        return false;
    }
    blocker["unique_id"].as_u64().is_some()
        || (matches!(
            blocker["kind"].as_str(),
            Some("source_terrain_void" | "wmo_floor_boundary")
        ) && blocker["method"]
            .as_str()
            .is_some_and(|method| !method.is_empty()))
}
fn touches(p: CoreVec2, b: &Obstacle, radius: f32) -> bool {
    (p.x - b.center.x).abs() < b.half_size.x + radius
        && (p.z - b.center.z).abs() < b.half_size.z + radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use survivors_core::{Command, Simulation, FIXED_DT};

    #[test]
    fn derived_hole_and_room_guards_require_explicit_source_provenance() {
        assert!(blocker_provenance(
            &json!({"unique_id":12,"source":"World\\tree.m2"})
        ));
        for kind in ["source_terrain_void", "wmo_floor_boundary"] {
            assert!(blocker_provenance(
                &json!({"kind":kind,"source":"original mesh","method":"physical source faces"})
            ));
            assert!(!blocker_provenance(
                &json!({"kind":kind,"source":"original mesh"})
            ));
        }
        assert!(!blocker_provenance(
            &json!({"kind":"arbitrary","source":"mesh","method":"generated"})
        ));
        assert!(!blocker_provenance(&json!({"unique_id":12})));
    }

    #[test]
    fn exact_ground_uses_triangle_plane_and_preserves_missing_columns() {
        let ground =
            Ground::from_json(&json!({"positions":[[0,1,0],[4,9,0],[0,13,4]],"indices":[0,1,2]}))
                .unwrap();
        // y = 1 + 2x + 3z; outside the triangle is absent even inside its AABB.
        assert!((ground.sample(CoreVec2::new(1.0, 0.5)).unwrap() - 4.5).abs() < 1e-5);
        assert!(ground.sample(CoreVec2::new(3.0, 3.0)).is_none());
        assert!(ground.sample(CoreVec2::new(f32::NAN, 0.0)).is_none());
        assert!(ground.sample_visual(CoreVec2::new(99.0, 99.0)).is_finite());
    }

    #[test]
    fn ground_support_prefers_selected_wmo_above_adt_independent_of_order() {
        let points = [
            [-4., -3.1342773, -4.],
            [4., -3.1342773, -4.],
            [0., -3.1342773, 4.],
            [-4., -0.010479285, -4.],
            [4., -0.010479285, -4.],
            [0., -0.010479285, 4.],
        ];
        for indices in [[0, 1, 2, 3, 4, 5], [3, 4, 5, 0, 1, 2]] {
            let ground = Ground::from_json(&json!({"positions":points,"indices":indices})).unwrap();
            assert!((ground.sample(CoreVec2::ZERO).unwrap() + 0.010479285).abs() < 1e-5);
        }
    }

    #[test]
    fn ground_receivers_are_original_deduplicated_triangles() {
        let points = [[0., 1., 0.], [12., 25., 0.], [0., 37., 12.]];
        let ground = Ground::from_json(&json!({"positions":points,"indices":[0,1,2]})).unwrap();
        assert_eq!(
            ground.triangles_in_rect(CoreVec2::new(1., 1.), CoreVec2::new(11., 11.)),
            vec![points]
        );
        assert!(ground
            .triangles_in_rect(CoreVec2::new(13., 13.), CoreVec2::new(14., 14.))
            .is_empty());
        assert!(ground
            .triangles_in_rect(CoreVec2::new(f32::NAN, 0.), CoreVec2::new(1., 1.))
            .is_empty());
    }

    #[test]
    fn menu_ground_never_becomes_gameplay_support() {
        let ground = Ground::empty();
        for position in [
            CoreVec2::ZERO,
            CoreVec2::new(10., -15.),
            CoreVec2::new(f32::NAN, 0.),
        ] {
            assert!(ground.sample(position).is_none());
            assert_eq!(ground.sample_visual(position), 0.);
        }
        assert!(ground
            .triangles_in_rect(CoreVec2::new(-140., -140.), CoreVec2::new(140., 140.))
            .is_empty());
    }

    fn real_package() -> WowPackage {
        let path = std::env::var_os("MYTH_WOW_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"Data"));
        // An absent path is deliberate: no offline scene package may be required.
        let cache =
            std::env::temp_dir().join(format!("myth-native-no-cache-{}", std::process::id()));
        assert!(
            !cache.exists(),
            "cold-start test requires an absent cache directory"
        );
        let menu = WowPackage::load_menu(&path).unwrap_or_else(|e| {
            panic!(
                "native WoW acceptance requires user MPQs at {}: {e:#}",
                path.display()
            )
        });
        assert!(!menu.region_ready());
        assert!(menu
            .models
            .keys()
            .all(|key| key.starts_with("actors/") || key.starts_with("pickups/")));
        assert!(menu.config.ground_triangles.is_empty());
        assert!(menu.ground.sample(CoreVec2::ZERO).is_none());
        assert_eq!(menu.manifest["native_loading"]["region_decode_ms"], 0);
        assert!(menu.manifest["region"]["chunks"]
            .as_array()
            .unwrap()
            .is_empty());
        println!("Menu-only loading: {}", menu.manifest["native_loading"]);
        let mut stages = Vec::<RegionLoadProgress>::new();
        let package = menu
            .load_region(|progress| {
                assert!(progress.completed <= progress.total);
                if let Some(previous) = stages
                    .last()
                    .filter(|previous| previous.stage == progress.stage)
                {
                    assert_eq!(progress.total, previous.total);
                    assert!(progress.completed >= previous.completed);
                } else if let Some(previous) = stages.last() {
                    assert_eq!(
                        previous.completed, previous.total,
                        "stage changed before completing actual work"
                    );
                }
                stages.push(progress);
            })
            .unwrap();
        assert!(package.region_ready());
        assert!(Arc::ptr_eq(&menu.source, &package.source));
        for (key, model) in &menu.models {
            assert!(Arc::ptr_eq(model, &package.models[key]));
        }
        assert_eq!(stages.first().unwrap().stage, "terrain_tiles");
        assert_eq!(stages.last().unwrap().stage, "region_validation");
        assert_eq!(stages.last().unwrap().completed, 1);
        assert!(!package.terrain.is_empty());
        assert!(package.terrain.iter().all(|tile| tile.validate()));
        println!("Deferred region progress callbacks: {}", stages.len());
        assert!(
            !cache.exists(),
            "native model loading must not write a GLB/cache package"
        );
        package
    }

    #[test]
    #[ignore = "requires local user-provided WoW MPQs; no offline export/cache required"]
    fn real_package_models_terrain_and_spawn_are_complete() {
        let package = real_package();
        assert_eq!(package.config.arena_half_size, 140.0);
        assert_eq!(package.config.start_position, CoreVec2::ZERO);
        assert_eq!(
            package.manifest["region"]["center_wow"],
            serde_json::json!([-9396.0, -633.0, 68.0])
        );
        assert_eq!(package.manifest["models"]["mage"]["display_id"], 50);
        assert_eq!(package.manifest["models"]["monster"]["display_id"], 165);
        assert!(package.manifest["models"].as_object().unwrap().len() >= 21);
        let mut encounter_paths = std::collections::BTreeSet::new();
        for (role, model) in package.manifest["models"].as_object().unwrap() {
            if role == "mage" || role == "monster" {
                continue;
            }
            if let Some(display) = role.strip_prefix("display_") {
                // Source-selected pets and transformation forms have a DBC
                // display scale; fixed Survivors encounter scales belong only
                // to the named REGION/AUX actors.
                assert_eq!(model["display_id"], display.parse::<u32>().unwrap());
                assert!(model["display_scale"].as_f64().is_some_and(|s| s > 0.));
            } else {
                assert!(model["world_scale"].as_f64().is_some_and(|s| s > 0.));
            }
            encounter_paths.insert(model["source_m2"].as_str().unwrap());
        }
        assert!(
            encounter_paths.len() >= 8,
            "encounter actors must resolve distinct original creature families"
        );
        let van_cleef = &package.manifest["models"]["edwin_van_cleef"];
        assert_eq!(van_cleef["source_skeleton"]["hierarchy_preserved"], true);
        assert!(van_cleef["appearance"]["bake_name"].as_str().is_some());
        let mut sampled = 0;
        for z in -140..=140 {
            for x in -140..=140 {
                assert!(package
                    .ground
                    .sample(CoreVec2::new(x as f32, z as f32))
                    .is_some());
                sampled += 1;
            }
        }
        assert_eq!(sampled, 78961);
        let collision = &package.collision;
        let h = &collision["heightfield"];
        let heights = h["heights"].as_array().unwrap();
        let columns = h["columns"].as_u64().unwrap() as usize;
        let min_x = h["min"][0].as_f64().unwrap() as f32;
        let min_z = h["min"][1].as_f64().unwrap() as f32;
        let cell = h["cell_size"].as_f64().unwrap() as f32;
        let mut max_error = 0.0f32;
        for z in -140..=140 {
            for x in -140..=140 {
                let actual = package
                    .ground
                    .sample(CoreVec2::new(x as f32, z as f32))
                    .unwrap();
                let row = ((z as f32 - min_z) / cell).round() as usize;
                let column = ((x as f32 - min_x) / cell).round() as usize;
                let source = heights[row * columns + column].as_f64().unwrap() as f32;
                max_error = max_error.max((actual - source).abs());
            }
        }
        assert!(
            max_error < 0.002,
            "render-triangle vs original MCVT samples differ by {max_error}"
        );
        // Check the actual native render buffers against the same exact source
        // triangle planes used by gameplay/decal receivers, including outer ground.
        let mut native_samples = 0;
        let mut render_error = 0.0f32;
        let center = package.manifest["region"]["center_wow"].as_array().unwrap();
        let origin = Vec3::new(
            -center[1].as_f64().unwrap() as f32,
            center[2].as_f64().unwrap() as f32,
            -center[0].as_f64().unwrap() as f32,
        );
        let render_half = package.manifest["region"]["render_half_size"]
            .as_f64()
            .unwrap() as f32;
        for tile in &package.terrain {
            assert!(tile.validate());
            for chunk in &tile.chunks {
                let referenced: std::collections::BTreeSet<_> =
                    chunk.indices.iter().copied().collect();
                for index in referenced.into_iter().step_by(19) {
                    let point = Vec3::from_array(chunk.positions[index as usize]) - origin;
                    // Source rendering keeps whole MCNKs; gameplay receivers
                    // deliberately retain the original clipped region extent.
                    if point.x.abs() > render_half || point.z.abs() > render_half {
                        continue;
                    }
                    let height = package
                        .ground
                        .sample(CoreVec2::new(point.x, point.z))
                        .expect("source terrain sample must have an original collision receiver");
                    render_error = render_error.max((height - point.y).abs());
                    native_samples += 1;
                }
            }
        }
        assert!(native_samples > 0);
        assert!(
            render_error < 0.003,
            "native render/source ground mismatch: {render_error}"
        );
        assert_eq!(
            package.config.obstacles.len(),
            collision["projected_blockers"].as_array().unwrap().len()
        );
        assert!(collision["static_meshes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "wmo"));
        assert_eq!(
            package.manifest["region"]["validation"]["missing_playable_ground_samples"],
            0
        );
        assert_eq!(
            package.manifest["pickups"]["cache"]["gameobject_display_id"],
            259
        );
        assert!(package.models.values().all(|m| !m.meshes.is_empty()));
        println!("Native loading: {}", package.manifest["native_loading"]);
        println!(
            "Native region: {}",
            package.manifest["region"]["validation"]
        );
        println!(
            "Native/source terrain: {native_samples} render samples, max error {render_error}"
        );
        // Optional migration evidence only, never a startup requirement. Supplying
        // the legacy JSON allows exact old/new collision and placement comparison.
        if let Some(reference) = std::env::var_os("MYTH_WOW_LEGACY_REFERENCE") {
            let reference = PathBuf::from(reference);
            let old_manifest: Value =
                serde_json::from_slice(&std::fs::read(reference.join("manifest.json")).unwrap())
                    .unwrap();
            let old_collision: Value = serde_json::from_slice(
                &std::fs::read(
                    reference.join(old_manifest["region"]["collision"].as_str().unwrap()),
                )
                .unwrap(),
            )
            .unwrap();
            let collision_parity =
                assert_source_json_parity(&package.collision, &old_collision, "/collision");
            let validation_parity = assert_source_json_parity(
                &package.manifest["region"]["validation"],
                &old_manifest["region"]["validation"],
                "/validation",
            );
            assert_eq!(
                package.manifest["region"]["instances"]
                    .as_array()
                    .unwrap()
                    .len(),
                old_manifest["region"]["instances"]
                    .as_array()
                    .unwrap()
                    .len(),
                "placement count differs"
            );
            for (native, legacy) in package.manifest["region"]["instances"]
                .as_array()
                .unwrap()
                .iter()
                .zip(old_manifest["region"]["instances"].as_array().unwrap())
            {
                for field in [
                    "position",
                    "rotation",
                    "scale",
                    "unique_id",
                    "source",
                    "doodad_set",
                ] {
                    assert_source_json_parity(
                        &native[field],
                        &legacy[field],
                        &format!("/placement/{field}"),
                    );
                }
            }
            println!("Legacy/native collision parity: {collision_parity:?}");
            println!("Legacy/native region validation parity: {validation_parity:?}");
        }
    }

    #[derive(Debug, Default)]
    struct SourceParity {
        json_roundtrip_differences: usize,
        transform_rounding_differences: usize,
        max_transform_delta: f64,
        first_transform_difference: Option<String>,
        failures: usize,
        first_failure: Option<String>,
    }

    /// The legacy standalone exporter used glam's SIMD implementation, while
    /// Myth selects scalar-math. An independent two-library probe reproduced all
    /// 126 old placement quaternions with SIMD, versus 51 with scalar-math.
    /// Only derived hull coordinates/blocker bounds and placement quaternions may
    /// differ: max observed hull delta was 1.526e-5 yards (about 14 micrometres).
    /// ADT heights/vertices, indices, source identities and counts remain exact f32.
    fn source_json_parity(native: &Value, legacy: &Value, path: &str, out: &mut SourceParity) {
        if native == legacy {
            return;
        }
        match (native, legacy) {
            (Value::Object(a), Value::Object(b)) if a.keys().eq(b.keys()) => {
                for (key, value) in a {
                    source_json_parity(value, &b[key], &format!("{path}/{key}"), out);
                }
                return;
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                for (index, (a, b)) in a.iter().zip(b).enumerate() {
                    source_json_parity(a, b, &format!("{path}/{index}"), out);
                }
                return;
            }
            (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
                let a = a.as_f64().unwrap();
                let b = b.as_f64().unwrap();
                // The old JSON decoder changes some exact f32-as-f64 values by
                // one f64 ULP. Restoring their authoritative f32 is lossless.
                if (a as f32).to_bits() == (b as f32).to_bits() {
                    out.json_roundtrip_differences += 1;
                    return;
                }
                let limit = if (path.starts_with("/collision/static_meshes/")
                    && path.contains("/positions/"))
                    || (path.starts_with("/collision/projected_blockers/")
                        && (path.contains("/center/") || path.contains("/half_size/")))
                {
                    2.0e-5 // yards, only transform-derived coordinates
                } else if path.starts_with("/placement/rotation/") {
                    2.5e-7 // dimensionless unit-quaternion components
                } else {
                    0.0
                };
                let delta = (a - b).abs();
                if delta <= limit {
                    out.transform_rounding_differences += 1;
                    out.max_transform_delta = out.max_transform_delta.max(delta);
                    if out.first_transform_difference.is_none() {
                        out.first_transform_difference =
                            Some(format!("{path}: {a:?} vs {b:?}, delta={delta:e}"));
                    }
                    return;
                }
            }
            _ => {}
        }
        out.failures += 1;
        if out.first_failure.is_none() {
            let short = |value: &Value| match value {
                Value::Array(values) => format!("array(len={})", values.len()),
                Value::Object(values) => {
                    format!("object(keys={:?})", values.keys().collect::<Vec<_>>())
                }
                _ => value.to_string().chars().take(160).collect::<String>(),
            };
            out.first_failure = Some(format!(
                "{path}: native={}, legacy={}",
                short(native),
                short(legacy)
            ));
        }
    }

    fn assert_source_json_parity(native: &Value, legacy: &Value, path: &str) -> SourceParity {
        let mut report = SourceParity::default();
        source_json_parity(native, legacy, path, &mut report);
        assert_eq!(report.failures, 0, "source parity failed: {report:?}");
        report
    }

    #[test]
    fn migration_parity_rejects_source_geometry_changes_and_limits_transform_rounding() {
        let original = json!({"ground":{"positions":[[1.0,2.0,3.0]],"indices":[0,1,2]},
            "static_meshes":[{"positions":[[1.0,2.0,3.0]]}]});
        let mut changed = original.clone();
        changed["static_meshes"][0]["positions"][0][0] = json!(1.00001);
        assert_eq!(
            assert_source_json_parity(&changed, &original, "/collision")
                .transform_rounding_differences,
            1
        );
        for (pointer, value) in [
            ("/ground/positions/0/0", json!(1.00001)),
            ("/ground/indices/0", json!(2)),
            ("/static_meshes/0/positions/0/0", json!(1.0001)),
        ] {
            let mut changed = original.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            let mut report = SourceParity::default();
            source_json_parity(&changed, &original, "/collision", &mut report);
            assert_eq!(report.failures, 1, "must reject {pointer}");
            assert!(report.first_failure.as_ref().unwrap().contains(pointer));
        }
    }

    #[test]
    #[ignore = "requires local user-provided WoW MPQs; no offline export/cache required"]
    fn imported_hull_projection_blocks_core_movement_with_free_control() {
        let package = real_package();
        let actual = *package
            .config
            .obstacles
            .iter()
            .filter(|blocker| blocker.center.length() + blocker.half_size.length() < 100.0)
            .max_by(|a, b| {
                (a.half_size.x * a.half_size.z).total_cmp(&(b.half_size.x * b.half_size.z))
            })
            .unwrap();
        let mut config = package.config.clone();
        config.start_position =
            CoreVec2::new(actual.center.x - actual.half_size.x - 1.25, actual.center.z);
        config.max_enemies = 0;
        config.xp_rate = 0.0;
        assert!(package.ground.sample(config.start_position).is_some());
        let mut blocked = Simulation::with_config(1121, config.clone());
        blocked.command(Command::Start).unwrap();
        blocked
            .command(Command::Move(CoreVec2::new(1.0, 0.0)))
            .unwrap();
        for _ in 0..120 {
            blocked.step(FIXED_DT);
        }
        let stopped = blocked.snapshot().hero.position;
        assert!(stopped.x <= actual.center.x - actual.half_size.x - 0.49);
        assert!(
            stopped.x > config.start_position.x + 0.1,
            "test start should approach the real blocker"
        );
        assert!((stopped.z - config.start_position.z).abs() < 1e-5);
        config.obstacles.clear();
        let mut free = Simulation::with_config(1121, config);
        free.command(Command::Start).unwrap();
        free.command(Command::Move(CoreVec2::new(1.0, 0.0)))
            .unwrap();
        for _ in 0..120 {
            free.step(FIXED_DT);
        }
        assert!(
            free.snapshot().hero.position.x > stopped.x + 5.0,
            "free control must traverse imported blocker region"
        );
    }
}
