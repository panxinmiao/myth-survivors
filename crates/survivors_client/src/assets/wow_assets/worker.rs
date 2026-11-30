//! Validated CPU package transport. Geometry is binary and bounded per message;
//! source collision JSON is diagnostic input, not a second runtime geometry copy.
use super::*;
#[cfg(target_arch = "wasm32")]
use anyhow::Context;
use menilla_assets::wire;
use serde::{Deserialize, Serialize};

const TRIANGLES_PER_PART: usize = 4096;
const BIN_BYTES_PER_PART: usize = 256 * 1024;
// Fixint bincode uses three u64 scalar fields plus one u64 slice length.
const BINARY_FRAGMENT_BYTES: usize = BIN_BYTES_PER_PART - 4 * 8;

#[derive(Serialize, Deserialize)]
struct Header {
    #[serde(with = "wire::json")]
    manifest: Value,
    ground: Ground,
    region: u8,
    half: f32,
    radius: Option<f32>,
    start: [f32; 2],
    obstacles: Vec<([f32; 2], [f32; 2])>,
    ground_count: usize,
    bin_count: usize,
    gameplay_count: usize,
    camera_count: usize,
    body_count: usize,
    terrain_count: usize,
    surface_required: bool,
    body_geometry_bytes: usize,
}

pub(crate) struct PackagePart {
    data: Part,
}
enum Part {
    Header(Header),
    Ground(usize, Vec<Triangle>),
    Bins(usize, Vec<Vec<usize>>),
    Gameplay(usize, Vec<[[f32; 3]; 3]>),
    Camera(usize, Vec<([Vec3; 3], bool)>),
    BodyGeometryFragment {
        encoded: Arc<Vec<u8>>,
        offset: usize,
        end: usize,
    },
    #[cfg(target_arch = "wasm32")]
    TerrainFragment {
        tile: usize,
        encoded: Arc<Vec<u8>>,
        offset: usize,
        end: usize,
    },
    #[cfg(target_arch = "wasm32")]
    SurfaceFragment {
        encoded: Arc<Vec<u8>>,
        offset: usize,
        end: usize,
    },
    #[cfg(target_arch = "wasm32")]
    Environment(Arc<benilla_formats::environment::RegionEnvironment>),
    #[cfg(target_arch = "wasm32")]
    AtmosphereFragment {
        encoded: Arc<Vec<u8>>,
        offset: usize,
        end: usize,
    },
    #[cfg(target_arch = "wasm32")]
    Lighting(Arc<benilla_formats::LightCatalog>),
    #[cfg(target_arch = "wasm32")]
    NativeEffects(crate::assets::native_effect_assets::Part),
}
impl PackagePart {
    pub(crate) fn encode(self) -> Result<(&'static str, String, Vec<u8>)> {
        Ok(match self.data {
            Part::BodyGeometryFragment {
                encoded,
                offset,
                end,
            } => (
                "package_body_geometry",
                offset.to_string(),
                wire::encode(&(encoded.len(), offset, &encoded[offset..end]))?,
            ),
            #[cfg(target_arch = "wasm32")]
            Part::NativeEffects(part) => part.encode("package_native_effects")?,
            #[cfg(target_arch = "wasm32")]
            Part::TerrainFragment {
                tile,
                encoded,
                offset,
                end,
            } => (
                "package_terrain",
                format!("{tile}:{offset}"),
                wire::encode(&(tile, encoded.len(), offset, &encoded[offset..end]))?,
            ),
            #[cfg(target_arch = "wasm32")]
            Part::AtmosphereFragment {
                encoded,
                offset,
                end,
            } => (
                "package_atmosphere",
                offset.to_string(),
                wire::encode(&(encoded.len(), offset, &encoded[offset..end]))?,
            ),
            #[cfg(target_arch = "wasm32")]
            Part::SurfaceFragment {
                encoded,
                offset,
                end,
            } => (
                "package_surface",
                offset.to_string(),
                wire::encode(&(encoded.len(), offset, &encoded[offset..end]))?,
            ),
            #[cfg(target_arch = "wasm32")]
            Part::Environment(environment) => (
                "package_environment",
                String::new(),
                wire::encode(&(
                    benilla_formats::environment::REGION_ENVIRONMENT_VERSION,
                    environment.as_ref(),
                ))?,
            ),
            #[cfg(target_arch = "wasm32")]
            Part::Lighting(catalog) => (
                "package_lighting",
                String::new(),
                wire::encode(catalog.as_ref())?,
            ),
            Part::Header(header) => ("package_header", String::new(), wire::encode(&header)?),
            Part::Ground(offset, items) => (
                "package_ground",
                offset.to_string(),
                wire::encode(&(offset, items))?,
            ),
            Part::Bins(offset, items) => (
                "package_bins",
                offset.to_string(),
                wire::encode(&(offset, items))?,
            ),
            Part::Gameplay(offset, items) => (
                "package_gameplay",
                offset.to_string(),
                wire::encode(&(offset, items))?,
            ),
            Part::Camera(offset, items) => (
                "package_camera",
                offset.to_string(),
                wire::encode(&(offset, items))?,
            ),
        })
    }
}

