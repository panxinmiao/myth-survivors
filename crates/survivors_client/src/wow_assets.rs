//! Validated local asset package and read-only, exact imported terrain sampling.
//! Converts the imported floor into engine-neutral core terrain for jumping.

use serde_json::Value;
use std::{
    error::Error,
    fs, io,
    path::{Component, Path, PathBuf},
};
use survivors_core::{BossId, Config, Obstacle, Vec2 as CoreVec2};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct WowPackage {
    pub root: PathBuf,
    pub manifest: Value,
    pub ground: Ground,
    pub config: Config,
}

impl WowPackage {
    pub fn load(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let manifest: Value = serde_json::from_slice(&read_bounded(
            &asset_path(&root, "manifest.json")?,
            32 * 1024 * 1024,
        )?)?;
        require(
            manifest["schema_version"].as_u64() == Some(1),
            "unsupported WoW manifest schema",
        )?;
        require(
            manifest["source"]["community_sha"]
                .as_str()
                .is_some_and(|s| s.len() == 40),
            "manifest is missing source revision",
        )?;
        validate_paths(&root, &manifest, None)?;
        let region = &manifest["region"];
        for key in ["glb", "collision", "heightfield"] {
            asset_path(&root, text(&region[key], key)?)?;
        }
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
        let collision: Value = serde_json::from_slice(&read_bounded(
            &asset_path(&root, text(&region["collision"], "collision")?)?,
            128 * 1024 * 1024,
        )?)?;
        require(
            collision["schema"].as_u64() == Some(1),
            "unsupported collision schema",
        )?;
        let ground = Ground::from_json(&collision["ground"])?;
        require(
            ground.min.x <= -half
                && ground.min.z <= -half
                && ground.max.x >= half
                && ground.max.z >= half,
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
                && battlefield_radius > 0.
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
            ..Config::default()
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
                blocker["unique_id"].as_u64().is_some() && blocker["source"].as_str().is_some(),
                "obstacle lacks source placement",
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
        for boss in BossId::ALL {
            let model = boss.key();
            require(
                manifest["models"][model]["original_boss_id"].as_u64()
                    == Some(u64::from(boss.original_id())),
                "boss model identity mismatch; reimport current models",
            )?;
            actor_models.push((model, &["idle", "walk", "run", "attack", "death"]));
        }
        let ordinary_roles: Vec<_> = survivors_core::elwynn_enemies()
            .iter()
            .map(|enemy| (format!("enemy_{}", enemy.id), enemy.id))
            .collect();
        for (role, id) in &ordinary_roles {
            require(
                manifest["models"][role]["original_enemy_id"].as_u64() == Some(u64::from(*id)),
                "ordinary enemy model identity mismatch; reimport current models",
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
            let glb = validate_glb(&asset_path(&root, text(&entry["glb"], "model glb")?)?)?;
            require(
                glb["skins"].as_array().is_some_and(|s| !s.is_empty()),
                "actor GLB has no skeleton",
            )?;
            let animations = array(&glb["animations"], "actor GLB animations")?;
            for name in clips {
                require(
                    animations.iter().any(|v| v["name"].as_str() == Some(*name)),
                    &format!("{model} has no {name} animation"),
                )?;
            }
        }
        validate_glb(&asset_path(&root, text(&region["glb"], "terrain glb")?)?)?;
        let visual_half = finite(&region["render_half_size"], "visual terrain half size")?;
        require(
            visual_half >= 512.0 && visual_half > half,
            "visual terrain must extend beyond the combat region",
        )?;
        for layer in array(
            &region["terrain_surroundings"],
            "surrounding terrain layers",
        )? {
            validate_glb(&asset_path(
                &root,
                text(&layer["glb"], "surrounding terrain glb")?,
            )?)?;
        }
        let instances = array(&region["instances"], "region instances")?;
        require(!instances.is_empty(), "region has no actual static models")?;
        let mut checked_static_models = std::collections::BTreeSet::new();
        for instance in instances {
            let model_path = text(&instance["glb"], "static glb")?;
            if checked_static_models.insert(model_path) {
                validate_glb(&asset_path(&root, model_path)?)?;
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
        // A dense arena check is cheap at load time and rejects partial exports,
        // accidental gray planes, holes, or a coordinate mismatch before play.
        let mut y_min = f32::INFINITY;
        let mut y_max = f32::NEG_INFINITY;
        for z in -(half.floor() as i32)..=half.floor() as i32 {
            for x in -(half.floor() as i32)..=half.floor() as i32 {
                let y = ground
                    .sample(CoreVec2::new(x as f32, z as f32))
                    .ok_or_else(|| invalid("playable arena has an uncovered ground point"))?;
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }
        require(y_max - y_min > 0.25, "expected real non-flat ADT ground")?;
        Ok(Self {
            root,
            manifest,
            ground,
            config,
        })
    }

    pub fn asset_path(&self, relative: &str) -> Result<PathBuf> {
        asset_path(&self.root, relative)
    }
}

#[derive(Clone, Copy)]
struct Triangle {
    p: [[f32; 3]; 3],
    denominator: f32,
}

/// Original exported ADT fan triangles, indexed by four-yard spatial bins.
pub struct Ground {
    triangles: Vec<Triangle>,
    bins: Vec<Vec<usize>>,
    min: CoreVec2,
    max: CoreVec2,
    columns: usize,
    rows: usize,
    cell: f32,
}

impl Ground {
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
            .find_map(|&i| self.triangles[i].height(point))
    }

    /// Presentation-only edge handling for effects and geometry outside the arena.
    /// Clamp to the exported bounds; if that column is a real hole, use the closest
    /// surviving triangle edge. This never changes an actor's authoritative XZ.
    pub fn sample_visual(&self, point: CoreVec2) -> f32 {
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
fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    require(
        fs::metadata(path)?.len() <= max,
        "asset exceeds allowed size",
    )?;
    Ok(fs::read(path)?)
}
fn touches(p: CoreVec2, b: &Obstacle, radius: f32) -> bool {
    (p.x - b.center.x).abs() < b.half_size.x + radius
        && (p.z - b.center.z).abs() < b.half_size.z + radius
}

fn asset_path(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = Path::new(relative);
    require(
        !relative.is_empty()
            && !relative.contains(':')
            && !relative.contains('\0')
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "asset path must stay relative to cache",
    )?;
    let absolute = root.join(path).canonicalize()?;
    require(
        absolute.starts_with(root) && absolute.is_file(),
        "asset resolves outside cache or is not a file",
    )?;
    Ok(absolute)
}

fn validate_paths(root: &Path, value: &Value, key: Option<&str>) -> Result<()> {
    if matches!(key, Some("glb" | "albedo" | "collision" | "heightfield")) && value.is_string() {
        asset_path(root, value.as_str().unwrap())?;
    }
    if key == Some("cells") {
        for cell in array(value, "effect cells")? {
            asset_path(root, text(cell, "effect cell")?)?;
        }
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                validate_paths(root, child, Some(key))?;
            }
        }
        Value::Array(values) => {
            for child in values {
                validate_paths(root, child, None)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_glb(path: &Path) -> Result<Value> {
    let bytes = read_bounded(path, 512 * 1024 * 1024)?;
    require(bytes.len() >= 28, "GLB header is truncated")?;
    let word = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    require(
        word(0) == 0x46546c67 && word(4) == 2 && word(8) == bytes.len(),
        "invalid GLB 2.0 header",
    )?;
    let json_length = word(12);
    require(
        word(16) == 0x4e4f534a && json_length <= bytes.len() - 20,
        "GLB JSON chunk is invalid",
    )?;
    let root: Value = serde_json::from_slice(&bytes[20..20 + json_length])?;
    require(
        root["asset"]["version"].as_str() == Some("2.0"),
        "unsupported glTF schema",
    )?;
    let buffers = array(&root["buffers"], "GLB buffers")?;
    require(
        buffers.len() == 1 && buffers[0].get("uri").is_none(),
        "GLB must use one embedded buffer",
    )?;
    let bin_start = 20 + json_length;
    require(
        bin_start + 8 <= bytes.len()
            && word(bin_start + 4) == 0x004e4942
            && bin_start + 8 + word(bin_start) == bytes.len(),
        "GLB binary chunk is invalid",
    )?;
    let length = buffers[0]["byteLength"]
        .as_u64()
        .ok_or_else(|| invalid("GLB buffer length missing"))? as usize;
    require(
        length <= word(bin_start),
        "GLB buffer length exceeds binary chunk",
    )?;
    let views = array(&root["bufferViews"], "GLB buffer views")?;
    for view in views {
        let offset = view["byteOffset"].as_u64().unwrap_or(0);
        let size = view["byteLength"]
            .as_u64()
            .ok_or_else(|| invalid("GLB view size missing"))?;
        require(
            offset
                .checked_add(size)
                .is_some_and(|end| end <= length as u64),
            "GLB view exceeds binary data",
        )?;
    }
    let images = array(&root["images"], "GLB images")?;
    require(!images.is_empty(), "GLB has no actual imported textures")?;
    for image in images {
        let i = image["bufferView"]
            .as_u64()
            .ok_or_else(|| invalid("GLB image must be embedded"))? as usize;
        let view = views
            .get(i)
            .ok_or_else(|| invalid("GLB image view out of range"))?;
        require(
            image["mimeType"].as_str() == Some("image/png") && image.get("uri").is_none(),
            "GLB must embed PNG textures",
        )?;
        let offset = bin_start + 8 + view["byteOffset"].as_u64().unwrap_or(0) as usize;
        require(
            view["byteLength"].as_u64().unwrap_or(0) >= 8
                && bytes.get(offset..offset + 8) == Some(&b"\x89PNG\r\n\x1a\n"[..]),
            "GLB embedded texture is not PNG",
        )?;
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use survivors_core::{Command, Simulation, FIXED_DT};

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
    fn imported_asset_paths_reject_escape_and_absolute_paths() {
        let root = std::env::current_dir().unwrap().canonicalize().unwrap();
        for path in [
            "../manifest.json",
            "a/../../manifest.json",
            "D:\\outside.glb",
            "/outside.glb",
            "",
            "a\0b",
        ] {
            assert!(asset_path(&root, path).is_err(), "{path:?}");
        }
    }

    fn real_package() -> WowPackage {
        let path = std::env::var_os("MYTH_WOW_CACHE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cache/original-client")
            });
        WowPackage::load(&path).unwrap_or_else(|e| {
            panic!(
                "real WoW asset acceptance requires wow_import output at {}: {e}",
                path.display()
            )
        })
    }

    #[test]
    #[ignore = "requires local user-provided WoW import; run explicitly after wow_import"]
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
            assert!(model["world_scale"].as_f64().is_some_and(|s| s > 0.));
            encounter_paths.insert(model["source_m2"].as_str().unwrap());
            assert!(model["validation"]["animations"]
                .as_array()
                .unwrap()
                .iter()
                .all(|clip| clip["max_trs_reconstruction_residual"].as_f64().unwrap() < 0.002));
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
        let collision: Value = serde_json::from_slice(
            &fs::read(
                package
                    .asset_path(package.manifest["region"]["collision"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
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
    }

    #[test]
    #[ignore = "requires local user-provided WoW import; run explicitly after wow_import"]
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
