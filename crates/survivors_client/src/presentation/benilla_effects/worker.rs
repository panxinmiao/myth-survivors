//! Cold effect resources cross the loading Worker in bounded individual parts.
//! Live particles, clocks and gameplay state are never transferred.
#[cfg(any(target_arch = "wasm32", test))]
use super::*;
#[cfg(any(target_arch = "wasm32", test))]
use menilla_assets::wire;
#[cfg(any(target_arch = "wasm32", test))]
use serde::{Deserialize, Serialize};

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Serialize, Deserialize)]
struct Header {
    chains: chains::ChainBeams,
    shake_data: ShakeData,
    world_objects: world_objects::WorldObjects,
    texture_paths: Vec<String>,
    source_blob_texture: Option<usize>,
    blood_catalog: menilla_assets::source_blood::BloodCatalog,
    blood_models: BTreeMap<u32, usize>,
    surface_prepared: menilla_world::runtime::source_surface_feedback::PreparedSurfaceFeedback,
    surface_textures: menilla_world::runtime::source_surface_feedback::SurfaceTextures,
    model_count: usize,
    model_cache: BTreeMap<String, usize>,
    auto_shot_weapons: BTreeMap<u32, Spell>,
    spells: Vec<Spell>,
    boss_spells: BTreeMap<u32, Spell>,
    #[serde(with = "json")]
    model_report: Value,
}

#[cfg(any(target_arch = "wasm32", test))]
enum PartData {
    Header(Header),
    Texture(usize, FxTexture),
    Model(usize, Model),
}
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct WorkerPart {
    key: String,
    data: PartData,
}
#[cfg(any(target_arch = "wasm32", test))]
impl WorkerPart {
    pub(crate) fn encode(self) -> Result<(&'static str, String, Vec<u8>)> {
        let (kind, bytes) = match self.data {
            PartData::Header(header) => ("effects_header", wire::encode(&header)?),
            PartData::Texture(index, texture) => {
                ("effects_texture", wire::encode(&(index, texture))?)
            }
            PartData::Model(index, model) => ("effects_model", wire::encode(&(index, model))?),
        };
        Ok((kind, self.key, bytes))
    }
}

