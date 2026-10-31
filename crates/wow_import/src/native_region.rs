//! Real encounter regions from the pinned client zone table. No client installation files are written.
//!
//! Terrain/M2 decoding is reused from the community's pure Rust `benilla-formats`.
//! MCLY/MCAL layers are composited in their original order (the terrain shader's
//! three successive mixes), then MCSH darkens the baked albedo. Myth supplies light.
//! This adapter deliberately retains both exact source triangles and the narrower
//! walk-height projection needed by the current two-dimensional survivors rules.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use web_time::Instant;

use crate::DecodedModel;
use anyhow::{ensure, Context, Result};
use benilla_formats::environment::{PlacementId, RegionEnvironment, WmoPlacement};
use benilla_formats::{
    accumulate_wmo_group_camera_collision, accumulate_wmo_group_collision, adt_to_tile_mesh,
    load_m2_collision_hull, parse_wmo_root, Chain, ChunkMesh, CollisionMesh, Doodad, WmoInstance,
    CHUNK_SIZE, TERRAIN_LAYER_TILES, TILE_SIZE,
};
use glam::{Mat3, Quat, Vec3};
use menilla_assets::environment_extract;
use serde_json::{json, Value};

mod interior;
mod liquids;
mod rooms;

/// Stable source encounter identity, separate from class/loadout and GPU handles.
/// Values below are literal SHA0258 zone rows, not estimated map locations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegionIdentity {
    #[default]
    Elwynn,
    Duskwood,
    WarsongGulch,
    Ungoro,
    ArathiBasin,
    Feralas,
    GurubashiArena,
    ScarletMonastery,
    AlteracValley,
    BlackrockMountain,
    AhnQiraj,
    Naxxramas,
}
impl RegionIdentity {
    pub const ALL: [Self; 12] = [
        Self::Elwynn,
        Self::Duskwood,
        Self::WarsongGulch,
        Self::Ungoro,
        Self::ArathiBasin,
        Self::Feralas,
        Self::GurubashiArena,
        Self::ScarletMonastery,
        Self::AlteracValley,
        Self::BlackrockMountain,
        Self::AhnQiraj,
        Self::Naxxramas,
    ];
    pub const fn raw(self) -> u8 {
        self as u8
    }
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Elwynn),
            1 => Some(Self::Duskwood),
            2 => Some(Self::WarsongGulch),
            3 => Some(Self::Ungoro),
            4 => Some(Self::ArathiBasin),
            5 => Some(Self::Feralas),
            6 => Some(Self::GurubashiArena),
            7 => Some(Self::ScarletMonastery),
            8 => Some(Self::AlteracValley),
            9 => Some(Self::BlackrockMountain),
            10 => Some(Self::AhnQiraj),
            11 => Some(Self::Naxxramas),
            _ => None,
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Elwynn => "elwynn",
            Self::Duskwood => "duskwood",
            Self::WarsongGulch => "wsg",
            Self::Ungoro => "ungoro",
            Self::ArathiBasin => "ab",
            Self::Feralas => "feralas",
            Self::GurubashiArena => "arena",
            Self::ScarletMonastery => "sm",
            Self::AlteracValley => "av",
            Self::BlackrockMountain => "brm",
            Self::AhnQiraj => "aq",
            Self::Naxxramas => "naxx",
        }
    }
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Elwynn => "艾尔文森林",
            Self::Duskwood => "暮色森林",
            Self::WarsongGulch => "战歌峡谷",
            Self::Ungoro => "安戈洛环形山",
            Self::ArathiBasin => "阿拉希盆地",
            Self::Feralas => "菲拉斯",
            Self::GurubashiArena => "古拉巴什竞技场",
            Self::ScarletMonastery => "血色修道院",
            Self::AlteracValley => "奥特兰克山谷",
            Self::BlackrockMountain => "黑石山",
            Self::AhnQiraj => "安其拉之门",
            Self::Naxxramas => "纳克萨玛斯",
        }
    }
    // SHA0258 stores 3.14 for Ahn'Qiraj; preserve the source value, not PI.
    #[allow(clippy::approx_constant)]
    pub const fn heading(self) -> f32 {
        match self {
            Self::Elwynn => 1.6,
            Self::Duskwood => 0.0,
            Self::WarsongGulch => 1.57,
            Self::Ungoro => 1.6,
            Self::ArathiBasin => 4.0,
            Self::Feralas => 6.05,
            Self::GurubashiArena => 0.0,
            Self::ScarletMonastery => 0.0,
            Self::AlteracValley => 1.0,
            Self::BlackrockMountain => 1.6,
            Self::AhnQiraj => 3.14,
            Self::Naxxramas => 0.0,
        }
    }
    pub const fn battlefield_radius(self) -> f32 {
        match self {
            Self::Elwynn => 120.0,
            Self::Duskwood => 120.0,
            Self::WarsongGulch => 120.0,
            Self::Ungoro => 120.0,
            Self::ArathiBasin => 127.5,
            Self::Feralas => 120.0,
            Self::GurubashiArena => 32.0,
            Self::ScarletMonastery => 150.0,
            Self::AlteracValley => 135.0,
            Self::BlackrockMountain => 120.0,
            Self::AhnQiraj => 120.0,
            Self::Naxxramas => 44.0,
        }
    }
    pub const fn center_wow(self) -> [f32; 3] {
        match self {
            Self::Elwynn => [-9396.0, -633.0, 68.0],
            Self::Duskwood => [-10540.0, 180.0, 30.3],
            Self::WarsongGulch => [1230.0, 1450.0, 310.0],
            Self::Ungoro => [-6720.0, -1920.0, -272.2],
            Self::ArathiBasin => [975.0, 1030.0, -45.0],
            Self::Feralas => [-4680.0, 1300.0, 95.2],
            Self::GurubashiArena => [-13204.0, 274.0, 21.9],
            Self::ScarletMonastery => [1045.0, 1396.0, 27.0],
            Self::AlteracValley => [-230.0, -290.0, 7.0],
            Self::BlackrockMountain => [-7760.0, -1800.0, 132.8],
            Self::AhnQiraj => [-7800.0, 1500.0, 1.5],
            Self::Naxxramas => [3716.0, -5106.0, 141.3],
        }
    }
    pub const fn map_id(self) -> u32 {
        match self {
            Self::Elwynn => 0,
            Self::Duskwood => 0,
            Self::WarsongGulch => 489,
            Self::Ungoro => 1,
            Self::ArathiBasin => 529,
            Self::Feralas => 1,
            Self::GurubashiArena => 0,
            Self::ScarletMonastery => 189,
            Self::AlteracValley => 30,
            Self::BlackrockMountain => 0,
            Self::AhnQiraj => 1,
            Self::Naxxramas => 533,
        }
    }
    pub const fn area_id(self) -> u32 {
        match self {
            Self::Elwynn => 12,
            Self::Duskwood => 10,
            Self::WarsongGulch => 3277,
            Self::Ungoro => 490,
            Self::ArathiBasin => 3358,
            Self::Feralas => 357,
            Self::GurubashiArena => 33,
            Self::ScarletMonastery => 796,
            Self::AlteracValley => 2597,
            Self::BlackrockMountain => 46,
            Self::AhnQiraj => 1377,
            Self::Naxxramas => 3456,
        }
    }
    pub const fn map_directory(self) -> &'static str {
        match self {
            Self::Elwynn => "Azeroth",
            Self::Duskwood => "Azeroth",
            Self::WarsongGulch => "PVPZone03",
            Self::Ungoro => "Kalimdor",
            Self::ArathiBasin => "PVPZone04",
            Self::Feralas => "Kalimdor",
            Self::GurubashiArena => "Azeroth",
            Self::ScarletMonastery => "MonasteryInstances",
            Self::AlteracValley => "PVPZone01",
            Self::BlackrockMountain => "Azeroth",
            Self::AhnQiraj => "Kalimdor",
            Self::Naxxramas => "Stratholme Raid",
        }
    }
    pub const fn loading_texture(self) -> &'static str {
        match self {
            Self::Elwynn => "loadscreeneasternkingdom",
            Self::Duskwood => "loadscreenshadowfangkeep",
            Self::WarsongGulch => "loadscreenwarsonggulch",
            Self::Ungoro => "loadscreenkalimdor",
            Self::ArathiBasin => "loadscreenarathibasin",
            Self::Feralas => "loadscreendiremaul",
            Self::GurubashiArena => "loadscreenzulgurub",
            Self::ScarletMonastery => "loadscreenmonastery",
            Self::AlteracValley => "loadscreenpvpbattleground",
            Self::BlackrockMountain => "loadscreenblackrockspire",
            Self::AhnQiraj => "loadscreenahnqiraj40man",
            Self::Naxxramas => "loadscreennaxxramas",
        }
    }
    pub const fn title(self) -> &'static str {
        match self {
            Self::Elwynn => "Elwynn Forest — The Defias Uprising",
            Self::Duskwood => "Duskwood — Night of the Nightbane",
            Self::WarsongGulch => "Warsong Gulch — The Burning Legion",
            Self::Ungoro => "Un'Goro Crater — The Primal Hunt",
            Self::ArathiBasin => "Arathi Basin — The Highlands Rise",
            Self::Feralas => "Feralas — The Gates of Dire Maul",
            Self::GurubashiArena => "Gurubashi Arena — The Blood God Wakes",
            Self::ScarletMonastery => "Scarlet Monastery — The Crusade's Last Stand",
            Self::AlteracValley => "Alterac Valley — The Frozen Wilds",
            Self::BlackrockMountain => "Blackrock Mountain — The Lord of Blackrock",
            Self::AhnQiraj => "Gates of Ahn'Qiraj — The Old God Stirs",
            Self::Naxxramas => "Naxxramas — The Scourge Invasion",
        }
    }
    pub const fn source_record(self) -> &'static str {
        match self {
            Self::Elwynn => "SHA0258 zone row 0x6cbf908",
            Self::Duskwood => "SHA0258 zone row 0x6cbf9f8",
            Self::WarsongGulch => "SHA0258 zone row 0x6cbfae8",
            Self::Ungoro => "SHA0258 zone row 0x6cbfbd8",
            Self::ArathiBasin => "SHA0258 zone row 0x6cbfcc8",
            Self::Feralas => "SHA0258 zone row 0x6cbfdb8",
            Self::GurubashiArena => "SHA0258 zone row 0x6cbfea8",
            Self::ScarletMonastery => "SHA0258 zone row 0x6cbff98",
            Self::AlteracValley => "SHA0258 zone row 0x6cc0088",
            Self::BlackrockMountain => "SHA0258 zone row 0x6cc0178",
            Self::AhnQiraj => "SHA0258 zone row 0x6cc0268",
            Self::Naxxramas => "SHA0258 zone row 0x6cc0358",
        }
    }
    fn static_asset_key(self, category: &str, index: usize, stem: &str) -> String {
        if self == Self::Elwynn {
            format!("{category}/{index}-{stem}")
        } else {
            format!("{category}/{}/{index}-{stem}", self.key())
        }
    }
}

