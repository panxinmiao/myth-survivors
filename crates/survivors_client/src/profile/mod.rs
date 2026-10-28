//! Myth-owned account progression. Never opens the original client's saves.
//! v1/v2 Mage profiles migrate in memory; the first successful save backs up
//! their exact bytes before replacing them with a class-keyed v4 account.
//! v3's nine-slot class records are padded in memory for the optional offhand.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    sync::atomic::{AtomicU64, Ordering},
};
use survivors_core::{
    talents_for_class, ClassId, GearId, GearProfile, GearProfileSnapshot, JewelryId, TalentProfile,
    TalentProfileSnapshot,
};

const VERSION: u64 = 4;
const FORMAT: &str = "myth-survivors-equipment";
const MAX_PROFILE_BYTES: usize = 256 * 1024;
#[cfg(not(target_arch = "wasm32"))]
static SAVE_SERIAL: AtomicU64 = AtomicU64::new(0);

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod browser_storage;

/// The Web bootstrap calls this only while holding its exclusive profile Web Lock.
#[cfg(target_arch = "wasm32")]
pub(crate) fn authorize_browser_session() {
    browser_storage::authorize_session();
}

/// Freeze the original positional v1/v2 Mage layout here. New saves use the
/// original talent keys; reordering a runtime catalog cannot remap old points.
const LEGACY_MAGE_TALENT_KEYS: [&str; 39] = [
    "arcane_focus",
    "arcane_subtlety",
    "imp_arcane_explosion",
    "magic_absorption",
    "arcane_concentration",
    "arcane_meditation",
    "arcane_mind",
    "imp_blink",
    "presence_of_mind",
    "arcane_instability",
    "arcane_fortitude",
    "arcane_reach",
    "arcane_power",
    "imp_fireball",
    "impact",
    "flame_throwing",
    "imp_flamestrike",
    "ignite",
    "incinerate",
    "master_elements",
    "critical_mass",
    "hot_streak",
    "fire_power",
    "burning_soul",
    "imp_blast_wave",
    "pyroclasm",
    "frost_warding",
    "imp_frostbolt",
    "elemental_precision",
    "ice_shards",
    "frostbite",
    "piercing_ice",
    "shatter",
    "arctic_reach",
    "splitting_ice",
    "frost_channeling",
    "permafrost",
    "imp_ice_barrier",
    "water_elemental",
];

/// Per-class cosmetic choices. Helmet visibility remains the existing global
/// client option; this record never grants gear or changes gameplay bonuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearanceProfile {
    pub race_id: u8,
    pub sex: u8,
    pub skin: u8,
    pub face: u8,
    pub hair_style: u8,
    pub hair_color: u8,
    pub facial_hair: u8,
    /// None means display the currently equipped item in that slot.
    pub visual_overrides: [Option<GearId>; 10],
}
impl Default for AppearanceProfile {
    fn default() -> Self {
        Self {
            race_id: 1,
            sex: 1,
            skin: 0,
            face: 0,
            hair_style: 0,
            hair_color: 0,
            facial_hair: 0,
            visual_overrides: [None; 10],
        }
    }
}
impl AppearanceProfile {
    /// A new class uses the source's same-faction fallback, preserving sex but
    /// resetting customization. Existing class records are restored verbatim.
    pub fn for_new_class(previous: &Self, class_id: ClassId) -> Self {
        let race = survivors_core::RaceId::from_raw(previous.race_id)
            .map(|race| survivors_core::race_after_class_change(race, class_id))
            .unwrap_or_else(|| survivors_core::default_race_for_class(class_id));
        Self {
            race_id: race.raw(),
            sex: previous.sex,
            ..Self::default()
        }
    }

    pub fn native_request(
        &self,
        equipped: &[Option<GearId>; 10],
        weapon_sheathed: bool,
        show_helmet: bool,
    ) -> myth_wow_assets::CharacterAppearanceRequest {
        myth_wow_assets::CharacterAppearanceRequest {
            race_id: self.race_id,
            sex: self.sex,
            skin: self.skin,
            face: self.face,
            hair_style: self.hair_style,
            hair_color: self.hair_color,
            facial_hair: self.facial_hair,
            display_ids: self
                .visual_equipped(equipped)
                .map(|id| id.map_or(0, |id| id.definition().display_id)),
            weapon_sheathed,
            show_helmet,
        }
    }

