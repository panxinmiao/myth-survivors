//! Game host inputs for Menilla's one source atmosphere owner.
use super::*;
use menilla_world::atmosphere::{Atmosphere, AtmosphereWind};
use myth::renderer::graph::core::{GraphBlackboard, RenderGraph};

pub(super) struct WorldEnvironment {
    atmosphere: Option<Atmosphere>,
    minute: f32,
    seconds: f64,
    delta: f32,
    active: bool,
    error: Option<String>,
}

impl WorldEnvironment {
    pub(super) fn set_source_config(
        &mut self,
        config: menilla_world::runtime::source_environment_config::SourceEnvironmentConfig,
    ) {
        if let Some(atmosphere) = &mut self.atmosphere {
            atmosphere.set_source_config(config);
        }
    }
    pub(super) fn surface_clock(&self) -> (f32, f32) {
        (self.seconds as f32, self.delta)
    }
    pub(super) fn new(
        engine: &mut Engine,
        package: &WowPackage,
        lights: Arc<menilla_assets::source_light_gpu::SourceLightBindings>,
    ) -> Result<Self, Box<dyn Error>> {
        let atmosphere = if package.region_ready() {
            let data = package
                .atmosphere
                .as_deref()
                .ok_or("missing atmosphere assets")?;
            let environment = package
                .environment
                .as_deref()
                .ok_or("missing source environment")?;
            let origin = array3(&package.manifest["region"]["center_wow"])
                .map(menilla_assets::wow_to_myth)
                .ok_or("missing environment origin")?;
            let scene = engine
                .scene_manager
                .active_scene_mut()
                .ok_or("missing world scene")?;
            let mut atmosphere =
                Atmosphere::from_assets(&engine.assets, scene, data, environment, origin, lights)?;
            atmosphere.prepare(engine);
            Some(atmosphere)
        } else {
            None
        };
        Ok(Self {
            atmosphere,
            minute: 720.,
            seconds: 0.,
            delta: 0.,
            active: false,
            error: None,
        })
    }

    pub(super) fn configure(&mut self, minute: u32, weather: Option<&str>) {
        self.minute = minute as f32;
        if let Some(atmosphere) = &mut self.atmosphere {
            atmosphere.set_weather_script(weather.unwrap_or(""));
        }
    }

    /// Weather resolves before the frame's room/light election. Its clock is
    /// independent of paused creature animation, as in the source viewer.
    pub(super) fn begin_frame(&mut self, dt: f32, position: Vec3, facing: Vec3, speed: f32) {
        self.delta = dt;
        self.seconds += f64::from(dt);
        if let Some(atmosphere) = &mut self.atmosphere {
            atmosphere.weather.tick(self.seconds);
            atmosphere.set_wind(AtmosphereWind {
                position,
                facing,
                planar_speed: speed,
            });
        }
    }

    pub(super) fn light_inputs(&self) -> (f32, f32) {
        (
            self.minute,
            self.atmosphere
                .as_ref()
                .map_or(0., |a| a.weather.state.sky_density),
        )
    }

    pub(super) fn sync(
        &mut self,
        scene: &mut Scene,
        source: &menilla_world::runtime::scene_state::SourceSceneState,
        catalog: Option<&benilla_formats::LightCatalog>,
    ) {
        self.sync_camera(scene, source, catalog, self.delta);
    }

    pub(super) fn refresh_camera(
        &mut self,
        scene: &mut Scene,
        source: &menilla_world::runtime::scene_state::SourceSceneState,
        catalog: Option<&benilla_formats::LightCatalog>,
    ) {
        self.sync_camera(scene, source, catalog, 0.);
    }

    fn sync_camera(
        &mut self,
        scene: &mut Scene,
        source: &menilla_world::runtime::scene_state::SourceSceneState,
        catalog: Option<&benilla_formats::LightCatalog>,
        delta: f32,
    ) {
        let Some(atmosphere) = &mut self.atmosphere else {
            return;
        };
        self.active = false;
        if let (Some(sample), Some(catalog)) = (source.atmosphere_sample(), catalog) {
            match atmosphere.sync_sample(scene, &sample, catalog, self.seconds, delta) {
                Ok(()) => {
                    self.active = true;
                    self.error = None;
                    return;
                }
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
        atmosphere.hide(scene);
    }

    pub(super) fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        bb: GraphBlackboard,
        plain: &'a menilla_world::presentation::SourceGammaPresentation,
    ) -> GraphBlackboard {
        if self.active {
            self.atmosphere
                .as_mut()
                .expect("active atmosphere")
                .wire(graph, bb)
        } else {
            plain.wire(graph, bb)
        }
    }

    pub(super) fn diagnostics(&self) -> Value {
        json!({"active":self.active,"error":self.error,"minute":self.minute,"seconds":self.seconds,
            "source":self.atmosphere.as_ref().map(Atmosphere::audit)})
    }
}

impl WowWorld {
    pub(crate) fn set_source_environment_config(
        &mut self,
        config: menilla_world::runtime::source_environment_config::SourceEnvironmentConfig,
    ) {
        self.source_scene.set_view_distance(config.farclip);
        self.environment.set_source_config(config);
    }
}
