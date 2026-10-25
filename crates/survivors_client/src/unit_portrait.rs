//! Stock unit-frame portrait: imported creature, authored M2 cameraLookup[0].
//! The retained offscreen scene is presentation only and shares Myth's device.
use crate::wow_assets::WowPackage;
use benilla_formats::{parse_m2_portrait_camera, Chain};
use myth::{
    prelude::*,
    renderer::{renderer::FrameTime, view::ViewInstance, Renderer},
    resources::Input,
};
use std::{collections::BTreeMap, error::Error, path::Path};

struct Model {
    prefab: PrefabHandle,
    idle: String,
    camera: Camera,
    authored: bool,
}
pub struct UnitPortrait {
    renderer: Renderer,
    scene: Scene,
    view: ViewInstance,
    models: BTreeMap<String, Model>,
    requested: Option<String>,
    loaded: Option<String>,
    root: Option<NodeHandle>,
    frame: u64,
}
fn convert(v: [f32; 3]) -> Vec3 {
    Vec3::new(-v[1], v[2], -v[0])
}
impl UnitPortrait {
    pub fn new(engine: &Engine, package: &WowPackage, data: &Path) -> Result<Self, Box<dyn Error>> {
        let renderer = engine.renderer.create_offscreen_view(128, 128)?;
        let chain = Chain::open(data)?;
        let mut models = BTreeMap::new();
        for (role, model) in package.manifest["models"]
            .as_object()
            .ok_or("portrait models")?
        {
            if role == "mage" || model["source_missing"].as_bool() == Some(true) {
                continue;
            }
            let Some(glb) = model["glb"].as_str() else {
                continue;
            };
            let Some(source) = model["source_m2"].as_str() else {
                continue;
            };
            let source_camera = parse_m2_portrait_camera(&chain.read(source)?);
            let (eye, target, fovy, near, roll) = if let Some(c) = source_camera {
                // benilla portrait/framing.rs corrected the older formats comment:
                // the portrait target is square; the M2 field is a diagonal FOV.
                (
                    convert(c.position),
                    convert(c.target),
                    (c.fov / std::f32::consts::SQRT_2).to_degrees(),
                    c.near_clip,
                    c.roll,
                )
            } else {
                // Explicit fallback for models with no authored portrait camera.
                let b = &model["idle_bounds"];
                let h = b["max"][1].as_f64().unwrap_or(2.) as f32;
                (
                    Vec3::new(0., h * 0.8, -h * 1.5),
                    Vec3::new(0., h * 0.7, 0.),
                    30.,
                    0.02,
                    0.,
                )
            };
            let up = Quat::from_axis_angle((target - eye).normalize(), roll) * Vec3::Y;
            let mut camera = Camera::new_perspective(fovy, 1., near.max(0.001));
            camera.update_view_projection(&Affine3A::from_mat4(
                Mat4::look_at_rh(eye, target, up).inverse(),
            ));
            models.insert(
                role.clone(),
                Model {
                    prefab: engine.assets.load_gltf(
                        package
                            .asset_path(glb)?
                            .to_string_lossy()
                            .replace('\\', "/"),
                    ),
                    idle: model["clips"]["idle"].as_str().unwrap_or("idle").into(),
                    camera,
                    authored: source_camera.is_some(),
                },
            );
        }
        let mut scene = Scene::new();
        scene
            .background
            .set_mode(BackgroundMode::color(0.025, 0.025, 0.025));
        scene.environment.set_ambient_light(Vec3::splat(0.65));
        let light = scene.add_light(Light::new_directional(Vec3::new(1., 0.96, 0.9), 2.));
        scene
            .edit_node(light)
            .set_position(-3., 5., -4.)
            .look_at(Vec3::Y);
        Ok(Self {
            renderer,
            scene,
            view: ViewInstance::new(),
            models,
            requested: None,
            loaded: None,
            root: None,
            frame: 0,
        })
    }
    pub fn request(&mut self, role: Option<String>) {
        self.requested = role;
    }
    pub fn ready(&self) -> bool {
        self.requested.is_some() && self.requested == self.loaded
    }
    pub fn texture_view(&self) -> wgpu::TextureView {
        self.renderer
            .headless_texture()
            .unwrap()
            .create_view(&wgpu::TextureViewDescriptor {
                format: Some(wgpu::TextureFormat::Rgba8Unorm),
                ..Default::default()
            })
    }
    pub fn render(&mut self, engine: &Engine) {
        let Some(role) = &self.requested else { return };
        let Some(model) = self.models.get(role) else {
            return;
        };
        if self.loaded.as_ref() != Some(role) {
            let Some(prefab) = engine.assets.prefabs.get(model.prefab) else {
                return;
            };
            if let Some(old) = self.root.take() {
                self.scene.remove_node(old);
            }
            let root = self.scene.instantiate(prefab.as_ref());
            if let Some(mixer) = self.scene.animation_mixers.get_mut(root) {
                mixer.play(&model.idle);
            }
            self.root = Some(root);
            self.loaded = Some(role.clone());
        }
        self.scene.update(&Input::default(), 0.);
        let publication = self.scene.publish_frame();
        if let Some(composer) = self.renderer.begin_view(
            &publication,
            &mut self.view,
            &model.camera.sample(),
            &engine.assets,
            FrameTime {
                frame_count: self.frame,
                ..Default::default()
            },
        ) {
            composer.render();
        }
        self.frame += 1;
    }
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"requested":self.requested,"loaded":self.loaded,"authored_camera":self.loaded.as_ref().and_then(|r|self.models.get(r)).is_some_and(|m|m.authored),"renders":self.frame})
    }
}
