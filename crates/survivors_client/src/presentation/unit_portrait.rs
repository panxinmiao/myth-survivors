//! Stock unit-frame portrait: native MPQ creature, authored M2 cameraLookup[0].
//! The retained offscreen scene is presentation only and shares Myth's device.
use super::wow_actor_pose::PreparedAppearanceRig;
use crate::assets::wow_assets::WowPackage;
use benilla_formats::parse_m2_portrait_camera;
use menilla_world::runtime::actor_pose::PreparedPortraitCamera;
use myth::{
    prelude::*,
    renderer::{renderer::FrameTime, view::ViewInstance, Renderer},
    resources::Input,
};
use std::{collections::BTreeMap, error::Error, sync::Arc};

struct Model {
    prefab: PrefabHandle,
    decoded: Arc<menilla_assets::DecodedModel>,
    _lease: menilla_assets::PublishedModel,
    idle: String,
    camera: Camera,
    camera_world: Affine3A,
    authored: bool,
    source: String,
}
/// Prepared before a map transaction commits. Keeps the existing renderer,
/// UI texture and dressed Human lease intact if either source form fails.
pub(crate) struct PlayerFormModels(BTreeMap<String, Model>);
struct PendingAppearance {
    key: String,
    decoded: Arc<menilla_assets::DecodedModel>,
    idle: String,
    resource: menilla_assets::PublishedModel,
    camera: Camera,
    camera_world: Affine3A,
    authored: bool,
    source: String,
}
pub struct UnitPortrait {
    renderer: Renderer,
    scene: Scene,
    view: ViewInstance,
    source_gamma: menilla_world::presentation::SourceGammaPresentation,
    models: BTreeMap<String, Model>,
    requested: Option<String>,
    loaded: Option<String>,
    root: Option<NodeHandle>,
    appearance_key: Option<String>,
    appearance: Option<menilla_assets::PublishedModel>,
    pending_appearance: Option<PendingAppearance>,
    frame: u64,
    material_clock: menilla_world::runtime::wow_material_animation::SceneClock,
}
fn convert(v: [f32; 3]) -> Vec3 {
    Vec3::new(-v[1], v[2], -v[0])
}
fn source_model(
    engine: &Engine,
    package: &WowPackage,
    model: &serde_json::Value,
) -> Result<Option<Model>, Box<dyn Error>> {
    if model["source_missing"].as_bool() == Some(true) {
        return Ok(None);
    }
    let Some(key) = model["asset_key"].as_str() else {
        return Ok(None);
    };
    let Some(source) = model["source_m2"].as_str() else {
        return Ok(None);
    };
    let source_camera =
        parse_m2_portrait_camera(&package.source.read_actor_source_bytes(source)?).map(Into::into);
    let (camera, camera_world) = portrait_framing(model, source_camera);
    let decoded = package
        .models
        .get(key)
        .cloned()
        .ok_or("portrait decoded model missing")?;
    // Portraits use the explicit fullbright view lane, independent of world lights.
    let lease = menilla_assets::publish_model_scoped(&engine.assets, &decoded)?;
    Ok(Some(Model {
        prefab: lease.handle,
        decoded,
        _lease: lease,
        idle: model["clips"]["idle"].as_str().unwrap_or("idle").into(),
        camera,
        camera_world,
        authored: source_camera.is_some(),
        source: source.into(),
    }))
}

fn portrait_framing(
    model: &serde_json::Value,
    source_camera: Option<PreparedPortraitCamera>,
) -> (Camera, Affine3A) {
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
    (camera, camera_world)
}
impl UnitPortrait {
    pub fn new(engine: &Engine, package: &WowPackage) -> Result<Self, Box<dyn Error>> {
        let mut portrait = Self::empty(engine)?;
        for role in package.manifest["models"]
            .as_object()
            .ok_or("portrait models")?
            .keys()
        {
            portrait.prepare_model(engine, package, role)?;
        }
        Ok(portrait)
    }