    pub fn reset_customizations(&mut self) {
        self.skin = 0;
        self.face = 0;
        self.hair_style = 0;
        self.hair_color = 0;
        self.facial_hair = 0;
    }

    /// Cosmetic equipment is a rendering view only. The caller must keep the
    /// authoritative equipped IDs for gameplay and saving. Unsupported race /
    /// customization options remain preserved data until their native rigs are
    /// implemented; this adapter does not fabricate those choices.
    pub fn visual_equipped(&self, equipped: &[Option<GearId>; 10]) -> [Option<GearId>; 10] {
        std::array::from_fn(|slot| self.visual_overrides[slot].or(equipped[slot]))
    }
}

pub struct ProfileStore {
    path: PathBuf,
}
pub struct ProfileLoad {
    pub class_id: ClassId,
    pub profile: GearProfileSnapshot,
    pub progress: survivors_core::ClassProgressSnapshot,
    pub talents: TalentProfileSnapshot,
    pub appearance: AppearanceProfile,
    /// Distinguishes remembered identity from an uncreated class's fallback.
    pub appearance_recorded: bool,
    pub discovered_jewelry: Vec<JewelryId>,
    pub recovered_from_backup: bool,
    pub migrated_from_legacy: bool,
}

/// Retains the complete JSON object while changing one class, including source
/// provenance and extension fields belonging to other class records.
struct AccountProfile {
    value: Value,
    migrated_from_legacy: bool,
}
impl Default for AccountProfile {
    fn default() -> Self {
        Self {
            value: json!({"format":FORMAT,"version":VERSION,
                "classes":{},"discovered_jewelry":[]}),
            migrated_from_legacy: false,
        }
    }
}

#[derive(Debug)]
pub enum ProfileError {
    Io(std::io::Error),
    Invalid(String),
    UnsupportedVersion(u64),
}
impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Invalid(e) => write!(f, "Invalid Myth account profile: {e}"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "Unsupported account profile version {v}; supported {VERSION}"
            ),
        }
    }
}
impl std::error::Error for ProfileError {}
impl From<std::io::Error> for ProfileError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
fn invalid(message: impl Into<String>) -> ProfileError {
    ProfileError::Invalid(message.into())
}