#[cfg(test)]
const CENTER_X: f32 = -9396.0;
#[cfg(test)]
const CENTER_Y: f32 = -633.0;
const DEFAULT_RENDER_HALF: f32 = 512.0;
const PLAY_HALF: f32 = 140.0;
const CAMERA_HALF: f32 = 184.0;

const WALK_LOW: f32 = -0.35;
const WALK_HIGH: f32 = 1.9;

#[derive(Clone, Copy)]
struct Vertex {
    p: Vec3,
    n: Vec3,
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

/// Completed source work units for the current loading stage. This intentionally
/// carries no predicted time or invented overall percentage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionLoadProgress {
    pub stage: &'static str,
    pub completed: usize,
    pub total: usize,
}

pub struct NativeRegion {
    pub metadata: Value,
    pub collision: Value,
    pub models: BTreeMap<String, Arc<DecodedModel>>,
    pub environment: Arc<RegionEnvironment>,
    pub lighting_catalog: Arc<benilla_formats::LightCatalog>,
}

/// Source-space region identity for minimap/audio lookups that do not need any
/// geometry. This is the same bounded tile list used by `decode_region`.
pub fn region_source_metadata(render_half: f32) -> Result<Value> {
    region_source_metadata_for(RegionIdentity::Elwynn, render_half)
}

pub fn region_source_metadata_for(identity: RegionIdentity, render_half: f32) -> Result<Value> {
    ensure!(
        render_half.is_finite()
            && (DEFAULT_RENDER_HALF..=768.).contains(&render_half)
            && render_half.fract() == 0.,
        "visual region half size must be an integer in 512..=768; gameplay stays 140"
    );
    let tile = |coordinate: f32| (32.0 - coordinate / TILE_SIZE).floor() as i32;
    let center = identity.center_wow();
    let map = identity.map_directory();
    let mut adts = Vec::new();
    for tx in tile(center[1] + render_half)..=tile(center[1] - render_half) {
        for ty in tile(center[0] + render_half)..=tile(center[0] - render_half) {
            adts.push(format!(r"World\Maps\{map}\{map}_{tx}_{ty}.adt"));
        }
    }
    Ok(
        json!({"region_id":identity.key(),"map_id":identity.map_id(),"area_id":identity.area_id(),
        "map_directory":map,"loading_texture":identity.loading_texture(),"heading":identity.heading(),
        "center_wow":center, "adts":adts,
        "half_size":PLAY_HALF.max((identity.battlefield_radius()+20.).ceil()), "render_half_size":render_half}),
    )
}

/// Decode the current encounter directly from MPQ. No exported file is read or
/// written: meshes, RGBA terrain and collision are returned together so the
/// visible ground and authoritative movement geometry share the same source.
pub fn decode_region(chain: &mut Chain, render_half: f32) -> Result<NativeRegion> {
    decode_region_with_progress(chain, render_half, &mut |_| {})
}

/// Same source decoder with observable stage completion for a responsive loader.
pub fn decode_region_with_progress(
    chain: &mut Chain,
    render_half: f32,
    progress: &mut impl FnMut(RegionLoadProgress),
) -> Result<NativeRegion> {
    decode_region_for_with_progress(chain, RegionIdentity::Elwynn, render_half, progress)
}

pub fn decode_region_for(
    chain: &mut Chain,
    identity: RegionIdentity,
    render_half: f32,
) -> Result<NativeRegion> {
    decode_region_for_with_progress(chain, identity, render_half, &mut |_| {})
}

pub fn decode_region_for_with_progress(
    chain: &mut Chain,
    identity: RegionIdentity,
    render_half: f32,
    progress: &mut impl FnMut(RegionLoadProgress),
) -> Result<NativeRegion> {
    let started = Instant::now();
    let mut stage = "prepare";
    let mut stage_started = started;
    let mut timings = BTreeMap::new();
    let mut report = |update: RegionLoadProgress| {
        if update.stage != stage {
            timings.insert(stage, stage_started.elapsed().as_secs_f64() * 1000.);
            stage = update.stage;
            stage_started = Instant::now();
        }
        progress(update);
    };
    let mut region = decode_region_impl(chain, identity, render_half, &mut report)?;
    timings.insert(stage, stage_started.elapsed().as_secs_f64() * 1000.);
    timings.insert("total", started.elapsed().as_secs_f64() * 1000.);
    region.metadata["decode_timings_ms"] = json!(timings);
    Ok(region)
}