#[cfg(any(target_arch = "wasm32", test))]
impl BenillaEffects {
    pub(crate) fn into_worker_parts(self) -> Result<Vec<WorkerPart>> {
        anyhow::ensure!(
            self.instances.is_empty() && self.aura_states.is_empty() && self.kit_plays == 0,
            "Only cold effect assets can cross the loading Worker"
        );
        anyhow::ensure!(
            self.textures.len() == self.texture_paths.len(),
            "Effect texture table mismatch"
        );
        let mut parts = Vec::with_capacity(1 + self.textures.len() + self.models.len());
        let texture_names = self.texture_paths.clone();
        parts.push(WorkerPart {
            key: String::new(),
            data: PartData::Header(Header {
                chains: self.chains,
                shake_data: self.shake_data,
                world_objects: self.world_objects,
                texture_paths: self.texture_paths,
                source_blob_texture: self.source_blob_texture,
                blood_catalog: self.blood_catalog,
                blood_models: self.blood_models,
                surface_prepared: self.surface_prepared,
                surface_textures: self.surface_textures,
                model_count: self.models.len(),
                model_cache: self.model_cache,
                auto_shot_weapons: self.auto_shot_weapons,
                spells: self.spells.into_iter().collect(),
                boss_spells: self.boss_spells,
                model_report: self.model_report,
            }),
        });
        parts.extend(
            self.textures
                .into_iter()
                .enumerate()
                .map(|(index, texture)| WorkerPart {
                    key: texture_names[index].clone(),
                    data: PartData::Texture(index, texture),
                }),
        );
        parts.extend(
            self.models
                .into_iter()
                .enumerate()
                .map(|(index, model)| WorkerPart {
                    key: model.path.clone(),
                    data: PartData::Model(index, model),
                }),
        );
        Ok(parts)
    }
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct WorkerReceiver {
    header: Option<Header>,
    textures: Vec<FxTexture>,
    models: Vec<Model>,
}
#[cfg(any(target_arch = "wasm32", test))]
impl WorkerReceiver {
    pub(crate) fn receive(&mut self, kind: &str, bytes: &[u8]) -> Result<()> {
        match kind {
            "effects_header" => {
                anyhow::ensure!(self.header.is_none(), "Duplicate Worker effect header");
                let header: Header = wire::decode(bytes)?;
                anyhow::ensure!(
                    header.spells.len() == SkillId::RUNTIME.len(),
                    "Effect payload spell schema mismatch"
                );
                anyhow::ensure!(
                    header.texture_paths.len() <= 32768 && header.model_count <= 32768,
                    "Worker effect catalog too large"
                );
                anyhow::ensure!(
                    header
                        .source_blob_texture
                        .is_none_or(|index| index < header.texture_paths.len()),
                    "Worker shadow texture index out of bounds"
                );
                anyhow::ensure!(
                    header.surface_textures.ring < header.texture_paths.len()
                        && header.surface_textures.wake < header.texture_paths.len()
                        && header
                            .surface_textures
                            .inks
                            .values()
                            .all(|&index| index < header.texture_paths.len())
                        && header
                            .surface_prepared
                            .inks
                            .keys()
                            .all(|id| header.surface_textures.inks.contains_key(id)),
                    "Worker surface-feedback texture index invalid"
                );
                anyhow::ensure!(
                    header
                        .blood_models
                        .values()
                        .all(|&index| index < header.model_count)
                        && header
                            .blood_catalog
                            .models()
                            .all(|effect| header.blood_models.contains_key(&effect.effect_id)),
                    "Worker blood model index invalid"
                );
                header.world_objects.validate_indices(header.model_count)?;
                self.textures.reserve(header.texture_paths.len());
                self.models.reserve(header.model_count);
                self.header = Some(header);
            }
            "effects_texture" => {
                let header = self
                    .header
                    .as_ref()
                    .context("Worker effect header missing")?;
                let (index, texture): (usize, FxTexture) = wire::decode(bytes)?;
                anyhow::ensure!(
                    index == self.textures.len() && index < header.texture_paths.len(),
                    "Worker effect texture order/count mismatch"
                );
                let expected = u64::from(texture.width) * u64::from(texture.height) * 4;
                anyhow::ensure!(
                    expected > 0 && expected == texture.rgba.len() as u64,
                    "Invalid Worker effect texture"
                );
                let (mut width, mut height) = (texture.width, texture.height);
                for mip in &texture.mipmaps {
                    anyhow::ensure!(
                        width > 1 || height > 1,
                        "Worker effect texture has extra mip levels"
                    );
                    width = (width / 2).max(1);
                    height = (height / 2).max(1);
                    anyhow::ensure!(
                        u64::from(width) * u64::from(height) * 4 == mip.len() as u64,
                        "Invalid Worker effect texture mip size"
                    );
                }
                self.textures.push(texture);
            }
            "effects_model" => {
                let header = self
                    .header
                    .as_ref()
                    .context("Worker effect header missing")?;
                let (index, model): (usize, Model) = wire::decode(bytes)?;
                anyhow::ensure!(
                    index == self.models.len() && index < header.model_count,
                    "Worker effect model order/count mismatch"
                );
                anyhow::ensure!(
                    model
                        .meshes
                        .iter()
                        .all(|mesh| mesh.texture < header.texture_paths.len()
                            && mesh
                                .stage1_texture
                                .is_none_or(|t| t < header.texture_paths.len()))
                        && model.emitters.iter().all(|emitter| emitter.texture
                            < header.texture_paths.len()
                            && emitter
                                .children
                                .iter()
                                .all(|child| child.texture < header.texture_paths.len())
                            && emitter
                                .geometry
                                .as_ref()
                                .is_none_or(|g| g
                                    .meshes
                                    .iter()
                                    .all(|m| m.texture < header.texture_paths.len()
                                        && m.stage1_texture
                                            .is_none_or(|t| t < header.texture_paths.len()))))
                        && model
                            .ribbons
                            .iter()
                            .all(|ribbon| ribbon.texture < header.texture_paths.len()),
                    "Worker effect model texture index invalid"
                );
                self.models.push(model);
            }
            _ => anyhow::bail!("Unknown Worker effect payload kind"),
        }
        Ok(())
    }
    pub(crate) fn finish(self) -> Result<BenillaEffects> {
        let header = self.header.context("Worker effect catalog missing")?;
        anyhow::ensure!(
            self.textures.len() == header.texture_paths.len()
                && self.models.len() == header.model_count,
            "Worker effect catalog incomplete"
        );
        anyhow::ensure!(
            header.model_cache.values().all(|&i| i < self.models.len()),
            "Invalid Worker model index"
        );
        let valid_spell = |spell: &Spell| {
            spell
                .bindings
                .iter()
                .all(|binding| binding.model < self.models.len())
                && spell
                    .shard
                    .is_none_or(|(model, _)| model < self.models.len())
        };
        anyhow::ensure!(
            header.spells.iter().all(valid_spell)
                && header.boss_spells.values().all(valid_spell)
                && header.auto_shot_weapons.values().all(valid_spell),
            "Invalid Worker effect spell binding"
        );
        let mut out = BenillaEffects::empty();
        out.chains = header.chains;
        out.shake_data = header.shake_data;
        out.world_objects = header.world_objects;
        out.textures = self.textures;
        out.texture_paths = header.texture_paths;
        out.source_blob_texture = header.source_blob_texture;
        out.blood_catalog = header.blood_catalog;
        out.blood_models = header.blood_models;
        out.surface_prepared = header.surface_prepared;
        out.surface_textures = header.surface_textures;
        out.models = self.models;
        out.model_cache = header.model_cache;
        out.auto_shot_weapons = header.auto_shot_weapons;
        out.spells = header
            .spells
            .try_into()
            .map_err(|_| anyhow::anyhow!("Effect schema mismatch"))?;
        out.boss_spells = header.boss_spells;
        out.model_report = header.model_report;
        Ok(out)
    }
}

pub(super) mod json {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<T: Serialize, S: Serializer>(value: &T, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&serde_json::to_string(value).map_err(serde::ser::Error::custom)?)
    }
    pub fn deserialize<'de, T: serde::de::DeserializeOwned, D: Deserializer<'de>>(
        d: D,
    ) -> Result<T, D::Error> {
        serde_json::from_str(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cold_effect_parts_round_trip_without_runtime_state() {
        let mut original = BenillaEffects::empty();
        original.spells[0].source = serde_json::json!({"id":133,"name":"火球术"});
        original.model_report = serde_json::json!({"models":[],"source":"owned MPQ"});
        original.shake_data.groups.insert(4, [15, 14, 15]);
        original.models.push(Model {
            path: "fixture.blood".into(),
            bounds: None,
            owner_reach: 0.,
            meshes: vec![],
            skeleton: Default::default(),
            globals: vec![],
            animations: vec![],
            idle_seq: None,
            emitters: vec![],
            ribbons: vec![],
        });
        original.blood_catalog =
            serde_json::from_value(serde_json::json!({"displays":{"1":1},"effects":{"1":[
            [{"effect_id":42,"path":"fixture.blood"},null],[null,null]]}}))
            .unwrap();
        original.blood_models.insert(42, 0);
        original
            .surface_prepared
            .inks
            .insert(77, "fixture.ink".into());
        original.surface_textures.inks.insert(77, 0);
        let mut receiver = WorkerReceiver::default();
        for part in original.into_worker_parts().unwrap() {
            let (kind, _, bytes) = part.encode().unwrap();
            receiver.receive(kind, &bytes).unwrap();
        }
        let decoded = receiver.finish().unwrap();
        assert_eq!(
            decoded.spells[0].source,
            serde_json::json!({"id":133,"name":"火球术"})
        );
        assert_eq!(
            decoded.model_report,
            serde_json::json!({"models":[],"source":"owned MPQ"})
        );
        assert_eq!(decoded.textures[0].rgba, [255; 4]);
        assert_eq!(decoded.shake_data.groups.get(&4), Some(&[15, 14, 15]));
        assert_eq!(decoded.blood_models.get(&42), Some(&0));
        assert_eq!(
            decoded
                .blood_catalog
                .effect(1, true, false)
                .unwrap()
                .effect_id,
            42
        );
        assert_eq!(
            decoded.surface_prepared.inks.get(&77).map(String::as_str),
            Some("fixture.ink")
        );
        assert_eq!(decoded.surface_textures.inks.get(&77), Some(&0));
        assert!(decoded.camera_shakes.is_empty());
        assert!(decoded.instances.is_empty());
        assert_eq!(decoded.run_id, u64::MAX);
    }
    #[test]
    fn incomplete_duplicate_and_invalid_texture_parts_are_rejected() {
        let mut live = BenillaEffects::empty();
        live.aura_states
            .sync([menilla_world::effects::aura_state::AuraFact {
                key: AuraKey {
                    owner: None,
                    spell_id: 118,
                },
                definition: Some(menilla_world::effects::aura_state::AuraDefinition {
                    effects: true,
                    ..Default::default()
                }),
            }]);
        assert!(
            live.into_worker_parts().is_err(),
            "an armed owner is runtime state even if its model slot was replaced"
        );
        let mut parts = BenillaEffects::empty()
            .into_worker_parts()
            .unwrap()
            .into_iter();
        let (kind, _, header) = parts.next().unwrap().encode().unwrap();
        let mut receiver = WorkerReceiver::default();
        receiver.receive(kind, &header).unwrap();
        assert!(receiver.receive(kind, &header).is_err());
        let invalid = wire::encode(&(
            0usize,
            FxTexture {
                width: 2,
                height: 2,
                rgba: vec![255; 4],
                mipmaps: Vec::new(),
            },
        ))
        .unwrap();
        assert!(receiver.receive("effects_texture", &invalid).is_err());
        assert!(receiver.finish().is_err());
        let mut bad = BenillaEffects::empty();
        bad.surface_textures.ring = 1;
        let (kind, _, header) = bad
            .into_worker_parts()
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .encode()
            .unwrap();
        assert!(WorkerReceiver::default().receive(kind, &header).is_err());
        let mut bad = BenillaEffects::empty();
        bad.blood_models.insert(42, 0);
        let (kind, _, header) = bad
            .into_worker_parts()
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
            .encode()
            .unwrap();
        assert!(WorkerReceiver::default().receive(kind, &header).is_err());
    }
}
