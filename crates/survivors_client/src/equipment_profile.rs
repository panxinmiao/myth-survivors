//! Myth-owned permanent equipment profile. Never opens the original client's saves.
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use survivors_core::{
    GearId, GearProfile, GearProfileSnapshot, JewelryId, TalentProfile, TalentProfileSnapshot,
};

const VERSION: u64 = 2;
const FORMAT: &str = "myth-survivors-equipment";
const SOURCE: &str = "0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c";
static SAVE_SERIAL: AtomicU64 = AtomicU64::new(0);
pub struct ProfileStore {
    path: PathBuf,
}
pub struct ProfileLoad {
    pub profile: GearProfileSnapshot,
    pub talents: TalentProfileSnapshot,
    pub discovered_jewelry: Vec<JewelryId>,
    pub recovered_from_backup: bool,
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
            Self::Invalid(e) => write!(f, "Invalid Myth equipment profile: {e}"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "Unsupported equipment profile version {v}; supported {VERSION}"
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
impl ProfileStore {
    pub fn project_default() -> Self {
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
    pub fn load(&self) -> Result<ProfileLoad, ProfileError> {
        match read_profile(&self.path) {
            Ok(profile) => Ok(ProfileLoad {
                profile,
                talents: read_talents(&self.path)?,
                discovered_jewelry: read_discoveries(&self.path)?,
                recovered_from_backup: false,
            }),
            Err(ProfileError::UnsupportedVersion(v)) => Err(ProfileError::UnsupportedVersion(v)),
            Err(ProfileError::Io(e))
                if e.kind() == std::io::ErrorKind::NotFound && !self.backup().exists() =>
            {
                Ok(ProfileLoad {
                    profile: GearProfileSnapshot::default(),
                    talents: TalentProfileSnapshot::default(),
                    discovered_jewelry: Vec::new(),
                    recovered_from_backup: false,
                })
            }
            Err(primary) => match read_profile(&self.backup()) {
                Ok(profile) => Ok(ProfileLoad {
                    profile,
                    talents: read_talents(&self.backup())?,
                    discovered_jewelry: read_discoveries(&self.backup())?,
                    recovered_from_backup: true,
                }),
                Err(_) => Err(primary),
            },
        }
    }
    #[cfg(test)]
    pub fn save(&self, snapshot: &GearProfileSnapshot) -> Result<(), ProfileError> {
        let talents = if self.path.exists() {
            read_talents(&self.path)?
        } else {
            TalentProfileSnapshot::default()
        };
        self.save_full(snapshot, &talents)
    }
    #[cfg(test)]
    pub fn save_full(
        &self,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
    ) -> Result<(), ProfileError> {
        // Older callers preserve discoveries instead of silently clearing them.
        let discoveries = if self.path.exists() {
            read_discoveries(&self.path)?
        } else {
            Vec::new()
        };
        self.save_full_with_discoveries(snapshot, talents, &discoveries)
    }
    pub fn save_full_with_discoveries(
        &self,
        snapshot: &GearProfileSnapshot,
        talents: &TalentProfileSnapshot,
        discovered_jewelry: &[JewelryId],
    ) -> Result<(), ProfileError> {
        GearProfile::from_snapshot(snapshot.clone())
            .map_err(|e| ProfileError::Invalid(format!("{e:?}")))?;
        TalentProfile::from_snapshot(talents.clone())
            .map_err(|e| ProfileError::Invalid(format!("talents: {e:?}")))?;
        let mut discoveries = discovered_jewelry.to_vec();
        discoveries.sort();
        discoveries.dedup();
        let value = json!({"format":FORMAT,"version":VERSION,"content_source_sha256":SOURCE,"class_id":8,
            "owned":snapshot.owned.iter().map(|id|id.raw()).collect::<Vec<_>>(),
            "equipped":snapshot.equipped.iter().map(|id|id.map(GearId::raw)).collect::<Vec<_>>(),
            "discovered_jewelry":discoveries.iter().map(|id|id.key()).collect::<Vec<_>>(),
            "talents":{"total_xp":talents.total_xp,"active_loadout":talents.active_loadout,
                "loadouts":talents.loadouts.iter().map(|r|r.to_vec()).collect::<Vec<_>>()}});
        let bytes =
            serde_json::to_vec_pretty(&value).map_err(|e| ProfileError::Invalid(e.to_string()))?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| ProfileError::Invalid("profile has no parent".into()))?;
        fs::create_dir_all(parent)?;
        // Do not overwrite an unsupported version or invalid primary. A caller
        // may present backup recovery, then explicitly restore it separately.
        if self.path.exists() {
            read_profile(&self.path)?;
        }
        let serial = SAVE_SERIAL.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .path
            .with_extension(format!("json.{}.{}.tmp", std::process::id(), serial));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Err(e) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        drop(file);
        if self.path.exists() {
            // Windows replacement has a recoverable prior file even when a crash
            // interrupts rename. Backup copies are synced before replacement.
            if let Err(e) = fs::copy(&self.path, self.backup()).and_then(|_| {
                OpenOptions::new()
                    .write(true)
                    .open(self.backup())?
                    .sync_all()
            }) {
                let _ = fs::remove_file(&tmp);
                return Err(e.into());
            }
        }
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
}
fn read_profile(path: &Path) -> Result<GearProfileSnapshot, ProfileError> {
    let bytes = fs::read(path)?;
    if bytes.len() > 64 * 1024 {
        return Err(ProfileError::Invalid("oversized profile".into()));
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| ProfileError::Invalid(e.to_string()))?;
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ProfileError::Invalid("missing version".into()))?;
    if version != 1 && version != VERSION {
        return Err(ProfileError::UnsupportedVersion(version));
    }
    if value.get("format").and_then(Value::as_str) != Some(FORMAT)
        || value.get("class_id").and_then(Value::as_u64) != Some(8)
        || value.get("content_source_sha256").and_then(Value::as_str) != Some(SOURCE)
    {
        return Err(ProfileError::Invalid(
            "wrong format, class or source build".into(),
        ));
    }
    let parse_id = |v: &Value| -> Result<GearId, ProfileError> {
        v.as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .and_then(GearId::from_raw)
            .ok_or_else(|| ProfileError::Invalid("unknown source gear ID".into()))
    };
    let owned = value
        .get("owned")
        .and_then(Value::as_array)
        .ok_or_else(|| ProfileError::Invalid("missing owned list".into()))?
        .iter()
        .map(parse_id)
        .collect::<Result<Vec<_>, _>>()?;
    if owned.len() > survivors_core::MAGE_GEAR_COUNT {
        return Err(ProfileError::Invalid("too many mage gear IDs".into()));
    }
    let equipped = value
        .get("equipped")
        .and_then(Value::as_array)
        .filter(|v| v.len() == 9)
        .ok_or_else(|| ProfileError::Invalid("expected 9 equipment slots".into()))?;
    let mut slots = [None; 9];
    for (i, value) in equipped.iter().enumerate() {
        if !value.is_null() {
            slots[i] = Some(parse_id(value)?);
        }
    }
    let profile = GearProfile::from_snapshot(GearProfileSnapshot {
        owned,
        equipped: slots,
    })
    .map_err(|e| ProfileError::Invalid(format!("{e:?}")))?;
    // Validate all v2 state before accepting the primary; invalid talents must
    // trigger the same backup recovery and overwrite protection as invalid gear.
    read_talents(path)?;
    read_discoveries(path)?;
    Ok(profile.snapshot())
}

/// Optional v2 extension: legacy profiles have no discoveries. Persist stable
/// original keys, never positional catalog indices or unsupported class unlocks.
fn read_discoveries(path: &Path) -> Result<Vec<JewelryId>, ProfileError> {
    let bytes = fs::read(path)?;
    if bytes.len() > 64 * 1024 {
        return Err(ProfileError::Invalid("oversized profile".into()));
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| ProfileError::Invalid(e.to_string()))?;
    let Some(raw) = value.get("discovered_jewelry") else {
        return Ok(Vec::new());
    };
    let bad = || ProfileError::Invalid("invalid discovered jewelry list".into());
    let list = raw
        .as_array()
        .filter(|a| a.len() <= JewelryId::ALL.len())
        .ok_or_else(bad)?;
    let mut out = Vec::new();
    for key in list {
        let id = key.as_str().and_then(JewelryId::from_key).ok_or_else(bad)?;
        if out.contains(&id) {
            return Err(bad());
        }
        out.push(id);
    }
    out.sort();
    Ok(out)
}

fn read_talents(path: &Path) -> Result<TalentProfileSnapshot, ProfileError> {
    let bytes = fs::read(path)?;
    if bytes.len() > 64 * 1024 {
        return Err(ProfileError::Invalid("oversized profile".into()));
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| ProfileError::Invalid(e.to_string()))?;
    if value["version"].as_u64() == Some(1) {
        return Ok(TalentProfileSnapshot::default());
    }
    let bad = || ProfileError::Invalid("invalid talent profile".into());
    let t = &value["talents"];
    let total_xp = t["total_xp"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(bad)?;
    let active_loadout = t["active_loadout"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .ok_or_else(bad)?;
    let rows = t["loadouts"]
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(bad)?;
    let mut loadouts = [[0u8; survivors_core::TALENT_COUNT]; 3];
    for (i, row) in rows.iter().enumerate() {
        let ranks = row
            .as_array()
            .filter(|a| a.len() == survivors_core::TALENT_COUNT)
            .ok_or_else(bad)?;
        for (j, rank) in ranks.iter().enumerate() {
            loadouts[i][j] = rank
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(bad)?;
        }
    }
    let p = TalentProfileSnapshot {
        total_xp,
        active_loadout,
        loadouts,
    };
    TalentProfile::from_snapshot(p.clone())
        .map_err(|e| ProfileError::Invalid(format!("talents: {e:?}")))?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn store(label: &str) -> ProfileStore {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/profile-tests");
        fs::create_dir_all(&root).unwrap();
        // Windows reuses process IDs. Reserve a genuinely new fixture directory
        // so a later run cannot inherit the deliberately corrupted old profile.
        loop {
            let n = SAVE_SERIAL.fetch_add(1, Ordering::Relaxed);
            let directory = root.join(format!("{label}-{}-{n}", std::process::id()));
            match fs::create_dir(&directory) {
                Ok(()) => return ProfileStore::in_directory(&directory),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("profile test directory: {error}"),
            }
        }
    }
    #[test]
    fn legacy_equipment_migrates_and_talents_survive_reload_without_free_points() {
        let s = store("v1-migration");
        let mut gear = GearProfile::default();
        let id = GearId::from_raw(108000).unwrap();
        gear.grant(id);
        gear.equip(id).unwrap();
        s.save(&gear.snapshot()).unwrap();
        let mut legacy: Value = serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        legacy["version"] = json!(1);
        legacy.as_object_mut().unwrap().remove("talents");
        fs::write(s.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let loaded = s.load().unwrap();
        assert_eq!(loaded.profile, gear.snapshot());
        assert_eq!(loaded.talents.total_xp, 0);
        let mut talents = TalentProfile::from_snapshot(TalentProfileSnapshot {
            total_xp: 175,
            ..Default::default()
        })
        .unwrap();
        talents.learn(0).unwrap();
        talents.select_loadout(1).unwrap();
        talents.learn(1).unwrap();
        s.save_full(&loaded.profile, &talents.snapshot()).unwrap();
        assert_eq!(s.load().unwrap().talents, talents.snapshot());
        let backup: Value = serde_json::from_slice(&fs::read(s.backup()).unwrap()).unwrap();
        assert_eq!(backup["version"], 1);
        let mut forged = talents.snapshot();
        forged.total_xp = 0;
        assert!(s.save_full(&gear.snapshot(), &forged).is_err());
        assert_eq!(s.load().unwrap().talents, talents.snapshot());
    }
    #[test]
    fn round_trip_replace_and_backup_on_windows() {
        let s = store("replace");
        let mut p = GearProfile::default();
        let id = GearId::from_raw(108010).unwrap();
        p.grant(id);
        p.equip(id).unwrap();
        s.save(&p.snapshot()).unwrap();
        assert_eq!(s.load().unwrap().profile, p.snapshot());
        p.unequip(0).unwrap();
        s.save(&p.snapshot()).unwrap();
        assert_eq!(s.load().unwrap().profile, p.snapshot());
        assert_eq!(read_profile(&s.backup()).unwrap().equipped[0], Some(id));
    }
    #[test]
    fn corrupt_primary_recovers_explicitly_but_newer_schema_is_not_hidden() {
        let s = store("recovery");
        s.save(&GearProfileSnapshot::default()).unwrap();
        s.save(&GearProfileSnapshot::default()).unwrap();
        fs::write(s.path(), b"{broken").unwrap();
        assert!(s.load().unwrap().recovered_from_backup);
        assert!(s.save(&GearProfileSnapshot::default()).is_err());
        fs::write(s.path(), br#"{"version":99}"#).unwrap();
        assert!(matches!(
            s.load(),
            Err(ProfileError::UnsupportedVersion(99))
        ));
    }
    #[test]
    fn rejects_forged_ownership_without_destroying_current_file() {
        let s = store("validation");
        s.save(&GearProfileSnapshot::default()).unwrap();
        let before = fs::read(s.path()).unwrap();
        let mut bad = GearProfileSnapshot::default();
        bad.equipped[0] = GearId::from_raw(108000);
        assert!(s.save(&bad).is_err());
        assert_eq!(before, fs::read(s.path()).unwrap());
    }
    #[test]
    fn version_two_without_discoveries_migrates_and_old_save_call_preserves_new_keys() {
        let s = store("codex-v2");
        let gear = GearProfileSnapshot::default();
        let talents = TalentProfileSnapshot::default();
        s.save_full(&gear, &talents).unwrap();
        let mut old: Value = serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("discovered_jewelry");
        fs::write(s.path(), serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(s.load().unwrap().discovered_jewelry.is_empty());
        let fireball = JewelryId::from_key("legendary:fireball").unwrap();
        let ring = JewelryId::from_key("accuria").unwrap();
        s.save_full_with_discoveries(&gear, &talents, &[fireball, ring, ring])
            .unwrap();
        assert_eq!(s.load().unwrap().discovered_jewelry, vec![ring, fireball]);
        s.save_full(&gear, &talents).unwrap();
        assert_eq!(s.load().unwrap().discovered_jewelry, vec![ring, fireball]);
        let saved: Value = serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        assert_eq!(saved["version"], 2);
        assert_eq!(saved["discovered_jewelry"][1], "legendary:fireball");
    }
    #[test]
    fn forged_discovery_recovers_backup_and_refuses_overwrite() {
        let s = store("codex-invalid");
        let gear = GearProfileSnapshot::default();
        s.save(&gear).unwrap();
        s.save(&gear).unwrap();
        let mut value: Value = serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        value["discovered_jewelry"] = json!(["legendary:unknown"]);
        let bad = serde_json::to_vec(&value).unwrap();
        fs::write(s.path(), &bad).unwrap();
        let recovered = s.load().unwrap();
        assert!(recovered.recovered_from_backup);
        assert!(recovered.discovered_jewelry.is_empty());
        assert!(s
            .save_full_with_discoveries(&gear, &TalentProfileSnapshot::default(), &[])
            .is_err());
        assert_eq!(fs::read(s.path()).unwrap(), bad);
    }
}