impl WowPackage {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn into_worker_parts(
        self,
    ) -> Result<(Vec<PackagePart>, BTreeMap<String, Arc<DecodedModel>>)> {
        // The same parser backs native camera collision, so transfer preserves
        // every source M2/WMO triangle and its order, not projected gameplay boxes.
        let camera = camera_triangles(&self.collision)?;
        let surface_ground = self.surface_ground;
        let mut output = parts(
            self.manifest,
            self.ground,
            self.config,
            camera,
            camera_body_flags(&self.collision)?,
            self.terrain.len(),
            surface_ground.is_some(),
        )?;
        if let Some(data) = surface_ground {
            let encoded = Arc::new(wire::encode(data.as_ref())?);
            for offset in (0..encoded.len()).step_by(BINARY_FRAGMENT_BYTES) {
                output.push(PackagePart {
                    data: Part::SurfaceFragment {
                        end: (offset + BINARY_FRAGMENT_BYTES).min(encoded.len()),
                        encoded: encoded.clone(),
                        offset,
                    },
                });
            }
        }
        for (index, tile) in self.terrain.into_iter().enumerate() {
            let encoded = Arc::new(wire::encode(tile.as_ref())?);
            for offset in (0..encoded.len()).step_by(BINARY_FRAGMENT_BYTES) {
                output.push(PackagePart {
                    data: Part::TerrainFragment {
                        tile: index,
                        end: (offset + BINARY_FRAGMENT_BYTES).min(encoded.len()),
                        encoded: encoded.clone(),
                        offset,
                    },
                });
            }
        }
        let atmosphere = self.atmosphere.context("region atmosphere missing")?;
        let encoded = Arc::new(wire::encode(&(
            menilla_assets::environment::atmosphere_assets::ENVIRONMENT_ASSETS_VERSION,
            atmosphere.as_ref(),
        ))?);
        for offset in (0..encoded.len()).step_by(BINARY_FRAGMENT_BYTES) {
            output.push(PackagePart {
                data: Part::AtmosphereFragment {
                    end: (offset + BINARY_FRAGMENT_BYTES).min(encoded.len()),
                    encoded: encoded.clone(),
                    offset,
                },
            });
        }
        output.push(PackagePart {
            data: Part::Environment(self.environment.context("region environment missing")?),
        });
        output.push(PackagePart {
            data: Part::Lighting(
                self.lighting_catalog
                    .context("region lighting catalog missing")?,
            ),
        });
        output.extend(
            crate::assets::native_effect_assets::parts(&self.native_effects)?
                .into_iter()
                .map(|part| PackagePart {
                    data: Part::NativeEffects(part),
                }),
        );
        Ok((output, self.models))
    }
}