impl ProfileStore {
    pub fn project_default() -> Self {
        #[cfg(target_arch = "wasm32")]
        return Self::in_directory(Path::new("browser/default"));
        #[cfg(not(target_arch = "wasm32"))]
        Self {
            path: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../artifacts/profile/equipment-v1.json"),
        }
    }
    /// Intended for isolated smoke/fixture directories owned by Myth.
    pub fn in_directory(directory: &Path) -> Self {
        Self {
            path: directory.join("equipment-v1.json"),
        }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    fn backup(&self) -> PathBuf {
        self.path.with_extension("json.bak")
    }

    /// Legacy Mage fixtures exercise migration through this test-only wrapper.
    #[cfg(test)]
    pub fn load(&self) -> Result<ProfileLoad, ProfileError> {
        self.load_for_class(ClassId::Mage)
    }
    pub fn load_for_class(&self, class_id: ClassId) -> Result<ProfileLoad, ProfileError> {
        let (account, recovered_from_backup) = match read_account(&self.path) {
            Ok(account) => (account, false),
            Err(ProfileError::UnsupportedVersion(v)) => {
                return Err(ProfileError::UnsupportedVersion(v));
            }
            Err(ProfileError::Io(e))
                if e.kind() == std::io::ErrorKind::NotFound && !storage_exists(&self.backup())? =>
            {
                (AccountProfile::default(), false)
            }
            Err(primary) => match read_account(&self.backup()) {
                Ok(account) => (account, true),
                Err(_) => return Err(primary),
            },
        };
        let (profile, talents, appearance) =
            match account.value["classes"].get(class_id.raw().to_string()) {
                Some(value) => read_class(class_id, value)?,
                None => (
                    GearProfileSnapshot::default(),
                    TalentProfileSnapshot::for_class(class_id),
                    AppearanceProfile::default(),
                ),
            };
        let progress = read_progress(
            class_id,
            account.value["classes"].get(class_id.raw().to_string()),
            &profile,
        )?;
        Ok(ProfileLoad {
            class_id,
            progress,
            profile,
            talents,
            appearance,
            appearance_recorded: account.value["classes"]
                .get(class_id.raw().to_string())
                .and_then(|class| class.get("appearance"))
                .is_some(),
            discovered_jewelry: read_discoveries(&account.value)?,
            recovered_from_backup,
            migrated_from_legacy: account.migrated_from_legacy,
        })
    }

    #[cfg(test)]
    pub fn save(&self, snapshot: &GearProfileSnapshot) -> Result<(), ProfileError> {
        let current = self.load()?;
        self.save_full(snapshot, &current.talents)
    }
    #[cfg(test)]
    pub fn save_full(
        &self,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
    ) -> Result<(), ProfileError> {
        self.save_full_with_discoveries(snapshot, talents, &[])
    }
    /// Legacy Mage fixtures preserve cosmetics and other classes on saving.
    #[cfg(test)]
    pub fn save_full_with_discoveries(
        &self,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
        discovered_jewelry: &[JewelryId],
    ) -> Result<(), ProfileError> {
        self.save_class(
            ClassId::Mage,
            snapshot,
            talents,
            None,
            discovered_jewelry,
            None,
        )
    }
    #[cfg(test)]
    pub fn save_for_class(
        &self,
        class_id: ClassId,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
        appearance: &AppearanceProfile,
        discovered_jewelry: &[JewelryId],
    ) -> Result<(), ProfileError> {
        self.save_class(
            class_id,
            snapshot,
            talents,
            Some(appearance),
            discovered_jewelry,
            None,
        )
    }
    pub fn save_for_class_progress(
        &self,
        class_id: ClassId,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
        appearance: &AppearanceProfile,
        discovered_jewelry: &[JewelryId],
        progress: &survivors_core::ClassProgressSnapshot,
    ) -> Result<(), ProfileError> {
        if progress.class_id != class_id {
            return Err(invalid("progress belongs to another class"));
        }
        self.save_class(
            class_id,
            snapshot,
            talents,
            Some(appearance),
            discovered_jewelry,
            Some(progress),
        )
    }
    fn save_class(
        &self,
        class_id: ClassId,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
        appearance: Option<&AppearanceProfile>,
        discovered_jewelry: &[JewelryId],
        progress: Option<&survivors_core::ClassProgressSnapshot>,
    ) -> Result<(), ProfileError> {
        validate_gear(class_id, snapshot)?;
        validate_talents(class_id, talents)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parent = self
                .path
                .parent()
                .ok_or_else(|| invalid("profile has no parent"))?;
            fs::create_dir_all(parent)?;
        }
        // Hold an OS-exclusive writer lock across read/merge/replace. The stable
        // lock file is never unlinked: exiting or crashing releases its handle,
        // while an active writer remains protected across process boundaries.
        let _lock = WriteLock::acquire(self.path.with_extension("json.lock"))?;
        let mut account = if storage_exists(&self.path)? {
            read_account(&self.path)? // never overwrite an invalid/newer primary
        } else if storage_exists(&self.backup())? {
            return Err(invalid(
                "primary is missing; restore the verified backup before saving",
            ));
        } else {
            AccountProfile::default()
        };
        let class_key = class_id.raw().to_string();
        let old_class = account.value["classes"].get(&class_key).cloned();
        let preserved_appearance = match &old_class {
            Some(value) => read_appearance(value.get("appearance"))?,
            None => AppearanceProfile::default(),
        };
        let appearance = appearance.unwrap_or(&preserved_appearance);
        validate_appearance(class_id, snapshot, appearance)?;
        let mut class_value = old_class.unwrap_or_else(|| json!({}));
        let mut owned = snapshot.owned.clone();
        if class_value.get("owned").is_some() {
            owned.extend(read_gear(class_id, &class_value)?.owned);
        }
        owned.sort_by_key(|id| id.raw());
        owned.dedup();
        class_value["owned"] = json!(owned.iter().map(|id| id.raw()).collect::<Vec<_>>());
        class_value["equipped"] = json!(snapshot.equipped.map(|id| id.map(GearId::raw)));
        merge_record_fields(
            &mut class_value["talents"],
            serialize_talents(class_id, talents),
        );
        merge_record_fields(
            &mut class_value["appearance"],
            serialize_appearance(appearance),
        );
        let disk = read_progress(class_id, Some(&class_value), snapshot)?;
        let progress = if let Some(progress) = progress {
            let mut progress = survivors_core::ClassProgress::from_snapshot(progress.clone())
                .map_err(|_| invalid("invalid class progress"))?
                .snapshot();
            progress.unlocked_count = progress.unlocked_count.max(disk.unlocked_count);
            progress.completed.extend(disk.completed);
            progress.completed.sort_by_key(|region| region.raw());
            progress.completed.dedup();
            survivors_core::ClassProgress::from_snapshot(progress)
                .map_err(|_| invalid("invalid merged progress"))?
                .snapshot()
        } else {
            disk
        };
        merge_record_fields(
            &mut class_value["progress"],
            json!({"unlocked_count":progress.unlocked_count,"completed":progress.completed.iter().map(|region|region.key()).collect::<Vec<_>>() }),
        );
        account.value["classes"][class_key] = class_value;
        account.value["version"] = json!(VERSION);
        let mut discoveries = read_discoveries(&account.value)?;
        discoveries.extend_from_slice(discovered_jewelry);
        discoveries.sort();
        discoveries.dedup();
        account.value["discovered_jewelry"] =
            json!(discoveries.iter().map(|id| id.key()).collect::<Vec<_>>());
        let bytes =
            serde_json::to_vec_pretty(&account.value).map_err(|e| invalid(e.to_string()))?;
        if bytes.len() > MAX_PROFILE_BYTES {
            return Err(invalid("oversized profile"));
        }
        write_replacement(&self.path, &self.backup(), &bytes)
    }
}

