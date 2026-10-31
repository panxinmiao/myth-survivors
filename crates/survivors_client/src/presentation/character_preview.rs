//! Live character preview on the main device. Separate scene, no simulation writes.
use crate::assets::wow_assets::WowPackage;
use myth::resources::Input;
use myth::{
    prelude::*,
    renderer::{renderer::FrameTime, view::ViewInstance, Renderer},
};
use std::{error::Error, sync::Arc};

// A wide transparent target gives rotating weapons room without making the
// body smaller. Compact menu/FrameXML portraits crop the original central .8.
const PREVIEW_ASPECT: f32 = 832. / 640.;
const BODY_FRAMING_ASPECT: f32 = 512. / 640.;
pub(crate) const PORTRAIT_U_MIN: f32 = (1. - BODY_FRAMING_ASPECT / PREVIEW_ASPECT) * 0.5;
pub(crate) const PORTRAIT_U_MAX: f32 = 1. - PORTRAIT_U_MIN;
const PREVIEW_FOV: f32 = 30.;
// Leave breathing room for the live idle animation and the frame's edges.
const PREVIEW_SAFE_NDC: f32 = 0.86;

pub struct CharacterPreview {
    renderer: Renderer,
    scene: Scene,
    view: ViewInstance,
    source_gamma: menilla_world::presentation::SourceGammaPresentation,
    camera: Camera,
    camera_world: Affine3A,
    prefab: PrefabHandle,
    _initial_lease: menilla_assets::PublishedModel,
    root: Option<NodeHandle>,
    idle: String,
    frame: u64,
    pending: Option<(
        menilla_assets::PublishedModel,
        String,
        Arc<menilla_assets::DecodedModel>,
    )>,
    appearance_lease: Option<menilla_assets::PublishedModel>,
    framing_model: Option<Arc<menilla_assets::DecodedModel>>,
    material_model: Arc<menilla_assets::DecodedModel>,
    material_clock: menilla_world::runtime::wow_material_animation::SceneClock,
}
impl CharacterPreview {
    pub fn new(engine: &Engine, package: &WowPackage) -> Result<Self, Box<dyn Error>> {
        let mut renderer = engine.renderer.create_offscreen_view(832, 640)?;
        let mut source_gamma = menilla_world::presentation::SourceGammaPresentation::default();
        source_gamma.prepare(&mut renderer);
        let model = &package.manifest["models"]["mage"];
        let key = model["asset_key"]
            .as_str()
            .ok_or("mage preview asset key")?;
        let framing_model = package
            .models
            .get(key)
            .cloned()
            .ok_or("mage preview decoded model")?;
        // This view has its own explicit fullbright policy, separate from world lights.
        let initial_lease = menilla_assets::publish_model_scoped(&engine.assets, &framing_model)?;
        let mut scene = Scene::new();
        scene
            .background
            .set_mode(BackgroundMode::color_with_alpha(0., 0., 0., 0.));
        scene.environment.set_ambient_light(Vec3::splat(0.7));
        menilla_world::presentation::SourceGammaPresentation::configure_tone_mapping(&mut scene);
        let light = scene.add_light(Light::new_directional(Vec3::new(1., 0.94, 0.82), 2.));
        scene
            .edit_node(light)
            .set_position(-3., 5., -4.)
            .look_at(Vec3::Y);
        let mut camera = Camera::new_perspective(PREVIEW_FOV, PREVIEW_ASPECT, 0.05);
        let camera_world = preview_framing(model);
        camera.update_view_projection(&camera_world);
        Ok(Self {
            renderer,
            scene,
            view: ViewInstance::new(),
            source_gamma,
            camera,
            camera_world,
            prefab: initial_lease.handle,
            _initial_lease: initial_lease,
            root: None,
            idle: model["clips"]["idle"]
                .as_str()
                .ok_or("mage preview idle")?
                .into(),
            frame: 0,
            pending: None,
            appearance_lease: None,
            framing_model: Some(framing_model.clone()),
            material_model: framing_model,
            material_clock: menilla_world::runtime::wow_material_animation::SceneClock::local(),
        })
    }
    pub fn queue_appearance(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
    ) -> Result<(), Box<dyn Error>> {
        let idle = appearance.model["clips"]["idle"]
            .as_str()
            .ok_or("appearance preview idle")?
            .to_owned();
        let lease = menilla_assets::publish_appearance(&engine.assets, appearance)?;
        self.pending = Some((lease, idle, appearance.decoded.clone()));
        Ok(())
    }
    pub fn ready(&self) -> bool {
        self.pending.is_none() && self.root.is_some()
    }
    pub fn texture_view(&self) -> wgpu::TextureView {
        self.renderer
            .headless_texture()
            .expect("retained preview target")
            .create_view(&wgpu::TextureViewDescriptor {
                format: Some(wgpu::TextureFormat::Rgba8Unorm),
                ..Default::default()
            })
    }
    pub fn render(&mut self, engine: &Engine, rotation: f32, dt: f32) {
        if let Some((lease, idle, decoded)) = &self.pending {
            if let Some(prefab) = engine.assets.prefabs.get(lease.handle) {
                let root = self.scene.instantiate(prefab.as_ref());
                if let Err(error) = menilla_world::runtime::actor_pose::offworld::install(
                    &mut self.scene,
                    root,
                    decoded,
                    idle,
                    &self.material_clock,
                ) {
                    eprintln!("preview source pose: {error}");
                }
                if let Err(error) = menilla_world::runtime::wow_material_animation::install(
                    &mut self.scene,
                    &engine.assets,
                    root,
                    decoded,
                    &self.material_clock,
                    menilla_assets::material_animation::ModelAnimationKind::Unit,
                ) {
                    eprintln!("preview material animation: {error}");
                }
                if let Err(error) = menilla_assets::billboard::attach_fixed(
                    &mut self.scene,
                    root,
                    self.camera_world,
                ) {
                    eprintln!("character preview palette: {error}");
                }
                if let Some(old) = self.root.replace(root) {
                    self.scene.remove_node(old);
                }
                self.prefab = lease.handle;
                self.idle = idle.clone();
                self.appearance_lease = Some(lease.clone());
                self.framing_model = Some(decoded.clone());
                self.material_model = decoded.clone();
                self.pending = None;
            }
        }
        if self.root.is_none() {
            if let Some(prefab) = engine.assets.prefabs.get(self.prefab) {
                let root = self.scene.instantiate(prefab.as_ref());
                if let Err(error) = menilla_world::runtime::actor_pose::offworld::install(
                    &mut self.scene,
                    root,
                    &self.material_model,
                    &self.idle,
                    &self.material_clock,
                ) {
                    eprintln!("preview source pose: {error}");
                }
                if let Err(error) = menilla_world::runtime::wow_material_animation::install(
                    &mut self.scene,
                    &engine.assets,
                    root,
                    &self.material_model,
                    &self.material_clock,
                    menilla_assets::material_animation::ModelAnimationKind::Unit,
                ) {
                    eprintln!("preview material animation: {error}");
                }
                if let Err(error) = menilla_assets::billboard::attach_fixed(
                    &mut self.scene,
                    root,
                    self.camera_world,
                ) {
                    eprintln!("character preview palette: {error}");
                }
                self.root = Some(root);
            }
        }
        if let Some(root) = self.root {
            self.scene
                .edit_node(root)
                .set_rotation(Quat::from_rotation_y(rotation));
        }
        self.material_clock.advance(dt.clamp(0., 0.1));
        self.scene.update(&Input::default(), dt.clamp(0., 0.1));
        if let Some(root) = self.root {
            if let Some(model) = self.framing_model.take() {
                match posed_preview_points(&self.scene, root, &model) {
                    Some(points) => {
                        if let Some(camera) = frame_preview_points(&points) {
                            self.camera_world = camera;
                            self.camera.update_view_projection(&self.camera_world);
                        }
                    }
                    None => {
                        eprintln!("character preview: could not measure visible posed geometry")
                    }
                }
            }
        }
        let publication = self.scene.publish_frame();
        if let Some(composer) = self.renderer.begin_view(
            &publication,
            &mut self.view,
            &self.camera.sample(),
            &engine.assets,
            FrameTime {
                frame_count: self.frame,
                ..Default::default()
            },
        ) {
            let source_gamma = &self.source_gamma;
            composer
                .add_custom_pass(
                    myth::renderer::graph::core::HookStage::BeforePostProcess,
                    move |graph, bb| source_gamma.wire(graph, bb),
                )
                .render();
        }
        self.frame += 1;
    }
}