fn parts(
    manifest: Value,
    mut ground: Ground,
    config: Config,
    camera: Vec<[Vec3; 3]>,
    body_flags: Vec<bool>,
    terrain_count: usize,
    surface_required: bool,
) -> Result<Vec<PackagePart>> {
    let body_geometry = Arc::new(wire::encode(config.body_geometry.as_ref())?);
    let ground_triangles = std::mem::take(&mut ground.triangles);
    let bins = std::mem::take(&mut ground.bins);
    let header = Header {
        manifest,
        ground,
        region: config.region_id.raw(),
        half: config.arena_half_size,
        radius: config.battlefield_radius,
        start: [config.start_position.x, config.start_position.z],
        obstacles: config
            .obstacles
            .iter()
            .map(|v| ([v.center.x, v.center.z], [v.half_size.x, v.half_size.z]))
            .collect(),
        ground_count: ground_triangles.len(),
        bin_count: bins.len(),
        gameplay_count: config.ground_triangles.len(),
        camera_count: camera.len(),
        body_count: body_flags.iter().filter(|&&body| body).count(),
        terrain_count,
        surface_required,
        body_geometry_bytes: body_geometry.len(),
    };
    let mut result = vec![PackagePart {
        data: Part::Header(header),
    }];
    append_parts(&mut result, ground_triangles, Part::Ground);
    // Spatial bins vary in length (especially indoor WMO floor sheets), so use
    // their actual binary size rather than a fixed number of bins per message.
    let mut batch = Vec::new();
    let mut byte_count = 16;
    let mut offset = 0;
    for bin in bins {
        let bytes = 8 + bin.len() * 8;
        if byte_count + bytes > BIN_BYTES_PER_PART && !batch.is_empty() {
            let length = batch.len();
            result.push(PackagePart {
                data: Part::Bins(offset, std::mem::take(&mut batch)),
            });
            offset += length;
            byte_count = 16;
        }
        byte_count += bytes;
        batch.push(bin);
    }
    if !batch.is_empty() {
        result.push(PackagePart {
            data: Part::Bins(offset, batch),
        });
    }
    append_parts(&mut result, config.ground_triangles, Part::Gameplay);
    append_parts(
        &mut result,
        camera.into_iter().zip(body_flags).collect(),
        Part::Camera,
    );
    for offset in (0..body_geometry.len()).step_by(BINARY_FRAGMENT_BYTES) {
        result.push(PackagePart {
            data: Part::BodyGeometryFragment {
                end: (offset + BINARY_FRAGMENT_BYTES).min(body_geometry.len()),
                encoded: body_geometry.clone(),
                offset,
            },
        });
    }
    Ok(result)
}
fn append_parts<T>(
    output: &mut Vec<PackagePart>,
    values: Vec<T>,
    constructor: impl Fn(usize, Vec<T>) -> Part,
) {
    let mut iter = values.into_iter();
    let mut offset = 0;
    loop {
        let items: Vec<_> = iter.by_ref().take(TRIANGLES_PER_PART).collect();
        if items.is_empty() {
            break;
        }
        let length = items.len();
        output.push(PackagePart {
            data: constructor(offset, items),
        });
        offset += length;
    }
}

