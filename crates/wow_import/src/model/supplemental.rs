//! Narrow, immutable recovery snapshot for omitted summon models and routed audio.
//! The original game owns all DBC/display/skin choices. No external DBC is loaded.
use super::*;
use std::{path::PathBuf, sync::Arc};

pub const SUPPLEMENTAL_ASSET_PATHS: [&str; 51] = [
    r"Creature\Egg\EggCreature.m2",
    r"Creature\Egg\EggCreature01.blp",
    r"Creature\Cocoon\Cocoon.m2",
    r"Creature\Cocoon\CocoonWrapping.blp",
    r"Sound\Item\Weapons\Mace2HMetal\2hMaceMetalHitFlesh1a.wav",
    r"Sound\Item\Weapons\Mace2HMetal\2hMaceMetalHitFlesh1b.wav",
    r"Sound\Item\Weapons\Mace2HMetal\2hMaceMetalHitFlesh1c.wav",
    r"Sound\Item\Weapons\Mace2HMetal\2hMaceMetalHitFleshCrit.wav",
    r"Sound\Item\Weapons\MissSwings\MissWhoosh2Handed.wav",
    r"Sound\Item\Weapons\Axe2H\m2hAxeHitWood1A.wav",
    r"Sound\Item\Weapons\Axe2H\m2hAxeHitWood1B.wav",
    r"Sound\Item\Weapons\Axe2H\m2hAxeHitWood1C.wav",
    r"Sound\Item\Weapons\Axe2H\m2hAxeHitWood1CritA.wav",
    r"Sound\Character\Human\Male\HumanMaleAggroA.wav",
    r"Sound\Creature\Boar\mWildBoarAggro1.wav",
    r"Sound\Creature\CryptFiend\CryptFiendAggro.wav",
    r"Sound\Creature\Gnoll\mGnollAggro1.wav",
    r"Sound\Creature\Kobold\mKoboldAggroA.wav",
    r"Sound\Creature\Murloc\mMurlocAggroOld.wav",
    r"Sound\Creature\Ogre\mOgreAggro1.wav",
    r"Sound\Creature\WaterElemental\WaterElementalAggro.wav",
    r"Sound\Creature\Wolf\mWolfAggro3.wav",
    r"Sound\Spells\EarthquakeCameraShake.wav",
    r"Sound\Spells\Heal_Low_Base.wav",
    r"Sound\Spells\KnockDown.wav",
    r"Sound\Spells\PreCastFrostMagicHigh.wav",
    r"Sound\Spells\PreCastHolyMagicHigh.wav",
    r"Sound\Spells\PreCastMageLow.wav",
    r"Sound\Spells\Rejuvenation.wav",
    r"Sound\Spells\Stealth.wav",
    r"Sound\Spells\Tradeskills\MiningHitA.wav",
    r"Sound\Spells\Tradeskills\MiningHitB.wav",
    r"Sound\Spells\Tradeskills\MiningHitC.wav",
    r"Sound\Spells\Tradeskills\MiningHitD.wav",
    r"Sound\Spells\Tradeskills\MiningHitE.wav",
    r"Sound\Spells\Vanish.wav",
    r"Sound\Ambience\ZoneAmbience\ForestScaryDay.wav",
    r"Sound\Character\Human\MaleNPC\HumanWarrior2\HumanMaleWarrior2Aggro.wav",
    r"Sound\Character\Human\MaleNPC\HumanWarrior2\HumanMaleWarrior2Death.wav",
    r"Sound\Creature\Carrion\mCarrionAggroA.wav",
    r"Sound\Creature\FleshGolem\FleshGolemAggroA.wav",
    r"Sound\Creature\Ghost\GhostAggroA.wav",
    r"Sound\Creature\Ghoul\mGhoulAggro2.wav",
    r"Sound\Creature\Skeleton\mArmoredSkeletonAggroA.wav",
    r"Sound\Creature\Tarantula\mTarantulaAggroA.wav",
    r"Sound\Creature\Wolf_Ghost\GhostWolfAggro1.wav",
    r"Sound\Creature\Wolf_Ghost\GhostWolfAggro2.wav",
    r"Sound\Creature\Wolf_Ghost\GhostWolfAggro3.wav",
    r"Sound\Creature\Wolf_Ghost\GhostWolfDeath.wav",
    r"Sound\Creature\Worgen\mWorgenAggroA.wav",
    r"Sound\Creature\Zombie\ZombieAggro.wav",
];
const KNOWN_BASE: &str = r"WoW-1.12.1/Data";
fn key(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}
fn allowed(path: &str) -> bool {
    SUPPLEMENTAL_ASSET_PATHS.iter().any(|p| key(p) == key(path))
}
fn model_allowed(path: &str) -> bool {
    [SUPPLEMENTAL_ASSET_PATHS[0], SUPPLEMENTAL_ASSET_PATHS[2]]
        .iter()
        .any(|p| key(p) == key(path))
}
#[derive(Clone)]
struct Asset {
    bytes: Arc<Vec<u8>>,
    archive: PathBuf,
}

