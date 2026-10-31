//! WDT one-object maps. Retain actual WMO floors and walls; never synthesize an ADT plane.
use super::*;
use benilla_formats::{wmo_group_liquid_mesh, GlobalWmo, LiquidMesh};
use std::collections::VecDeque;

/// One navigable sheet selected from authored ADT and physical WMO triangles.
/// Rendering and camera collision keep all source geometry; only the 2D rules'
/// support surface excludes buried terrain and unrelated overlapping storeys.
pub(super) struct ConnectedGround {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub heights: Vec<Option<f32>>,
    pub source: Value,
    floors: FloorIndex,
    selected: Vec<bool>,
}

impl ConnectedGround {
    fn new(floors: FloorIndex, spawn: f32, source: Value) -> Result<Self> {
        let (heights, connected) = floors.connected(spawn);
        ensure!(
            connected > 32,
            "source indoor spawn has too few connected floor samples: {connected}"
        );
        let selected = floors.connected_triangles(&heights);
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for (tri, &keep) in floors.triangles.iter().zip(&selected) {
            if keep {
                let first = positions.len() as u32;
                positions.extend(tri.iter().map(|p| p.to_array()));
                indices.extend([first, first + 1, first + 2]);
            }
        }
        Ok(Self {
            positions,
            indices,
            heights,
            source,
            floors,
            selected,
        })
    }

    pub fn sample(&self, x: f32, z: f32) -> Option<f32> {
        if x.abs() > self.floors.half || z.abs() > self.floors.half {
            return None;
        }
        self.floors.bins[self.floors.grid_index(x, z)]
            .iter()
            .filter(|&&i| self.selected[i])
            .filter_map(|&i| triangle_height(&self.floors.triangles[i], x, z))
            .max_by(f32::total_cmp)
    }
}