fn decode_region_impl(
    chain: &mut Chain,
    identity: RegionIdentity,
    render_half: f32,
    progress: &mut impl FnMut(RegionLoadProgress),
) -> Result<NativeRegion> {
    let source_metadata = region_source_metadata_for(identity, render_half)?;
    let maps = benilla_formats::load_map_catalog(chain)?;
    let directory = maps
        .directory(identity.map_id())
        .context("encounter Map.dbc row missing")?;
    ensure!(
        directory == identity.map_directory(),
        "Map.dbc directory differs from encounter identity: {directory}"
    );
    let wdt_path = format!(r"World\Maps\{directory}\{directory}.wdt");
    let wdt = benilla_formats::WdtReader::new(
        std::io::Cursor::new(chain.read(&wdt_path)?),
        benilla_formats::WowVersion::Classic,
    )
    .read()?;
    if wdt.is_one_object() {
        return interior::decode(
            chain,
            identity,
            wdt.global_wmo()
                .context("one-object WDT has no global WMO")?,
            progress,
        );
    }
    let play_half = PLAY_HALF.max((identity.battlefield_radius() + 20.).ceil());
    let center = identity.center_wow();
    let terrain_key = format!("terrain/{}", identity.key());
    let surroundings_key = format!("{terrain_key}-surroundings");
    let bake_size = 4096;
    let grid_side = (play_half * 2.) as usize + 1;
    let mut models = BTreeMap::new();
    let mut chunks = Vec::new();
    let mut environment = RegionEnvironment::default();
    let mut doodads = BTreeMap::<u32, Doodad>::new();
    let mut wmos = BTreeMap::<u32, WmoInstance>::new();
    let adts: Vec<String> = source_metadata["adts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .filter(|path| {
            let stem = path.trim_end_matches(".adt");
            let mut parts = stem.rsplit('_');
            let y = parts.next().and_then(|x| x.parse::<usize>().ok());
            let x = parts.next().and_then(|x| x.parse::<usize>().ok());
            x.zip(y)
                .and_then(|(x, y)| wdt.get_tile(x, y))
                .is_some_and(|tile| tile.has_adt)
        })
        .collect();
    // ADT X follows world Y and ADT Y follows world X. Retain source placement IDs.
    progress(RegionLoadProgress {
        stage: "terrain_tiles",
        completed: 0,
        total: adts.len(),
    });
    for (i, path) in adts.iter().enumerate() {
        let tile = adt_to_tile_mesh(&chain.read(path)?)?;
        environment_extract::append_terrain(&mut environment, path, &tile.chunks);
        chunks.extend(tile.chunks);
        for w in tile.wmos {
            wmos.entry(w.unique_id).or_insert(w);
        }
        for d in tile.doodads {
            doodads.entry(d.unique_id).or_insert(d);
        }
        progress(RegionLoadProgress {
            stage: "terrain_tiles",
            completed: i + 1,
            total: adts.len(),
        });
    }
    // Height lookup uses the exact MCVT fan, with a small barycentric tolerance
    // solely for floating-point seams; holes remain holes.
    let spawn_ground_wow = height_at(&chunks, center[0], center[1])
        .with_context(|| format!("{} spawn has no ADT ground", identity.key()))?;
    let center_z = center[2];
    // Some original maps (MonasteryInstances) retain empty, Z=0 ADTs and put
    // their entire real world in one MODF WMO. An ADT flag alone does not make
    // that placeholder plane the character's floor.
    let spawn_untextured = chunks
        .iter()
        .find(|c| chunk_uv(c, center[0], center[1]).is_some())
        .is_some_and(|c| c.layer_textures.is_empty());
    if spawn_untextured && (spawn_ground_wow - center_z).abs() > 10. && wmos.len() == 1 {
        let source = wmos.values().next().unwrap();
        let global = benilla_formats::GlobalWmo {
            model: source.model.clone(),
            position: source.position,
            rotation: source.rotation,
            doodad_set: source.doodad_set,
            name_set: source.name_set,
        };
        let mut region = interior::decode(chain, identity, &global, progress)?;
        region.metadata["terrain_source"] = json!("adt_wmo");
        region.metadata["adts"] = json!(adts);
        region.metadata["world_placement_source"] = json!({"kind":"ADT MODF","unique_id":source.unique_id,
            "unused_adt_spawn_height":spawn_ground_wow,"reason":"untextured placeholder ADT is more than ten yards from the source spawn; source MODF supplies the real WMO floor"});
        return Ok(region);
    }
    let selected: Vec<&ChunkMesh> = chunks
        .iter()
        .filter(|c| !c.indices.is_empty() && chunk_overlaps(c, center, render_half))
        .collect();
    ensure!(
        !selected.is_empty(),
        "no {} terrain chunks selected",
        identity.key()
    );

    let mut vertices = Vec::<Vertex>::new();
    let mut indices = Vec::<u32>::new();
    progress(RegionLoadProgress {
        stage: "terrain_mesh",
        completed: 0,
        total: selected.len(),
    });
    for (chunk_index, chunk) in selected.iter().enumerate() {
        for tri in chunk.indices.as_chunks::<3>().0 {
            let mut polygon: Vec<Vertex> = tri
                .iter()
                .map(|&i| {
                    let i = i as usize;
                    Vertex {
                        p: local(chunk.positions[i], center),
                        n: axis(chunk.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]))
                            .normalize_or_zero(),
                    }
                })
                .collect();
            for (axis_index, sign) in [(0, 1.0), (0, -1.0), (2, 1.0), (2, -1.0)] {
                polygon = clip_polygon(&polygon, |v| render_half - sign * v.p[axis_index]);
            }
            if polygon.len() < 3 {
                continue;
            }
            for i in 1..polygon.len() - 1 {
                let t = [polygon[0], polygon[i], polygon[i + 1]];
                if (t[1].p - t[0].p).cross(t[2].p - t[0].p).length_squared() < 1.0e-10 {
                    continue;
                }
                let first = vertices.len() as u32;
                vertices.extend(t);
                indices.extend([first, first + 1, first + 2]);
            }
        }
        progress(RegionLoadProgress {
            stage: "terrain_mesh",
            completed: chunk_index + 1,
            total: selected.len(),
        });
    }
    ensure!(!indices.is_empty(), "empty real terrain export");
    let texture_names: BTreeSet<String> = selected
        .iter()
        .flat_map(|c| c.layer_textures.iter().cloned())
        .collect();
    let mut textures = BTreeMap::new();
    let mut texture_details = Vec::new();
    progress(RegionLoadProgress {
        stage: "terrain_textures",
        completed: 0,
        total: texture_names.len(),
    });
    for (texture_index, name) in texture_names.iter().enumerate() {
        // Pinned benilla-assets/src/adt.rs::read_layer prefers the _s variant.
        // The standalone original client omits many matte copies entirely.
        // RGB is the terrain albedo; alpha is a sheen mask, not transparency.
        let specular = format!(
            "{}_s.blp",
            name.trim_end_matches(".blp").trim_end_matches(".BLP")
        );
        let source = if chain.contains(&specular) {
            &specular
        } else {
            name
        };
        let decoded = benilla_blp::decode(
            &chain
                .read(source)
                .with_context(|| format!("terrain texture {source} (ADT {name})"))?,
        )?;
        let mip = decoded
            .mips
            .first()
            .context("terrain BLP has no first mip")?;
        ensure!(
            mip.rgba.len() == mip.width as usize * mip.height as usize * 4,
            "terrain BLP size mismatch"
        );
        texture_details.push(json!({"adt_reference":name,"source":source,"width":mip.width,"height":mip.height,"specular_variant":source == &specular,"alpha_usage":"source sheen mask; RGB baked, specular lighting not reproduced"}));
        textures.insert(
            name.clone(),
            Texture {
                width: mip.width as usize,
                height: mip.height as usize,
                pixels: mip.rgba.clone(),
            },
        );
        progress(RegionLoadProgress {
            stage: "terrain_textures",
            completed: texture_index + 1,
            total: texture_names.len(),
        });
    }
    // Resolve names and source chunk descriptors once, outside 33.5 million pixels.
    let prepared = PreparedTerrain::new(&selected, &textures, center)?;
    let mut bake =
        |half: f32, stage: &'static str| bake_atlas(&prepared, bake_size, half, stage, progress);
    // Keep the existing 4096px detail around the player. The outer landscape
    // has its own texture and non-overlapping ring mesh, so widening the view
    // does not blur the combat ground or create coplanar z-fighting.
    let (rgba, uncovered_pixels) = bake(play_half, "terrain_near_atlas")?;
    let (inner_vertices, inner_indices) =
        terrain_section(&vertices, [-play_half, -play_half, play_half, play_half]);
    models.insert(
        terrain_key.clone(),
        Arc::new(terrain_model(
            &format!("{} real ADT terrain", identity.key()),
            &inner_vertices,
            &inner_indices,
            rgba,
            bake_size,
            play_half,
        )?),
    );
    let (outer_rgba, outer_uncovered_pixels) = bake(render_half, "terrain_far_atlas")?;
    let mut outer_vertices = Vec::new();
    let mut outer_indices = Vec::new();
    for rect in [
        [-render_half, -render_half, -play_half, render_half],
        [play_half, -render_half, render_half, render_half],
        [-play_half, -render_half, play_half, -play_half],
        [-play_half, play_half, play_half, render_half],
    ] {
        let (v, i) = terrain_section(&vertices, rect);
        let offset = outer_vertices.len() as u32;
        outer_vertices.extend(v);
        outer_indices.extend(i.into_iter().map(|i| i + offset));
    }
    models.insert(
        surroundings_key.clone(),
        Arc::new(terrain_model(
            &format!("{} surrounding ADT terrain", identity.key()),
            &outer_vertices,
            &outer_indices,
            outer_rgba,
            bake_size,
            render_half,
        )?),
    );

    let connected_ground = interior::adt_ground(
        chain,
        &wmos,
        center,
        spawn_ground_wow - center_z,
        &vertices,
        &indices,
        play_half,
    )?;
    let ground_at = |x: f32, z: f32| match &connected_ground {
        Some(ground) => ground.sample(x, z),
        None => ground_local(&chunks, center, x, z),
    };
    let mut heights = Vec::<Option<f32>>::with_capacity(grid_side * grid_side);
    let mut missing_playable_samples = 0;
    let mut missing_sample_positions = Vec::new();
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    progress(RegionLoadProgress {
        stage: "terrain_ground",
        completed: 0,
        total: grid_side,
    });
    for row in 0..grid_side {
        for col in 0..grid_side {
            let x = col as f32 - play_half;
            let z = row as f32 - play_half;
            let h = match &connected_ground {
                Some(ground) => ground.heights[row * grid_side + col],
                None => ground_at(x, z),
            };
            if let Some(y) = h {
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            if x.abs() <= play_half && z.abs() <= play_half && h.is_none() {
                missing_sample_positions.push([x, z]);
                if x * x + z * z <= (identity.battlefield_radius() + 10.).powi(2) {
                    missing_playable_samples += 1;
                }
            }
            heights.push(h);
        }
        if (row + 1) % 16 == 0 || row + 1 == grid_side {
            progress(RegionLoadProgress {
                stage: "terrain_ground",
                completed: row + 1,
                total: grid_side,
            });
        }
    }
    let mut instances = Vec::new();
    let mut static_meshes = Vec::new();
    let mut blockers = Vec::new();
    // A hole or an unreachable floor column remains unavailable to the 2D
    // controller. Seal its projection without synthesizing replacement ground.
    for row in 0..grid_side {
        let mut col = 0;
        while col < grid_side {
            if heights[row * grid_side + col].is_some() {
                col += 1;
                continue;
            }
            let first = col;
            while col < grid_side && heights[row * grid_side + col].is_none() {
                col += 1;
            }
            blockers.push(json!({"center":[(first+col-1) as f32*0.5-play_half,row as f32-play_half],
                "half_size":[(col-first) as f32*0.5,0.5],"kind":"source_terrain_void","source":"ADT holes / absent or unreachable source floor triangles",
                "method":"null source heightfield columns; no replacement ground generated"}));
        }
    }
    let mut decoded_models = BTreeMap::<String, (String, Value)>::new();
    let mut omitted_noncollidable = 0;
    let mut static_triangles = 0usize;
    progress(RegionLoadProgress {
        stage: "terrain_props",
        completed: 0,
        total: doodads.len(),
    });
    for (doodad_index, d) in doodads.values().enumerate() {
        // All placements are examined, including deliberate subset exclusions.
        progress(RegionLoadProgress {
            stage: "terrain_props",
            completed: doodad_index,
            total: doodads.len(),
        });
        let p = local(d.position, center);
        if p.x.abs() > render_half || p.z.abs() > render_half {
            continue;
        }
        let hull = load_m2_collision_hull(chain, &d.model)
            .with_context(|| format!("collision hull {}", d.model))?;
        // Outdoor structural props are the explicit imported subset; decorative
        // ground clutter without a collision hull is left to a later clutter pass.
        if hull.is_empty() {
            omitted_noncollidable += 1;
            continue;
        }
        let (file, validation) = if let Some(decoded) = decoded_models.get(&d.model) {
            decoded.clone()
        } else {
            let stem = d
                .model
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("prop")
                .split('.')
                .next()
                .unwrap_or("prop");
            let file = identity.static_asset_key("props", decoded_models.len(), stem);
            let decoded = crate::decode_static_model(chain, &d.model)?;
            let stats = decoded.metadata.clone();
            models.insert(file.clone(), Arc::new(decoded));
            decoded_models.insert(d.model.clone(), (file.clone(), stats.clone()));
            (file, stats)
        };
        let rotation = placement_rotation(d.rotation);
        let transformed: Vec<Vec3> = hull
            .positions
            .iter()
            .map(|&v| p + rotation * axis(v) * d.scale)
            .collect();
        ensure!(
            transformed.iter().all(|v| v.is_finite()),
            "nonfinite static collision"
        );
        for (center_xz, half_xz) in
            projected_walls(&transformed, &hull.indices, play_half, |x, z| {
                heights[(z + play_half) as usize * grid_side + (x + play_half) as usize]
            })
        {
            blockers.push(json!({"center":center_xz,"half_size":half_xz,
                "source":d.model,"unique_id":d.unique_id,
                "method":"one-yard original M2 wall triangles, retaining open wagons and arches",
                "walk_height_band":[0.35,WALK_HIGH]
            }));
        }
        if camera_bounds(transformed.iter().copied()) {
            static_triangles += hull.indices.len() / 3;
            static_meshes.push(json!({"source":d.model,"unique_id":d.unique_id,
                "positions":transformed.iter().map(|p| p.to_array()).collect::<Vec<_>>(),"indices":hull.indices}));
        }
        instances.push(json!({"asset_key":file,"source":d.model,"unique_id":d.unique_id,"position":p.to_array(),
            "rotation":rotation.to_array(),"scale":d.scale,"source_euler_degrees":d.rotation,"validation":validation}));
    }
    progress(RegionLoadProgress {
        stage: "terrain_props",
        completed: doodads.len(),
        total: doodads.len(),
    });
    // Buildings retain source camera collision and physical collision. Physical
    // hulls intersecting the ground walking band also block the outdoor rules;
    // this does not expose unimplemented interiors or allow walking through walls.
    let mut building_models = BTreeMap::<String, (String, Value)>::new();
    let mut building_instances = 0;
    let mut building_triangles = 0;
    let mut wmo_rooms = Vec::new();
    let mut source_liquids: Vec<_> = selected
        .iter()
        .flat_map(|chunk| chunk.liquids.iter())
        .cloned()
        .map(|liquid| (liquid, -axis(center), Quat::IDENTITY))
        .collect();
    progress(RegionLoadProgress {
        stage: "terrain_buildings",
        completed: 0,
        total: wmos.len(),
    });
    for (wmo_index, w) in wmos.values().enumerate() {
        progress(RegionLoadProgress {
            stage: "terrain_buildings",
            completed: wmo_index,
            total: wmos.len(),
        });
        let p = local(w.position, center);
        let rotation = placement_rotation(w.rotation);
        let root_bytes = chain.read(&w.model)?;
        let root = parse_wmo_root(&root_bytes)?;
        // Instance origins can be thousands of yards from the visible room.
        // Test transformed MOGI bounds, never the origin alone (Monastery).
        let overlaps = root.group_infos().is_empty()
            || root.group_infos().iter().any(|g| {
                let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
                for x in [g.bbox_min[0], g.bbox_max[0]] {
                    for y in [g.bbox_min[1], g.bbox_max[1]] {
                        for z in [g.bbox_min[2], g.bbox_max[2]] {
                            let v = p + rotation * axis([x, y, z]);
                            lo = lo.min(v);
                            hi = hi.max(v);
                        }
                    }
                }
                lo.x <= render_half
                    && hi.x >= -render_half
                    && lo.z <= render_half
                    && hi.z >= -render_half
            });
        if !overlaps {
            continue;
        }
        let (file, validation) = if let Some(decoded) = building_models.get(&w.model) {
            decoded.clone()
        } else {
            let stem = w
                .model
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("building")
                .split('.')
                .next()
                .unwrap_or("building");
            let file = identity.static_asset_key("buildings", building_models.len(), stem);
            let decoded = crate::decode_static_model(chain, &w.model)?;
            let validation = decoded.metadata.clone();
            models.insert(file.clone(), Arc::new(decoded));
            building_models.insert(w.model.clone(), (file.clone(), validation.clone()));
            (file, validation)
        };
        let environment_model = environment
            .wmo_models
            .iter()
            .position(|model| model.source_path.eq_ignore_ascii_case(&w.model));
        let mut fresh_environment_model = environment_model
            .is_none()
            .then(|| environment_extract::model(&w.model, &root_bytes, &root));
        let stem = w.model.trim_end_matches(".wmo").trim_end_matches(".WMO");
        let room_placement = rooms::Placement {
            source: &w.model,
            unique_id: w.unique_id,
            wmo_id: benilla_formats::wmo_root_id(&root_bytes),
            name_set: w.name_set,
            position: p,
            rotation,
        };
        for group in 0..root.group_count() {
            let bytes = chain.read(&format!("{stem}_{group:03}.wmo"))?;
            if let Some(model) = fresh_environment_model.as_mut() {
                environment_extract::group(model, group, &bytes);
            }
            if let Some(room) = room_placement.group(group, &bytes, &root) {
                wmo_rooms.push(room);
            }
            if let Some(liquid) = benilla_formats::wmo_group_liquid_mesh(&bytes) {
                source_liquids.push((liquid, p, rotation));
            }
        }
        let environment_model = if let Some(index) = environment_model {
            index
        } else {
            let mut model = fresh_environment_model.expect("new WMO environment");
            environment_extract::finish_model(&mut model);
            let index = environment.wmo_models.len();
            environment.wmo_models.push(model);
            index
        };
        environment.wmo_placements.push(WmoPlacement {
            id: PlacementId(u64::from(w.unique_id)),
            model: environment_model as u32,
            name_set: w.name_set,
            transform: environment_extract::source_transform(w.position, w.rotation, 1.),
        });
        let physical = building_collision(chain, &w.model, false)?;
        let physical_positions: Vec<_> = physical
            .positions
            .iter()
            .map(|&v| p + rotation * axis(v))
            .collect();
        for (center_xz, half_xz) in
            projected_walls(&physical_positions, &physical.indices, play_half, |x, z| {
                heights[(z + play_half) as usize * grid_side + (x + play_half) as usize]
            })
        {
            blockers.push(json!({"center":center_xz,"half_size":half_xz,
                "source":w.model,"unique_id":w.unique_id,"kind":"wmo",
                "method":"one-yard occupied cells from original wall triangles intersecting the ground-relative body slab; horizontal floors excluded",
                "walk_height_band":[0.35,WALK_HIGH]}));
        }
        let hull = building_collision(chain, &w.model, true)?;
        let positions: Vec<_> = hull
            .positions
            .iter()
            .map(|&v| (p + rotation * axis(v)).to_array())
            .collect();
        ensure!(
            positions.iter().flatten().all(|v| v.is_finite()),
            "nonfinite building collision"
        );
        if camera_bounds(positions.iter().map(|p| Vec3::from(*p))) {
            building_triangles += hull.indices.len() / 3;
            static_meshes.push(json!({"source":w.model,"unique_id":w.unique_id,"kind":"wmo","purpose":"camera collision; separate physical hull projects outdoor walking blockers","filter":"MOPY NOCAMCOLLIDE skipped; DETAIL overhangs retained","positions":positions,"indices":hull.indices}));
        }
        instances.push(json!({"asset_key":file,"source":w.model,"unique_id":w.unique_id,"kind":"wmo","position":p.to_array(),"rotation":rotation.to_array(),"scale":1.,"source_euler_degrees":w.rotation,"doodad_set":w.doodad_set,"validation":validation}));
        building_instances += 1;
    }
    progress(RegionLoadProgress {
        stage: "terrain_buildings",
        completed: wmos.len(),
        total: wmos.len(),
    });
    // Empty liquid sets previously deferred the required catalog read until metadata.
    let lights = if source_liquids.is_empty() {
        None
    } else {
        Some(benilla_formats::LightCatalog::load(chain)?)
    };
    let liquid_info = if let Some(lights) = &lights {
        liquids::append(
            chain,
            identity,
            lights,
            &source_liquids,
            &mut models,
            &mut instances,
        )?
    } else {
        json!([])
    };
    progress(RegionLoadProgress {
        stage: "terrain_metadata",
        completed: 0,
        total: 1,
    });
    ensure!(
        !instances.is_empty(),
        "real region needs at least one actual static prop"
    );
    // The original encounter spawn is the origin. Verify its actual support
    // and a clear one-yard start margin against every imported blocker.
    let clear_start = |p: [f32; 2]| {
        ground_at(p[0], p[1]).is_some()
            && blockers.iter().all(|b| {
                let c = b["center"].as_array().unwrap();
                let h = b["half_size"].as_array().unwrap();
                (p[0] - c[0].as_f64().unwrap() as f32).abs() > h[0].as_f64().unwrap() as f32 + 1.
                    || (p[1] - c[1].as_f64().unwrap() as f32).abs()
                        > h[1].as_f64().unwrap() as f32 + 1.
            })
    };
    let mut start = [0.0f32, 0.0];
    if !clear_start(start) {
        // A decoration can overlap the source spawn under the conservative 2D adapter.
        // Move only to nearby original ground, retaining both source spawn and obstacle.
        let mut candidates: Vec<_> = (-24..=24)
            .flat_map(|z| (-24..=24).map(move |x| [x as f32 * 0.5, z as f32 * 0.5]))
            .filter(|p| p[0] * p[0] + p[1] * p[1] <= 144.)
            .collect();
        candidates
            .sort_by(|a, b| (a[0] * a[0] + a[1] * a[1]).total_cmp(&(b[0] * b[0] + b[1] * b[1])));
        start = candidates
            .into_iter()
            .find(|&p| clear_start(p))
            .context("source encounter spawn has no clear original ground within 12 yards")?;
    }
    let spawn_ground_wow = ground_at(start[0], start[1])
        .context("selected source spawn has no published support floor")?
        + center_z;
    let (ground_positions, ground_indices, ground_source) = match &connected_ground {
        Some(ground) => (
            ground.positions.clone(),
            ground.indices.clone(),
            "exact physical WMO and ADT triangles selected by source-spawn-connected floor samples"
                .to_owned(),
        ),
        None => (
            vertices.iter().map(|v| v.p.to_array()).collect::<Vec<_>>(),
            indices.clone(),
            format!(
                "ADT MCVT fan triangles, holes retained, clipped to {}x{} yards",
                render_half * 2.,
                render_half * 2.
            ),
        ),
    };
    let collision = json!({"schema":1,"coordinate_system":"local XZ ground, +Y up, yards; C(wow-center)=(-dy,dz,-dx)",
        "center_wow":center,
        "ground":{"positions":ground_positions,"indices":ground_indices,"source":ground_source},
        "heightfield":{"min":[-play_half,-play_half],"max":[play_half,play_half],"columns":grid_side,"rows":grid_side,"cell_size":1.0,
            "heights":heights,"order":"rows along +local Z, columns along +local X; null = no terrain; Y relative to center_wow[2]"},
        "static_meshes":static_meshes,"projected_blockers":blockers,
        "limitations":["M2 and WMO walls use one-yard projected wall cells, preserving building courtyards and floor openings.",
            "Indoor source spawns use one connected physical WMO/ADT floor sheet; outdoor spawns retain ADT support. Overlapping storeys do not form a full 3D navigation controller.",
            "Full static hull triangles are retained for future narrow-phase collision; current rules clip hulls to a -0.35..1.9 yard ground-relative walking band."]});
    let source_chunks: Vec<Value> = selected.iter().map(|c| json!({"index_x":c.index_x,"index_y":c.index_y,"northwest_wow":c.positions[0],"area_id":c.area_id,
        "holes":c.holes,"layers":c.layer_textures,"has_alpha":c.alpha_map.is_some(),"has_shadow":c.shadow.is_some()})).collect();
    let validation = json!({"terrain_vertices":vertices.len(),"terrain_triangles":indices.len()/3,"texture_sources":textures.len(),
            "zero_layer_chunks":selected.iter().filter(|c|c.layer_textures.is_empty()).map(|c|json!({"northwest_wow":c.positions.first(),"triangles":c.indices.len()/3})).collect::<Vec<_>>(),
            "zero_layer_material":"pinned benilla-assets/adt.rs pack_layers fallback RGB [107,133,82]; original MCVT geometry unchanged",
            "baked_texture_width":bake_size,"baked_texture_height":bake_size,"uncovered_texture_pixels":uncovered_pixels,
            "outer_uncovered_texture_pixels":outer_uncovered_pixels,"inner_terrain_triangles":inner_indices.len()/3,"surrounding_terrain_triangles":outer_indices.len()/3,
            "heightfield_samples":grid_side*grid_side,"missing_playable_ground_samples":missing_playable_samples,
            "missing_heightfield_samples":missing_sample_positions.len(),"missing_heightfield_positions":missing_sample_positions,
            "ground_y_range":[min_y,max_y],"static_instances":instances.len(),"distinct_static_models":decoded_models.len()+building_models.len(),
            "static_collision_triangles":static_triangles+building_triangles,"wmo_instances":building_instances,"wmo_collision_triangles":building_triangles,"projected_blockers":blockers.len(),"omitted_noncollidable_clutter":omitted_noncollidable});
    let view_contract = json!({"maximum_player_radius":130.0,"maximum_camera_boom":42.0,"haze_start":160.0,"haze_opaque":300.0,"minimum_edge_distance_from_camera":render_half-130.0-42.0,"kind":"Myth outdoor visibility adapter; source ADT surroundings, not recovered original fog"});
    let lights = match lights {
        Some(lights) => lights,
        None => benilla_formats::LightCatalog::load(chain)?,
    };
    let atmosphere = lights.sample_noon(identity.map_id(), center);
    let source_lighting = json!({"source":"MPQ Light.dbc + LightParams.dbc + LightIntBand.dbc + LightFloatBand.dbc via pinned benilla LightCatalog::sample_noon",
        "map_id":identity.map_id(),"position_wow":center,"minute_of_day":720,"weather":"clear",
        "fog_end":atmosphere.fog_end,"fog_start_fraction":atmosphere.fog_start_frac,"fog_color":atmosphere.fog_color,
        "sun_diffuse":atmosphere.sun_diffuse,"sun_color":atmosphere.sun_color,"ambient":atmosphere.ambient,
        "sky":atmosphere.sky,"glow":atmosphere.glow,"cloud_density":atmosphere.cloud_density,
        "color_space":"source sRGB 0..1","qualification":"Source point sample at fixed noon, not full weather/time/area-blended original renderer."});
    let terrain_surroundings = json!([{"asset_key":surroundings_key,"inner_half_size":play_half,"outer_half_size":render_half}]);
    let metadata = json!({"name":identity.title(),"asset_key":terrain_key,"terrain_source":if connected_ground.is_some(){"adt_wmo"}else if missing_sample_positions.is_empty(){"adt"}else{"adt_sparse"},
        "walk_surface_selection":connected_ground.as_ref().map(|ground| &ground.source),
        "region_id":identity.key(),"map_id":identity.map_id(),"area_id":identity.area_id(),
        "map_directory":identity.map_directory(),"heading":identity.heading(),"loading_texture":identity.loading_texture(),
        "source_lighting":source_lighting,
        "terrain_surroundings":terrain_surroundings,
        "collision_source":"source ADT/M2/WMO, decoded in memory",
        "center_wow":center,"coordinate_transform":"local=(-wowY+centerY,wowZ-centerZ,-wowX+centerX)","unit":"yard",
        "half_size":play_half,"render_half_size":render_half,"start_local":start,
        "spawn_adapter":{"original_local":[0.,0.],"actual_local":start,"adjusted":start!=[0.,0.],"policy":"nearest original clear ground within 12 yards only when conservative collision overlaps source spawn"},
        "view_contract":view_contract,
        "original_spawn_wow":center,"spawn_ground_wow_z":spawn_ground_wow,
        "source_encounter":identity.source_record(),
        "gameplay_bounds":{"shape":"circle","origin":[0.0,0.0],"radius":identity.battlefield_radius(),"boundary_buffer":10.0,"reentry_buffer":6.0,"source":"original movement code: distance > radius+10 projects to radius+6"},
        "playable_bounds":{"min":[-play_half,-play_half],"max":[play_half,play_half]},
        "adts":adts,"chunks":source_chunks,"textures":texture_details,"instances":instances,"obstacles":blockers,"liquids":liquid_info,"wmo_rooms":wmo_rooms,
        "validation":validation,
        "limitations":collision["limitations"],
        "rendering_limits":[
            "MCLY/MCAL/MCSH composited to two CPU RGBA atlases; source sheen-mask specular is not reproduced.",
            "Source liquid wet cells render with a static material adapter; animated ripples and liquid gameplay are not implemented. Terrain detail-doodad scatter is not rendered.",
            "M2 props without collision hulls remain omitted, matching the established outdoor region subset.",
            "WMO root/group geometry, separate camera/physical hulls and liquids are decoded. ADT placement internal doodad sets and portal visibility remain pending; placement doodad_set is retained."]});
    progress(RegionLoadProgress {
        stage: "terrain_metadata",
        completed: 1,
        total: 1,
    });
    Ok(NativeRegion {
        metadata,
        collision,
        models,
        environment: Arc::new(environment),
        lighting_catalog: Arc::new(lights),
    })
}

