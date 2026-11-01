//! Game actor/form catalog selection for Menilla's source-lit portrait view.
use super::wow_actor_pose::PreparedAppearanceRig;
use crate::assets::wow_assets::WowPackage;
use menilla_world::{
    presentation::preview::{ActorPreview, PreviewKind},
    runtime::actor_pose::PreparedPortraitCamera,
};
use myth::prelude::*;
use std::{collections::BTreeMap, error::Error, sync::Arc};
struct Model {
    resource: menilla_assets::PublishedModel,
    decoded: Arc<menilla_assets::DecodedModel>,
    portrait: Option<PreparedPortraitCamera>,
}
pub(crate) struct PlayerFormModels(BTreeMap<String, Model>);
struct PendingAppearance {
    key: String,
    model: Model,
}
pub struct UnitPortrait {
    preview: ActorPreview,
    models: BTreeMap<String, Model>,
    requested: Option<String>,
    loaded: Option<String>,
    appearance_key: Option<String>,
    pending_appearance: Option<PendingAppearance>,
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
    let portrait =
        benilla_formats::parse_m2_portrait_camera(&package.source.read_actor_source_bytes(source)?)
            .map(Into::into);
    let decoded = package
        .models
        .get(key)
        .cloned()
        .ok_or("portrait decoded model missing")?;
    let resource = menilla_assets::publish_model_scoped(&engine.assets, &decoded)?;
    Ok(Some(Model {
        resource,
        decoded,
        portrait,
    }))
}
impl UnitPortrait {
    pub fn new(engine: &Engine, package: &WowPackage) -> Result<Self, Box<dyn Error>> {
        let mut view = Self::empty(engine)?;
        for role in package.manifest["models"]
            .as_object()
            .ok_or("portrait models")?
            .keys()
        {
            view.prepare_model(engine, package, role)?;
        }
        Ok(view)
    }
    pub(crate) fn empty(engine: &Engine) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            preview: ActorPreview::empty(engine, PreviewKind::UnitPortrait)?,
            models: BTreeMap::new(),
            requested: None,
            loaded: None,
            appearance_key: None,
            pending_appearance: None,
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
        if !appearance.model["source_m2"].as_str().is_some_and(|path| {
            path.eq_ignore_ascii_case(model.decoded.metadata["source_m2"].as_str().unwrap_or(""))
        }) {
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
        let original = self
            .models
            .get("mage")
            .ok_or("mage portrait model missing")?;
        let portrait = rig.map_or(original.portrait, |r| r.portrait);
        let resource = menilla_assets::publish_appearance(&engine.assets, appearance)?;
        self.pending_appearance = Some(PendingAppearance {
            key: appearance.key.clone(),
            model: Model {
                resource,
                decoded: appearance.decoded.clone(),
                portrait,
            },
        });
        Ok(())
    }
    pub fn set_context(&mut self, context: menilla_world::presentation::preview::PreviewContext) {
        self.preview.set_context(context);
    }
    pub fn ready(&self) -> bool {
        self.requested.is_some() && self.requested == self.loaded && self.preview.ready()
    }
    pub fn texture_view(&self) -> wgpu::TextureView {
        self.preview.texture_view()
    }
    pub fn render(&mut self, engine: &Engine) {
        let Some(role) = self.requested.clone() else {
            return;
        };
        if role == "mage" {
            if let Some(pending) = &self.pending_appearance {
                match self.preview.set_model(
                    engine,
                    &pending.model.resource,
                    pending.model.portrait,
                    Some(pending.model.decoded.clone()),
                ) {
                    Ok(true) => {
                        let pending = self.pending_appearance.take().unwrap();
                        self.models.insert("mage".into(), pending.model);
                        self.appearance_key = Some(pending.key);
                        self.loaded = Some("mage".into());
                    }
                    Ok(false) => {}
                    Err(error) => eprintln!("portrait source model: {error:#}"),
                }
            }
        }
        if self.loaded.as_deref() != Some(role.as_str()) {
            let Some(model) = self.models.get(&role) else {
                return;
            };
            match self.preview.set_model(
                engine,
                &model.resource,
                model.portrait,
                Some(model.decoded.clone()),
            ) {
                Ok(true) => self.loaded = Some(role),
                Ok(false) => return,
                Err(error) => {
                    eprintln!("portrait source model: {error:#}");
                    return;
                }
            }
        }
        if let Err(error) = self.preview.render(engine, 0., 0.) {
            eprintln!("portrait render: {error:#}");
        }
    }
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"requested":self.requested,"loaded":self.loaded,"appearance":self.appearance_key,"pending_appearance":self.pending_appearance.as_ref().map(|p|&p.key),"authored_camera":self.loaded.as_ref().and_then(|r|self.models.get(r)).is_some_and(|m|m.portrait.is_some()),"renders":self.preview.frames(),"shared":self.preview.diagnostics(),"asset_path":"native MPQ -> Menilla source preview"})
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
            .character_appearance_with_identity(
                ClassId::Druid.raw(),
                menilla_assets::CharacterAppearanceRequest {
                    race_id: 1,
                    sex: 1,
                    skin: 0,
                    face: 0,
                    hair_style: 0,
                    hair_color: 0,
                    facial_hair: 0,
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
        let root = portrait.preview.diagnostics()["root"].clone();
        let human = portrait.models["mage"].resource.handle;
        let catalog_len = portrait.models.len();
        // Missing the second source model cannot partially install the first or
        // discard the still-renderable dressed Human.
        let cat = package.manifest["models"]
            .as_object_mut()
            .unwrap()
            .remove("display_892")
            .unwrap();
        assert!(UnitPortrait::prepare_player_forms(&engine, &package).is_err());
        assert_eq!(portrait.preview.diagnostics()["root"], root);
        assert_eq!(portrait.models.len(), catalog_len);
        assert!(portrait.ready());
        package.manifest["models"]
            .as_object_mut()
            .unwrap()
            .insert("display_892".into(), cat);
        let prepared = UnitPortrait::prepare_player_forms(&engine, &package).unwrap();
        portrait.install_player_forms(prepared);
        assert_eq!(portrait.preview.diagnostics()["root"], root);
        assert_eq!(portrait.models["mage"].resource.handle, human);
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
            assert_eq!(portrait.models["mage"].resource.handle, human);
            assert_eq!(
                portrait.appearance_key.as_deref(),
                Some(appearance.key.as_str())
            );
            let pixels = portrait.preview.readback_pixels().unwrap();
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
