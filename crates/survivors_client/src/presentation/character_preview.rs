//! Live character preview on the main device. Separate scene, no simulation writes.
use crate::assets::wow_assets::WowPackage;
use myth::resources::Input;
use myth::{
    prelude::*,
    renderer::{renderer::FrameTime, view::ViewInstance, Renderer},
};
use std::error::Error;

pub struct CharacterPreview {
    renderer: Renderer,
    scene: Scene,
    view: ViewInstance,
    camera: Camera,
    camera_world: Affine3A,
    prefab: PrefabHandle,
    _initial_lease: myth_wow_assets::PublishedModel,
    root: Option<NodeHandle>,
    idle: String,
    frame: u64,
    pending: Option<(myth_wow_assets::PublishedModel, String)>,
    appearance_lease: Option<myth_wow_assets::PublishedModel>,
}
impl CharacterPreview {
    pub fn new(engine: &Engine, package: &WowPackage) -> Result<Self, Box<dyn Error>> {
        let renderer = engine.renderer.create_offscreen_view(512, 640)?;
        let model = &package.manifest["models"]["mage"];
        let initial_lease = package.prefab_lease(
            &engine.assets,
            model["asset_key"]
                .as_str()
                .ok_or("mage preview asset key")?,
        )?;
        let mut scene = Scene::new();
        scene
            .background
            .set_mode(BackgroundMode::color(0.012, 0.009, 0.004));
        scene.environment.set_ambient_light(Vec3::splat(0.7));
        scene.tone_mapping.set_exposure(1.0);
        let light = scene.add_light(Light::new_directional(Vec3::new(1., 0.94, 0.82), 2.));
        scene
            .edit_node(light)
            .set_position(-3., 5., -4.)
            .look_at(Vec3::Y);
        let mut camera = Camera::new_perspective(30., 512. / 640., 0.05);
        let camera_world = Affine3A::from_mat4(
            Mat4::look_at_rh(Vec3::new(0., 1.25, -4.5), Vec3::new(0., 1.05, 0.), Vec3::Y).inverse(),
        );
        camera.update_view_projection(&camera_world);
        Ok(Self {
            renderer,
            scene,
            view: ViewInstance::new(),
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
        })
    }
    pub fn queue_appearance(
        &mut self,
        engine: &Engine,
        appearance: &myth_wow_assets::NativeAppearance,
    ) -> Result<(), Box<dyn Error>> {
        let idle = appearance.model["clips"]["idle"]
            .as_str()
            .ok_or("appearance preview idle")?
            .to_owned();
        let lease = myth_wow_assets::publish_appearance(&engine.assets, appearance)?;
        self.pending = Some((lease, idle));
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
        if let Some((lease, idle)) = &self.pending {
            if let Some(prefab) = engine.assets.prefabs.get(lease.handle) {
                let root = self.scene.instantiate(prefab.as_ref());
                if let Err(error) = crate::presentation::wow_billboards::attach_fixed(
                    &mut self.scene,
                    root,
                    self.camera_world,
                ) {
                    eprintln!("character preview palette: {error}");
                }
                if let Some(mixer) = self.scene.animation_mixers.get_mut(root) {
                    mixer.play(idle);
                }
                if let Some(old) = self.root.replace(root) {
                    self.scene.remove_node(old);
                }
                self.prefab = lease.handle;
                self.idle = idle.clone();
                self.appearance_lease = Some(lease.clone());
                self.pending = None;
            }
        }
        if self.root.is_none() {
            if let Some(prefab) = engine.assets.prefabs.get(self.prefab) {
                let root = self.scene.instantiate(prefab.as_ref());
                if let Err(error) = crate::presentation::wow_billboards::attach_fixed(
                    &mut self.scene,
                    root,
                    self.camera_world,
                ) {
                    eprintln!("character preview palette: {error}");
                }
                if let Some(mixer) = self.scene.animation_mixers.get_mut(root) {
                    mixer.play(&self.idle);
                }
                self.root = Some(root);
            }
        }
        if let Some(root) = self.root {
            self.scene
                .edit_node(root)
                .set_rotation(Quat::from_rotation_y(rotation));
        }
        self.scene.update(&Input::default(), dt.clamp(0., 0.1));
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
            composer.render();
        }
        self.frame += 1;
    }
}
