//! An opened MPQ snapshot and bounded, thread-safe CPU decode caches.
use anyhow::{anyhow, Context, Result};
use benilla_formats::Chain;
use menilla_assets::{
    source_cache::{AppearanceCache, ModelCache},
    CharacterAppearanceRequest, DecodedModel,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::time::UNIX_EPOCH;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const APPEARANCE_CAPACITY: usize = 8;
const ACTOR_CACHE_CAPACITY: usize = 96;
pub use menilla_assets::NativeAppearance;

struct SourceState {
    chain: Chain,
    creatures: Option<Arc<benilla_formats::CreatureCatalog>>,
    spells: Option<Arc<menilla_assets::spell_visual::SourceSpellCatalog>>,
    actors: ModelCache,
    pickups: Option<BTreeMap<String, Arc<DecodedModel>>>,
    appearances: AppearanceCache,
}
fn cached_creatures(state: &mut SourceState) -> Result<Arc<benilla_formats::CreatureCatalog>> {
    if let Some(catalog) = &state.creatures {
        return Ok(catalog.clone());
    }
    let catalog = Arc::new(benilla_formats::load_creature_catalog(&mut state.chain)?);
    state.creatures = Some(catalog.clone());
    Ok(catalog)
}

pub struct WowSource {
    state: Mutex<SourceState>,
    supplemental: super::SupplementalSource,
    pub data: PathBuf,
    pub fingerprint: String,
    pub provenance: Value,
}
impl WowSource {
    pub fn open(data: &Path) -> Result<Self> {
        Self::open_with_policy(data, None)
    }
    #[cfg(test)]
    fn open_with_supplemental(data: &Path, base_path: Option<PathBuf>) -> Result<Self> {
        Self::open_with_policy(data, Some(base_path))
    }
    #[cfg(target_arch = "wasm32")]
    fn open_with_policy(data: &Path, _base_override: Option<Option<PathBuf>>) -> Result<Self> {
        let chain = Chain::open(data)?;
        let bundle = super::asset_bundle::descriptor(&chain)?
            .context("Web assets must come from an independent Myth bundle")?;
        let fingerprint = format!("{:x}", Sha256::digest(serde_json::to_vec(&bundle)?));
        let supplemental = super::SupplementalSource::from_path(&chain, None)?;
        let provenance = json!({"format":"myth-http-assets-v1","source_snapshot":fingerprint,
            "archives":[{"transport":"HTTP","base":data}],"asset_bundle":bundle,
            "supplemental_base":null,"cache":"browser HTTP cache and bounded decoded model cache",
            "benilla_commit":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3"});
        Ok(Self {
            state: Mutex::new(SourceState {
                chain,
                creatures: None,
                spells: None,
                actors: ModelCache::new(ACTOR_CACHE_CAPACITY),
                pickups: None,
                appearances: AppearanceCache::new(APPEARANCE_CAPACITY),
            }),
            data: data.to_owned(),
            fingerprint,
            provenance,
            supplemental,
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn open_with_policy(data: &Path, base_override: Option<Option<PathBuf>>) -> Result<Self> {
        let data = std::fs::canonicalize(data)
            .with_context(|| format!("opening MPQ source {}", data.display()))?;
        let chain = Chain::open(&data)?;
        let bundle = super::asset_bundle::descriptor(&chain)?;
        let supplemental = match base_override {
            Some(path) => super::SupplementalSource::from_path(&chain, path.as_deref())?,
            None => super::SupplementalSource::from_environment(&chain)?,
        };
        let base_path = supplemental.base_path().map(Path::to_owned);
        let mut paths = if data.is_dir() {
            std::fs::read_dir(&data)?
                .filter_map(|r| r.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("mpq")))
                .collect::<Vec<_>>()
        } else {
            vec![data.clone()]
        };
        paths.sort();
        let mut archives = Vec::new();
        let mut digest = Sha256::new();
        digest.update(b"myth-native-v1;benilla-03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3");
        if let Some(bundle) = &bundle {
            digest.update(serde_json::to_vec(bundle)?);
        }
        for path in paths {
            let meta = std::fs::metadata(&path)?;
            let modified = meta.modified()?.duration_since(UNIX_EPOCH)?.as_nanos();
            let name = path.to_string_lossy().to_string();
            digest.update(name.as_bytes());
            digest.update(meta.len().to_le_bytes());
            digest.update(modified.to_le_bytes());
            archives.push(
                json!({"path":name,"bytes":meta.len(),"modified_unix_ns":modified.to_string()}),
            );
        }
        // Hash the actual DBC bytes used to resolve bodies and equipment as well as
        // archive metadata. This is a session identity, not a full archive checksum.
        for name in [
            r"DBFilesClient\CreatureDisplayInfo.dbc",
            r"DBFilesClient\CreatureModelData.dbc",
            r"DBFilesClient\ItemDisplayInfo.dbc",
            r"DBFilesClient\ChrRaces.dbc",
            r"DBFilesClient\CharHairGeosets.dbc",
            r"DBFilesClient\CharSections.dbc",
            r"DBFilesClient\CharacterFacialHairStyles.dbc",
            r"DBFilesClient\HelmetGeosetVisData.dbc",
        ] {
            digest.update(name.as_bytes());
            digest.update(chain.read(name)?);
        }
        // Only the exact audited model/skin/audio paths may use a compatible
        // local client. Hash the same pinned bytes used by consumers so a repaired
        // installation or changed optional base invalidates actor/region caches.
        let mut supplemental_provenance = Vec::new();
        digest.update(b"missing-dependency-snapshot-v2");
        digest.update(serde_json::to_vec(&base_path)?);
        for name in super::SUPPLEMENTAL_ASSET_PATHS {
            digest.update(name.as_bytes());
            if let Ok(bytes) = supplemental.read(&chain, name) {
                digest.update([1]);
                digest.update(&bytes);
                supplemental_provenance.push(json!({"path":name,"available":true,"archive":supplemental.archive(&chain,name),"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(&bytes))}));
            } else {
                digest.update([0]);
                supplemental_provenance.push(json!({"path":name,"available":false}));
            }
        }
        let fingerprint = format!("{:x}", digest.finalize());
        let provenance = json!({"format":"myth-native-v1","source_snapshot":fingerprint,"fingerprint_policy":"SHA256 of archive path/size/mtime snapshot plus appearance DBC contents and immutable exact supplemental dependency bytes; not full MPQ checksums","archives":archives,"supplemental_base":base_path,"supplemental_policy":"Primary paths and delete markers always win; exact allowlist only. Supplemental models/textures use the compatible MPQ chain; legacy supplemental audio uses only sound.MPQ; regional, class and active creature audio additions use audited file hashes from exactly sound.MPQ or patch.MPQ, never local patch-3/4 re-encodes. Missing optional audio does not discard model recovery.","supplemental_dependencies":supplemental_provenance,"cache":"in-memory only; source reopened every process","benilla_commit":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3"});
        let mut provenance = provenance;
        provenance["asset_bundle"] = bundle.into();
        Ok(Self {
            state: Mutex::new(SourceState {
                chain,
                creatures: None,
                spells: None,
                actors: ModelCache::new(ACTOR_CACHE_CAPACITY),
                pickups: None,
                appearances: AppearanceCache::new(APPEARANCE_CAPACITY),
            }),
            data,
            supplemental,
            fingerprint,
            provenance,
        })
    }
    pub fn with_chain<T>(&self, f: impl FnOnce(&mut Chain) -> Result<T>) -> Result<T> {
        f(&mut self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?
            .chain)
    }
    /// One immutable Menilla catalog per source session. Cold FX and audio
    /// preparation share its definitions; a new MPQ session gets a fresh cache.
    pub(crate) fn spell_visuals(
        &self,
    ) -> Result<Arc<menilla_assets::spell_visual::SourceSpellCatalog>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        if let Some(catalog) = &state.spells {
            return Ok(catalog.clone());
        }
        let catalog = Arc::new(menilla_assets::spell_visual::SourceSpellCatalog::load(
            &mut state.chain,
        )?);
        state.spells = Some(catalog.clone());
        Ok(catalog)
    }
    pub fn creatures(&self) -> Result<Arc<benilla_formats::CreatureCatalog>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        cached_creatures(&mut state)
    }
    pub fn read_actor_source_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        self.supplemental.read_actor(&state.chain, path)
    }
    pub fn read_supplemental_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        self.supplemental.read(&state.chain, path)
    }
    pub fn supplemental_snapshot(&self) -> super::SupplementalSource {
        self.supplemental.clone()
    }
    pub fn actor(&self, name: &str) -> Result<Arc<DecodedModel>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        if let Some(model) = state.actors.get(name) {
            return Ok(model);
        }
        let creatures = cached_creatures(&mut state)?;
        let mut decoded = super::model::decode_selected_models_with_catalog(
            &mut state.chain,
            Some(&[name]),
            &self.supplemental,
            &creatures,
        )?;
        let model = Arc::new(
            decoded
                .remove(name)
                .with_context(|| format!("unknown actor {name}"))?,
        );
        state.actors.insert(name.into(), model.clone());
        Ok(model)
    }
    pub fn actors(&self) -> Result<BTreeMap<String, Arc<DecodedModel>>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        let names = [
            "mage",
            "monster",
            "hogger",
            "mother_fang",
            "rhahk_zor",
            "mr_smite",
            "edwin_van_cleef",
            "enemy_600",
            "enemy_601",
            "enemy_602",
            "enemy_603",
            "enemy_604",
            "enemy_605",
            "enemy_606",
            "enemy_607",
            "enemy_608",
            "enemy_609",
            "enemy_610",
            "enemy_611",
            "sheep",
            "enemy_9600",
            "water_elemental",
        ];
        for name in names {
            if state.actors.contains_key(name) {
                state.actors.touch(name);
            }
        }
        let missing: Vec<_> = names
            .into_iter()
            .filter(|name| !state.actors.contains_key(*name))
            .collect();
        if !missing.is_empty() {
            let creatures = cached_creatures(&mut state)?;
            for (key, model) in super::model::decode_selected_models_with_catalog(
                &mut state.chain,
                Some(&missing),
                &self.supplemental,
                &creatures,
            )? {
                state.actors.insert(key, Arc::new(model));
            }
        }
        // The startup package requests only these actors even if this source
        // has previously decoded another region's catalog.
        Ok(names
            .into_iter()
            .filter_map(|name| {
                state
                    .actors
                    .peek(name)
                    .map(|model| (name.to_owned(), model.clone()))
            })
            .collect())
    }
    pub fn pickups(&self) -> Result<BTreeMap<String, Arc<DecodedModel>>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        if state.pickups.is_none() {
            state.pickups = Some(
                super::decode_pickup_models(&mut state.chain)?
                    .into_iter()
                    .map(|(k, v)| (k, Arc::new(v)))
                    .collect(),
            );
        }
        Ok(state.pickups.as_ref().unwrap().clone())
    }
    /// Full source identity, including race, sex and customization.
    pub fn character_appearance_with_identity(
        &self,
        class_id: u8,
        request: CharacterAppearanceRequest,
    ) -> Result<NativeAppearance> {
        anyhow::ensure!(
            matches!(class_id, 1 | 2 | 3 | 4 | 5 | 7 | 8 | 9 | 11),
            "Unsupported character class {class_id}"
        );
        let key = super::CharacterAppearanceCacheKey::new(&self.fingerprint, class_id, request)
            .asset_key();
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow!("MPQ source lock poisoned"))?;
        if let Some(result) = state.appearances.get(&key) {
            return Ok(result);
        }
        let creatures = cached_creatures(&mut state)?;
        let mut decoded = super::model::decode_character_appearance_with_catalog(
            &mut state.chain,
            class_id,
            request,
            &creatures,
        )?;
        decoded.metadata["appearance_request"] = serde_json::to_value(request)?;
        decoded.metadata["source_snapshot"] = json!(self.fingerprint);
        decoded.metadata["wardrobe_cache_key"] = json!(key);
        decoded.metadata["asset_key"] = json!(key);
        Ok(state.appearances.insert(key, decoded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires installed survivors and compatible local WoW MPQs"]
    fn optional_source_availability_changes_snapshot_without_env_mutation() {
        let data = Path::new(r"Data");
        let enabled = WowSource::open_with_supplemental(
            data,
            Some(PathBuf::from(
                r"WoW-1.12.1/Data",
            )),
        )
        .unwrap();
        let disabled = WowSource::open_with_supplemental(data, None).unwrap();
        assert_ne!(enabled.fingerprint, disabled.fingerprint);
        let on = enabled.provenance["supplemental_dependencies"]
            .as_array()
            .unwrap();
        let off = disabled.provenance["supplemental_dependencies"]
            .as_array()
            .unwrap();
        assert_eq!(
            on.len(),
            crate::assets::content::SUPPLEMENTAL_ASSET_PATHS.len()
        );
        assert!(
            on.iter()
                .all(|v| v["available"] == true
                    && v["sha256"].as_str().is_some_and(|s| s.len() == 64))
        );
        assert!(off.iter().all(|v| v["available"] == false));
        assert_eq!(
            enabled.provenance["archives"],
            disabled.provenance["archives"]
        );
        // Disabled is a real per-source policy, not only a different hash.
        // Neither decoding nor later bounds/portrait reads can rediscover base.
        for role in ["enemy_9600", "enemy_9607"] {
            let restored = enabled.actor(role).unwrap();
            let proxy = disabled.actor(role).unwrap();
            assert_eq!(restored.metadata["source_missing"], false);
            assert_eq!(proxy.metadata["source_missing"], true);
            let path = restored.metadata["source_m2"].as_str().unwrap();
            assert!(enabled.read_actor_source_bytes(path).is_ok());
            assert!(disabled.read_actor_source_bytes(path).is_err());
        }
    }

    #[test]
    #[ignore = "requires installed MPQ files (MYTH_WOW_DATA)"]
    fn class_is_part_of_native_identity_and_warrior_starter_is_not_mage_art() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let source = WowSource::open(Path::new(&data)).unwrap();
        let request = menilla_assets::CharacterAppearanceRequest {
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
        };
        let mage = source
            .character_appearance_with_identity(8, request)
            .unwrap();
        let warrior = source
            .character_appearance_with_identity(1, request)
            .unwrap();
        assert_ne!(mage.key, warrior.key);
        assert_eq!(mage.model["appearance"]["class"], json!(8));
        assert_eq!(warrior.model["appearance"]["class"], json!(1));
        assert_eq!(
            warrior.model["appearance"]["display_ids"],
            json!(request.display_ids)
        );
        // Fixed original nine-class outfit table (class_outfits.rs), rather
        // than the retired two-class leather/weapon-only fixture.
        assert_eq!(
            warrior.model["appearance"]["effective_display_ids"],
            json!([0, 26164, 16183, 3418, 3414, 25828, 4448, 25831, 563, 0])
        );
        let body_sources = warrior.model["appearance"]["body_texture_sources"].to_string();
        assert!(body_sources.contains("Plate_A_01Silver"));
        assert!(!body_sources.contains("Robe_A_01Indigo"));
        let attachments = warrior.model["appearance"]["attachments"]
            .as_array()
            .unwrap();
        assert_eq!(attachments.len(), 3);
        let attachment_ids: Vec<_> = attachments
            .iter()
            .map(|item| {
                (
                    item["display_id"].as_u64().unwrap(),
                    item["attachment"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(attachment_ids, [(26164, 6), (26164, 5), (563, 1)]);
        let cached = source
            .character_appearance_with_identity(1, request)
            .unwrap();
        assert!(Arc::ptr_eq(&warrior.decoded, &cached.decoded));
        let explicit = source
            .character_appearance_with_identity(8, request)
            .unwrap();
        assert_eq!(explicit.key, mage.key);
        assert!(Arc::ptr_eq(&mage.decoded, &explicit.decoded));
        // Warlock (9) is supported by the nine-class catalog; 6 is not a
        // playable class ID in the fixed source version.
        assert!(source
            .character_appearance_with_identity(6, request)
            .is_err());

        // The starter Hunter bow keeps a live item palette after the authored
        // body. Exercise the same preparation and canonical Worker payload as
        // entering the game, for its drawn world and sheathed adjacent state.
        for weapon_sheathed in [false, true] {
            let hunter = source
                .character_appearance_with_identity(
                    3,
                    menilla_assets::CharacterAppearanceRequest {
                        race_id: survivors_core::default_race_for_class(
                            survivors_core::ClassId::Hunter,
                        )
                        .raw(),
                        weapon_sheathed,
                        ..request
                    },
                )
                .unwrap();
            let body_count = hunter
                .decoded
                .source_rig
                .as_ref()
                .unwrap()
                .skeleton
                .bones
                .len();
            let palette_count = hunter.decoded.bones.len();
            let bow = hunter.model["appearance"]["attachments"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["display_id"] == 2786)
                .expect("source Hunter starter bow");
            assert_eq!(bow["requires_live_palette"], true);
            assert!(palette_count > body_count);
            let rig = crate::presentation::wow_actor_pose::prepare_appearance_rig(
                &source,
                survivors_core::ClassId::Hunter,
                &hunter,
            )
            .unwrap();
            let model_wire = menilla_assets::wire::encode(hunter.decoded.as_ref()).unwrap();
            let decoded: DecodedModel = menilla_assets::wire::decode(&model_wire).unwrap();
            let copied = NativeAppearance {
                key: hunter.key.clone(),
                model: decoded.metadata.clone(),
                decoded: Arc::new(decoded),
            };
            let rig_wire = rig.encode_worker().unwrap();
            let returned = crate::presentation::wow_actor_pose::PreparedAppearanceRig::
                decode_worker_with_model(&rig_wire, &copied).unwrap();
            returned.validate(&copied).unwrap();
            assert_eq!(returned.pose().skeleton.bones.len(), body_count);
            assert_eq!(copied.decoded.bones.len(), palette_count);

            let mut missing_item = copied.clone();
            let decoded = Arc::make_mut(&mut missing_item.decoded);
            decoded.bones.pop();
            decoded.metadata["validation"]["bones"] = json!(decoded.bones.len());
            missing_item.model = decoded.metadata.clone();
            assert!(
                returned.validate(&missing_item).is_err(),
                "missing bow palette accepted"
            );

            let mut wrong_body = copied;
            let decoded = Arc::make_mut(&mut wrong_body.decoded);
            Arc::make_mut(decoded.source_rig.as_mut().unwrap())
                .skeleton
                .bones
                .pop();
            assert!(crate::presentation::wow_actor_pose::PreparedAppearanceRig::
                decode_worker_with_model(&rig_wire, &wrong_body).is_err(),
                "changed authored body accepted");
            eprintln!("Hunter default bow: sheathed={weapon_sheathed} body_bones={body_count} palette_bones={palette_count}; canonical model/rig Worker roundtrip retained both");
        }
    }

    #[test]
    #[ignore = "requires installed MPQ files (MYTH_WOW_DATA)"]
    fn helmet_visibility_is_part_of_shared_native_appearance_identity() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let source = WowSource::open(Path::new(&data)).unwrap();
        let mut request = menilla_assets::CharacterAppearanceRequest {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            display_ids: [36440, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            weapon_sheathed: true,
            show_helmet: true,
        };
        let visible = source
            .character_appearance_with_identity(8, request)
            .unwrap();
        request.show_helmet = false;
        let hidden = source
            .character_appearance_with_identity(8, request)
            .unwrap();
        assert_ne!(visible.key, hidden.key);
        assert_eq!(visible.model["appearance"]["hair_visible"], json!(false));
        assert_eq!(hidden.model["appearance"]["hair_visible"], json!(true));
        assert_eq!(hidden.model["appearance"]["attachments"], json!([]));
        assert_eq!(
            hidden.model["appearance"]["display_ids"],
            json!(request.display_ids)
        );
        request.show_helmet = true;
        let restored = source
            .character_appearance_with_identity(8, request)
            .unwrap();
        assert!(Arc::ptr_eq(&visible.decoded, &restored.decoded));
        assert_eq!(visible.key, restored.key);
    }

    #[test]
    #[ignore = "requires independent MPQ bundle (MYTH_WOW_DATA)"]
    fn full_appearance_identity_is_cached_without_cross_race_or_customization_aliases() {
        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let source = WowSource::open(Path::new(&data)).unwrap();
        assert!(source.provenance["asset_bundle"].is_object());
        let legacy = menilla_assets::CharacterAppearanceRequest {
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
        };
        let original = source
            .character_appearance_with_identity(1, legacy)
            .unwrap();
        let mut request = legacy;
        request.sex = 0;
        let male = source
            .character_appearance_with_identity(1, request)
            .unwrap();
        assert_ne!(original.key, male.key);
        assert_ne!(original.model["source_m2"], male.model["source_m2"]);
        request.skin = 1;
        let skin = source
            .character_appearance_with_identity(1, request)
            .unwrap();
        assert_ne!(male.key, skin.key);
        assert_eq!(skin.model["appearance"]["skin"], 1);
        assert!(!Arc::ptr_eq(&male.decoded, &skin.decoded));
        let repeated = source
            .character_appearance_with_identity(1, request)
            .unwrap();
        assert!(Arc::ptr_eq(&skin.decoded, &repeated.decoded));
        request.skin = 255;
        assert!(source
            .character_appearance_with_identity(1, request)
            .is_err());
    }
}