    /// A Web map transaction fills this catalog a model at a time before it
    /// replaces the visible portrait. Each model retains its own asset lease.
    pub(crate) fn empty(engine: &Engine) -> Result<Self, Box<dyn Error>> {
        let mut renderer = engine.renderer.create_offscreen_view(128, 128)?;
        let mut source_gamma = menilla_world::presentation::SourceGammaPresentation::default();
        source_gamma.prepare(&mut renderer);
        let mut scene = Scene::new();
        scene.background.set_mode(BackgroundMode::Color(
            menilla_world::presentation::linear_to_source_gamma(Vec3::splat(0.025)).extend(1.),
        ));
        menilla_world::presentation::SourceGammaPresentation::configure_tone_mapping(&mut scene);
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
            source_gamma,
            models: BTreeMap::new(),
            requested: None,
            loaded: None,
            root: None,
            appearance_key: None,
            appearance: None,
            pending_appearance: None,
            frame: 0,
            material_clock: menilla_world::runtime::wow_material_animation::SceneClock::local(),
        })
    }

    pub(crate) fn prepare_model(
        &mut self,
        engine: &Engine,
        package: &WowPackage,
        role: &str,
    ) -> Result<(), Box<dyn Error>> {
        if let Some(model) = source_model(engine, package, &package.manifest["models"][role])? {
            self.models.insert(role.to_owned(), model);
        }
        Ok(())
    }
    /// The fast menu package omits combat actors. Prepare both original Druid
    /// displays from the completed map package before changing the live catalog.
    pub(crate) fn prepare_player_forms(
        engine: &Engine,
        package: &WowPackage,
    ) -> Result<PlayerFormModels, Box<dyn Error>> {
        let mut models = BTreeMap::new();
        for display in [2281u32, 892] {
            let role = format!("display_{display}");
            let metadata = &package.manifest["models"][&role];
            if metadata["display_id"].as_u64() != Some(u64::from(display)) {
                return Err(format!("source player portrait display missing: {role}").into());
            }
            let model = source_model(engine, package, metadata)?
                .ok_or_else(|| format!("source player portrait model unavailable: {role}"))?;
            models.insert(role, model);
        }
        Ok(PlayerFormModels(models))
    }

    pub(crate) fn install_player_forms(&mut self, prepared: PlayerFormModels) {
        self.models.extend(prepared.0);
    }

    pub fn request(&mut self, role: Option<String>) {
        self.requested = role;
    }
    /// The same native equipped actor is shared with the world/armory. Source
    /// portrait framing belongs to the body M2 and remains stable through gear
    /// changes. Keep the old portrait until the replacement prefab is ready.
    #[cfg(test)]
    pub fn queue_mage_appearance(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
    ) -> Result<(), Box<dyn Error>> {
        let model = self
            .models
            .get("mage")
            .ok_or("mage portrait model missing")?;
        if !appearance.model["source_m2"]
            .as_str()
            .is_some_and(|path| path.eq_ignore_ascii_case(&model.source))
        {
            return Err("Portrait body changed; a newly prepared source camera is required".into());
        }
        self.queue_appearance_inner(engine, appearance, None)
    }

    pub fn queue_appearance_with_rig(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
        rig: &Arc<PreparedAppearanceRig>,
    ) -> Result<(), Box<dyn Error>> {
        rig.validate(appearance)?;
        self.queue_appearance_inner(engine, appearance, Some(rig))
    }

    fn queue_appearance_inner(
        &mut self,
        engine: &Engine,
        appearance: &menilla_assets::NativeAppearance,
        rig: Option<&PreparedAppearanceRig>,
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
        let model = self
            .models
            .get("mage")
            .ok_or("mage portrait model missing")?;
        let (camera, camera_world, authored) = match rig {
            Some(rig) => {
                let (camera, world) = portrait_framing(&appearance.model, rig.portrait);
                (camera, world, rig.portrait.is_some())
            }
            None => (model.camera.clone(), model.camera_world, model.authored),
        };
        let idle = appearance.model["clips"]["idle"]
            .as_str()
            .ok_or("mage portrait idle missing")?
            .to_owned();
        let resource = menilla_assets::publish_appearance(&engine.assets, appearance)?;
        self.pending_appearance = Some(PendingAppearance {
            key: appearance.key.clone(),
            decoded: appearance.decoded.clone(),
            idle,
            resource,
            camera,
            camera_world,
            authored,
            source: appearance.model["source_m2"]
                .as_str()
                .ok_or("portrait body source missing")?
                .into(),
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
                if let Err(error) = menilla_world::runtime::actor_pose::offworld::install(
                    &mut self.scene,
                    root,
                    &pending.decoded,
                    &pending.idle,
                    &self.material_clock,
                ) {
                    eprintln!("portrait source pose: {error}");
                }
                if let Err(error) = menilla_world::runtime::wow_material_animation::install(
                    &mut self.scene,
                    &engine.assets,
                    root,
                    &pending.decoded,
                    &self.material_clock,
                    menilla_assets::material_animation::ModelAnimationKind::Unit,
                ) {
                    eprintln!("portrait material animation: {error}");
                }
                if let Err(error) = menilla_assets::billboard::attach_fixed(
                    &mut self.scene,
                    root,
                    pending.camera_world,
                ) {
                    eprintln!("portrait_billboard={error:#}");
                }
                if let Some(old) = self.root.replace(root) {
                    self.scene.remove_node(old);
                }
                let model = self.models.get_mut("mage").unwrap();
                model.prefab = pending.resource.handle;
                model.decoded = pending.decoded;
                model.idle = pending.idle;
                model.camera = pending.camera;
                model.camera_world = pending.camera_world;
                model.authored = pending.authored;
                model.source = pending.source;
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
            if let Err(error) = menilla_world::runtime::actor_pose::offworld::install(
                &mut self.scene,
                root,
                &model.decoded,
                &model.idle,
                &self.material_clock,
            ) {
                eprintln!("portrait source pose: {error}");
            }
            if let Err(error) = menilla_world::runtime::wow_material_animation::install(
                &mut self.scene,
                &engine.assets,
                root,
                &model.decoded,
                &self.material_clock,
                menilla_assets::material_animation::ModelAnimationKind::Unit,
            ) {
                eprintln!("portrait material animation: {error}");
            }
            if let Err(error) =
                menilla_assets::billboard::attach_fixed(&mut self.scene, root, model.camera_world)
            {
                eprintln!("portrait_billboard={error:#}");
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
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"requested":self.requested,"loaded":self.loaded,"appearance":self.appearance_key,"pending_appearance":self.pending_appearance.as_ref().map(|p|&p.key),"authored_camera":self.loaded.as_ref().and_then(|r|self.models.get(r)).is_some_and(|m|m.authored),"renders":self.frame,"asset_path":"native MPQ -> Myth prefab"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use survivors_core::{ClassId, RegionId};

    #[test]
    #[ignore = "requires original MPQs and a native GPU; switches a menu portrait through source Druid displays"]
    fn installed_player_portrait_switches_forms_without_replacing_dressed_human() {
        let data =
            std::env::var_os("MYTH_WOW_DATA").unwrap_or_else(|| r"Data".into());
        let menu = WowPackage::load_menu(Path::new(&data)).unwrap();
        let mut package = menu.load_region_for(RegionId::Elwynn, |_| {}).unwrap();
        let mut engine = Engine::new(
            RendererInitConfig::default(),
            crate::app::renderer_settings(),
        );
        pollster::block_on(engine.init_headless(128, 128, None)).unwrap();
        // Reproduce native startup: the portrait was constructed from the small
        // menu package, not the full-region package used by headless captures.
        let mut portrait = UnitPortrait::new(&engine, &menu).unwrap();
        assert!(!portrait.models.contains_key("display_2281"));
        assert!(!portrait.models.contains_key("display_892"));
        let appearance = menu
            .source
            .character_appearance(
                ClassId::Druid.raw(),
                crate::assets::content::MageAppearanceRequest {
                    display_ids: [0; 10],
                    weapon_sheathed: false,
                    show_helmet: true,
                },
            )
            .unwrap();
        portrait
            .queue_mage_appearance(&engine, &appearance)
            .unwrap();
        portrait.request(Some("mage".into()));
        for _ in 0..8 {
            portrait.render(&engine);
        }
        assert!(portrait.ready());
        let root = portrait.root;
        let human = portrait.models["mage"].prefab;
        let catalog_len = portrait.models.len();
        // Missing the second source model cannot partially install the first or
        // discard the still-renderable dressed Human.
        let cat = package.manifest["models"]
            .as_object_mut()
            .unwrap()
            .remove("display_892")
            .unwrap();
        assert!(UnitPortrait::prepare_player_forms(&engine, &package).is_err());
        assert_eq!(portrait.root, root);
        assert_eq!(portrait.models.len(), catalog_len);
        assert!(portrait.ready());
        package.manifest["models"]
            .as_object_mut()
            .unwrap()
            .insert("display_892".into(), cat);
        let prepared = UnitPortrait::prepare_player_forms(&engine, &package).unwrap();
        portrait.install_player_forms(prepared);
        assert_eq!(portrait.root, root);
        assert_eq!(portrait.models["mage"].prefab, human);
        assert_eq!(
            portrait.appearance_key.as_deref(),
            Some(appearance.key.as_str())
        );
        let output = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/all-content/form-portraits");
        std::fs::create_dir_all(&output).unwrap();
        let mut rows = Vec::new();
        let mut pixels_by_role = BTreeMap::new();
        for (index, role) in ["mage", "display_2281", "display_892", "mage"]
            .into_iter()
            .enumerate()
        {
            portrait.request(Some(role.into()));
            for _ in 0..8 {
                portrait.render(&engine);
            }
            assert!(portrait.ready(), "{role}: {}", portrait.stats());
            assert_eq!(portrait.loaded.as_deref(), Some(role));
            assert_eq!(portrait.models["mage"].prefab, human);
            assert_eq!(
                portrait.appearance_key.as_deref(),
                Some(appearance.key.as_str())
            );
            let pixels = portrait.renderer.readback_pixels().unwrap();
            assert_eq!(pixels.len(), 128 * 128 * 4);
            let distinct: std::collections::BTreeSet<_> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            assert!(distinct.len() > 16, "{role} rendered an empty portrait");
            let path = output.join(format!("{index}-{role}.png"));
            image::save_buffer(&path, &pixels, 128, 128, image::ColorType::Rgba8).unwrap();
            pixels_by_role.insert(role.to_string(), pixels);
            rows.push(serde_json::json!({"role":role,"portrait":portrait.stats(),
                "distinct_rgb":distinct.len(),"image":path}));
        }
        assert_ne!(pixels_by_role["mage"], pixels_by_role["display_2281"]);
        assert_ne!(pixels_by_role["mage"], pixels_by_role["display_892"]);
        assert_ne!(
            pixels_by_role["display_2281"],
            pixels_by_role["display_892"]
        );
        std::fs::write(output.join("validation.json"), serde_json::to_vec_pretty(
            &serde_json::json!({"passed":true,"evidence":"real menu-to-map catalog publication + original M2 portrait cameras + offscreen GPU; no OS input claim",
                "partial_failure_kept_existing_portrait":true,"dressed_human_lease_preserved":true,"cases":rows})
        ).unwrap()).unwrap();
    }
}