struct TerrainAssembly {
    expected_bytes: usize,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct PackageReceiver {
    header: Option<Header>,
    gameplay: Vec<[[f32; 3]; 3]>,
    camera: Vec<[Vec3; 3]>,
    environment: Option<Arc<benilla_formats::environment::RegionEnvironment>>,
    body: Vec<[Vec3; 3]>,
    lighting_catalog: Option<Arc<benilla_formats::LightCatalog>>,
    terrain: Vec<Arc<benilla_formats::source_terrain::TerrainTile>>,
    terrain_pending: Option<TerrainAssembly>,
    atmosphere: Option<Arc<menilla_assets::environment::atmosphere_assets::EnvironmentAssets>>,
    atmosphere_pending: Option<TerrainAssembly>,
    surface_ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    surface_pending: Option<TerrainAssembly>,
    body_geometry_pending: Option<TerrainAssembly>,
    body_geometry: Option<Arc<menilla_movement::BodyGeometry>>,
    prepared_body_world: Option<Arc<menilla_movement::BodyWorld>>,
    #[cfg(target_arch = "wasm32")]
    native_effects: crate::assets::native_effect_assets::Receiver,
}
impl PackageReceiver {
    pub(crate) fn receive(&mut self, kind: &str, bytes: &[u8]) -> Result<()> {
        if kind == "package_header" {
            require(self.header.is_none(), "duplicate worker package header")?;
            let mut header: Header = wire::decode(bytes)?;
            require(
                header.manifest["region"]["loaded"] == true,
                "worker region is incomplete",
            )?;
            require(
                RegionId::from_raw(header.region).is_some(),
                "worker region identity is invalid",
            )?;
            require(
                header.ground.triangles.is_empty() && header.ground.bins.is_empty(),
                "worker geometry must be chunked",
            )?;
            require(
                header.ground_count <= 8_000_000
                    && header.gameplay_count <= 8_000_000
                    && header.camera_count <= 8_000_000
                    && header.body_count <= header.camera_count,
                "worker triangle count exceeds limit",
            )?;
            require(
                header.bin_count <= 1_000_000
                    && header.ground.columns.checked_mul(header.ground.rows)
                        == Some(header.bin_count),
                "worker spatial grid is invalid",
            )?;
            require(
                header.terrain_count <= 256
                    && header.terrain_count
                        == header.manifest["region"]["terrain_tiles"]
                            .as_array()
                            .map_or(0, Vec::len),
                "worker source terrain count is invalid",
            )?;
            header.ground.triangles = Vec::with_capacity(header.ground_count);
            header.ground.bins = Vec::with_capacity(header.bin_count);
            self.gameplay = Vec::with_capacity(header.gameplay_count);
            self.camera = Vec::with_capacity(header.camera_count);
            self.body = Vec::with_capacity(header.body_count);
            self.header = Some(header);
            return Ok(());
        }
        let header = self
            .header
            .as_mut()
            .ok_or_else(|| invalid("worker package header missing"))?;
        match kind {
            "package_body_geometry" => {
                require(
                    bytes.len() <= BIN_BYTES_PER_PART && self.body_geometry.is_none(),
                    "body geometry fragment is too large or already complete",
                )?;
                let (total, offset, data): (usize, usize, Vec<u8>) = wire::decode(bytes)?;
                require(
                    total == header.body_geometry_bytes
                        && total > 0
                        && total <= wire::MAX_PAYLOAD
                        && !data.is_empty(),
                    "invalid body geometry byte count",
                )?;
                if self.body_geometry_pending.is_none() {
                    require(offset == 0, "first body geometry fragment missing")?;
                    self.body_geometry_pending = Some(TerrainAssembly {
                        expected_bytes: total,
                        bytes: Vec::with_capacity(total),
                    });
                }
                let pending = self
                    .body_geometry_pending
                    .as_mut()
                    .expect("body geometry assembly");
                require(
                    pending.expected_bytes == total
                        && offset == pending.bytes.len()
                        && offset
                            .checked_add(data.len())
                            .is_some_and(|end| end <= total),
                    "body geometry fragment duplicate/out of order/too large",
                )?;
                pending.bytes.extend(data);
                if pending.bytes.len() == total {
                    let encoded = self
                        .body_geometry_pending
                        .take()
                        .expect("completed body geometry");
                    let geometry: menilla_movement::BodyGeometry = wire::decode(&encoded.bytes)?;
                    require(
                        geometry.resident,
                        "ready package has incomplete body geometry",
                    )?;
                    let geometry = Arc::new(geometry);
                    let world = {
                        let _timing = crate::presentation::loading_metrics::Stage::new(
                            "body_world_prepare",
                            "",
                        );
                        menilla_movement::BodyWorld::shared(&geometry)?
                    };
                    self.body_geometry = Some(geometry);
                    self.prepared_body_world = Some(world);
                }
            }
            #[cfg(target_arch = "wasm32")]
            "package_native_effects" => self.native_effects.receive(bytes)?,
            "package_terrain" => {
                require(
                    bytes.len() <= BIN_BYTES_PER_PART,
                    "terrain fragment exceeds transfer budget",
                )?;
                let (index, total, offset, data): (usize, usize, usize, Vec<u8>) =
                    wire::decode(bytes)?;
                require(
                    index == self.terrain.len() && index < header.terrain_count,
                    "worker terrain tile is duplicate or out of order",
                )?;
                require(
                    total > 0 && total <= wire::MAX_PAYLOAD && !data.is_empty(),
                    "worker terrain byte count is invalid",
                )?;
                if self.terrain_pending.is_none() {
                    require(offset == 0, "worker terrain first fragment is missing")?;
                    self.terrain_pending = Some(TerrainAssembly {
                        expected_bytes: total,
                        bytes: Vec::with_capacity(total),
                    });
                }
                let pending = self
                    .terrain_pending
                    .as_mut()
                    .expect("created terrain assembly");
                require(
                    pending.expected_bytes == total
                        && offset == pending.bytes.len()
                        && offset
                            .checked_add(data.len())
                            .is_some_and(|end| end <= total),
                    "worker terrain fragment is duplicate, out of order or too large",
                )?;
                pending.bytes.extend_from_slice(&data);
                if pending.bytes.len() == pending.expected_bytes {
                    let pending = self
                        .terrain_pending
                        .take()
                        .expect("completed terrain assembly");
                    let tile: benilla_formats::source_terrain::TerrainTile =
                        wire::decode(&pending.bytes)?;
                    require(tile.validate(), "worker source terrain tile is invalid")?;
                    require(
                        header.manifest["region"]["terrain_tiles"][index]["source_path"].as_str()
                            == Some(tile.source_path.as_str()),
                        "worker terrain source identity differs from header",
                    )?;
                    self.terrain.push(Arc::new(tile));
                }
            }
            "package_atmosphere" => {
                require(self.atmosphere.is_none(), "duplicate worker atmosphere")?;
                require(
                    bytes.len() <= BIN_BYTES_PER_PART,
                    "atmosphere fragment exceeds transfer budget",
                )?;
                let (total, offset, data): (usize, usize, Vec<u8>) = wire::decode(bytes)?;
                require(
                    total > 0 && total <= wire::MAX_PAYLOAD && !data.is_empty(),
                    "worker atmosphere byte count is invalid",
                )?;
                if self.atmosphere_pending.is_none() {
                    require(offset == 0, "worker atmosphere first fragment is missing")?;
                    self.atmosphere_pending = Some(TerrainAssembly {
                        expected_bytes: total,
                        bytes: Vec::with_capacity(total),
                    });
                }
                let pending = self
                    .atmosphere_pending
                    .as_mut()
                    .expect("created atmosphere assembly");
                require(
                    pending.expected_bytes == total
                        && offset == pending.bytes.len()
                        && offset
                            .checked_add(data.len())
                            .is_some_and(|end| end <= total),
                    "worker atmosphere fragment is duplicate, out of order or too large",
                )?;
                pending.bytes.extend_from_slice(&data);
                if pending.bytes.len() == pending.expected_bytes {
                    let pending = self
                        .atmosphere_pending
                        .take()
                        .expect("completed atmosphere assembly");
                    let (version, atmosphere): (
                        u32,
                        menilla_assets::environment::atmosphere_assets::EnvironmentAssets,
                    ) = wire::decode(&pending.bytes)?;
                    require(version == menilla_assets::environment::atmosphere_assets::ENVIRONMENT_ASSETS_VERSION, "worker atmosphere version mismatch")?;
                    atmosphere.validate_transport()?;
                    self.atmosphere = Some(Arc::new(atmosphere));
                }
            }
            "package_surface" => {
                require(
                    header.surface_required && self.surface_ground.is_none(),
                    "unexpected/duplicate source surface data",
                )?;
                require(
                    bytes.len() <= BIN_BYTES_PER_PART,
                    "surface fragment exceeds transfer budget",
                )?;
                let (total, offset, data): (usize, usize, Vec<u8>) = wire::decode(bytes)?;
                require(
                    total > 0 && total <= wire::MAX_PAYLOAD && !data.is_empty(),
                    "invalid surface byte count",
                )?;
                if self.surface_pending.is_none() {
                    require(offset == 0, "first source surface fragment missing")?;
                    self.surface_pending = Some(TerrainAssembly {
                        expected_bytes: total,
                        bytes: Vec::with_capacity(total),
                    });
                }
                let pending = self
                    .surface_pending
                    .as_mut()
                    .expect("source surface assembly");
                require(
                    pending.expected_bytes == total
                        && pending.bytes.len() == offset
                        && offset
                            .checked_add(data.len())
                            .is_some_and(|end| end <= total),
                    "source surface fragment duplicate/out of order/too large",
                )?;
                pending.bytes.extend_from_slice(&data);
                if pending.bytes.len() == total {
                    let pending = self
                        .surface_pending
                        .take()
                        .expect("complete source surface");
                    self.surface_ground = Some(Arc::new(wire::decode(&pending.bytes)?));
                }
            }
            "package_environment" => {
                require(self.environment.is_none(), "duplicate worker environment")?;
                let (version, environment): (u32, benilla_formats::environment::RegionEnvironment) =
                    wire::decode(bytes)?;
                require(
                    version == benilla_formats::environment::REGION_ENVIRONMENT_VERSION,
                    "worker environment version mismatch",
                )?;
                environment.validate_transport()?;
                self.environment = Some(Arc::new(environment));
            }
            "package_lighting" => {
                require(
                    self.lighting_catalog.is_none(),
                    "duplicate worker lighting catalog",
                )?;
                self.lighting_catalog = Some(Arc::new(wire::decode(bytes)?));
            }
            "package_ground" => {
                let (offset, values): (usize, Vec<Triangle>) = wire::decode(bytes)?;
                require(
                    values.iter().all(|v| {
                        v.denominator.is_finite()
                            && v.denominator.abs() > 1e-9
                            && v.p.iter().flatten().all(|v| v.is_finite())
                    }),
                    "worker ground triangle is invalid",
                )?;
                append_checked(
                    &mut header.ground.triangles,
                    offset,
                    values,
                    header.ground_count,
                )?;
            }
            "package_bins" => {
                let (offset, values): (usize, Vec<Vec<usize>>) = wire::decode(bytes)?;
                require(
                    values.iter().flatten().all(|i| *i < header.ground_count),
                    "worker ground bin index is invalid",
                )?;
                append_checked(&mut header.ground.bins, offset, values, header.bin_count)?;
            }
            "package_gameplay" => {
                let (offset, values): (usize, Vec<[[f32; 3]; 3]>) = wire::decode(bytes)?;
                require(
                    values.iter().flatten().flatten().all(|v| v.is_finite()),
                    "worker gameplay triangle is invalid",
                )?;
                append_checked(&mut self.gameplay, offset, values, header.gameplay_count)?;
            }
            "package_camera" => {
                let (offset, values): (usize, Vec<([Vec3; 3], bool)>) = wire::decode(bytes)?;
                require(
                    values
                        .iter()
                        .all(|(tri, _)| tri.iter().all(|p| p.is_finite())),
                    "worker camera triangle is invalid",
                )?;
                append_checked(
                    &mut self.camera,
                    offset,
                    values.iter().map(|(tri, _)| *tri).collect(),
                    header.camera_count,
                )?;
                self.body.extend(
                    values
                        .into_iter()
                        .filter_map(|(tri, body)| body.then_some(tri)),
                );
                require(
                    self.body.len() <= header.body_count,
                    "worker body triangle count exceeds header",
                )?;
            }
            _ => return Err(invalid("unexpected worker package part").into()),
        }
        Ok(())
    }
    fn complete(
        self,
    ) -> Result<(
        Header,
        Config,
        Arc<Vec<[Vec3; 3]>>,
        Arc<Vec<[Vec3; 3]>>,
        Vec<Arc<benilla_formats::source_terrain::TerrainTile>>,
        Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    )> {
        let header = self
            .header
            .ok_or_else(|| invalid("worker package missing"))?;
        require(
            header.ground.triangles.len() == header.ground_count
                && header.ground.bins.len() == header.bin_count
                && self.gameplay.len() == header.gameplay_count
                && self.camera.len() == header.camera_count
                && self.body.len() == header.body_count,
            "worker package geometry is incomplete",
        )?;
        require(
            self.terrain_pending.is_none() && self.terrain.len() == header.terrain_count,
            "worker source terrain is incomplete",
        )?;
        require(
            self.surface_pending.is_none()
                && self.surface_ground.is_some() == header.surface_required,
            "source surface data incomplete",
        )?;
        let region = RegionId::from_raw(header.region)
            .ok_or_else(|| invalid("worker region identity is invalid"))?;
        let config = Config {
            arena_half_size: header.half,
            battlefield_radius: header.radius,
            start_position: CoreVec2::new(header.start[0], header.start[1]),
            obstacles: header
                .obstacles
                .iter()
                .map(|(center, half)| Obstacle {
                    center: CoreVec2::new(center[0], center[1]),
                    half_size: CoreVec2::new(half[0], half[1]),
                })
                .collect(),
            ground_triangles: self.gameplay,
            body_geometry: self
                .body_geometry
                .filter(|_| self.body_geometry_pending.is_none())
                .ok_or_else(|| invalid("worker body geometry incomplete"))?,
            ..Config::for_content(ClassId::Mage, region)
        };
        Ok((
            header,
            config,
            Arc::new(self.camera),
            Arc::new(self.body),
            self.terrain,
            self.surface_ground,
        ))
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn finish(
        mut self,
        models: BTreeMap<String, Arc<DecodedModel>>,
        source: Arc<WowSource>,
    ) -> Result<WowPackage> {
        let environment = Some(
            self.environment
                .take()
                .context("worker environment missing")?,
        );
        require(
            self.atmosphere_pending.is_none(),
            "worker atmosphere is incomplete",
        )?;
        let atmosphere = Some(
            self.atmosphere
                .take()
                .context("worker atmosphere missing")?,
        );
        let lighting_catalog = Some(
            self.lighting_catalog
                .take()
                .context("worker lighting catalog missing")?,
        );
        let native_effects = std::mem::take(&mut self.native_effects).finish()?;
        let prepared_body_world = self
            .prepared_body_world
            .take()
            .context("worker body query index missing")?;
        let (header, config, camera, body, terrain, surface_ground) = self.complete()?;
        Ok(WowPackage {
            manifest: header.manifest,
            // Source JSON is only consumed by native comparison tests. The Web
            // runtime uses exact Ground/config/camera geometry above instead.
            collision: json!({"schema":1,"transport":"validated_binary_geometry"}),
            camera_solids: Some(camera),
            body_solids: Some(body),
            surface_ground,
            source,
            models,
            terrain,
            environment,
            atmosphere,
            native_effects,
            lighting_catalog,
            ground: header.ground,
            config,
            prepared_body_world: Some(prepared_body_world),
            prefabs: Arc::new(Mutex::new(Vec::new())),
            region_ready: true,
        })
    }
}
fn append_checked<T>(
    destination: &mut Vec<T>,
    offset: usize,
    mut values: Vec<T>,
    expected: usize,
) -> Result<()> {
    require(
        offset == destination.len()
            && !values.is_empty()
            && offset
                .checked_add(values.len())
                .is_some_and(|end| end <= expected),
        "worker geometry chunk is duplicate, out of order or too large",
    )?;
    destination.append(&mut values);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Value, Ground, Config, Vec<[Vec3; 3]>) {
        let ground = Ground::from_json(&json!({"positions":[[-4.,-0.0,-4.],[4.,1.,-4.],[4.,2.,4.],[-4.,1.,4.]],"indices":[0,1,2,0,2,3]})).unwrap();
        let mut config = Config {
            ground_triangles: ground.triangles.iter().map(|t| t.p).collect(),
            obstacles: vec![Obstacle {
                center: CoreVec2::new(2., 3.),
                half_size: CoreVec2::new(0.5, 1.25),
            }],
            ..Config::default()
        };
        // Two perpendicular vertical faces plus an overhang; repeating exceeds
        // one message and proves the whole camera hull survives bounded receive.
        let camera = camera_triangles(&json!({"static_meshes":[{"positions":[[0.,0.,0.],[0.,8.,0.],[0.,8.,4.],[4.,8.,4.]],"indices":[0,1,2,1,2,3]}]})).unwrap();
        config.body_geometry = Arc::new(menilla_movement::BodyGeometry {
            meshes: vec![menilla_movement::BodyMesh {
                source_id: 42,
                audience: menilla_movement::BodyAudience::M2,
                shape: menilla_movement::BodyShape::Triangles(Arc::new(
                    camera
                        .iter()
                        .copied()
                        .cycle()
                        .take(10_000)
                        .map(|tri| tri.map(|p| p.to_array()))
                        .collect(),
                )),
            }],
            resident: true,
            ..Default::default()
        });
        (
            json!({"region":{"loaded":true},"source":{"retained":"metadata"}}),
            ground,
            config,
            camera.repeat(5000),
        )
    }
    #[test]
    fn exact_geometry_and_spatial_bins_survive_bounded_binary_parts() {
        let (manifest, ground, config, camera) = fixture();
        let ground_before = wire::encode(&ground).unwrap();
        let gameplay_before = wire::encode(&config.ground_triangles).unwrap();
        let camera_before = wire::encode(&camera).unwrap();
        let body_before = wire::encode(config.body_geometry.as_ref()).unwrap();
        let mut receiver = PackageReceiver::default();
        let mut camera_parts = 0;
        let mut body_parts = 0;
        let flags = (0..camera.len()).map(|i| i % 2 == 0).collect();
        for part in parts(manifest.clone(), ground, config, camera, flags, 0, false).unwrap() {
            let (kind, _, bytes) = part.encode().unwrap();
            assert!(bytes.len() <= BIN_BYTES_PER_PART);
            if kind == "package_camera" {
                camera_parts += 1;
            }
            if kind == "package_body_geometry" {
                body_parts += 1;
            }
            receiver.receive(kind, &bytes).unwrap();
        }
        assert!(camera_parts > 1);
        assert!(body_parts > 1);
        let (header, config, camera, body, terrain, surface_ground) = receiver.complete().unwrap();
        assert!(surface_ground.is_none());
        assert_eq!(body.len() * 2, camera.len());
        assert_eq!(
            body.as_slice(),
            camera
                .iter()
                .step_by(2)
                .copied()
                .collect::<Vec<_>>()
                .as_slice()
        );
        assert!(terrain.is_empty());
        assert_eq!(header.manifest, manifest);
        assert_eq!(wire::encode(&header.ground).unwrap(), ground_before);
        assert_eq!(
            wire::encode(&config.ground_triangles).unwrap(),
            gameplay_before
        );
        assert_eq!(wire::encode(camera.as_ref()).unwrap(), camera_before);
        assert_eq!(
            wire::encode(config.body_geometry.as_ref()).unwrap(),
            body_before
        );
        assert_eq!(config.obstacles[0].center, CoreVec2::new(2., 3.));
    }
    #[test]
    fn missing_duplicate_out_of_order_and_invalid_geometry_are_rejected() {
        let (manifest, ground, config, camera) = fixture();
        let flags = vec![false; camera.len()];
        let encoded: Vec<_> = parts(manifest, ground, config, camera, flags, 0, false)
            .unwrap()
            .into_iter()
            .map(|p| p.encode().unwrap())
            .collect();
        let mut receiver = PackageReceiver::default();
        assert!(receiver.receive(&encoded[1].0, &encoded[1].2).is_err());
        receiver.receive(&encoded[0].0, &encoded[0].2).unwrap();
        assert!(receiver.receive(&encoded[0].0, &encoded[0].2).is_err());
        receiver.receive(&encoded[1].0, &encoded[1].2).unwrap();
        assert!(receiver.receive(&encoded[1].0, &encoded[1].2).is_err());
        let invalid_bin = wire::encode(&(0usize, vec![vec![usize::MAX]])).unwrap();
        assert!(receiver.receive("package_bins", &invalid_bin).is_err());
        let invalid_camera =
            wire::encode(&(0usize, vec![([Vec3::splat(f32::NAN); 3], true)])).unwrap();
        assert!(receiver.receive("package_camera", &invalid_camera).is_err());
        assert!(receiver.complete().is_err());
    }

    #[test]
    fn required_shared_surface_payload_cannot_be_omitted_or_replayed() {
        let (manifest, ground, config, camera) = fixture();
        let flags = vec![false; camera.len()];
        let encoded: Vec<_> = parts(manifest, ground, config, camera, flags, 0, true)
            .unwrap()
            .into_iter()
            .map(|p| p.encode().unwrap())
            .collect();
        let mut receiver = PackageReceiver::default();
        for (kind, _, bytes) in &encoded {
            receiver.receive(kind, bytes).unwrap();
        }
        assert!(receiver.complete().is_err());

        let mut receiver = PackageReceiver::default();
        receiver.receive(&encoded[0].0, &encoded[0].2).unwrap();
        let late = wire::encode(&(4usize, 1usize, vec![1u8])).unwrap();
        assert!(receiver.receive("package_surface", &late).is_err());
        let first = wire::encode(&(4usize, 0usize, vec![1u8])).unwrap();
        receiver.receive("package_surface", &first).unwrap();
        assert!(receiver.receive("package_surface", &first).is_err());
    }
}
