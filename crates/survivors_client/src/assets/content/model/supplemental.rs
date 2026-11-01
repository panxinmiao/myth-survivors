//! Narrow, immutable recovery snapshot for omitted summon models and routed audio.
//! The original game owns all DBC/display/skin choices. No external DBC is loaded.
use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, sync::Arc};
#[path = "class_audio_data.rs"]
mod class_audio_data;
#[path = "creature_voice_audio_data.rs"]
mod creature_voice_audio_data;
#[path = "region_audio_data.rs"]
mod region_audio_data;
use class_audio_data::{CLASS_PATCH_MPQ, CLASS_SOUND_MPQ};
use creature_voice_audio_data::{CREATURE_VOICE_PATCH_MPQ, CREATURE_VOICE_SOUND_MPQ};
use region_audio_data::{ADDITIONAL_REGION_SOUND_MPQ, REGION_PATCH_MPQ};

pub const SUPPLEMENTAL_ASSET_PATHS: [&str; 242] = [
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
    r"Creature\QuestObjects\Grad3.blp",
    r"Creature\ZigguratCrystal\GlowStar_Blue.blp",
    r"World\Azeroth\Deadmines\PassiveDoodads\GoblinMeltingPot\MeltingPotChain.blp",
    r"World\Expansion01\Doodads\HellfirePeninsula\DarkPortal\SmokePuff.blp",
    r"World\Generic\PassiveDoodads\DuelingFlag\Dust2B.blp",
    r"Sound\Ambience\WMOAmbience\BlackrockSpire.wav",
    r"Sound\Ambience\WMOAmbience\DarnassusNight.wav",
    r"Sound\Ambience\WMOAmbience\DungeonCatheadral.wav",
    r"Sound\Ambience\WMOAmbience\DungeonCrypt.wav",
    r"Sound\Ambience\WMOAmbience\MineStandardDungeon.wav",
    r"Sound\Ambience\WMOAmbience\mini-hive.wav",
    r"Sound\Ambience\ZoneAmbience\BeachDay.wav",
    r"Sound\Ambience\ZoneAmbience\BeachNight.wav",
    r"Sound\Ambience\ZoneAmbience\EnchantedForestNight.wav",
    r"Sound\Ambience\ZoneAmbience\ForestNormalNight.wav",
    r"Sound\Ambience\ZoneAmbience\ForestSnowNight.wav",
    r"Sound\Ambience\ZoneAmbience\JungleNight.wav",
    r"Sound\Ambience\ZoneAmbience\MarshNight.wav",
    r"Sound\Ambience\ZoneAmbience\PlainsDesertNight.wav",
    r"Sound\Ambience\ZoneAmbience\VolcanicDay.wav",
    r"Sound\Music\CityMusic\Orgrimmar\orgrimmar01-zone.mp3",
    r"Sound\Music\CityMusic\Orgrimmar\orgrimmar02-zone.mp3",
    r"Sound\Music\CityMusic\Stormwind\stormwind03-moment.mp3",
    r"Sound\Music\CityMusic\Stormwind\stormwind07-zone.mp3",
    r"Sound\Music\CityMusic\Stormwind\stormwind_highSeas-moment.mp3",
    r"Sound\Music\CityMusic\Thunderbluff\Thunderbluff Walking 01.mp3",
    r"Sound\Music\CityMusic\Thunderbluff\Thunderbluff Walking 02.mp3",
    r"Sound\Music\CityMusic\Thunderbluff\Thunderbluff Walking 03.mp3",
    r"Sound\Music\Musical Moments\battle\battle03.mp3",
    r"Sound\Music\Musical Moments\battle\battle05.mp3",
    r"Sound\Music\Musical Moments\gloomy\gloomy01.mp3",
    r"Sound\Music\Musical Moments\gloomy\gloomy02.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery01-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery02-zone.mp3",
    r"Sound\Music\Musical Moments\Sacred\Sacred01.mp3",
    r"Sound\Music\ZoneMusic\BarrenDry\DayBarrenDry03.mp3",
    r"Sound\Music\ZoneMusic\Desert\NightDesert01.mp3",
    r"Sound\Music\ZoneMusic\Desert\NightDesert02.mp3",
    r"Sound\Music\ZoneMusic\Desert\NightDesert03.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\DayEvilForest01.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\DayEvilForest02.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\DayEvilForest03.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\NightEvilForest01.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\NightEvilForest02.mp3",
    r"Sound\Music\ZoneMusic\EvilForest\NightEvilForest03.mp3",
    r"Sound\Music\ZoneMusic\SoggyPlace\soggyplace-zone2.mp3",
    r"Sound\Music\ZoneMusic\SoggyPlace\soggyplace-zone5.mp3",
    r"Sound\Ambience\WMOAmbience\LargeRoomToneNew.wav",
    r"Sound\Ambience\WMOAmbience\NaxxramasAbominationWing.wav",
    r"Sound\Ambience\WMOAmbience\NaxxramasDeathknightWing.wav",
    r"Sound\Ambience\WMOAmbience\NaxxramasEntrance.wav",
    r"Sound\Ambience\WMOAmbience\NaxxramasPlagueWing.wav",
    r"Sound\Ambience\WMOAmbience\NaxxramasSpiderWing.wav",
    r"Sound\Music\Musical Moments\mystery\mystery03-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery04-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery05-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery06-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery07-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery08-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery09-zone.mp3",
    r"Sound\Music\Musical Moments\mystery\mystery10-zone.mp3",
    r"Sound\Music\Musical Moments\ZulGurubVooDoo.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasAbominationWing1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasAbominationWing2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasAbominationWing3.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasFrostwyrm1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasFrostwyrm2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasFrostwyrm3.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasFrostwyrm4.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasPlagueBoss1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasPlagueWing1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasPlagueWing2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasPlagueWing3.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasSpiderBoss1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasSpiderBoss2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasSpiderWing1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasSpiderWing2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasSpiderWing3.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking1.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking2.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking3.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking4.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking5.mp3",
    r"Sound\Music\ZoneMusic\Naxxramas\NaxxramasWalking6.mp3",
    r"Creature\ZigguratCrystal\ZigguratCrystal.m2",
    r"Creature\ZigguratCrystal\ZigguratCrystal.blp",
    r"Creature\ZigguratCrystal\ZigguratCrystalEnvironmentMap.blp",
    r"Creature\ZigguratCrystal\ZigguratCrystalGlow.blp",
    r"Sound\Creature\Dragons\DragonAggro.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitStone1A.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitStone1B.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitStone1C.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitStone1Crit.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitWood1A.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitWood1B.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitWood1C.wav",
    r"Sound\Item\Weapons\Axe1H\m1hAxeHitWood1CritA.wav",
    r"Sound\Item\Weapons\Ethereal\Ethereal1H1.wav",
    r"Sound\Item\Weapons\Ethereal\Ethereal1H2.wav",
    r"Sound\Item\Weapons\Ethereal\Ethereal1H3.wav",
    r"Sound\Item\Weapons\MissSwings\MissWhoosh1Handed.wav",
    r"Sound\Item\Weapons\Unarmed\UnarmedAttackSmallA.wav",
    r"Sound\Spells\AspectofTheSnake.wav",
    r"Sound\Spells\BurningSpirit.wav",
    r"Sound\Spells\CounterSpell.wav",
    r"Sound\Spells\Cripple.wav",
    r"Sound\Spells\CthunEyeAttackLoop.wav",
    r"Sound\Spells\CurseofTounges.wav",
    r"Sound\Spells\DefensiveStance.wav",
    r"Sound\Spells\EnvelopingWindLoop.wav",
    r"Sound\Spells\FaerieFire.wav",
    r"Sound\Spells\Flamebreath.wav",
    r"Sound\Spells\FrostBreath.wav",
    r"Sound\Spells\HolyLight_Low_Head.wav",
    r"Sound\Spells\IceBarrirerState.wav",
    r"Sound\Spells\IceNuke_Impact.wav",
    r"Sound\Spells\NatureImpact.wav",
    r"Sound\Spells\PreCastFireHigh.wav",
    r"Sound\Spells\PreCastHolyMagicMedium.wav",
    r"Sound\Spells\PreCastNatureMagicMedium.wav",
    r"Sound\Spells\PreCastShadowMagicHigh.wav",
    r"Sound\Spells\Renew.wav",
    r"Sound\Spells\RestorationImpact.wav",
    r"Sound\Spells\Resurrection.wav",
    r"Sound\Spells\ShadowFormImpact.wav",
    r"Sound\Spells\ShadowWordFumble.wav",
    r"Sound\Spells\SpiritWolf.wav",
    r"Sound\Spells\Teleport.wav",
    r"Sound\Spells\WhirlwindLoop.wav",
    r"Sound\Creature\AncientProtector\mAncientDeath1.wav",
    r"Sound\Creature\AncientTreeOfWar\AncientTreeofWarAggro.wav",
    r"Sound\Creature\AncientTreeOfWar\AncientTreeofWarDeath.wav",
    r"Sound\Creature\Anusibath\AnusibathAggro.wav",
    r"Sound\Creature\Banshee\BansheeAggroA.wav",
    r"Sound\Creature\Basilisk\mBasiliskAggroA.wav",
    r"Sound\Creature\Bear\mBearAggroA.wav",
    r"Sound\Creature\Crab\CrabAggro.wav",
    r"Sound\Creature\CryptLord\CryptLordDeath.wav",
    r"Sound\Creature\CThun\CthunDeath.wav",
    r"Sound\Creature\DoomGuard\DoomGuardAggroA.wav",
    r"Sound\Creature\Dragons\DragonDeathA.wav",
    r"Sound\Creature\DragonSpawn\mDragonSpawnAttackCritical1.wav",
    r"Sound\Creature\DragonWhelp\mDragonWhelpAggroB.wav",
    r"Sound\Creature\Drake\DrakeAggro.wav",
    r"Sound\Creature\DreadLord\DreadLordAggroA.wav",
    r"Sound\Creature\DreadLord\DreadLordDeathA.wav",
    r"Sound\Creature\ElementalAir\AirElementalAggro.wav",
    r"Sound\Creature\ElementalEarth\mElementalEarthAggroA.wav",
    r"Sound\Creature\ElementalEarth\mElementalEarthDeathA.wav",
    r"Sound\Creature\ElementalFire\FireElementalAggro.wav",
    r"Sound\Creature\Ent\EntAggroA.wav",
    r"Sound\Creature\FaerieDragon\FaerieDragonAggroA.wav",
    r"Sound\Creature\FelBat\FelBatAggro.wav",
    r"Sound\Creature\FelBeast\FelBeastAggro.wav",
    r"Sound\Creature\FelHound\FelHoundAggroA.wav",
    r"Sound\Creature\FrostWyrm\FrostWyrmDeath.wav",
    r"Sound\Creature\Gorilla\GorillaAggroA.wav",
    r"Sound\Creature\Grell\GrellAggroA.wav",
    r"Sound\Creature\Hakkar\HakkarDeath.wav",
    r"Sound\Creature\Horisath\HorisathAggro.wav",
    r"Sound\Creature\Horisath\HorisathDeath.wav",
    r"Sound\Creature\HorseUndead\HorseUndeadAggro.wav",
    r"Sound\Creature\Hyena\HyenaAggroA.wav",
    r"Sound\Creature\Infernal\mInfernalAggroA.wav",
    r"Sound\Creature\Kelthuzad\KelthuzadDeath.wav",
    r"Sound\Creature\Lasher\LasherAggro.wav",
    r"Sound\Creature\Mobat\MobatAggro.wav",
    r"Sound\Creature\MountainGiant\MountainGiantAggro.wav",
    r"Sound\Creature\Naga\NagaAggro.wav",
    r"Sound\Creature\Naga\NagaDeath.wav",
    r"Sound\Creature\OgreMage\mOgreMageAggro1.wav",
    r"Sound\Creature\Pterrodax\PterrodaxAggro.wav",
    r"Sound\Creature\QuirajGladiator\QuirajGladiatorAggro.wav",
    r"Sound\Creature\QuirajProphet\QuirajProphetAggro.wav",
    r"Sound\Creature\QurajiProphet\QurajiProphetAggro.wav",
    r"Sound\Creature\Raptor\mRaptorAggroA.wav",
    r"Sound\Creature\Satyr\SatyrAggroA.wav",
    r"Sound\Creature\Serpent\SerpentAggro.wav",
    r"Sound\Creature\SilithidWasp\mSilithidWaspAggroA.wav",
    r"Sound\Creature\SilthidWaspBoss\SilithidWaspBossAggro.wav",
    r"Sound\Creature\SilthidWaspBoss\SilithidWaspBossDeath.wav",
    r"Sound\Creature\SkeletonMage\SkeletonMageAggro.wav",
    r"Sound\Creature\Succubus\SuccubusAggroA.wav",
    r"Sound\Creature\Trex\TrexAggro.wav",
    r"Sound\Creature\Trex\TrexDeath.wav",
    r"Sound\Creature\Troll\TrollAggroA.wav",
    r"Sound\Creature\VoidWalker\VoidWalkerAggroA.wav",
    r"Sound\Creature\Wendigo\WendigoAggroA.wav",
    r"Sound\Creature\Wight\WightAggro.wav",
    r"Sound\Creature\Wight\WightDeath.wav",
    r"Sound\Creature\WindSerpant\mWindSerpantAggroA.wav",
];
// Source CreatureDisplayInfo 9832 / CreatureModelData, used by enemy_9605.
// Exact bytes from the user's compatible client, not a replacement DBC/model.
// Audit: artifacts/all-content/ziggurat-crystal-probe.json. GlowStar already
// belonged to the FX allowlist; pin its actual texture.MPQ bytes here as well.
const ZIGGURAT_RECOVERY: [(&str, &str, &str); 5] = [
    (
        r"Creature\ZigguratCrystal\ZigguratCrystal.m2",
        "model.MPQ",
        "c8097f72c6bc12c4ce4c882279c911c2b4b1b383db6b3b9fc6ab7b4630765f49",
    ),
    (
        r"Creature\ZigguratCrystal\ZigguratCrystal.blp",
        "texture.MPQ",
        "330e638788c23e62968fc04d9e935a80033eaf6bce98e62750fb7b609d194352",
    ),
    (
        r"Creature\ZigguratCrystal\ZigguratCrystalEnvironmentMap.blp",
        "texture.MPQ",
        "a93de82ec07bc0d3b4ae15bf615c02843036dfe97b559a4c4cf06abb077702e9",
    ),
    (
        r"Creature\ZigguratCrystal\ZigguratCrystalGlow.blp",
        "texture.MPQ",
        "8034f6fc7c2eb9714feabdba3d0da111d97fcbd5471bec038e5db04f715b627b",
    ),
    (
        r"Creature\ZigguratCrystal\GlowStar_Blue.blp",
        "texture.MPQ",
        "5f60c721ee53ef7f5f0adf7fc0cfdde45312b0f7358b88639a8c0dfe84456048",
    ),
];
const KNOWN_BASE: &str = r"WoW-1.12.1/Data";
fn key(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}
fn allowed(path: &str) -> bool {
    SUPPLEMENTAL_ASSET_PATHS.iter().any(|p| key(p) == key(path))
}
fn audited_audio(path: &str) -> Option<(&'static str, bool)> {
    ADDITIONAL_REGION_SOUND_MPQ
        .iter()
        .chain(CLASS_SOUND_MPQ)
        .chain(CREATURE_VOICE_SOUND_MPQ)
        .find(|(name, _)| key(name) == key(path))
        .map(|(_, hash)| (*hash, false))
        .or_else(|| {
            REGION_PATCH_MPQ
                .iter()
                .chain(CLASS_PATCH_MPQ)
                .chain(CREATURE_VOICE_PATCH_MPQ)
                .find(|(name, _)| key(name) == key(path))
                .map(|(_, hash)| (*hash, true))
        })
}
fn named_archive(path: &Path, name: &str) -> Option<Chain> {
    std::fs::read_dir(path)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            entry
                .file_name()
                .eq_ignore_ascii_case(name)
                .then(|| Chain::open(&entry.path()).ok())
                .flatten()
        })
}
fn model_allowed(path: &str) -> bool {
    [
        SUPPLEMENTAL_ASSET_PATHS[0],
        SUPPLEMENTAL_ASSET_PATHS[2],
        ZIGGURAT_RECOVERY[0].0,
    ]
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
        if crate::assets::content::asset_bundle::descriptor(original)?.is_some() {
            return Ok(Self::default());
        }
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
        // A built bundle is self-contained even if a developer has a WoW data
        // directory configured. Required missing resources must stay observable.
        if crate::assets::content::asset_bundle::descriptor(original)?.is_some() {
            return Ok(Self::default());
        }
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
            let sound = named_archive(path, "sound.MPQ");
            // Only exact, hash-pinned regional/class additions may read the
            // named patch.MPQ. Local patch-3/4 audio is never searched.
            let regional_patch = named_archive(path, "patch.MPQ");
            let models = named_archive(path, "model.MPQ");
            let textures = named_archive(path, "texture.MPQ");
            let mut result = Self {
                base_path: Some(std::fs::canonicalize(path)?),
                assets: HashMap::new(),
            };
            for name in SUPPLEMENTAL_ASSET_PATHS {
                let is_audio = key(name).starts_with("sound\\");
                let audited = audited_audio(name);
                let pinned_model = ZIGGURAT_RECOVERY
                    .iter()
                    .find(|(p, _, _)| key(p) == key(name));
                let source = if let Some((_, archive, _)) = pinned_model {
                    let selected = if *archive == "model.MPQ" {
                        &models
                    } else {
                        &textures
                    };
                    let Some(selected) = selected else { continue };
                    selected
                } else if audited.is_some_and(|(_, patch)| patch) {
                    let Some(patch) = &regional_patch else {
                        continue;
                    };
                    patch
                } else if is_audio {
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
                    if let Some((expected, _)) = audited {
                        if format!("{:x}", Sha256::digest(&bytes)) != expected {
                            continue;
                        }
                    }
                    if let Some((_, _, expected)) = pinned_model {
                        if format!("{:x}", Sha256::digest(&bytes)) != *expected {
                            continue;
                        }
                    }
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
    pub fn contains(&self, original: &Chain, path: &str) -> bool {
        if original.find_file_archive(path).is_some() {
            return original.contains(path);
        }
        allowed(path) && self.assets.contains_key(&key(path))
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
            dependencies.push(json!({"path":path,"bytes":data.len(),"sha256":format!("{:x}",Sha256::digest(&data)),"archive":snapshot.archive(original,path),"original_priority":original_priority}));
        }
    }
    Ok(Some(Recovered {
        bytes,
        meshes,
        textures,
        provenance: json!({"policy":"missing-source-model-exact-allowlist-v3","base_data":snapshot.base_path(),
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
        assert!(model_allowed(
            r"Creature\ZigguratCrystal\ZigguratCrystal.m2"
        ));
        assert!(!allowed(r"Creature\ZigguratCrystal\ZigguratCrystal02.blp"));
        assert!(!allowed(r"DBFilesClient\CreatureModelData.dbc"));
        assert!(allowed(r"sound/spells/rejuvenation.wav"));
        assert!(!allowed(r"Sound\Spells\Rejuvenation2.wav"));
        let unique: std::collections::HashSet<_> = SUPPLEMENTAL_ASSET_PATHS
            .iter()
            .map(|path| key(path))
            .collect();
        assert_eq!(unique.len(), SUPPLEMENTAL_ASSET_PATHS.len());
        assert_eq!(ADDITIONAL_REGION_SOUND_MPQ.len(), 42);
        assert_eq!(REGION_PATCH_MPQ.len(), 37);
        assert_eq!(CLASS_SOUND_MPQ.len(), 39);
        assert_eq!(CLASS_PATCH_MPQ.len(), 2);
        assert_eq!(CREATURE_VOICE_SOUND_MPQ.len(), 72);
        assert_eq!(CREATURE_VOICE_PATCH_MPQ.len(), 13);
        // Only the current region/pet catalog is covered; the inactive AUX
        // SporeCreature entry was decoded for evidence, not authorized at runtime.
        assert!(!allowed(
            r"Sound\Creature\SporeCreature\SporeCreatureAttackA.wav"
        ));
        assert!(!allowed(
            r"Sound\Creature\SporeCreature\SporeCreatureDeath.wav"
        ));
        for (name, hash) in ADDITIONAL_REGION_SOUND_MPQ
            .iter()
            .chain(REGION_PATCH_MPQ)
            .chain(CLASS_SOUND_MPQ)
            .chain(CLASS_PATCH_MPQ)
            .chain(CREATURE_VOICE_SOUND_MPQ)
            .chain(CREATURE_VOICE_PATCH_MPQ)
        {
            assert!(allowed(name), "audited audio absent from allowlist: {name}");
            assert_eq!(hash.len(), 64, "{name}");
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{name}");
        }
        for (name, archive, hash) in ZIGGURAT_RECOVERY {
            assert!(allowed(name), "audited crystal path absent: {name}");
            assert!(matches!(archive, "model.MPQ" | "texture.MPQ"));
            assert_eq!(hash.len(), 64, "{name}");
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{name}");
        }
    }
    #[test]
    #[ignore = "requires installed source and compatible local WoW MPQs"]
    fn supplemental_audio_is_exact_base_archive_and_original_stays_authoritative() {
        let original = Chain::open(Path::new(r"Data")).unwrap();
        let full = Chain::open(Path::new(KNOWN_BASE)).unwrap();
        let sound_path = Path::new(KNOWN_BASE).join("sound.MPQ");
        let sound = Chain::open(&sound_path).unwrap();
        let patch_path = Path::new(KNOWN_BASE).join("patch.MPQ");
        let patch = Chain::open(&patch_path).unwrap();
        let on = SupplementalSource::from_path(&original, Some(Path::new(KNOWN_BASE))).unwrap();
        let off = SupplementalSource::from_path(&original, None).unwrap();
        for name in SUPPLEMENTAL_ASSET_PATHS
            .iter()
            .filter(|p| key(p).starts_with("sound\\"))
        {
            assert!(original.find_file_archive(name).is_none(), "{name}");
            let audited = audited_audio(name);
            let (archive, source_path) = if audited.is_some_and(|(_, patch)| patch) {
                (&patch, &patch_path)
            } else {
                (&sound, &sound_path)
            };
            let expected = archive.read(name).unwrap();
            if let Some((hash, _)) = audited {
                assert_eq!(format!("{:x}", Sha256::digest(&expected)), hash, "{name}");
            } else {
                assert_eq!(&expected[..4], b"RIFF", "{name}");
            }
            assert_eq!(on.read(&original, name).unwrap(), expected, "{name}");
            assert_eq!(
                on.archive(&original, name),
                Some(source_path.clone()),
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
        for display in [10056, 16213, 9832] {
            let model = catalog.model(display).unwrap();
            let source = model_file_name(&model.model_path);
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
    #[ignore = "requires original MPQs and exact compatible model.MPQ/texture.MPQ bytes"]
    fn recovered_aq_crystal_keeps_source_display_skin_and_native_rig() {
        let mut original = Chain::open(Path::new(r"Data")).unwrap();
        let full = Chain::open(Path::new(KNOWN_BASE)).unwrap();
        let on = SupplementalSource::from_path(&original, Some(Path::new(KNOWN_BASE))).unwrap();
        let off = SupplementalSource::from_path(&original, None).unwrap();
        for (name, archive, hash) in ZIGGURAT_RECOVERY {
            assert!(original.find_file_archive(name).is_none(), "{name}");
            let bytes = on.read(&original, name).unwrap();
            assert_eq!(format!("{:x}", Sha256::digest(&bytes)), hash, "{name}");
            assert_eq!(
                on.archive(&original, name),
                Some(Path::new(KNOWN_BASE).join(archive))
            );
            assert!(off.read(&original, name).is_err(), "{name}");
            assert_eq!(on.read(&full, name).unwrap(), full.read(name).unwrap());
            assert_eq!(
                on.archive(&full, name).as_deref(),
                full.find_file_archive(name)
            );
        }
        let catalog = load_creature_catalog(&mut original).unwrap();
        let source = catalog.model(9832).unwrap();
        assert_eq!(
            model_file_name(&source.model_path),
            key(ZIGGURAT_RECOVERY[0].0)
        );
        assert_eq!(source.textures[0].as_deref(), Some("ZigguratCrystal"));
        let bytes = on.read_actor(&original, ZIGGURAT_RECOVERY[0].0).unwrap();
        assert_eq!(
            benilla_formats::parse_m2_particle_emitters(&bytes)
                .unwrap()
                .len(),
            1
        );
        let models =
            decode_selected_models_with_supplemental(&mut original, Some(&["enemy_9605"]), &on)
                .unwrap();
        let model = &models["enemy_9605"];
        assert_eq!(model.metadata["display_id"], 9832);
        assert_eq!(model.metadata["source_missing"], false);
        assert_eq!(
            model.metadata["supplemental_recovery"]["original_dbc_preserved"],
            true
        );
        assert!(!model.meshes.is_empty());
        assert!(!model.bones.is_empty());
        assert!(!model.clips.is_empty());
        assert!(model.textures.values().all(|t| !t.mips.is_empty()));
        assert_eq!(model.metadata["validation"]["finite_geometry"], true);
        assert_eq!(model.metadata["validation"]["indices_in_range"], true);
        // Disabled recovery must fail instead of publishing a proxy for the new actor.
        assert!(decode_selected_models_with_supplemental(
            &mut original,
            Some(&["enemy_9605"]),
            &off
        )
        .is_err());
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