/// Measure the body geometry actually published for this outfit, after the source idle
/// animation and exact billboard/parent-arm palette have run. The source idle
/// metadata is an importer diagnostic, not the live renderer's framing bound.
/// Indexed vertices only: hidden geosets have already been removed upstream,
/// and unused vertices or skeleton pivots must not move the preview camera.
/// Hand-held items are rendered normally but do not shrink the body to fit a
/// long weapon's complete turn. Keep head/shoulder equipment in the body fit.
fn posed_preview_points(
    scene: &Scene,
    root: NodeHandle,
    model: &menilla_assets::DecodedModel,
) -> Option<Vec<Vec3>> {
    let root_inverse = scene.world_transform(root)?.inverse();
    let mut palette = Vec::with_capacity(model.bones.len());
    if !model.bones.is_empty() {
        let rig = scene.animation_mixers.get(root)?.rig();
        for bone in &model.bones {
            let node = rig
                .bones
                .iter()
                .copied()
                .find(|&node| scene.name(node) == Some(bone.name.as_str()))?;
            palette
                .push(Mat4::from(root_inverse * scene.world_transform(node)?) * bone.inverse_bind);
        }
    }
    let mut points = Vec::new();
    for (batch, mesh) in model.meshes.iter().enumerate() {
        let handheld = model.metadata["appearance"]["attachments"]
            .as_array()
            .is_some_and(|attachments| {
                attachments.iter().any(|item| {
                    let source = item["source_m2"]
                        .as_str()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let start = item["mesh_start"].as_u64().unwrap_or(u64::MAX);
                    let count = item["mesh_count"].as_u64().unwrap_or(0);
                    (source.starts_with("item\\objectcomponents\\weapon\\")
                        || source.starts_with("item\\objectcomponents\\shield\\"))
                        && (start..start.saturating_add(count)).contains(&(batch as u64))
                })
            });
        if handheld {
            continue;
        }
        let mut seen = vec![false; mesh.positions.len()];
        for &index in &mesh.indices {
            let index = index as usize;
            if *seen.get(index)? {
                continue;
            }
            seen[index] = true;
            let original = Vec3::from(*mesh.positions.get(index)?);
            let point = if palette.is_empty() {
                original
            } else {
                let joints = mesh.joints.get(index)?;
                let weights = mesh.weights.get(index)?;
                let mut point = Vec3::ZERO;
                for lane in 0..4 {
                    if weights[lane] > 0. {
                        point += palette
                            .get(joints[lane] as usize)?
                            .transform_point3(original)
                            * weights[lane];
                    }
                }
                point
            };
            if !point.is_finite() {
                return None;
            }
            points.push(point);
        }
    }
    (!points.is_empty()).then_some(points)
}