/// Update known schema fields without discarding additive extension fields.
fn merge_record_fields(target: &mut Value, update: Value) {
    if !target.is_object() {
        *target = json!({});
    }
    target
        .as_object_mut()
        .unwrap()
        .extend(update.as_object().unwrap().clone());
}

#[cfg(not(target_arch = "wasm32"))]
struct WriteLock {
    _file: fs::File,
}
#[cfg(not(target_arch = "wasm32"))]
impl WriteLock {
    fn acquire(path: PathBuf) -> Result<Self, ProfileError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.try_lock()
            .map_err(|error| invalid(format!("account writer lock unavailable: {error}")))?;
        file.set_len(0)?;
        writeln!(file, "{}", std::process::id())?;
        file.sync_all()?;
        Ok(Self { _file: file })
    }
}
#[cfg(target_arch = "wasm32")]
struct WriteLock {
    _guard: browser_storage::WriterGuard,
}
#[cfg(target_arch = "wasm32")]
impl WriteLock {
    fn acquire(path: PathBuf) -> Result<Self, ProfileError> {
        // The stable browser account lease belongs to the whole game session;
        // this guard also rejects synchronous reentrant writers in that session.
        Ok(Self {
            _guard: browser_storage::writer(&path)?,
        })
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn write_synced_temp(path: &Path, bytes: &[u8]) -> Result<PathBuf, ProfileError> {
    let serial = SAVE_SERIAL.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), serial));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(tmp)
}
#[cfg(not(target_arch = "wasm32"))]
fn write_replacement(path: &Path, backup: &Path, bytes: &[u8]) -> Result<(), ProfileError> {
    let tmp = write_synced_temp(path, bytes)?;
    let result = (|| -> Result<(), ProfileError> {
        if path.exists() {
            let backup_tmp = write_synced_temp(backup, &fs::read(path)?)?;
            if let Err(e) = fs::rename(&backup_tmp, backup) {
                let _ = fs::remove_file(&backup_tmp);
                return Err(e.into());
            }
        }
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(target_arch = "wasm32")]
fn write_replacement(path: &Path, _backup: &Path, bytes: &[u8]) -> Result<(), ProfileError> {
    browser_storage::replace(path, bytes).map_err(Into::into)
}

fn storage_exists(path: &Path) -> Result<bool, ProfileError> {
    #[cfg(not(target_arch = "wasm32"))]
    return Ok(path.exists());
    #[cfg(target_arch = "wasm32")]
    Ok(browser_storage::read(path)?.is_some())
}

fn read_account(path: &Path) -> Result<AccountProfile, ProfileError> {
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = fs::read(path)?;
    #[cfg(target_arch = "wasm32")]
    let bytes = browser_storage::read(path)?.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "browser account profile not found",
        )
    })?;
    if bytes.len() > MAX_PROFILE_BYTES {
        return Err(invalid("oversized profile"));
    }
    let mut value: Value = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
    let version = value["version"]
        .as_u64()
        .ok_or_else(|| invalid("missing version"))?;
    if !matches!(version, 1..=VERSION) {
        return Err(ProfileError::UnsupportedVersion(version));
    }
    if value["format"].as_str() != Some(FORMAT) {
        return Err(invalid("wrong format"));
    }
    let migrated_from_legacy = version < VERSION;
    if version <= 2 {
        if value["class_id"].as_u64() != Some(8) {
            return Err(invalid("legacy profile is not Mage"));
        }
        let gear = read_gear(ClassId::Mage, &value)?;
        let talents = read_legacy_talents(&value, version)?;
        let appearance = read_appearance(value.get("appearance"))?;
        validate_appearance(ClassId::Mage, &gear, &appearance)?;
        let discoveries = read_discoveries(&value)?;
        let mut migrated = json!({"format":FORMAT,"version":VERSION,
            "classes":{"8":{"owned":value["owned"],"equipped":value["equipped"],
                "talents":serialize_talents(ClassId::Mage,&talents),"appearance":serialize_appearance(&appearance)}},
            "discovered_jewelry":discoveries.iter().map(|id|id.key()).collect::<Vec<_>>()});
        // Source builds are provenance, not a compatibility/schema requirement.
        if let Some(source) = value.get("content_source_sha256") {
            migrated["migration"] =
                json!({"from_version":version,"legacy_content_source_sha256":source});
        } else {
            migrated["migration"] = json!({"from_version":version});
        }
        value = migrated;
    }
    let classes = value["classes"]
        .as_object()
        .ok_or_else(|| invalid("missing class records"))?;
    for (key, class) in classes {
        let raw = key
            .parse::<u8>()
            .ok()
            .filter(|raw| *raw > 0 && raw.to_string() == *key)
            .ok_or_else(|| invalid(format!("invalid class key {key}")))?;
        if !class.is_object() {
            return Err(invalid("class record must be an object"));
        }
        if let Some(class_id) = ClassId::from_raw(raw) {
            let (gear, _, _) = read_class(class_id, class)?;
            read_progress(class_id, Some(class), &gear)?;
        }
        // A future class is opaque to this build. It is never selected, granted
        // or modified, but saving a known class must preserve its exact JSON.
    }
    read_discoveries(&value)?;
    Ok(AccountProfile {
        value,
        migrated_from_legacy,
    })
}
fn read_class(
    class_id: ClassId,
    value: &Value,
) -> Result<
    (
        GearProfileSnapshot,
        TalentProfileSnapshot,
        AppearanceProfile,
    ),
    ProfileError,