/// Resolved once alongside the original MPQ source. Both the fingerprint and
/// every dependent reader consume these exact bytes, never a second env lookup.
#[derive(Clone, Default)]
pub struct SupplementalSource {
    base_path: Option<PathBuf>,
    assets: HashMap<String, Asset>,
}
impl SupplementalSource {
    pub fn from_environment(original: &Chain) -> Result<Self> {
        match std::env::var_os("MYTH_WOW_BASE_DATA") {
            Some(v) if v.is_empty() || v.to_string_lossy().eq_ignore_ascii_case("off") => {
                Ok(Self::default())
            }
            Some(v) => Self::from_path(original, Some(Path::new(&v))),
            None => Self::load(original, Some(Path::new(KNOWN_BASE)), false),
        }
    }
    /// Explicit optional policy, useful for deterministic callers and tests.
    /// None stays disabled for this snapshot even if the process env changes.
    pub fn from_path(original: &Chain, path: Option<&Path>) -> Result<Self> {
        Self::load(original, path, true)
    }
    fn load(original: &Chain, path: Option<&Path>, strict: bool) -> Result<Self> {
        // No optional disk access if all audited original paths already exist.
        // Delete markers also win: an external client must not resurrect them.
        if SUPPLEMENTAL_ASSET_PATHS
            .iter()
            .all(|p| original.find_file_archive(p).is_some())
        {
            return Ok(Self::default());
        }
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let prepare = || -> Result<Self> {
            let base = Chain::open(path)?;
            // The compatible local client has audio re-encodes in patch-3/4.
            // Recover only audited sound.MPQ bytes, never those local overrides.
            // Missing/corrupt sound.MPQ is optional even for an explicit Data
            // directory, and must not discard otherwise valid model recovery.
            let sound = std::fs::read_dir(path).ok().and_then(|entries| {
                entries.filter_map(Result::ok).find_map(|entry| {
                    entry
                        .file_name()
                        .eq_ignore_ascii_case("sound.MPQ")
                        .then(|| Chain::open(&entry.path()).ok())
                        .flatten()
                })
            });
            let mut result = Self {
                base_path: Some(std::fs::canonicalize(path)?),
                assets: HashMap::new(),
            };
            for name in SUPPLEMENTAL_ASSET_PATHS {
                let is_audio = key(name).starts_with("sound\\");
                let source = if is_audio {
                    let Some(sound) = &sound else { continue };
                    sound
                } else {
                    &base
                };
                if original.find_file_archive(name).is_none() && source.contains(name) {
                    let bytes = match source.read(name) {
                        Ok(bytes) => bytes,
                        Err(_) if is_audio => continue,
                        Err(error) => return Err(error),
                    };
                    result.assets.insert(
                        key(name),
                        Asset {
                            bytes: Arc::new(bytes),
                            archive: source
                                .find_file_archive(name)
                                .context("supplemental archive missing")?
                                .to_owned(),
                        },
                    );
                }
            }
            Ok(result)
        };
        match prepare() {
            Ok(source) => Ok(source),
            Err(error) if strict => Err(error.context("opening explicit MYTH_WOW_BASE_DATA")),
            // Discovery is a convenience; removed, empty or corrupt known data
            // never prevents use of the explicit proxy.
            Err(_) => Ok(Self::default()),
        }
    }
    pub fn base_path(&self) -> Option<&Path> {
        self.base_path.as_deref()
    }
    pub fn read(&self, original: &Chain, path: &str) -> Result<Vec<u8>> {
        if original.find_file_archive(path).is_some() {
            return original.read(path);
        }
        if allowed(path) {
            if let Some(asset) = self.assets.get(&key(path)) {
                return Ok(asset.bytes.as_ref().clone());
            }
        }
        original.read(path)
    }
    pub fn archive(&self, original: &Chain, path: &str) -> Option<PathBuf> {
        original
            .find_file_archive(path)
            .map(Path::to_owned)
            .or_else(|| self.assets.get(&key(path)).map(|a| a.archive.clone()))
    }
    pub fn read_actor(&self, original: &Chain, path: &str) -> Result<Vec<u8>> {
        if model_allowed(path) {
            self.read(original, path)
        } else {
            original.read(path)
        }
    }
}
pub(super) struct Recovered {
    pub bytes: Vec<u8>,
    pub meshes: Vec<RenderSubmesh>,
    pub textures: HashMap<String, benilla_formats::BlpMipChain>,
    pub provenance: Value,
}
pub(super) fn recover(
    original: &mut Chain,
    source: &str,
    skins: &[Option<String>],
    snapshot: &SupplementalSource,
) -> Result<Option<Recovered>> {
    if original.find_file_archive(source).is_some()
        || !model_allowed(source)
        || !snapshot.assets.contains_key(&key(source))
    {
        return Ok(None);
    }
    let bytes = snapshot.read_actor(original, source)?;
    let dir = source
        .rsplit_once('\\')
        .context("missing model directory")?
        .0;
    let meshes = benilla_formats::parse_m2_render_submeshes(&bytes, dir, skins)?;
    let mut textures = HashMap::new();
    let mut dependencies = Vec::new();
    for mesh in &meshes {
        for path in mesh
            .texture
            .iter()
            .chain(mesh.stage1.iter().filter_map(|s| s.texture.as_ref()))
        {
            if textures.contains_key(path) {
                continue;
            }
            let original_priority = original.find_file_archive(path).is_some();
            ensure!(
                original_priority || allowed(path),
                "supplemental dependency outside exact whitelist: {path}"
            );
            let data = snapshot.read(original, path)?;
            textures.insert(
                path.clone(),
                benilla_formats::blp_bytes_to_mip_chain(&data)?,
            );
            dependencies.push(json!({"path":path,"bytes":data.len(),"archive":snapshot.archive(original,path),"original_priority":original_priority}));
        }
    }
    Ok(Some(Recovered {
        bytes,
        meshes,
        textures,
        provenance: json!({"policy":"missing-egg-cocoon-only-v2-pinned","base_data":snapshot.base_path(),
        "source_archive":snapshot.archive(original,source),"original_dbc_preserved":true,"dependencies":dependencies}),
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_whitelist_excludes_other_files_in_same_directory() {
        assert!(allowed("creature/egg/eggcreature01.blp"));
        assert!(!allowed(r"Creature\Egg\EggCreature02.blp"));
        assert!(!allowed(r"Creature\Cocoon\Other.blp"));
        assert!(!allowed(r"DBFilesClient\CreatureModelData.dbc"));
        assert!(allowed(r"sound/spells/rejuvenation.wav"));
        assert!(!allowed(r"Sound\Spells\Rejuvenation2.wav"));
        let unique: std::collections::HashSet<_> = SUPPLEMENTAL_ASSET_PATHS
            .iter()
            .map(|path| key(path))
            .collect();
        assert_eq!(unique.len(), SUPPLEMENTAL_ASSET_PATHS.len());
    }
    #[test]
    #[ignore = "requires installed source and compatible local WoW MPQs"]
    fn supplemental_audio_is_exact_base_archive_and_original_stays_authoritative() {
        let original = Chain::open(Path::new(r"Data")).unwrap();
        let full = Chain::open(Path::new(KNOWN_BASE)).unwrap();
        let sound_path = Path::new(KNOWN_BASE).join("sound.MPQ");
        let sound = Chain::open(&sound_path).unwrap();
        let on = SupplementalSource::from_path(&original, Some(Path::new(KNOWN_BASE))).unwrap();
        let off = SupplementalSource::from_path(&original, None).unwrap();
        for name in SUPPLEMENTAL_ASSET_PATHS
            .iter()
            .filter(|p| key(p).starts_with("sound\\"))
        {
            assert!(original.find_file_archive(name).is_none(), "{name}");
            let expected = sound.read(name).unwrap();
            assert_eq!(&expected[..4], b"RIFF", "{name}");
            assert_eq!(on.read(&original, name).unwrap(), expected, "{name}");
            assert_eq!(
                on.archive(&original, name),
                Some(sound_path.clone()),
                "{name}"
            );
            assert!(off.read(&original, name).is_err(), "{name}");
            // A primary chain may contain its own higher-priority versions;
            // neither availability nor provenance may override those bytes.
            assert_eq!(
                on.read(&full, name).unwrap(),
                full.read(name).unwrap(),
                "{name}"
            );
            assert_eq!(
                on.archive(&full, name).as_deref(),
                full.find_file_archive(name),
                "{name}"
            );
        }
    }
    #[test]
    #[ignore = "requires installed source and compatible local WoW MPQs"]
    fn exact_models_recover_dependencies_and_preserve_original_priority() {
        let base_path = Path::new(KNOWN_BASE);
        let mut original = Chain::open(Path::new(r"Data")).unwrap();
        let on = SupplementalSource::from_path(&original, Some(base_path)).unwrap();
        let off = SupplementalSource::from_path(&original, None).unwrap();
        let catalog = load_creature_catalog(&mut original).unwrap();
        for display in [10056, 16213] {
            let model = catalog.model(display).unwrap();
            let source = model_path(&model.model_path);
            assert!(recover(&mut original, &source, &model.textures, &off)
                .unwrap()
                .is_none());
            assert!(off.read_actor(&original, &source).is_err());
            let recovered = recover(&mut original, &source, &model.textures, &on)
                .unwrap()
                .unwrap();
            assert!(!recovered.meshes.is_empty());
            assert_eq!(on.read_actor(&original, &source).unwrap(), recovered.bytes);
            assert!(!recovered.textures.is_empty());
            assert!(recovered.textures.values().all(|t| !t.mips.is_empty()));
            let mut full = Chain::open(base_path).unwrap();
            let unavailable =
                SupplementalSource::from_path(&full, Some(Path::new("unavailable-client")))
                    .unwrap();
            assert!(recover(&mut full, &source, &model.textures, &unavailable)
                .unwrap()
                .is_none());
        }
        assert!(
            SupplementalSource::load(&original, Some(Path::new(".")), false)
                .unwrap()
                .assets
                .is_empty()
        );
        assert!(SupplementalSource::from_path(&original, Some(Path::new("."))).is_err());
    }
    #[test]
    #[ignore = "requires installed source and compatible local WoW MPQs"]
    fn recovered_summons_decode_as_native_animated_models() {
        let mut original = Chain::open(Path::new(r"Data")).unwrap();
        let on = SupplementalSource::from_path(&original, Some(Path::new(KNOWN_BASE))).unwrap();
        let models = decode_selected_models_with_supplemental(
            &mut original,
            Some(&["enemy_9600", "enemy_9607"]),
            &on,
        )
        .unwrap();
        let off = SupplementalSource::default();
        let proxies = decode_selected_models_with_supplemental(
            &mut original,
            Some(&["enemy_9600", "enemy_9607"]),
            &off,
        )
        .unwrap();
        let mut evidence = serde_json::Map::new();
        for (role, display) in [("enemy_9600", 10056), ("enemy_9607", 16213)] {
            let model = &models[role];
            assert_eq!(model.metadata["display_id"], display);
            assert_eq!(model.metadata["source_missing"], false);
            assert_eq!(proxies[role].metadata["source_missing"], true);
            assert_eq!(
                model.metadata["supplemental_recovery"]["original_dbc_preserved"],
                true
            );
            assert!(!model.bones.is_empty());
            assert!(model.clips.iter().any(|clip| clip.name == "death"));
            assert!(!model.textures.is_empty());
            assert_eq!(model.metadata["validation"]["finite_geometry"], true);
            assert_eq!(model.metadata["validation"]["indices_in_range"], true);
            evidence.insert(role.into(), model.metadata.clone());
        }
        if let Some(path) = std::env::var_os("MYTH_SUMMON_AUDIT") {
            let path = PathBuf::from(path);
            assert!(path.is_absolute(), "MYTH_SUMMON_AUDIT must be absolute");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
        }
    }
}