/// An ADT can be real textured terrain and still lie underneath an authored
/// indoor encounter. Select that room only when its physical floor is below
/// (or within floating-point tolerance of) the original spawn Z and closer to
/// that Z than the ADT. No map identity or WMO filename determines the result.
pub(super) fn adt_ground(
    chain: &mut Chain,
    placements: &BTreeMap<u32, WmoInstance>,
    center: [f32; 3],
    adt_spawn: f32,
    terrain: &[Vertex],
    terrain_indices: &[u32],
    half: f32,
) -> Result<Option<ConnectedGround>> {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut seed: Option<(f32, Value)> = None;
    for placement in placements.values() {
        let position = local(placement.position, center);
        let rotation = placement_rotation(placement.rotation);
        let bytes = chain.read(&placement.model)?;
        let root = parse_wmo_root(&bytes)?;
        let stem = placement
            .model
            .trim_end_matches(".wmo")
            .trim_end_matches(".WMO");
        for (group, info) in root.group_infos().iter().enumerate() {
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for x in [info.bbox_min[0], info.bbox_max[0]] {
                for y in [info.bbox_min[1], info.bbox_max[1]] {
                    for z in [info.bbox_min[2], info.bbox_max[2]] {
                        let p = position + rotation * axis([x, y, z]);
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
            }
            if lo.x > half || hi.x < -half || lo.z > half || hi.z < -half {
                continue;
            }
            let group_bytes = chain.read(&format!("{stem}_{group:03}.wmo"))?;
            let header = benilla_formats::wmo_group_header(&group_bytes)
                .context("source WMO group header missing")?;
            let (mut points, mut faces) = (Vec::new(), Vec::new());
            accumulate_wmo_group_collision(&group_bytes, &mut points, &mut faces);
            let points: Vec<_> = points
                .into_iter()
                .map(|p| position + rotation * axis(p))
                .collect();
            if header.flags & 0x8 == 0 && lo.y <= 0.1 && hi.y >= -0.1 {
                for face in faces.as_chunks::<3>().0 {
                    let tri = face.map(|i| points[i as usize]);
                    if (tri[1] - tri[0])
                        .cross(tri[2] - tri[0])
                        .normalize_or_zero()
                        .y
                        .abs()
                        < 0.65
                    {
                        continue;
                    }
                    let Some(y) = triangle_height(&tri, 0., 0.) else {
                        continue;
                    };
                    if source_floor_preferred(y, adt_spawn)
                        && seed.as_ref().is_none_or(|(old, _)| y.abs() < old.abs())
                    {
                        seed = Some((
                            y,
                            json!({"source":placement.model,"unique_id":placement.unique_id,
                            "wmo_id":benilla_formats::wmo_root_id(&bytes),"group_index":group,
                            "group_id":header.area_table_id,"group_flags":header.flags,
                            "original_spawn_wow_z":center[2],"adt_spawn_wow_z":adt_spawn+center[2],
                            "wmo_spawn_wow_z":y+center[2],
                            "policy":"nearest original indoor physical floor below source spawn Z; select one connected ADT/WMO support sheet"}),
                        ));
                    }
                }
            }
            let first = positions.len() as u32;
            positions.extend(points);
            indices.extend(faces.into_iter().map(|i| first + i));
        }
    }
    let Some((spawn, source)) = seed else {
        return Ok(None);
    };
    let first = positions.len() as u32;
    positions.extend(terrain.iter().map(|v| v.p));
    indices.extend(terrain_indices.iter().map(|i| first + i));
    ConnectedGround::new(FloorIndex::new(&positions, &indices, half), spawn, source).map(Some)
}

fn source_floor_preferred(wmo: f32, adt: f32) -> bool {
    (-10.0..=0.1).contains(&wmo) && wmo.abs() + 0.1 < adt.abs()
}

pub(super) fn decode(
    chain: &mut Chain,
    identity: RegionIdentity,
    global: &GlobalWmo,
    progress: &mut impl FnMut(RegionLoadProgress),
) -> Result<NativeRegion> {
    let center = identity.center_wow();
    let half = (identity.battlefield_radius() + 20.).ceil();
    let position = local(global.position, center);
    let rotation = placement_rotation(global.rotation);
    let root_bytes = chain.read(&global.model)?;
    let root = parse_wmo_root(&root_bytes)?;
    let mut environment_model = environment_extract::model(&global.model, &root_bytes, &root);
    let terrain_key = format!("terrain/{}", identity.key());
    progress(RegionLoadProgress {
        stage: "wmo_geometry",
        completed: 0,
        total: 1,
    });
    let mut model = crate::decode_static_model(chain, &global.model)?;
    // The base world node is identity-transformed. Apply the actual global WMO transform once.
    for mesh in &mut model.meshes {
        for p in &mut mesh.positions {
            *p = (position + rotation * Vec3::from(*p)).to_array();
        }
        for n in &mut mesh.normals {
            *n = (rotation * Vec3::from(*n)).to_array();
        }
    }
    let (mut model_min, mut model_max) =
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in model.meshes.iter().flat_map(|mesh| &mesh.positions) {
        model_min = model_min.min(Vec3::from(*p));
        model_max = model_max.max(Vec3::from(*p));
    }
    model.metadata["bounds"] = json!({"min":model_min.to_array(),"max":model_max.to_array()});
    let physical = building_collision(chain, &global.model, false)?;
    let positions: Vec<Vec3> = physical
        .positions
        .iter()
        .map(|&p| position + rotation * axis(p))
        .collect();
    let camera = building_collision(chain, &global.model, true)?;
    let camera_positions: Vec<_> = camera
        .positions
        .iter()
        .map(|&p| (position + rotation * axis(p)).to_array())
        .collect();
    let mut static_meshes = vec![
        json!({"source":global.model,"kind":"wmo","positions":camera_positions,"indices":camera.indices}),
    ];
    let floors = FloorIndex::new(&positions, &physical.indices, half);
    let spawn = floors
        .at(0., 0.)
        .into_iter()
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .context("source WMO has no floor below the encounter spawn column")?;
    ensure!(
        spawn.abs() < 10.,
        "source WMO floor is {spawn} yards from the source encounter spawn"
    );
    let (heights, connected) = floors.connected(spawn);
    ensure!(
        connected > 32,
        "source WMO encounter has too few connected floor samples: {connected}"
    );
    let mut ground_positions = Vec::new();
    let mut ground_indices = Vec::new();
    for (tri, selected) in floors
        .triangles
        .iter()
        .zip(floors.connected_triangles(&heights))
    {
        if selected {
            let first = ground_positions.len() as u32;
            ground_positions.extend(tri.iter().map(|p| p.to_array()));
            ground_indices.extend([first, first + 1, first + 2]);
        }
    }
    ensure!(
        !ground_indices.is_empty(),
        "no original WMO floor triangles selected"
    );
    // Keep individual wall triangles, rather than filling the whole building's AABB.
    let mut blocked = vec![false; heights.len()];
    for tri in physical.indices.as_chunks::<3>().0 {
        let t = tri.map(|i| positions[i as usize]);
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        if n.y.abs() > 0.65 {
            continue;
        }
        let lo = t.iter().fold(Vec3::splat(f32::INFINITY), |a, p| a.min(*p));
        let hi = t
            .iter()
            .fold(Vec3::splat(f32::NEG_INFINITY), |a, p| a.max(*p));
        for z in (lo.z.floor() as i32).max(-half as i32)..=(hi.z.ceil() as i32).min(half as i32) {
            for x in (lo.x.floor() as i32).max(-half as i32)..=(hi.x.ceil() as i32).min(half as i32)
            {
                let ix = floors.grid_index(x as f32, z as f32);
                let Some(h) = heights[ix] else {
                    continue;
                };
                if hi.y < h + 0.35 || lo.y > h + WALK_HIGH {
                    continue;
                }
                // Exact horizontal triangle-plane intersection against the body slab.
                let polygon = t.map(|p| Vertex { p, n: Vec3::Y }).to_vec();
                let polygon = clip_polygon(&polygon, |v| v.p.y - h - 0.35);
                let polygon = clip_polygon(&polygon, |v| h + WALK_HIGH - v.p.y);
                if polygon
                    .iter()
                    .zip(polygon.iter().cycle().skip(1))
                    .take(polygon.len())
                    .any(|(a, b)| segment_distance([x as f32, z as f32], a.p, b.p) < 0.55)
                {
                    blocked[ix] = true;
                }
            }
        }
    }
    // A null column is a real void, sealed for this 2D rules adapter. Merge each row into spans.
    for (b, h) in blocked.iter_mut().zip(&heights) {
        *b |= h.is_none();
    }
    let mut blockers = Vec::new();
    for z in 0..floors.side {
        let mut x = 0;
        while x < floors.side {
            if !blocked[z * floors.side + x] {
                x += 1;
                continue;
            }
            let first = x;
            while x < floors.side && blocked[z * floors.side + x] {
                x += 1;
            }
            blockers.push(json!({"center":[(first+x-1) as f32*0.5-half,z as f32-half],
                "half_size":[(x-first) as f32*0.5,0.5],"source":global.model,
                "kind":"wmo_floor_boundary","method":"one-yard conservative projection of source wall triangles and actual floor voids"}));
        }
    }
    ensure!(
        !blocked[floors.grid_index(0., 0.)],
        "original spawn is blocked by decoded WMO wall"
    );
    let mut models = BTreeMap::from([(terrain_key.clone(), Arc::new(model))]);
    let mut instances = vec![
        json!({"asset_key":terrain_key,"source":global.model,"kind":"global_wmo",
        "unique_id":u32::MAX,"position":[0.,0.,0.],"rotation":[0.,0.,0.,1.],"scale":1.,
        "rendered_by_base":true,"source_position":global.position,"source_rotation":global.rotation,
        "doodad_set":global.doodad_set,"name_set":global.name_set}),
    ];
    progress(RegionLoadProgress {
        stage: "wmo_geometry",
        completed: 1,
        total: 1,
    });
    let mut selected_doodads = BTreeSet::new();
    for set in [0, global.doodad_set as usize] {
        if let Some(s) = root.doodad_sets().get(set) {
            selected_doodads.extend(s.start as usize..(s.start + s.count) as usize);
        }
    }
    let mut assets = BTreeMap::<String, String>::new();
    let mut effect_sources = BTreeMap::<String, (String, usize, usize)>::new();
    let mut effect_only = BTreeSet::new();
    let mut effect_doodads = Vec::new();
    progress(RegionLoadProgress {
        stage: "wmo_doodads",
        completed: 0,
        total: selected_doodads.len(),
    });
    for (i, index) in selected_doodads.iter().enumerate() {
        let d = root
            .doodads()
            .get(*index)
            .context("WMO doodad set range invalid")?;
        let p = position + rotation * axis(d.position);
        if p.x.abs() > half + 80. || p.z.abs() > half + 80. {
            continue;
        }
        let key = if effect_only.contains(&d.model) {
            None
        } else if let Some(key) = assets.get(&d.model) {
            Some(key.clone())
        } else {
            let lower = d.model.to_ascii_lowercase();
            let source = if lower.ends_with(".mdx") || lower.ends_with(".mdl") {
                format!("{}.m2", &d.model[..d.model.len() - 4])
            } else {
                d.model.clone()
            };
            let bytes = chain.read(&source)?;
            let particles = benilla_formats::parse_m2_particle_emitters(&bytes)?.len();
            let ribbons = benilla_formats::parse_m2_ribbon_emitters(&bytes)?.len();
            if particles + ribbons > 0 {
                effect_sources.insert(d.model.clone(), (source, particles, ribbons));
            }
            let key = format!("buildings/{}/doodad-{}", identity.key(), assets.len());
            match crate::decode_static_model(chain, &d.model) {
                Ok(model) => {
                    models.insert(key.clone(), Arc::new(model));
                    assets.insert(d.model.clone(), key.clone());
                    Some(key)
                }
                Err(error) => {
                    // Some authored doodads (e.g. instance portals) contain only emitters.
                    // Verify that the parsed model really has no triangles; other decode
                    // failures must remain fatal rather than silently losing geometry.
                    let meshes = benilla_formats::load_object_model(chain, &d.model)?;
                    if particles + ribbons == 0 || meshes.iter().any(|m| !m.indices.is_empty()) {
                        return Err(error).with_context(|| format!("WMO doodad {}", d.model));
                    }
                    effect_only.insert(d.model.clone());
                    None
                }
            }
        };
        let basis = Quat::from_mat3(&Mat3::from_cols(
            axis([1., 0., 0.]),
            axis([0., 1., 0.]),
            axis([0., 0., 1.]),
        ));
        let q = rotation * basis * Quat::from_array(d.orientation) * basis.inverse();
        let hull = load_m2_collision_hull(chain, &d.model)?;
        if !hull.is_empty() {
            let points: Vec<Vec3> = hull
                .positions
                .iter()
                .map(|&v| p + q * axis(v) * d.scale)
                .collect();
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for tri in hull.indices.as_chunks::<3>().0 {
                let polygon: Vec<_> = tri
                    .iter()
                    .map(|&i| Vertex {
                        p: points[i as usize],
                        n: Vec3::Y,
                    })
                    .collect();
                let distance = |v: Vertex| {
                    v.p.y
                        - floors
                            .grid_height(&heights, v.p.x, v.p.z)
                            .unwrap_or(v.p.y + 1000.)
                };
                let polygon = clip_polygon(&polygon, |v| distance(v) - WALK_LOW);
                let polygon = clip_polygon(&polygon, |v| WALK_HIGH - distance(v));
                for v in polygon {
                    lo = lo.min(v.p);
                    hi = hi.max(v.p);
                }
            }
            if lo.is_finite() && hi.is_finite() {
                blockers.push(json!({"source":d.model,"kind":"wmo_doodad","unique_id":index,
                    "center":[(lo.x+hi.x)*0.5,(lo.z+hi.z)*0.5],"half_size":[((hi.x-lo.x)*0.5).max(0.03),((hi.z-lo.z)*0.5).max(0.03)],
                    "method":"original M2 hull clipped against source WMO floor height"}));
            }
            static_meshes.push(json!({"source":d.model,"kind":"wmo_doodad","positions":points.iter().map(|p|p.to_array()).collect::<Vec<_>>(),"indices":hull.indices}));
        }
        if let Some(key) = key {
            instances.push(json!({"asset_key":key,"source":d.model,"kind":"wmo_doodad","unique_id":index,
                "position":p.to_array(),"rotation":q.normalize().to_array(),"scale":d.scale,"source_color_rgba":d.color}));
        }
        if let Some((source, particles, ribbons)) = effect_sources.get(&d.model) {
            effect_doodads.push(json!({"source":source,"source_placement_path":d.model,
                "kind":"wmo_doodad","unique_id":index,"position":p.to_array(),
                "rotation":q.normalize().to_array(),"scale":d.scale,"source_color_rgba":d.color,
                "particle_emitters":particles,"ribbon_emitters":ribbons,"effect_only":effect_only.contains(&d.model)}));
        }
        progress(RegionLoadProgress {
            stage: "wmo_doodads",
            completed: i + 1,
            total: selected_doodads.len(),
        });
    }
    progress(RegionLoadProgress {
        stage: "wmo_doodads",
        completed: selected_doodads.len(),
        total: selected_doodads.len(),
    });
    let stem = global
        .model
        .trim_end_matches(".wmo")
        .trim_end_matches(".WMO");
    let mut liquids = Vec::<(LiquidMesh, Vec3, Quat)>::new();
    let mut wmo_rooms = Vec::new();
    let room_placement = super::rooms::Placement {
        source: &global.model,
        unique_id: u32::MAX,
        wmo_id: benilla_formats::wmo_root_id(&root_bytes),
        name_set: global.name_set,
        position,
        rotation,
    };
    for group in 0..root.group_count() {
        let bytes = chain.read(&format!("{stem}_{group:03}.wmo"))?;
        environment_extract::group(&mut environment_model, group, &bytes);
        if let Some(room) = room_placement.group(group, &bytes, &root) {
            wmo_rooms.push(room);
        }
        if let Some(liquid) = wmo_group_liquid_mesh(&bytes) {
            liquids.push((liquid, position, rotation));
        }
    }
    let lights = if liquids.is_empty() {
        None
    } else {
        Some(benilla_formats::LightCatalog::load(chain)?)
    };
    let liquid_info = if let Some(lights) = &lights {
        super::liquids::append(
            chain,
            identity,
            lights,
            &liquids,
            &mut models,
            &mut instances,
        )?
    } else {
        json!([])
    };
    let min_y = heights
        .iter()
        .flatten()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let max_y = heights
        .iter()
        .flatten()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let limits=["Movement uses one connected WMO floor sheet and conservative wall projections; overlapping storeys do not form a full 3D navigation controller.",
        "All source WMO groups render; portal visibility and local WMO light volumes are not yet applied."];
    let collision = json!({"schema":1,"center_wow":center,
        "ground":{"positions":ground_positions,"indices":ground_indices,"source":"exact physical WMO triangles selected by spawn-connected source floor samples"},
        "heightfield":{"min":[-half,-half],"max":[half,half],"columns":floors.side,"rows":floors.side,"cell_size":1.,"heights":heights},
        "static_meshes":static_meshes,
        "projected_blockers":blockers,"limitations":limits});
    let lights = match lights {
        Some(lights) => lights,
        None => benilla_formats::LightCatalog::load(chain)?,
    };
    let a = lights.sample_noon(identity.map_id(), center);
    let metadata = json!({"name":identity.title(),"asset_key":terrain_key,"terrain_source":"wdt_global_wmo",
        "region_id":identity.key(),"map_id":identity.map_id(),"area_id":identity.area_id(),"map_directory":identity.map_directory(),
        "loading_texture":identity.loading_texture(),"heading":identity.heading(),"center_wow":center,"original_spawn_wow":center,
        "spawn_ground_wow_z":spawn+center[2],"source_encounter":identity.source_record(),"start_local":[0.,0.],
        "half_size":half,"render_half_size":half+80.,"adts":[],"chunks":[],"textures":[],
        "instances":instances,"effect_doodads":effect_doodads,"wmo_rooms":wmo_rooms,"obstacles":blockers,"liquids":liquid_info,"playable_bounds":{"min":[-half,-half],"max":[half,half]},
        "gameplay_bounds":{"shape":"circle","origin":[0.,0.],"radius":identity.battlefield_radius(),"boundary_buffer":10.,"reentry_buffer":6.},
        "source_lighting":{"fog_end":a.fog_end,"fog_start_fraction":a.fog_start_frac,"fog_color":a.fog_color,
            "sun_diffuse":a.sun_diffuse,"sun_color":a.sun_color,"ambient":a.ambient,"sky":a.sky,"glow":a.glow,"cloud_density":a.cloud_density},
        "validation":{"terrain_vertices":ground_positions.len(),"terrain_triangles":ground_indices.len()/3,
            "heightfield_samples":heights.len(),"connected_floor_samples":connected,"ground_y_range":[min_y,max_y],
            "wmo_instances":1,"wmo_collision_triangles":physical.indices.len()/3,"static_instances":instances.len(),"effect_doodads":effect_doodads.len(),
            "projected_blockers":blockers.len(),"missing_heightfield_samples":heights.len()-connected},"limitations":limits});
    environment_extract::finish_model(&mut environment_model);
    let mut environment = RegionEnvironment::default();
    environment.wmo_models.push(environment_model);
    environment.wmo_placements.push(WmoPlacement {
        id: environment_extract::GLOBAL_PLACEMENT,
        model: 0,
        name_set: global.name_set,
        transform: environment_extract::source_transform(global.position, global.rotation, 1.),
    });
    Ok(NativeRegion {
        metadata,
        collision,
        models,
        terrain: Vec::new(),
        environment: Arc::new(environment),
        lighting_catalog: Arc::new(lights),
    })
}

fn segment_distance(p: [f32; 2], a: Vec3, b: Vec3) -> f32 {
    let d = glam::Vec2::new(b.x - a.x, b.z - a.z);
    let p = glam::Vec2::new(p[0] - a.x, p[1] - a.z);
    let t = (p.dot(d) / d.length_squared().max(1e-10)).clamp(0., 1.);
    (p - d * t).length()
}

struct FloorIndex {
    triangles: Vec<[Vec3; 3]>,
    bins: Vec<Vec<usize>>,
    side: usize,
    half: f32,
}
impl FloorIndex {
    fn new(positions: &[Vec3], indices: &[u32], half: f32) -> Self {
        let side = (half * 2.) as usize + 1;
        let mut out = Self {
            triangles: Vec::new(),
            bins: vec![Vec::new(); side * side],
            side,
            half,
        };
        for t in indices.as_chunks::<3>().0 {
            let t = t.map(|i| positions[i as usize]);
            if (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().y.abs() < 0.65 {
                continue;
            }
            let lo = t.iter().fold(Vec3::splat(f32::INFINITY), |a, p| a.min(*p));
            let hi = t
                .iter()
                .fold(Vec3::splat(f32::NEG_INFINITY), |a, p| a.max(*p));
            if lo.x > half || hi.x < -half || lo.z > half || hi.z < -half {
                continue;
            }
            let id = out.triangles.len();
            out.triangles.push(t);
            for z in (lo.z.floor() as i32).max(-half as i32)..=(hi.z.ceil() as i32).min(half as i32)
            {
                for x in
                    (lo.x.floor() as i32).max(-half as i32)..=(hi.x.ceil() as i32).min(half as i32)
                {
                    let i = out.grid_index(x as f32, z as f32);
                    out.bins[i].push(id);
                }
            }
        }
        out
    }
    fn grid_index(&self, x: f32, z: f32) -> usize {
        let x = (x + self.half).round().clamp(0., (self.side - 1) as f32) as usize;
        let z = (z + self.half).round().clamp(0., (self.side - 1) as f32) as usize;
        z * self.side + x
    }
    fn grid_height(&self, heights: &[Option<f32>], x: f32, z: f32) -> Option<f32> {
        if x.abs() > self.half || z.abs() > self.half {
            return None;
        }
        heights[self.grid_index(x, z)]
    }
    fn at(&self, x: f32, z: f32) -> Vec<f32> {
        if x.abs() > self.half || z.abs() > self.half {
            return Vec::new();
        }
        self.bins[self.grid_index(x, z)]
            .iter()
            .filter_map(|&i| triangle_height(&self.triangles[i], x, z))
            .collect()
    }
    /// Retain the original triangles that actually supplied the connected
    /// heights. A centroid can round into a void or another storey, even when
    /// an edge of the same triangle supports several reachable grid points.
    /// Match the source height, not the 1.5-yard traversal step allowance:
    /// nearby overlapping floors must not become a second ground sheet.
    fn connected_triangles(&self, heights: &[Option<f32>]) -> Vec<bool> {
        let mut selected = vec![false; self.triangles.len()];
        for (cell, height) in heights.iter().enumerate() {
            let Some(height) = height else { continue };
            let x = (cell % self.side) as f32 - self.half;
            let z = (cell / self.side) as f32 - self.half;
            for &i in &self.bins[cell] {
                if triangle_height(&self.triangles[i], x, z)
                    .is_some_and(|y| (y - height).abs() <= 1e-4)
                {
                    selected[i] = true;
                }
            }
        }
        selected
    }
    fn connected(&self, spawn: f32) -> (Vec<Option<f32>>, usize) {
        let mut out = vec![None; self.bins.len()];
        let seed = self.grid_index(0., 0.);
        out[seed] = Some(spawn);
        let mut queue = VecDeque::from([seed]);
        let mut count = 1;
        while let Some(i) = queue.pop_front() {
            let x = i % self.side;
            let z = i / self.side;
            let h = out[i].unwrap();
            for (nx, nz) in [
                (x.wrapping_sub(1), z),
                (x + 1, z),
                (x, z.wrapping_sub(1)),
                (x, z + 1),
            ] {
                if nx >= self.side || nz >= self.side {
                    continue;
                }
                let ni = nz * self.side + nx;
                if out[ni].is_some() {
                    continue;
                }
                let y = self
                    .at(nx as f32 - self.half, nz as f32 - self.half)
                    .into_iter()
                    .filter(|y| (y - h).abs() <= 1.5)
                    .min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs()));
                if let Some(y) = y {
                    out[ni] = Some(y);
                    queue.push_back(ni);
                    count += 1;
                }
            }
        }
        (out, count)
    }
}

fn triangle_height(triangle: &[Vec3; 3], x: f32, z: f32) -> Option<f32> {
    // Ground::sample rejects coordinates outside the published mesh bounds.
    // Keep source sampling at least as strict, including at the outer edge.
    if triangle.iter().all(|p| x < p.x)
        || triangle.iter().all(|p| x > p.x)
        || triangle.iter().all(|p| z < p.z)
        || triangle.iter().all(|p| z > p.z)
    {
        return None;
    }
    let [a, b, c] = *triangle;
    let den = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
    if den.abs() <= 1e-9 {
        return None;
    }
    let u = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / den;
    let v = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / den;
    let w = 1. - u - v;
    // Identical barycentric tolerance to the client Ground::Triangle::height.
    (u >= -1e-5 && v >= -1e-5 && w >= -1e-5).then_some(u * a.y + v * b.y + w * c.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_spawn_selects_wmo_sheet_above_adt_without_selecting_roof() {
        // The source encounter's Z is local zero. Keep both original layers as
        // inputs, including the textured ADT underneath and a real roof above.
        let mut points = Vec::new();
        let mut indices = Vec::new();
        for y in [-3.1342773, -0.010479285, 8.] {
            let first = points.len() as u32;
            points.extend([
                Vec3::new(-4., y, -4.),
                Vec3::new(4., y, -4.),
                Vec3::new(4., y, 4.),
                Vec3::new(-4., y, 4.),
            ]);
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
        assert!(source_floor_preferred(-0.010479285, -3.1342773));
        assert!(!source_floor_preferred(8., -3.1342773));
        assert!(!source_floor_preferred(-3.1342773, -0.010479285));
        let floor = ConnectedGround::new(
            FloorIndex::new(&points, &indices, 6.),
            -0.010479285,
            Value::Null,
        )
        .unwrap();
        assert_eq!(floor.selected, [false, false, true, true, false, false]);
        assert!((floor.sample(0., 0.).unwrap() + 0.010479285).abs() < 1e-5);
        assert!(
            floor.sample(5., 0.).is_none(),
            "a real floor edge stays a void"
        );
        assert!(floor
            .positions
            .iter()
            .all(|p| (p[1] + 0.010479285).abs() < 1e-5));
    }

    #[test]
    #[ignore = "requires installed source MPQs; real Naxx WMO/ADT stacked floor and original spawn"]
    fn installed_adt_wmo_spawn_uses_physical_room_floor() {
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"Data"));
        let mut chain = Chain::open(&data).unwrap();
        let identity = RegionIdentity::Naxxramas;
        let region = super::super::decode_region_for(&mut chain, identity, 512.).unwrap();
        let source = &region.metadata["walk_surface_selection"];
        assert_eq!(region.metadata["terrain_source"], "adt_wmo");
        assert_eq!(source["wmo_id"], 4491);
        assert_eq!(source["group_id"], 20118);
        assert_eq!(source["group_flags"].as_u64().unwrap() & 0x8, 0);
        let old_adt = source["adt_spawn_wow_z"].as_f64().unwrap() as f32;
        let ground_z = region.metadata["spawn_ground_wow_z"].as_f64().unwrap() as f32;
        assert!(ground_z - old_adt > 3. && ground_z - old_adt < 3.2);
        assert!((ground_z - identity.center_wow()[2]).abs() < 0.02);
        assert_eq!(region.metadata["start_local"], json!([0., 0.]));
        let positions: Vec<[f32; 3]> =
            serde_json::from_value(region.collision["ground"]["positions"].clone()).unwrap();
        let indices: Vec<u32> =
            serde_json::from_value(region.collision["ground"]["indices"].clone()).unwrap();
        let floors = FloorIndex::new(
            &positions
                .iter()
                .copied()
                .map(Vec3::from)
                .collect::<Vec<_>>(),
            &indices,
            140.,
        );
        let heights = floors.at(0., 0.);
        assert!(!heights.is_empty());
        assert!(
            heights
                .iter()
                .all(|h| (*h - (ground_z - identity.center_wow()[2])).abs() < 1e-4),
            "no buried ADT or roof may become published support at the source spawn: {heights:?}"
        );
        let grid = &region.collision["heightfield"];
        let side = grid["columns"].as_u64().unwrap() as usize;
        let h = grid["heights"][side * side / 2].as_f64().unwrap() as f32;
        assert!((h - heights[0]).abs() < 1e-4);
        // Ground selection does not replace or erase the authored terrain/model.
        assert!(region.models.contains_key("terrain/naxx"));
        assert!(region.models.contains_key("terrain/naxx-surroundings"));
        assert!(region.metadata["instances"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "wmo"));
    }
    #[test]
    fn source_floor_connectivity_does_not_turn_roofs_or_voids_into_ground() {
        let p = [
            Vec3::new(-2., 0., -2.),
            Vec3::new(2., 0., -2.),
            Vec3::new(2., 0., 2.),
            Vec3::new(-2., 0., 2.),
            Vec3::new(-2., 8., -2.),
            Vec3::new(2., 8., -2.),
            Vec3::new(2., 8., 2.),
            Vec3::new(-2., 8., 2.),
        ];
        let floor = FloorIndex::new(&p, &[0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7], 4.);
        let (h, count) = floor.connected(0.);
        assert_eq!(count, 25);
        assert_eq!(floor.grid_height(&h, 1., 1.), Some(0.));
        assert_eq!(floor.grid_height(&h, 3., 3.), None);
        assert_eq!(floor.connected_triangles(&h), [true, true, false, false]);
    }

    #[test]
    fn reachable_edge_floor_is_kept_when_its_centroid_rounds_into_a_void() {
        let p = [
            Vec3::new(-8., 0., -8.),
            Vec3::new(0., 0., -8.),
            Vec3::new(0., 0., 0.),
            Vec3::new(-8., 0., 0.),
            Vec3::new(2., 0., 0.),
            Vec3::new(7., 0., 2.),
        ];
        let floors = FloorIndex::new(&p, &[0, 1, 2, 0, 2, 3, 2, 4, 5], 10.);
        let (heights, connected) = floors.connected(0.);
        assert!(connected > 32);
        let narrow = floors.triangles[2];
        let centroid = (narrow[0] + narrow[1] + narrow[2]) / 3.;
        assert_eq!(floors.grid_height(&heights, centroid.x, centroid.z), None);
        assert_eq!(floors.grid_height(&heights, 2., 0.), Some(0.));
        let selected = floors.connected_triangles(&heights);
        assert!(selected[2], "retain the actual source support at (2, 0)");
        for (i, height) in heights.iter().enumerate() {
            if let Some(height) = height {
                let x = (i % floors.side) as f32 - floors.half;
                let z = (i / floors.side) as f32 - floors.half;
                assert!(floors
                    .triangles
                    .iter()
                    .zip(&selected)
                    .any(|(t, &keep)| keep && triangle_height(t, x, z) == Some(*height)));
            }
        }
        assert!(
            floors.at(3., 1.).is_empty(),
            "a real source void remains a void"
        );
    }

    #[test]
    fn floor_selection_does_not_use_step_allowance_to_admit_an_overlapping_storey() {
        let p = [
            Vec3::new(-2., 0., -2.),
            Vec3::new(2., 0., -2.),
            Vec3::new(0., 0., 2.),
            Vec3::new(-2., 0.75, -2.),
            Vec3::new(2., 0.75, -2.),
            Vec3::new(0., 0.75, 2.),
        ];
        let floors = FloorIndex::new(&p, &[0, 1, 2, 3, 4, 5], 3.);
        let (heights, _) = floors.connected(0.);
        assert_eq!(floors.connected_triangles(&heights), [true, false]);
    }

    #[test]
    fn floor_sampling_cannot_accept_points_rejected_by_published_ground() {
        let p = [Vec3::ZERO, Vec3::X, Vec3::Z];
        let floors = FloorIndex::new(&p, &[0, 1, 2], 2.);
        assert_eq!(floors.at(0.5, 0.5), vec![0.]);
        assert!(
            floors.at(0.5, 0.50005).is_empty(),
            "old 1e-4 tolerance admitted this hole"
        );
        assert!(
            floors.at(-0.000001, 0.5).is_empty(),
            "outside published mesh bounds"
        );
        assert_eq!(floors.at(0.5, 0.500005), vec![0.]);
    }
}