> {
    let gear = read_gear(class_id, value)?;
    let talents = read_talents(class_id, &value["talents"])?;
    let appearance = read_appearance(value.get("appearance"))?;
    validate_appearance(class_id, &gear, &appearance)?;
    Ok((gear, talents, appearance))
}
fn parse_gear_id(value: &Value) -> Result<GearId, ProfileError> {
    value
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .and_then(GearId::from_raw)
        .ok_or_else(|| invalid("unknown gear ID"))
}
fn parse_slots(value: &Value) -> Result<[Option<GearId>; 10], ProfileError> {
    let values = value
        .as_array()
        .filter(|a| matches!(a.len(), 9 | 10))
        .ok_or_else(|| invalid("expected 9 legacy or 10 equipment slots"))?;
    let mut slots = [None; 10];
    for (i, value) in values.iter().enumerate() {
        if !value.is_null() {
            slots[i] = Some(parse_gear_id(value)?);
        }
    }
    Ok(slots)
}
fn read_gear(class_id: ClassId, value: &Value) -> Result<GearProfileSnapshot, ProfileError> {
    let owned = value["owned"]
        .as_array()
        .filter(|a| a.len() <= class_id.gear_slot_count() * 6)
        .ok_or_else(|| invalid("missing or oversized owned list"))?
        .iter()
        .map(parse_gear_id)
        .collect::<Result<Vec<_>, _>>()?;
    let snapshot = GearProfileSnapshot {
        owned,
        equipped: parse_slots(&value["equipped"])?,
    };
    validate_gear(class_id, &snapshot)?;
    Ok(snapshot)
}
fn validate_gear(class_id: ClassId, snapshot: &GearProfileSnapshot) -> Result<(), ProfileError> {
    if snapshot.owned.len() > class_id.gear_slot_count() * 6
        || snapshot
            .owned
            .iter()
            .chain(snapshot.equipped.iter().flatten())
            .any(|id| id.class_id() != class_id)
    {
        return Err(invalid(
            "gear belongs to a different class or exceeds catalog size",
        ));
    }
    GearProfile::from_snapshot(snapshot.clone()).map_err(|e| invalid(format!("gear: {e:?}")))?;
    Ok(())
}
fn validate_talents(
    class_id: ClassId,
    snapshot: &TalentProfileSnapshot,
) -> Result<(), ProfileError> {
    if snapshot.class_id != class_id {
        return Err(invalid("talents belong to a different class"));
    }
    TalentProfile::from_snapshot(snapshot.clone())
        .map_err(|e| invalid(format!("talents: {e:?}")))?;
    Ok(())
}
fn read_discoveries(value: &Value) -> Result<Vec<JewelryId>, ProfileError> {
    let Some(raw) = value.get("discovered_jewelry") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .filter(|a| a.len() <= JewelryId::ALL.len())
        .ok_or_else(|| invalid("invalid discovered jewelry list"))?;
    let mut out = Vec::new();
    for key in list {
        let id = key
            .as_str()
            .and_then(JewelryId::from_key)
            .ok_or_else(|| invalid("unknown discovered jewelry key"))?;
        if out.contains(&id) {
            return Err(invalid("duplicate discovered jewelry key"));
        }
        out.push(id);
    }
    out.sort();
    Ok(out)
}
fn serialize_talents(class_id: ClassId, talents: &TalentProfileSnapshot) -> Value {
    let rows = talents
        .loadouts
        .iter()
        .map(|ranks| {
            talents_for_class(class_id)
                .iter()
                .filter(|node| ranks[node.index] > 0)
                .map(|node| (node.key.to_owned(), json!(ranks[node.index])))
                .collect::<Map<_, _>>()
        })
        .collect::<Vec<_>>();
    json!({"total_xp":talents.total_xp,"active_loadout":talents.active_loadout,"loadouts":rows})
}
fn talent_header(class_id: ClassId, value: &Value) -> Result<TalentProfileSnapshot, ProfileError> {
    let mut out = TalentProfileSnapshot::for_class(class_id);
    out.total_xp = value["total_xp"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| invalid("invalid talent XP"))?;
    out.active_loadout = value["active_loadout"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| *v < 3)
        .ok_or_else(|| invalid("invalid active talent loadout"))?;
    Ok(out)
}
fn read_talents(class_id: ClassId, value: &Value) -> Result<TalentProfileSnapshot, ProfileError> {
    let mut out = talent_header(class_id, value)?;
    let rows = value["loadouts"]
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| invalid("expected 3 keyed talent loadouts"))?;
    let catalog = talents_for_class(class_id);
    for (i, row) in rows.iter().enumerate() {
        let ranks = row
            .as_object()
            .ok_or_else(|| invalid("talent loadout must use stable keys"))?;
        for (key, rank) in ranks {
            let node = catalog.iter().find(|node| node.key == key).ok_or_else(|| {
                invalid(format!(
                    "unknown talent key {key} for class {}",
                    class_id.raw()
                ))
            })?;
            out.loadouts[i][node.index] = rank
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| invalid("invalid talent rank"))?;
        }
    }
    validate_talents(class_id, &out)?;
    Ok(out)
}
fn read_legacy_talents(value: &Value, version: u64) -> Result<TalentProfileSnapshot, ProfileError> {
    if version == 1 {
        return Ok(TalentProfileSnapshot::for_class(ClassId::Mage));
    }
    let value = &value["talents"];
    let mut out = talent_header(ClassId::Mage, value)?;
    let rows = value["loadouts"]
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| invalid("expected 3 legacy talent loadouts"))?;
    for (i, row) in rows.iter().enumerate() {
        let ranks = row
            .as_array()
            .filter(|a| a.len() == LEGACY_MAGE_TALENT_KEYS.len())
            .ok_or_else(|| invalid("invalid legacy Mage talent array"))?;
        for (legacy_index, rank) in ranks.iter().enumerate() {
            let key = LEGACY_MAGE_TALENT_KEYS[legacy_index];
            let node = talents_for_class(ClassId::Mage)
                .iter()
                .find(|node| node.key == key)
                .ok_or_else(|| invalid(format!("missing legacy Mage talent {key}")))?;
            out.loadouts[i][node.index] = rank
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| invalid("invalid legacy talent rank"))?;
        }
    }
    validate_talents(ClassId::Mage, &out)?;
    Ok(out)
}
fn serialize_appearance(a: &AppearanceProfile) -> Value {
    json!({"race_id":a.race_id,"sex":a.sex,"skin":a.skin,"face":a.face,
        "hair_style":a.hair_style,"hair_color":a.hair_color,"facial_hair":a.facial_hair,
        "visual_overrides":a.visual_overrides.map(|id|id.map(GearId::raw))})
}
fn read_appearance(value: Option<&Value>) -> Result<AppearanceProfile, ProfileError> {
    let Some(value) = value else {
        return Ok(AppearanceProfile::default());
    };
    if !value.is_object() {
        return Err(invalid("invalid appearance record"));
    }
    let mut out = AppearanceProfile::default();
    for (key, target) in [
        ("race_id", &mut out.race_id),
        ("sex", &mut out.sex),
        ("skin", &mut out.skin),
        ("face", &mut out.face),
        ("hair_style", &mut out.hair_style),
        ("hair_color", &mut out.hair_color),
        ("facial_hair", &mut out.facial_hair),
    ] {
        if let Some(v) = value.get(key) {
            *target = v
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| invalid(format!("invalid appearance {key}")))?;
        }
    }
    if let Some(v) = value.get("visual_overrides") {
        out.visual_overrides = parse_slots(v)?;
    }
    Ok(out)
}
fn validate_appearance(
    class_id: ClassId,
    gear: &GearProfileSnapshot,
    a: &AppearanceProfile,
) -> Result<(), ProfileError> {
    if !(1..=8).contains(&a.race_id) || a.sex > 1 {
        return Err(invalid("invalid appearance race or sex"));
    }
    for (slot, id) in a.visual_overrides.iter().enumerate() {
        if let Some(id) = id {
            if id.class_id() != class_id || id.slot_index() != slot || !gear.owned.contains(id) {
                return Err(invalid(
                    "cosmetic gear must be owned by this class and match its slot",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "tests.rs"]
mod tests;

fn read_progress(
    class_id: ClassId,
    value: Option<&Value>,
    gear: &GearProfileSnapshot,
) -> Result<survivors_core::ClassProgressSnapshot, ProfileError> {
    use survivors_core::{ClassProgress, ClassProgressSnapshot, RegionId};
    let Some(value) = value.and_then(|value| value.get("progress")) else {
        return Ok(ClassProgress::from_legacy_gear(class_id, &gear.owned).snapshot());
    };
    let unlocked_count = value["unlocked_count"]
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or_else(|| invalid("invalid unlocked region count"))?;
    let completed = value["completed"]
        .as_array()
        .ok_or_else(|| invalid("invalid completed regions"))?
        .iter()
        .map(|key| {
            let key = key
                .as_str()
                .ok_or_else(|| invalid("invalid completed region key"))?;
            RegionId::ALL
                .into_iter()
                .find(|region| region.key() == key)
                .ok_or_else(|| invalid("unknown completed region"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    ClassProgress::from_snapshot(ClassProgressSnapshot {
        class_id,
        unlocked_count,
        completed,
    })
    .map(|progress| progress.snapshot())
    .map_err(|_| invalid("invalid class progression"))
}