/// Keep the source body's vertical axis fixed on screen throughout a turn.
/// Fit the body's full yaw sweep once per outfit: chasing a rotated AABB center
/// makes an asymmetric weapon translate and zoom the body while dragging.
fn frame_preview_points(points: &[Vec3]) -> Option<Affine3A> {
    if points.is_empty() {
        return None;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for &point in points {
        if !point.is_finite() {
            return None;
        }
        min = min.min(point);
        max = max.max(point);
    }
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    // M2 character geometry rotates about its authored model origin. Do not
    // move this axis toward the center of an equipped weapon's bounds.
    let target = Vec3::new(0., (min.y + max.y) * 0.5, 0.);
    let vertical = (PREVIEW_FOV.to_radians() * 0.5).tan() * PREVIEW_SAFE_NDC;
    let horizontal = vertical * BODY_FRAMING_ASPECT;
    let mut distance = 0.1f32;
    for &point in points {
        let radius = point.x.hypot(point.z);
        // Exact maxima over yaw of |x| / tan(fov) - z and |y| / tan(fov) - z.
        distance = distance
            .max(radius * (1. + horizontal.recip().powi(2)).sqrt())
            .max((point.y - target.y).abs() / vertical + radius)
            .max(0.06 + radius);
    }
    Some(Affine3A::from_mat4(
        Mat4::look_at_rh(target - Vec3::Z * distance, target, Vec3::Y).inverse(),
    ))
}

/// Temporary bootstrap camera, replaced from visible posed geometry before the
/// first offscreen draw. Retained only for malformed/missing model diagnostics.
fn preview_framing(model: &serde_json::Value) -> Affine3A {
    let bounds = &model["idle_bounds"];
    let read = |name: &str, fallback: Vec3| {
        let v = &bounds[name];
        let p = Vec3::new(
            v[0].as_f64().unwrap_or(fallback.x as f64) as f32,
            v[1].as_f64().unwrap_or(fallback.y as f64) as f32,
            v[2].as_f64().unwrap_or(fallback.z as f64) as f32,
        );
        if p.is_finite() {
            p
        } else {
            fallback
        }
    };
    let min = read("min", Vec3::new(-0.5, 0., -0.5));
    let max = read("max", Vec3::new(0.5, 2., 0.5));
    let height = (max.y - min.y).max(0.1);
    let radius = [min.x.abs(), max.x.abs(), min.z.abs(), max.z.abs()]
        .into_iter()
        .fold(0.1f32, f32::max);
    let half_fov = 15f32.to_radians();
    let distance = ((height * 0.5) / half_fov.tan()).max(radius / (half_fov.tan() * (512. / 640.)))
        * 1.15
        + radius;
    let target = Vec3::new(0., (min.y + max.y) * 0.5, 0.);
    Affine3A::from_mat4(Mat4::look_at_rh(target - Vec3::Z * distance, target, Vec3::Y).inverse())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected_extent(points: &[Vec3], rotation: f32, camera: Affine3A) -> (Vec3, Vec3) {
        let view = Mat4::perspective_rh(PREVIEW_FOV.to_radians(), PREVIEW_ASPECT, 0.05, 1000.)
            * Mat4::from(camera.inverse())
            * Mat4::from_rotation_y(rotation);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &point in points {
            let p = view * point.extend(1.);
            assert!(p.w > 0., "visible point behind preview camera");
            let p = p.truncate() / p.w;
            min = min.min(p);
            max = max.max(p);
        }
        (min, max)
    }

    #[test]
    fn preview_camera_keeps_body_axis_stationary_through_a_full_turn_with_asymmetric_weapon() {
        let mut points = vec![];
        for x in [-0.4, 0.4] {
            for y in [0., 2.] {
                for z in [-0.25, 0.25] {
                    points.push(Vec3::new(x, y, z));
                }
            }
        }
        // An off-center long weapon must be included, even when rotated toward the camera.
        points.extend([Vec3::new(1.8, 0.5, -0.4), Vec3::new(0.3, 1.2, -0.1)]);
        let camera = frame_preview_points(&points).unwrap();
        assert_eq!(camera.translation.x, 0.);
        let mut maximum_extent = 0f32;
        for step in 0..360 {
            let angle = (step as f32).to_radians();
            let (min, max) = projected_extent(&points, angle, camera);
            let occupied = min
                .x
                .abs()
                .max(max.x.abs())
                .max(min.y.abs())
                .max(max.y.abs());
            assert!(occupied <= PREVIEW_SAFE_NDC + 0.0001);
            maximum_extent = maximum_extent.max(occupied);
            let pivot = Vec3::new(0., camera.translation.y, 0.);
            let (at, _) = projected_extent(&[pivot], angle, camera);
            assert!(
                at.x.abs() < 1e-5 && at.y.abs() < 1e-5,
                "turning must not move the source body's vertical axis on screen"
            );
        }
        assert!(
            maximum_extent > 0.5,
            "body framing must remain useful inside the wider transparent canvas"
        );
        let body = &points[..8];
        let (min, max) = projected_extent(body, 0., frame_preview_points(body).unwrap());
        assert!(
            (max.y - min.y) * 0.5 > 0.8,
            "body should occupy the main preview area"
        );
    }

    #[test]
    fn preview_measurement_uses_live_skin_scale_and_only_drawn_vertices() {
        let mut model = menilla_assets::DecodedModel::static_mesh(
            "preview-fixture",
            vec![[-1., 0., 0.], [1., 0., 0.], [0., 4., 0.], [1000.; 3]],
            vec![[0., 0., 1.]; 4],
            vec![[0.; 2]; 4],
            vec![0, 1, 2],
            vec![255; 4],
            [1, 1],
        )
        .unwrap();
        model.bones = vec![menilla_assets::DecodedBone {
            name: "m2_bone_0".into(),
            parent: None,
            translation: Vec3::ZERO,
            inverse_bind: Mat4::IDENTITY,
            billboard: None,
            parent_arm: None,
        }];
        model.meshes[0].joints = vec![[0; 4]; 4];
        model.meshes[0].weights = vec![[1., 0., 0., 0.]; 4];
        let skeleton = benilla_formats::Skeleton {
            bones: vec![benilla_formats::SkeletonBone {
                parent: -1,
                pivot: [0.; 3],
                key_bone: -1,
                billboard: None,
                parent_arm: None,
            }],
        };
        let idle = benilla_formats::ModelAnimation {
            anim_id: 0,
            seq_index: 0,
            start_ms: 0,
            end_ms: 1000,
            duration: 1.,
            looping: true,
            move_speed: 0.,
            blend_time: 0.,
            bounds_center: [0.; 3],
            bounds_radius: 1.,
            bounds_min: [-1.; 3],
            bounds_max: [1.; 3],
            frequency: 1,
            min_replay: 0,
            max_replay: 0,
            bones: vec![benilla_formats::BoneKeys {
                bone: 0,
                translation: vec![],
                rotation: vec![],
                scale: vec![(0., [0.5; 3])],
            }],
            events: vec![],
        };
        menilla_assets::set_model_source_rig(
            &mut model,
            menilla_assets::ModelRig {
                skeleton: &skeleton,
                globals: &[],
                animations: vec![("idle".into(), &idle)],
            },
        )
        .unwrap();
        let assets = myth::assets::AssetServer::new();
        let prefab = menilla_assets::publish_model(&assets, &model).unwrap();
        let prefab = assets.prefabs.get(prefab).unwrap();
        let mut scene = Scene::new();
        let root = scene.instantiate(&prefab);
        let clock = menilla_world::runtime::wow_material_animation::SceneClock::local();
        menilla_world::runtime::actor_pose::offworld::install(
            &mut scene, root, &model, "idle", &clock,
        )
        .unwrap();
        scene.update(&Default::default(), 0.01);
        let points = posed_preview_points(&scene, root, &model).unwrap();
        assert_eq!(
            points.len(),
            3,
            "unreferenced vertex must not affect framing"
        );
        assert_eq!(points[0], Vec3::new(-0.5, 0., 0.));
        assert_eq!(points[2], Vec3::new(0., 2., 0.));
        let (min, max) = projected_extent(&points, 0., frame_preview_points(&points).unwrap());
        assert!((max.y - min.y) * 0.5 > 0.75);
        let mut weapon = model.meshes[0].clone();
        weapon.positions = weapon
            .positions
            .iter()
            .map(|p| [p[0] + 20., p[1], p[2]])
            .collect();
        model.meshes.push(weapon);
        model.metadata["appearance"] = serde_json::json!({"attachments":[{
            "source_m2":"Item\\ObjectComponents\\Weapon\\test.m2", "mesh_start":1, "mesh_count":1
        }]});
        let with_weapon = posed_preview_points(&scene, root, &model).unwrap();
        assert_eq!(
            with_weapon, points,
            "hand-held gear must not shrink or move the body camera"
        );
        model.metadata["appearance"]["attachments"][0]["source_m2"] =
            serde_json::json!("Item\\ObjectComponents\\Head\\test.m2");
        assert_eq!(
            posed_preview_points(&scene, root, &model).unwrap().len(),
            6,
            "head and shoulder attachments remain in the body fit"
        );
    }

    #[test]
    #[ignore = "requires the standalone bundle; measures all sixteen actual visible idle bodies, without a GPU"]
    fn installed_all_sixteen_preview_bodies_fit_actual_decoded_geometry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let data = std::env::var_os("MYTH_WOW_DATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| root.join("assets/packs/myth-survivors.mpq"));
        let data = if data.is_dir() {
            data.join("myth-survivors.mpq")
        } else {
            data
        };
        assert!(data
            .parent()
            .unwrap()
            .join("myth-survivors.bundle.json")
            .is_file());
        let source = crate::assets::content::WowSource::open(&data).unwrap();
        let mut reports = vec![];
        for race_id in 1..=8 {
            for sex in 0..=1 {
                let request = menilla_assets::CharacterAppearanceRequest {
                    race_id,
                    sex,
                    skin: 0,
                    face: 0,
                    hair_style: 0,
                    hair_color: 0,
                    facial_hair: 0,
                    display_ids: [0; 10],
                    weapon_sheathed: false,
                    show_helmet: true,
                };
                let appearance = source
                    .character_appearance_with_identity(1, request)
                    .unwrap();
                let model = &appearance.decoded;
                let assets = myth::assets::AssetServer::new();
                let prefab = menilla_assets::publish_model(&assets, model).unwrap();
                let prefab = assets.prefabs.get(prefab).unwrap();
                let mut scene = Scene::new();
                let actor = scene.instantiate(&prefab);
                let old_camera = preview_framing(&model.metadata);
                let clock = menilla_world::runtime::wow_material_animation::SceneClock::local();
                menilla_world::runtime::actor_pose::offworld::install(
                    &mut scene, actor, model, "idle", &clock,
                )
                .unwrap();
                menilla_assets::billboard::attach_fixed(&mut scene, actor, old_camera).unwrap();
                clock.advance(1. / 60.);
                scene.update(&Default::default(), 1. / 60.);
                let points = posed_preview_points(&scene, actor, model).unwrap();
                let min = points
                    .iter()
                    .fold(Vec3::splat(f32::INFINITY), |a, b| a.min(*b));
                let max = points
                    .iter()
                    .fold(Vec3::splat(f32::NEG_INFINITY), |a, b| a.max(*b));
                let mut angles = vec![];
                for rotation in [0., 0.4, 1.57, 3.14, 4.71] {
                    let camera = frame_preview_points(&points).unwrap();
                    let (screen_min, screen_max) = projected_extent(&points, rotation, camera);
                    assert!(
                        screen_min.x >= -PREVIEW_SAFE_NDC - 0.001
                            && screen_min.y >= -PREVIEW_SAFE_NDC - 0.001
                            && screen_max.x <= PREVIEW_SAFE_NDC + 0.001
                            && screen_max.y <= PREVIEW_SAFE_NDC + 0.001,
                        "race {race_id} sex {sex} rotation {rotation}: clipping"
                    );
                    assert!(
                        (screen_max.y - screen_min.y) * 0.5 > 0.7,
                        "race {race_id} sex {sex}: held weapons must not shrink the body preview"
                    );
                    angles.push(serde_json::json!({"rotation":rotation,"height_fraction":(screen_max.y-screen_min.y)*0.5,
                    "width_fraction":(screen_max.x-screen_min.x)*0.5,"camera":camera.translation.to_array()}));
                }
                let (old_min, old_max) = projected_extent(&points, 0.4, old_camera);
                reports.push(serde_json::json!({"race_id":race_id,"sex":sex,"source":model.metadata["source_m2"],
                "importer_idle_bounds":model.metadata["idle_bounds"],"visible_posed_bounds":{"min":min.to_array(),"max":max.to_array()},
                "indexed_vertices":points.len(),"old_height_fraction_at_default_rotation":(old_max.y-old_min.y)*0.5,
                "new_framing":angles}));
            }
        }
        let path = root.join("artifacts/race-contract/preview-framing-audit.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(&serde_json::json!({"passed":true,
            "qualification":"Actual decoded body plus head/shoulder indexed vertices after Myth idle skinning; hand-held attachment ranges do not control framing. CPU perspective checks, not GPU screenshots or every idle/customization combination", "bodies":reports})).unwrap()).unwrap();
    }
    #[test]
    fn preview_camera_follows_source_height_and_width() {
        let small = serde_json::json!({"idle_bounds":{"min":[-0.3,0.,-0.3],"max":[0.3,1.,0.3]}});
        let large = serde_json::json!({"idle_bounds":{"min":[-1.,-0.2,-0.8],"max":[1.,3.,0.8]}});
        let a = preview_framing(&small);
        let b = preview_framing(&large);
        assert!(a.is_finite() && b.is_finite());
        assert_eq!(a.translation.y, 0.5);
        assert!((b.translation.y - 1.4).abs() < 0.001);
        assert!(b.translation.z < a.translation.z);
    }
}