fn chunk_key(world_x: f32, world_y: f32) -> (i32, i32) {
    (
        (world_y / CHUNK_SIZE).floor() as i32,
        (world_x / CHUNK_SIZE).floor() as i32,
    )
}

fn camera_bounds(points: impl Iterator<Item = Vec3>) -> bool {
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    hi.x >= -CAMERA_HALF && lo.x <= CAMERA_HALF && hi.z >= -CAMERA_HALF && lo.z <= CAMERA_HALF
}

fn terrain_section(source: &[Vertex], rect: [f32; 4]) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for triangle in source.as_chunks::<3>().0 {
        let mut polygon = triangle.to_vec();
        for (axis, sign, limit) in [
            (0, -1., -rect[0]),
            (2, -1., -rect[1]),
            (0, 1., rect[2]),
            (2, 1., rect[3]),
        ] {
            polygon = clip_polygon(&polygon, |v| limit - sign * v.p[axis]);
        }
        for i in 1..polygon.len().saturating_sub(1) {
            let tri = [polygon[0], polygon[i], polygon[i + 1]];
            if (tri[1].p - tri[0].p)
                .cross(tri[2].p - tri[0].p)
                .length_squared()
                < 1.0e-10
            {
                continue;
            }
            let first = vertices.len() as u32;
            vertices.extend(tri);
            indices.extend([first, first + 1, first + 2]);
        }
    }
    (vertices, indices)
}

