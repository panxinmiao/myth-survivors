//! Stock unit-frame portrait: native MPQ creature, authored M2 cameraLookup[0].
//! The retained offscreen scene is presentation only and shares Myth's device.
use crate::wow_assets::WowPackage;
use benilla_formats::parse_m2_portrait_camera;
use myth::{
    prelude::*,
    renderer::{renderer::FrameTime, view::ViewInstance, Renderer},
    resources::Input,
};
use std::{collections::BTreeMap, error::Error};

struct Model {
    prefab: PrefabHandle,
    idle: String,
    camera: Camera,
    camera_world: Affine3A,
    authored: bool,
}
struct PendingAppearance {
    key: String,
    idle: String,
    resource: myth_wow_assets::PublishedModel,
}
pub struct UnitPortrait {
    renderer: Renderer,
    scene: Scene,
    view: ViewInstance,
    models: BTreeMap<String, Model>,
    requested: Option<String>,
    loaded: Option<String>,
    root: Option<NodeHandle>,
    appearance_key: Option<String>,
    appearance: Option<myth_wow_assets::PublishedModel>,
    pending_appearance: Option<PendingAppearance>,
    frame: u64,
}
fn convert(v: [f32; 3]) -> Vec3 {
    Vec3::new(-v[1], v[2], -v[0])
}
impl UnitPortrait {
    pub fn new(engine: &Engine, package: &WowPackage) -> Result<Self, Box<dyn Error>> {
        let renderer = engine.renderer.create_offscreen_view(128, 128)?;
        let mut models = BTreeMap::new();
        for (role, model) in package.manifest["models"]
            .as_object()
            .ok_or("portrait models")?
        {
            if model["source_missing"].as_bool() == Some(true) {
                continue;
            }
            let Some(key) = model["asset_key"].as_str() else {
                continue;
            };
            let Some(source) = model["source_m2"].as_str() else {
                continue;
            };
            let source_camera = package
                .source
                .with_chain(|chain| Ok(parse_m2_portrait_camera(&chain.read(source)?)))?;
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
            let camera_world = Affine3A::from_mat4(Mat4::look_at_rh(eye, target, up).inverse());
            camera.update_view_projection(&camera_world);
            models.insert(
                role.clone(),
                Model {
                    prefab: package.prefab(&engine.assets, key)?,
                    idle: model["clips"]["idle"].as_str().unwrap_or("idle").into(),
                    camera,
                    camera_world,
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
            appearance_key: None,
            appearance: None,
            pending_appearance: None,
            frame: 0,
        })
    }
    pub fn request(&mut self, role: Option<String>) {
        self.requested = role;
    }
    /// The same native equipped actor is shared with the world/armory. Source
    /// portrait framing belongs to the body M2 and remains stable through gear
    /// changes. Keep the old portrait until the replacement prefab is ready.
    pub fn queue_mage_appearance(
        &mut self,
        engine: &Engine,
        appearance: &myth_wow_assets::NativeAppearance,
    ) -> Result<(), Box<dyn Error>> {
        if self.appearance_key.as_deref() == Some(appearance.key.as_str()) {
            self.pending_appearance = None;
            return Ok(());
        }
        if self
            .pending_appearance
            .as_ref()
            .is_some_and(|p| p.key == appearance.key)
        {
            return Ok(());
        }
        if !self.models.contains_key("mage") {
            return Err("mage portrait model missing".into());
        }
        let idle = appearance.model["clips"]["idle"]
            .as_str()
            .ok_or("mage portrait idle missing")?
            .to_owned();
        let resource = myth_wow_assets::publish_appearance(&engine.assets, appearance)?;
        self.pending_appearance = Some(PendingAppearance {
            key: appearance.key.clone(),
            idle,
            resource,
        });
        Ok(())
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
        if role == "mage" {
            let replacement = self
                .pending_appearance
                .as_ref()
                .and_then(|pending| engine.assets.prefabs.get(pending.resource.handle));
            if let Some(prefab) = replacement {
                let pending = self.pending_appearance.take().unwrap();
                let root = self.scene.instantiate(prefab.as_ref());
                if let Some(mixer) = self.scene.animation_mixers.get_mut(root) {
                    mixer.play(&pending.idle);
                }
                if let Some(old) = self.root.replace(root) {
                    self.scene.remove_node(old);
                }
                let model = self.models.get_mut("mage").unwrap();
                model.prefab = pending.resource.handle;
                model.idle = pending.idle;
                self.appearance_key = Some(pending.key);
                // Retire the previous lease only after its nodes are removed.
                self.appearance = Some(pending.resource);
                self.loaded = Some("mage".into());
            }
        }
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
            if let Err(error) =
                crate::wow_billboards::attach_fixed(&mut self.scene, root, model.camera_world)
            {
                eprintln!("portrait_billboard={error:#}");
            }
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
        serde_json::json!({"requested":self.requested,"loaded":self.loaded,"appearance":self.appearance_key,"pending_appearance":self.pending_appearance.as_ref().map(|p|&p.key),"authored_camera":self.loaded.as_ref().and_then(|r|self.models.get(r)).is_some_and(|m|m.authored),"renders":self.frame,"asset_path":"native MPQ -> Myth prefab"})
    }
}