/// A building is a shell, not one solid box. Rasterize only walls at player height.
fn projected_walls(
    positions: &[Vec3],
    indices: &[u32],
    half: f32,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Vec<([f32; 2], [f32; 2])> {
    let half = half.ceil() as i32;
    let side = (half * 2 + 1) as usize;
    let mut cells = vec![false; side * side];
    for tri in indices.as_chunks::<3>().0 {
        let t = tri.map(|i| positions[i as usize]);
        if (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().y.abs() > 0.65 {
            continue;
        }
        let lo = t.iter().fold(Vec3::splat(f32::INFINITY), |a, p| a.min(*p));
        let hi = t
            .iter()
            .fold(Vec3::splat(f32::NEG_INFINITY), |a, p| a.max(*p));
        for z in (lo.z.floor() as i32).max(-half)..=(hi.z.ceil() as i32).min(half) {
            for x in (lo.x.floor() as i32).max(-half)..=(hi.x.ceil() as i32).min(half) {
                let i = (z + half) as usize * side + (x + half) as usize;
                if cells[i] {
                    continue;
                }
                let Some(h) = ground(x as f32, z as f32) else {
                    continue;
                };
                if hi.y < h + 0.35 || lo.y > h + WALK_HIGH {
                    continue;
                }
                let polygon = t.map(|p| Vertex { p, n: Vec3::Y }).to_vec();
                let polygon = clip_polygon(&polygon, |v| v.p.y - h - 0.35);
                let polygon = clip_polygon(&polygon, |v| h + WALK_HIGH - v.p.y);
                cells[i] = polygon
                    .iter()
                    .zip(polygon.iter().cycle().skip(1))
                    .take(polygon.len())
                    .any(|(a, b)| {
                        let d = glam::Vec2::new(b.p.x - a.p.x, b.p.z - a.p.z);
                        let p = glam::Vec2::new(x as f32 - a.p.x, z as f32 - a.p.z);
                        let t = (p.dot(d) / d.length_squared().max(1e-10)).clamp(0., 1.);
                        (p - d * t).length() < 0.55
                    });
            }
        }
    }
    let mut spans = Vec::new();
    for z in 0..side {
        let mut x = 0;
        while x < side {
            if !cells[z * side + x] {
                x += 1;
                continue;
            }
            let first = x;
            while x < side && cells[z * side + x] {
                x += 1;
            }
            spans.push((
                [
                    (first + x - 1) as f32 * 0.5 - half as f32,
                    z as f32 - half as f32,
                ],
                [(x - first) as f32 * 0.5, 0.5],
            ));
        }
    }
    spans
}

#[cfg(test)]
mod wall_projection_tests {
    use super::*;
    #[test]
    fn horizontal_floor_and_hollow_room_do_not_block_the_spawn() {
        let floor = [
            Vec3::new(-4., 0.1, -4.),
            Vec3::new(4., 0.1, -4.),
            Vec3::new(4., 0.1, 4.),
            Vec3::new(-4., 0.1, 4.),
        ];
        assert!(projected_walls(&floor, &[0, 1, 2, 0, 2, 3], 8., |_, _| Some(0.)).is_empty());
        let wall = [
            Vec3::new(-4., 0., -4.),
            Vec3::new(4., 0., -4.),
            Vec3::new(4., 3., -4.),
            Vec3::new(-4., 3., -4.),
        ];
        let spans = projected_walls(&wall, &[0, 1, 2, 0, 2, 3], 8., |_, _| Some(0.));
        assert!(!spans.is_empty());
        assert!(spans
            .iter()
            .all(|(c, h)| c[0].abs() > h[0] + 1. || c[1].abs() > h[1] + 1.));
        assert!(spans
            .iter()
            .any(|(c, h)| c[0].abs() <= h[0] && (-4. - c[1]).abs() <= h[1]));
    }
}

fn building_collision(chain: &mut Chain, path: &str, camera: bool) -> Result<CollisionMesh> {
    let path = path.to_ascii_lowercase();
    let root = parse_wmo_root(&chain.read(&path)?)?;
    let stem = path.strip_suffix(".wmo").context("WMO suffix missing")?;
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    for group in 0..root.group_count() {
        let bytes = chain.read(&format!("{stem}_{group:03}.wmo"))?;
        if camera {
            accumulate_wmo_group_camera_collision(&bytes, &mut positions, &mut indices);
        } else {
            accumulate_wmo_group_collision(&bytes, &mut positions, &mut indices);
        }
    }
    Ok(CollisionMesh { positions, indices })
}

fn axis(p: [f32; 3]) -> Vec3 {
    Vec3::new(-p[1], p[2], -p[0])
}
fn local(p: [f32; 3], center: [f32; 3]) -> Vec3 {
    axis([p[0] - center[0], p[1] - center[1], p[2] - center[2]])
}

// Same createPlacementMatrix and basis conjugation as the community adapter's
// benilla-assets/src/coords.rs, without importing its Bevy/render dependencies.
fn placement_rotation(r: [f32; 3]) -> Quat {
    use std::f32::consts::{FRAC_PI_2, PI};
    let q = Quat::from_rotation_x(FRAC_PI_2)
        * Quat::from_rotation_y(r[1].to_radians() - PI)
        * Quat::from_rotation_z(-r[0].to_radians())
        * Quat::from_rotation_x(r[2].to_radians() - FRAC_PI_2);
    let basis = Quat::from_mat3(&Mat3::from_cols(
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ));
    (basis * q * basis.inverse()).normalize()
}

fn chunk_overlaps(c: &ChunkMesh, center: [f32; 3], half: f32) -> bool {
    let p = c.positions[0];
    p[0] >= center[0] - half
        && p[0] - CHUNK_SIZE <= center[0] + half
        && p[1] >= center[1] - half
        && p[1] - CHUNK_SIZE <= center[1] + half
}

fn chunk_uv(c: &ChunkMesh, wx: f32, wy: f32) -> Option<[f32; 2]> {
    let p = c.positions.first()?;
    let u = (p[1] - wy) / CHUNK_SIZE;
    let v = (p[0] - wx) / CHUNK_SIZE;
    (u >= -1.0e-5 && v >= -1.0e-5 && u <= 1.0 + 1.0e-5 && v <= 1.0 + 1.0e-5)
        .then_some([u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)])
}

fn height_at(chunks: &[ChunkMesh], wx: f32, wy: f32) -> Option<f32> {
    for c in chunks {
        if chunk_uv(c, wx, wy).is_none() {
            continue;
        }
        if let Some(h) = c.height_at([wx, wy, 0.0]) {
            return Some(h);
        }
        // Exact seam coordinates can acquire a negative 1e-7 barycentric weight
        // from the snapped source lattice. Only existing indexed triangles count.
        for t in c.indices.as_chunks::<3>().0 {
            let a = c.positions[t[0] as usize];
            let b = c.positions[t[1] as usize];
            let d = c.positions[t[2] as usize];
            let den = (b[1] - d[1]) * (a[0] - d[0]) + (d[0] - b[0]) * (a[1] - d[1]);
            if den.abs() < 1.0e-9 {
                continue;
            }
            let u = ((b[1] - d[1]) * (wx - d[0]) + (d[0] - b[0]) * (wy - d[1])) / den;
            let v = ((d[1] - a[1]) * (wx - d[0]) + (a[0] - d[0]) * (wy - d[1])) / den;
            let w = 1.0 - u - v;
            if u >= -1.0e-4 && v >= -1.0e-4 && w >= -1.0e-4 {
                return Some(u * a[2] + v * b[2] + w * d[2]);
            }
        }
    }
    None
}

fn ground_local(chunks: &[ChunkMesh], center: [f32; 3], x: f32, z: f32) -> Option<f32> {
    height_at(chunks, center[0] - z, center[1] - x).map(|h| h - center[2])
}

fn clip_polygon(input: &[Vertex], distance: impl Fn(Vertex) -> f32) -> Vec<Vertex> {
    let mut result = Vec::new();
    if input.is_empty() {
        return result;
    }
    let mut previous = *input.last().unwrap();
    let mut pd = distance(previous);
    for &current in input {
        let cd = distance(current);
        if (pd >= 0.0) != (cd >= 0.0) {
            let t = (pd / (pd - cd)).clamp(0.0, 1.0);
            result.push(Vertex {
                p: previous.p.lerp(current.p, t),
                n: previous.n.lerp(current.n, t).normalize_or_zero(),
            });
        }
        if cd >= 0.0 {
            result.push(current);
        }
        previous = current;
        pd = cd;
    }
    result
}

struct PreparedChunk<'a> {
    northwest: [f32; 2],
    layers: Vec<&'a Texture>,
    alpha: Option<&'a [u8]>,
    shadow: Option<&'a [u8]>,
}
impl PreparedChunk<'_> {
    fn uv(&self, wx: f32, wy: f32) -> Option<[f32; 2]> {
        let u = (self.northwest[1] - wy) / CHUNK_SIZE;
        let v = (self.northwest[0] - wx) / CHUNK_SIZE;
        (u >= -1.0e-5 && v >= -1.0e-5 && u <= 1.0 + 1.0e-5 && v <= 1.0 + 1.0e-5)
            .then_some([u.clamp(0., 1.), v.clamp(0., 1.)])
    }
    fn pixel(&self, uv: [f32; 2]) -> [u8; 4] {
        // Exact pinned benilla-assets/adt.rs fallback layer: zero-layer chunks
        // still carry authored MCVT triangles. This supplies their material only.
        if self.layers.is_empty() {
            return [107, 133, 82, 255];
        }
        let tiled = [uv[0] * TERRAIN_LAYER_TILES, uv[1] * TERRAIN_LAYER_TILES];
        let layer = |texture: &Texture| {
            sample(
                &texture.pixels,
                texture.width,
                texture.height,
                4,
                tiled,
                true,
            )
        };
        let mut color = layer(self.layers[0]);
        let alpha = self
            .alpha
            .map(|p| sample(p, 64, 64, 4, uv, false))
            .unwrap_or([0.; 4]);
        for (i, texture) in self.layers.iter().enumerate().skip(1) {
            let src = layer(texture);
            let a = alpha[i - 1];
            for channel in 0..3 {
                color[channel] = color[channel] * (1.0 - a) + src[channel] * a;
            }
        }
        let shadow = self
            .shadow
            .map(|p| sample(p, 64, 64, 1, uv, false)[0])
            .unwrap_or(0.);
        [
            (color[0] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
            (color[1] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
            (color[2] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
            255,
        ]
    }
}
struct PreparedTerrain<'a> {
    chunks: Vec<PreparedChunk<'a>>,
    lookup: BTreeMap<(i32, i32), usize>,
    center: [f32; 3],
}
impl<'a> PreparedTerrain<'a> {
    fn new(
        selected: &[&'a ChunkMesh],
        textures: &'a BTreeMap<String, Texture>,
        center: [f32; 3],
    ) -> Result<Self> {
        let mut chunks = Vec::with_capacity(selected.len());
        let mut lookup = BTreeMap::new();
        for (index, chunk) in selected.iter().enumerate() {
            let p = chunk.positions.first().context("empty terrain chunk")?;
            let layers = chunk
                .layer_textures
                .iter()
                .take(4)
                .map(|name| textures.get(name).context("unloaded terrain layer"))
                .collect::<Result<Vec<_>>>()?;
            let alpha = chunk.alpha_map.as_deref();
            let shadow = chunk.shadow.as_deref();
            ensure!(
                alpha.is_none_or(|p| p.len() == 64 * 64 * 4),
                "invalid terrain alpha map"
            );
            ensure!(
                shadow.is_none_or(|p| p.len() == 64 * 64),
                "invalid terrain shadow map"
            );
            lookup.insert(
                chunk_key(p[0] - CHUNK_SIZE * 0.5, p[1] - CHUNK_SIZE * 0.5),
                index,
            );
            chunks.push(PreparedChunk {
                northwest: [p[0], p[1]],
                layers,
                alpha,
                shadow,
            });
        }
        Ok(Self {
            chunks,
            lookup,
            center,
        })
    }
    fn bake_rows(&self, output: &mut [u8], first_row: usize, size: usize, half: f32) -> usize {
        let mut uncovered = 0;
        let spacing = 2.0 * half / size as f32;
        for (offset, row) in output.chunks_exact_mut(size * 4).enumerate() {
            let z = -half + ((first_row + offset) as f32 + 0.5) * spacing;
            let wx = self.center[0] - z;
            let mut last_key = None;
            let mut candidate = None;
            for (col, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = -half + (col as f32 + 0.5) * spacing;
                let wy = self.center[1] - x;
                let key = chunk_key(wx, wy);
                if last_key != Some(key) {
                    last_key = Some(key);
                    candidate = self.lookup.get(&key).copied();
                }
                // Cache only the map lookup, not a fallback chunk: this preserves
                // the legacy seam precedence where source lattice rounding overlaps.
                let found = candidate
                    .and_then(|index| {
                        let chunk = &self.chunks[index];
                        chunk.uv(wx, wy).map(|uv| (chunk, uv))
                    })
                    .or_else(|| {
                        self.chunks
                            .iter()
                            .find_map(|chunk| chunk.uv(wx, wy).map(|uv| (chunk, uv)))
                    });
                let color = if let Some((chunk, uv)) = found {
                    chunk.pixel(uv)
                } else {
                    uncovered += 1;
                    [0, 0, 0, 255]
                };
                pixel.copy_from_slice(&color);
            }
        }
        uncovered
    }
}

fn bake_atlas(
    prepared: &PreparedTerrain<'_>,
    size: u32,
    half: f32,
    stage: &'static str,
    progress: &mut impl FnMut(RegionLoadProgress),
) -> Result<(Vec<u8>, usize)> {
    let size = size as usize;
    let mut rgba = vec![0u8; size * size * 4];
    progress(RegionLoadProgress {
        stage,
        completed: 0,
        total: size,
    });
    #[cfg(not(target_arch = "wasm32"))]
    let parallelism = std::thread::available_parallelism().map_or(1, usize::from);
    // Leave a logical CPU for the responsive loading window; bounded on large hosts.
    #[cfg(not(target_arch = "wasm32"))]
    let workers = parallelism.saturating_sub(1).clamp(1, 8).min(size);
    #[cfg(not(target_arch = "wasm32"))]
    let rows_per_worker = size.div_ceil(workers);
    let row_bytes = size * 4;
    #[cfg(not(target_arch = "wasm32"))]
    let uncovered_pixels = std::thread::scope(|scope| -> Result<usize> {
        let (send, receive) = mpsc::channel::<usize>();
        let mut jobs = Vec::new();
        for (worker, stripe) in rgba.chunks_mut(rows_per_worker * row_bytes).enumerate() {
            let send = send.clone();
            jobs.push(scope.spawn(move || {
                let first_row = worker * rows_per_worker;
                let mut uncovered = 0;
                for (block, pixels) in stripe.chunks_mut(32 * row_bytes).enumerate() {
                    let rows = pixels.len() / row_bytes;
                    uncovered += prepared.bake_rows(pixels, first_row + block * 32, size, half);
                    let _ = send.send(rows);
                }
                uncovered
            }));
        }
        drop(send);
        let mut completed = 0;
        for rows in receive {
            // Each notification represents disjoint, fully written rows, so this
            // stays monotonic even when workers finish blocks out of order.
            completed += rows;
            progress(RegionLoadProgress {
                stage,
                completed,
                total: size,
            });
        }
        let mut uncovered = 0;
        for job in jobs {
            uncovered += job
                .join()
                .map_err(|_| anyhow::anyhow!("terrain atlas worker panicked"))?;
        }
        ensure!(
            completed == size,
            "terrain atlas worker did not finish every row"
        );
        Ok(uncovered)
    })?;
    #[cfg(target_arch = "wasm32")]
    let uncovered_pixels = {
        // Browser builds share the exact per-row compositor, but cannot spawn
        // OS threads. Blocks preserve the same monotonic completed-row reports.
        let mut uncovered = 0;
        let mut completed = 0;
        for (block, pixels) in rgba.chunks_mut(32 * row_bytes).enumerate() {
            let rows = pixels.len() / row_bytes;
            uncovered += prepared.bake_rows(pixels, block * 32, size, half);
            completed += rows;
            progress(RegionLoadProgress {
                stage,
                completed,
                total: size,
            });
        }
        ensure!(completed == size, "terrain atlas did not finish every row");
        uncovered
    };
    // Sparse battleground WDTs legitimately have no ADT outside their authored map.
    // Those texels are never used by geometry; retain the count for validation.
    Ok((rgba, uncovered_pixels))
}

fn sample(
    pixels: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    uv: [f32; 2],
    wrap: bool,
) -> [f32; 4] {
    let x = uv[0] * width as f32 - 0.5;
    let y = uv[1] * height as f32 - 0.5;
    let floor_x = x.floor();
    let floor_y = y.floor();
    let ix = floor_x as i32;
    let iy = floor_y as i32;
    let tx = x - floor_x;
    let ty = y - floor_y;
    let coordinate = |v: i32, size: usize| {
        if wrap {
            v.rem_euclid(size as i32) as usize
        } else {
            v.clamp(0, size as i32 - 1) as usize
        }
    };
    let x0 = coordinate(ix, width);
    let x1 = coordinate(ix + 1, width);
    let y0 = coordinate(iy, height) * width;
    let y1 = coordinate(iy + 1, height) * width;
    let offsets = [
        (y0 + x0) * channels,
        (y0 + x1) * channels,
        (y1 + x0) * channels,
        (y1 + x1) * channels,
    ];
    std::array::from_fn(|c| {
        let fetch = |i: usize| {
            if c < channels {
                pixels[offsets[i] + c] as f32
            } else {
                255.
            }
        };
        let a = fetch(0) * (1.0 - tx) + fetch(1) * tx;
        let b = fetch(2) * (1.0 - tx) + fetch(3) * tx;
        (a * (1.0 - ty) + b * ty) / 255.0
    })
}

#[cfg(test)]
fn sample_reference(
    pixels: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    uv: [f32; 2],
    wrap: bool,
) -> [f32; 4] {
    let x = uv[0] * width as f32 - 0.5;
    let y = uv[1] * height as f32 - 0.5;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let tx = x - x.floor();
    let ty = y - y.floor();
    let fetch = |x: i32, y: i32, c: usize| {
        if c >= channels {
            return 255.0;
        }
        let x = if wrap {
            x.rem_euclid(width as i32)
        } else {
            x.clamp(0, width as i32 - 1)
        } as usize;
        let y = if wrap {
            y.rem_euclid(height as i32)
        } else {
            y.clamp(0, height as i32 - 1)
        } as usize;
        pixels[(y * width + x) * channels + c] as f32
    };
    std::array::from_fn(|c| {
        let a = fetch(ix, iy, c) * (1.0 - tx) + fetch(ix + 1, iy, c) * tx;
        let b = fetch(ix, iy + 1, c) * (1.0 - tx) + fetch(ix + 1, iy + 1, c) * tx;
        (a * (1.0 - ty) + b * ty) / 255.0
    })
}

#[cfg(test)]
fn bake_pixel_reference(
    c: &ChunkMesh,
    textures: &BTreeMap<String, Texture>,
    wx: f32,
    wy: f32,
) -> Result<[u8; 4]> {
    let uv = chunk_uv(c, wx, wy).context("pixel off selected chunk")?;
    let tiled = [uv[0] * TERRAIN_LAYER_TILES, uv[1] * TERRAIN_LAYER_TILES];
    let layer = |i: usize| -> Result<[f32; 4]> {
        let name = c
            .layer_textures
            .get(i)
            .or_else(|| c.layer_textures.first())
            .context("terrain chunk has no material layer")?;
        let t = textures.get(name).context("unloaded terrain layer")?;
        Ok(sample_reference(
            &t.pixels, t.width, t.height, 4, tiled, true,
        ))
    };
    let mut color = layer(0)?;
    let alpha = c
        .alpha_map
        .as_ref()
        .map(|p| sample_reference(p, 64, 64, 4, uv, false))
        .unwrap_or([0.0; 4]);
    for i in 1..c.layer_textures.len().min(4) {
        let src = layer(i)?;
        let a = alpha[i - 1];
        for channel in 0..3 {
            color[channel] = color[channel] * (1.0 - a) + src[channel] * a;
        }
    }
    // MCSH carries a monochrome baked shadow mask; leave final direct/ambient
    // lighting to Myth instead of baking community time-of-day lighting twice.
    let shadow = c
        .shadow
        .as_ref()
        .map(|p| sample_reference(p, 64, 64, 1, uv, false)[0])
        .unwrap_or(0.0);
    Ok([
        (color[0] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
        (color[1] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
        (color[2] * (1.0 - 0.28 * shadow) * 255.0).round() as u8,
        255,
    ])
}

fn terrain_model(
    name: &str,
    vertices: &[Vertex],
    indices: &[u32],
    rgba: Vec<u8>,
    bake_size: u32,
    half: f32,
) -> Result<DecodedModel> {
    DecodedModel::static_mesh(
        name,
        vertices.iter().map(|v| v.p.to_array()).collect(),
        vertices.iter().map(|v| v.n.to_array()).collect(),
        vertices
            .iter()
            .map(|v| [(v.p.x + half) / (2. * half), (v.p.z + half) / (2. * half)])
            .collect(),
        indices.to_vec(),
        rgba,
        [bake_size, bake_size],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn region_identity_isolates_tiles_and_publication_keys() {
        let old = region_source_metadata(512.).unwrap();
        let elwynn = region_source_metadata_for(RegionIdentity::Elwynn, 512.).unwrap();
        let duskwood = region_source_metadata_for(RegionIdentity::Duskwood, 512.).unwrap();
        assert_eq!(old, elwynn);
        assert_eq!(elwynn["center_wow"], json!([-9396., -633., 68.]));
        assert_eq!(
            duskwood["center_wow"],
            json!(RegionIdentity::Duskwood.center_wow())
        );
        assert_ne!(elwynn["adts"], duskwood["adts"]);
        for category in ["props", "buildings"] {
            assert_eq!(
                RegionIdentity::Elwynn.static_asset_key(category, 0, "tree"),
                format!("{category}/0-tree")
            );
            assert_ne!(
                RegionIdentity::Elwynn.static_asset_key(category, 0, "tree"),
                RegionIdentity::Duskwood.static_asset_key(category, 0, "tree")
            );
        }
    }

    #[test]
    #[ignore = "requires user-provided MPQs; actual two-map terrain/roster decode and cache-key isolation"]
    fn installed_two_region_sources_are_distinct() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"Data"));
        let out = std::env::var_os("MYTH_REGION_EVIDENCE").map(PathBuf::from);
        if let Some(out) = &out {
            std::fs::create_dir_all(out).unwrap();
        }
        let mut chain = Chain::open(&data).unwrap();
        let mut previous_keys = BTreeSet::new();
        let mut results = Vec::new();
        for identity in [RegionIdentity::Elwynn, RegionIdentity::Duskwood] {
            let mut stage_progress = BTreeMap::new();
            let region = decode_region_for_with_progress(&mut chain, identity, 512., &mut |p| {
                let prev = stage_progress.entry(p.stage).or_insert(0usize);
                assert!(p.completed >= *prev && p.completed <= p.total);
                *prev = p.completed;
            })
            .unwrap();
            let keys: BTreeSet<_> = region.models.keys().cloned().collect();
            assert!(
                previous_keys.is_disjoint(&keys),
                "shared GPU cache would alias two regions"
            );
            previous_keys.extend(keys.iter().cloned());
            assert_eq!(region.metadata["validation"]["uncovered_texture_pixels"], 0);
            assert_eq!(
                region.metadata["validation"]["outer_uncovered_texture_pixels"],
                0
            );
            assert_eq!(
                region.metadata["validation"]["missing_playable_ground_samples"],
                0
            );
            assert_eq!(region.metadata["center_wow"], json!(identity.center_wow()));
            let loading = chain.read(identity.loading_texture()).unwrap();
            let loading = benilla_blp::decode(&loading).unwrap();
            assert!(!loading.mips.is_empty());
            let mut terrain_pixels = Vec::new();
            for suffix in ["", "-surroundings"] {
                let model = &region.models[&format!("terrain/{}{suffix}", identity.key())];
                let texture = model.textures.values().next().unwrap();
                assert_eq!([texture.width, texture.height], [4096, 4096]);
                terrain_pixels.push(texture.mips[0].len());
                if let Some(out) = &out {
                    image::save_buffer(
                        out.join(format!("{}-atlas{suffix}.png", identity.key())),
                        &texture.mips[0],
                        texture.width,
                        texture.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
            results.push(json!({"region":identity.key(),"center_wow":region.metadata["center_wow"],"adts":region.metadata["adts"],
                "source_lighting":region.metadata["source_lighting"],"validation":region.metadata["validation"],"phase_ms":region.metadata["decode_timings_ms"],"model_keys":keys,
                "loading_texture":identity.loading_texture(),"loading_dimensions":[loading.mips[0].width,loading.mips[0].height],
                "atlas_byte_lengths":terrain_pixels,"completed_stages":stage_progress}));
        }
        let roles: Vec<_> = crate::model::DUSKWOOD_BOSS_DISPLAYS
            .iter()
            .chain(crate::model::DUSKWOOD_ENEMY_DISPLAYS.iter())
            .map(|x| x.0)
            .collect();
        let actors = crate::decode_selected_models(&mut chain, Some(&roles)).unwrap();
        assert_eq!(actors.len(), 17);
        for (name, _, display, scale) in crate::model::DUSKWOOD_BOSS_DISPLAYS
            .iter()
            .chain(crate::model::DUSKWOOD_ENEMY_DISPLAYS.iter())
        {
            let actor = &actors[*name];
            assert_eq!(actor.metadata["display_id"], *display);
            assert_eq!(actor.metadata["world_scale"], json!(*scale));
            assert!(!actor.meshes.is_empty());
        }
        let result = json!({"regions":results,"duskwood_actor_roles":roles,"duskwood_actors":actors.iter().map(|(key,model)|(key,model.metadata.clone())).collect::<BTreeMap<_,_>>(),
            "source":data,"qualification":"Actual MPQ CPU decoding; no GPU upload or native-window acceptance implied. All region publication keys are disjoint."});
        if let Some(out) = out {
            std::fs::write(
                out.join("regions.json"),
                serde_json::to_vec_pretty(&result).unwrap(),
            )
            .unwrap();
        }
        println!(
            "two_region_validation={}",
            json!({"regions":result["regions"],"duskwood_actors":actors.len()})
        );
    }

    #[test]
    #[ignore = "requires local source MPQ; decodes Duskwood cocoon and shield spirits"]
    fn installed_duskwood_summon_dependencies() {
        let mut chain = Chain::open(std::path::Path::new(r"Data")).unwrap();
        let voices = benilla_formats::load_creature_voice_catalog(&mut chain).unwrap();
        let catalog = benilla_formats::load_creature_catalog(&mut chain).unwrap();
        for display in [16213, 1825] {
            let source = &catalog.model(display).unwrap().model_path;
            let m2 = source
                .trim_end_matches(".mdx")
                .trim_end_matches(".MDX")
                .to_owned()
                + ".m2";
            println!(
                "summon_source_lookup={}",
                json!({"display":display,"dbc_path":source,"dbc_path_present":chain.contains(source),"m2_path":m2,"m2_present":chain.contains(&m2),"lowercase_present":chain.contains(&m2.to_ascii_lowercase())})
            );
        }
        let models =
            crate::decode_selected_models(&mut chain, Some(&["enemy_9607", "enemy_9609"])).unwrap();
        assert_eq!(models.len(), 2);
        for (role, entry, display, scale) in [
            ("enemy_9607", 9607, 16213, 1.0),
            ("enemy_9609", 9609, 1825, 1.2),
        ] {
            let model = &models[role];
            assert_eq!(model.metadata["original_enemy_id"], entry);
            assert_eq!(model.metadata["display_id"], display);
            assert_eq!(model.metadata["world_scale"], json!(scale as f32));
            assert!(!model.meshes.is_empty());
            assert!(model.meshes.iter().all(|mesh| !mesh.welded_billboard));
            if entry == 9609 {
                assert_ne!(model.metadata["source_missing"], true);
                assert!(!model.clips.is_empty());
            }
            let billboard_cards: Vec<_> = model
                .meshes
                .iter()
                .filter_map(|mesh| {
                    mesh.billboard
                        .as_ref()
                        .map(|b| json!({"bone":b.bone,"kind":format!("{:?}",b.kind)}))
                })
                .collect();
            let voice = voices.for_display(display);
            println!(
                "duskwood_summon={}",
                json!({"role":role,"metadata":model.metadata,"billboard_cards":billboard_cards,"voice":voice.map(|v|json!({"aggro":v.aggro,"death":v.death}))})
            );
        }
    }

    #[test]
    #[ignore = "requires local source MPQ; audits source billboard dependencies before actor conversion"]
    fn installed_duskwood_billboard_dependencies() {
        let mut chain = Chain::open(std::path::Path::new(r"Data")).unwrap();
        let catalog = benilla_formats::load_creature_catalog(&mut chain).unwrap();
        for (name, _, display, _) in crate::DUSKWOOD_BOSS_DISPLAYS
            .iter()
            .chain(crate::DUSKWOOD_ENEMY_DISPLAYS.iter())
        {
            let model = catalog.model(*display).unwrap();
            let path = model
                .model_path
                .trim_end_matches(".mdx")
                .trim_end_matches(".MDX")
                .to_owned()
                + ".m2";
            let bytes = chain.read(&path).unwrap();
            let skeleton = benilla_formats::parse_m2_skeleton(&bytes).unwrap();
            let billboard_bones: Vec<_> = skeleton
                .bones
                .iter()
                .enumerate()
                .filter_map(|(i, b)| b.billboard.map(|kind| (i, format!("{kind:?}"))))
                .collect();
            if billboard_bones.is_empty() {
                continue;
            }
            let meshes = benilla_formats::load_m2_mesh_skinned(
                &mut chain,
                &model.model_path,
                &model.textures,
            )
            .unwrap();
            let batches:Vec<_> = meshes.iter().map(|m|json!({"texture":m.texture,"billboard":format!("{:?}",m.billboard),"welded":m.welded_billboard,"vertices":m.positions.len(),"joint_ids":m.joints.iter().zip(&m.weights).flat_map(|(j,w)|j.iter().zip(w).filter_map(|(j,w)|(*w>0.).then_some(*j))).collect::<BTreeSet<_>>()})).collect();
            println!(
                "billboard_audit={}",
                json!({"role":name,"source":model.model_path,"bones":billboard_bones,"batches":batches})
            );
        }
    }

    #[test]
    fn bilinear_address_reuse_preserves_source_arithmetic() {
        for (width, height, channels) in [(4, 8, 4), (7, 5, 4), (64, 64, 1)] {
            let pixels: Vec<_> = (0..width * height * channels)
                .map(|i| ((i * 71 + i / 3) % 256) as u8)
                .collect();
            for wrap in [false, true] {
                for n in 0..4096 {
                    let uv = [
                        (n as f32 * 0.00317) - 2.,
                        ((n * 13 % 1021) as f32 * 0.00631) - 1.,
                    ];
                    let expected = sample_reference(&pixels, width, height, channels, uv, wrap);
                    let actual = sample(&pixels, width, height, channels, uv, wrap);
                    assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
                }
            }
        }
    }

    fn atlas_reference(
        selected: &[&ChunkMesh],
        textures: &BTreeMap<String, Texture>,
        size: u32,
        half: f32,
    ) -> Vec<u8> {
        let lookup: BTreeMap<_, _> = selected
            .iter()
            .map(|chunk| {
                let p = chunk.positions[0];
                (
                    chunk_key(p[0] - CHUNK_SIZE * 0.5, p[1] - CHUNK_SIZE * 0.5),
                    *chunk,
                )
            })
            .collect();
        let mut rgba = vec![0; size as usize * size as usize * 4];
        for row in 0..size {
            for col in 0..size {
                let x = -half + (col as f32 + 0.5) * (2. * half / size as f32);
                let z = -half + (row as f32 + 0.5) * (2. * half / size as f32);
                let wx = CENTER_X - z;
                let wy = CENTER_Y - x;
                let chunk = lookup
                    .get(&chunk_key(wx, wy))
                    .copied()
                    .filter(|c| chunk_uv(c, wx, wy).is_some())
                    .or_else(|| {
                        selected
                            .iter()
                            .copied()
                            .find(|c| chunk_uv(c, wx, wy).is_some())
                    })
                    .expect("actual source terrain gap");
                let color = bake_pixel_reference(chunk, textures, wx, wy).unwrap();
                let p = (row as usize * size as usize + col as usize) * 4;
                rgba[p..p + 4].copy_from_slice(&color);
            }
        }
        rgba
    }

    #[test]
    #[ignore = "requires installed MPQs; full 4096px legacy/optimized byte comparison and phase timings"]
    fn installed_atlas_cpu_optimization_exact() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"Data"));
        let out = std::env::var_os("MYTH_ATLAS_EVIDENCE").map(PathBuf::from);
        if let Some(out) = &out {
            std::fs::create_dir_all(out).unwrap();
        }
        let mut chain = Chain::open(&data).unwrap();
        let source = region_source_metadata(512.).unwrap();
        let mut chunks = Vec::new();
        for path in source["adts"].as_array().unwrap() {
            chunks.extend(
                adt_to_tile_mesh(&chain.read(path.as_str().unwrap()).unwrap())
                    .unwrap()
                    .chunks,
            );
        }
        let selected: Vec<_> = chunks
            .iter()
            .filter(|c| chunk_overlaps(c, RegionIdentity::Elwynn.center_wow(), 512.))
            .collect();
        let names: BTreeSet<_> = selected
            .iter()
            .flat_map(|c| c.layer_textures.iter().cloned())
            .collect();
        let mut textures = BTreeMap::new();
        for name in names {
            let specular = format!(
                "{}_s.blp",
                name.trim_end_matches(".blp").trim_end_matches(".BLP")
            );
            let source = if chain.contains(&specular) {
                &specular
            } else {
                &name
            };
            let decoded = benilla_blp::decode(&chain.read(source).unwrap()).unwrap();
            let mip = &decoded.mips[0];
            textures.insert(
                name,
                Texture {
                    width: mip.width as usize,
                    height: mip.height as usize,
                    pixels: mip.rgba.clone(),
                },
            );
        }
        let prepared =
            PreparedTerrain::new(&selected, &textures, RegionIdentity::Elwynn.center_wow())
                .unwrap();
        let mut results = Vec::new();
        for (label, half) in [("near", 140.), ("far", 512.)] {
            let begin = Instant::now();
            let reference = atlas_reference(&selected, &textures, 4096, half);
            let reference_seconds = begin.elapsed().as_secs_f64();
            let begin = Instant::now();
            let mut updates = Vec::new();
            let (optimized, uncovered) =
                bake_atlas(&prepared, 4096, half, "test_atlas", &mut |p| {
                    updates.push(p)
                })
                .unwrap();
            let optimized_seconds = begin.elapsed().as_secs_f64();
            let differences = reference
                .iter()
                .zip(&optimized)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differences, 0, "{label} atlas output changed");
            assert_eq!(uncovered, 0);
            assert_eq!(updates.first().unwrap().completed, 0);
            assert_eq!(updates.last().unwrap().completed, 4096);
            assert!(updates
                .windows(2)
                .all(|pair| pair[0].completed < pair[1].completed));
            if let Some(out) = &out {
                for (version, pixels) in [("reference", &reference), ("optimized", &optimized)] {
                    image::save_buffer(
                        out.join(format!("atlas-{label}-{version}.png")),
                        pixels,
                        4096,
                        4096,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
            let result = json!({"name":label,"resolution":[4096,4096],"reference_seconds":reference_seconds,
                "optimized_seconds":optimized_seconds,"speedup":reference_seconds/optimized_seconds,
                "compared_bytes":reference.len(),"different_bytes":differences,"progress_updates":updates.len(),
                "source":"same MPQ ADT/MCLY/MCAL/MCSH and BLP inputs; legacy f32 sampling/mixing preserved"});
            println!("atlas_optimization={result}");
            results.push(result);
        }
        let region_begin = Instant::now();
        let region = decode_region_with_progress(&mut chain, 512., &mut |_| {}).unwrap();
        let result = json!({"atlases":results,"region_seconds":region_begin.elapsed().as_secs_f64(),
            "phase_ms":region.metadata["decode_timings_ms"],"source":data,"logical_cpus":std::thread::available_parallelism().unwrap().get(),
            "validation":region.metadata["validation"],"qualification":"CPU release benchmark; no GPU upload or first-window time"});
        println!("region_optimization={result}");
        if let Some(out) = out {
            std::fs::write(
                out.join("terrain-optimization.json"),
                serde_json::to_vec_pretty(&result).unwrap(),
            )
            .unwrap();
        }
    }
}
