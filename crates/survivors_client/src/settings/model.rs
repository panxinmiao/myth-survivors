use serde_json::{json, Value};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    sync::atomic::{AtomicU64, Ordering},
};
use survivors_i18n::{self as i18n, Locale};
use winit::keyboard::KeyCode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Action {
    MoveForward,
    MoveBackward,
    TurnLeft,
    TurnRight,
    StrafeLeft,
    StrafeRight,
    Jump,
    ToggleWalk,
    NextTarget,
    Character,
    Talents,
    ResetCamera,
}
impl Action {
    pub const ALL: [Self; 12] = [
        Self::MoveForward,
        Self::MoveBackward,
        Self::TurnLeft,
        Self::TurnRight,
        Self::StrafeLeft,
        Self::StrafeRight,
        Self::Jump,
        Self::ToggleWalk,
        Self::NextTarget,
        Self::Character,
        Self::Talents,
        Self::ResetCamera,
    ];
    pub fn label(self) -> &'static str {
        i18n::text(
            [
                "settings.action.move_forward",
                "settings.action.move_backward",
                "settings.action.turn_left",
                "settings.action.turn_right",
                "settings.action.strafe_left",
                "settings.action.strafe_right",
                "settings.action.jump",
                "settings.action.toggle_walk",
                "settings.action.next_target",
                "settings.action.character",
                "settings.action.talents",
                "settings.action.reset_camera",
            ][self as usize],
        )
    }
    fn id(self) -> &'static str {
        [
            "move_forward",
            "move_backward",
            "turn_left",
            "turn_right",
            "strafe_left",
            "strafe_right",
            "jump",
            "toggle_walk",
            "next_target",
            "character",
            "talents",
            "reset_camera",
        ][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bindings {
    keys: [Option<KeyCode>; 12],
}
impl Default for Bindings {
    fn default() -> Self {
        use KeyCode::*;
        Self {
            keys: [
                KeyW,
                KeyS,
                KeyA,
                KeyD,
                KeyQ,
                KeyE,
                Space,
                NumpadDivide,
                Tab,
                KeyC,
                KeyN,
                Home,
            ]
            .map(Some),
        }
    }
}
impl Bindings {
    pub fn key(&self, action: Action) -> Option<KeyCode> {
        self.keys[action as usize]
    }
    pub fn movement_hint(&self) -> String {
        let label = |action| key_label(self.key(action));
        format_text(
            "settings.movement_hint",
            &[
                ("forward", label(Action::MoveForward)),
                ("backward", label(Action::MoveBackward)),
                ("turn_left", label(Action::TurnLeft)),
                ("turn_right", label(Action::TurnRight)),
                ("strafe_left", label(Action::StrafeLeft)),
                ("strafe_right", label(Action::StrafeRight)),
                ("jump", label(Action::Jump)),
            ],
        )
    }
    /// Arrow movement aliases remain fixed and cannot collide with rebindings.
    pub fn action(&self, key: KeyCode) -> Option<Action> {
        match key {
            KeyCode::ArrowUp => Some(Action::MoveForward),
            KeyCode::ArrowDown => Some(Action::MoveBackward),
            KeyCode::ArrowLeft => Some(Action::TurnLeft),
            KeyCode::ArrowRight => Some(Action::TurnRight),
            _ => Action::ALL.into_iter().find(|a| self.key(*a) == Some(key)),
        }
    }
    /// A requested binding owns the key. The displaced action becomes unbound,
    /// rather than swapping to the requested action's previous key. Menu escape
    /// and fixed arrow aliases remain outside the configurable binding table.
    pub fn rebind(&mut self, action: Action, key: KeyCode) -> Result<Option<Action>, String> {
        if !allowed_keys().contains(&key) {
            return Err(i18n::text("settings.binding.reserved").into());
        }
        let displaced = Action::ALL
            .into_iter()
            .find(|a| *a != action && self.key(*a) == Some(key));
        if let Some(other) = displaced {
            self.keys[other as usize] = None;
        }
        self.keys[action as usize] = Some(key);
        Ok(displaced)
    }
}

fn allowed_keys() -> &'static [KeyCode] {
    use KeyCode::*;
    &[
        KeyA,
        KeyB,
        KeyC,
        KeyD,
        KeyE,
        KeyF,
        KeyG,
        KeyH,
        KeyI,
        KeyJ,
        KeyK,
        KeyL,
        KeyM,
        KeyN,
        KeyO,
        KeyP,
        KeyQ,
        KeyS,
        KeyT,
        KeyU,
        KeyV,
        KeyW,
        KeyX,
        KeyY,
        KeyZ,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        Digit0,
        Space,
        Tab,
        Home,
        End,
        Insert,
        Delete,
        PageUp,
        PageDown,
        Backspace,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        Numpad0,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad4,
        Numpad5,
        Numpad6,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadDivide,
        NumpadMultiply,
        NumpadSubtract,
        NumpadAdd,
        NumpadDecimal,
        BracketLeft,
        BracketRight,
        Backslash,
        Semicolon,
        Quote,
        Comma,
        Period,
        Slash,
        Minus,
        Equal,
        Backquote,
    ]
}
pub(super) fn key_label(key: Option<KeyCode>) -> String {
    match key {
        None => i18n::text("settings.key.unbound").into(),
        Some(KeyCode::Space) => i18n::text("settings.key.space").into(),
        Some(KeyCode::NumpadDivide) => i18n::text("settings.key.numpad_divide").into(),
        Some(key) => {
            let s = format!("{key:?}");
            s.strip_prefix("Key")
                .or_else(|| s.strip_prefix("Digit"))
                .unwrap_or(&s)
                .to_owned()
        }
    }
}
fn parse_key(s: &str) -> Option<KeyCode> {
    allowed_keys()
        .iter()
        .copied()
        .find(|key| format!("{key:?}") == s)
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioSettings {
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub ambience: f32,
    pub ui: f32,
}
impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master: 0.65,
            music: 1.,
            sfx: 1.,
            ambience: 1.,
            ui: 1.,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct VideoSettings {
    pub vsync: bool,
    pub fullscreen: bool,
    pub bloom: bool,
    pub fxaa: bool,
}
impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            vsync: true,
            fullscreen: false,
            bloom: true,
            fxaa: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct CameraSettings {
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub auto_follow: bool,
}
impl Default for CameraSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 1.,
            invert_y: false,
            auto_follow: true,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ClientSettings {
    pub locale: Locale,
    pub audio: AudioSettings,
    pub video: VideoSettings,
    pub camera: CameraSettings,
    pub bindings: Bindings,
    pub show_helmet: bool,
}
impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            locale: Locale::ZhCn,
            audio: AudioSettings::default(),
            video: VideoSettings::default(),
            camera: CameraSettings::default(),
            bindings: Bindings::default(),
            show_helmet: true,
        }
    }
}
impl ClientSettings {
    fn validate(&self) -> Result<(), String> {
        for value in [
            self.audio.master,
            self.audio.music,
            self.audio.sfx,
            self.audio.ambience,
            self.audio.ui,
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(i18n::text("settings.error.volume").into());
            }
        }
        if !self.camera.mouse_sensitivity.is_finite()
            || !(0.2..=3.).contains(&self.camera.mouse_sensitivity)
        {
            return Err(i18n::text("settings.error.sensitivity").into());
        }
        for action in Action::ALL {
            let Some(key) = self.bindings.key(action) else {
                continue;
            };
            if !allowed_keys().contains(&key)
                || Action::ALL
                    .into_iter()
                    .any(|a| a != action && self.bindings.key(a) == Some(key))
            {
                return Err(i18n::text("settings.error.bindings").into());
            }
        }
        Ok(())
    }
    fn to_json(&self) -> Value {
        let bindings: serde_json::Map<String, Value> = Action::ALL
            .into_iter()
            .map(|a| {
                (
                    a.id().into(),
                    json!(self.bindings.key(a).map(|key| format!("{key:?}"))),
                )
            })
            .collect();
        json!({"format":"myth-survivors-client-settings", "version":1,"locale":self.locale.code(),
            "audio":{"master":self.audio.master,"music":self.audio.music,"sfx":self.audio.sfx,"ambience":self.audio.ambience,"ui":self.audio.ui},
            "video":{"vsync":self.video.vsync,"fullscreen":self.video.fullscreen,"bloom":self.video.bloom,"fxaa":self.video.fxaa},
            "camera":{"mouse_sensitivity":self.camera.mouse_sensitivity,"invert_y":self.camera.invert_y,"auto_follow":self.camera.auto_follow},
            "bindings":bindings,"show_helmet":self.show_helmet})
    }
    fn from_json(v: &Value) -> Result<Self, String> {
        if v["format"] != "myth-survivors-client-settings" || v["version"] != 1 {
            return Err(i18n::text("settings.error.format").into());
        }
        let f = |group: &str, field: &str| {
            v[group][field].as_f64().map(|x| x as f32).ok_or_else(|| {
                format_text(
                    "settings.error.field",
                    &[("group", group.into()), ("field", field.into())],
                )
            })
        };
        let b = |group: &str, field: &str| {
            v[group][field].as_bool().ok_or_else(|| {
                format_text(
                    "settings.error.field",
                    &[("group", group.into()), ("field", field.into())],
                )
            })
        };
        let mut result = Self {
            // Version 1 predates this optional field. Reading an old file never
            // rewrites it; malformed or unsupported language values still fail.
            locale: match v.get("locale") {
                None => Locale::ZhCn,
                Some(Value::String(code)) => code
                    .parse()
                    .map_err(|_| i18n::text("settings.error.locale").to_owned())?,
                Some(_) => return Err(i18n::text("settings.error.locale").to_owned()),
            },
            audio: AudioSettings {
                master: f("audio", "master")?,
                music: f("audio", "music")?,
                sfx: f("audio", "sfx")?,
                ambience: f("audio", "ambience")?,
                ui: f("audio", "ui")?,
            },
            video: VideoSettings {
                vsync: b("video", "vsync")?,
                fullscreen: b("video", "fullscreen")?,
                bloom: b("video", "bloom")?,
                fxaa: b("video", "fxaa")?,
            },
            camera: CameraSettings {
                mouse_sensitivity: f("camera", "mouse_sensitivity")?,
                invert_y: b("camera", "invert_y")?,
                auto_follow: b("camera", "auto_follow")?,
            },
            bindings: Bindings::default(),
            show_helmet: match v.get("show_helmet") {
                None => true,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err(i18n::text("settings.error.show_helmet").into()),
            },
        };
        for action in Action::ALL {
            // Decode the complete table before validation; never use rebind()
            // here, as doing so would silently repair duplicate/corrupt files.
            result.bindings.keys[action as usize] = match v["bindings"].get(action.id()) {
                Some(Value::Null) => None,
                Some(Value::String(key)) => Some(parse_key(key).ok_or_else(|| {
                    format_text(
                        "settings.error.invalid_binding",
                        &[("action", action.label().into())],
                    )
                })?),
                _ => {
                    return Err(format_text(
                        "settings.error.missing_binding",
                        &[("action", action.label().into())],
                    ))
                }
            };
        }
        result.validate()?;
        Ok(result)
    }
}

pub(super) fn format_text(key: &str, values: &[(&str, String)]) -> String {
    i18n::format(key, values).unwrap_or_else(|_| i18n::text("settings.text_unavailable").to_owned())
}

pub struct SettingsStore {
    path: PathBuf,
}
#[cfg(not(target_arch = "wasm32"))]
static SERIAL: AtomicU64 = AtomicU64::new(0);
impl SettingsStore {
    pub fn new(profile_dir: &Path) -> Self {
        Self {
            path: profile_dir.join("client-settings.json"),
        }
    }
    pub fn load(&self) -> Result<ClientSettings, String> {
        match read(&self.path) {
            Ok(Some(s)) => Ok(s),
            Ok(None) => Ok(ClientSettings::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self, settings: &ClientSettings) -> Result<(), String> {
        settings.validate()?;
        #[cfg(target_arch = "wasm32")]
        let _writer = crate::profile::browser_storage::writer(&self.path)
            .map_err(|error| error.to_string())?;
        // Recheck on every save: a future-version/corrupt user file is never silently overwritten.
        #[cfg(not(target_arch = "wasm32"))]
        if read(&self.path)?.is_some() {
            let bytes = fs::read(&self.path).map_err(|e| e.to_string())?;
            atomic_write(&self.path.with_extension("json.bak"), &bytes)?;
        }
        #[cfg(target_arch = "wasm32")]
        read(&self.path)?;
        let bytes = serde_json::to_vec_pretty(&settings.to_json()).map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        return atomic_write(&self.path, &bytes);
        #[cfg(target_arch = "wasm32")]
        crate::profile::browser_storage::replace(&self.path, &bytes)
            .map_err(|error| error.to_string())
    }
}
fn read(path: &Path) -> Result<Option<ClientSettings>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = {
        match fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
            Ok(meta) if meta.len() > 65536 => {
                return Err(i18n::text("settings.error.too_large").into())
            }
            _ => {}
        }
        fs::read(path).map_err(|e| e.to_string())?
    };
    #[cfg(target_arch = "wasm32")]
    let bytes =
        match crate::profile::browser_storage::read(path).map_err(|error| error.to_string())? {
            Some(bytes) => bytes,
            None => return Ok(None),
        };
    if bytes.len() > 65536 {
        return Err(i18n::text("settings.error.too_large").into());
    }
    let value = serde_json::from_slice::<Value>(&bytes)
        .map_err(|e| format_text("settings.error.read", &[("error", e.to_string())]))?;
    ClientSettings::from_json(&value).map(Some)
}
#[cfg(not(target_arch = "wasm32"))]
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| i18n::text("settings.error.directory").to_string())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(
        ".settings-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut out = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format_text("settings.error.save", &[("error", e.to_string())]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rebind_takes_over_existing_key_and_keeps_menu_escape_and_arrow_aliases() {
        let mut b = Bindings::default();
        let before = b.clone();
        assert!(b.rebind(Action::Jump, KeyCode::Escape).is_err());
        assert!(b.rebind(Action::Jump, KeyCode::ArrowUp).is_err());
        assert_eq!(b, before);
        assert_eq!(
            b.rebind(Action::Jump, KeyCode::KeyW).unwrap(),
            Some(Action::MoveForward)
        );
        assert_eq!(b.key(Action::MoveForward), None);
        assert_eq!(b.key(Action::Jump), Some(KeyCode::KeyW));
        assert_eq!(b.action(KeyCode::KeyW), Some(Action::Jump));
        assert_eq!(b.action(KeyCode::Space), None);
        assert_eq!(b.action(KeyCode::ArrowUp), Some(Action::MoveForward));
        assert!(b.movement_hint().starts_with("未绑定/S"));
        assert_eq!(b.rebind(Action::Jump, KeyCode::KeyW).unwrap(), None);
        assert_eq!(b.key(Action::MoveForward), None);
        assert_eq!(
            b.rebind(Action::MoveForward, KeyCode::KeyW).unwrap(),
            Some(Action::Jump)
        );
        assert_eq!(b.key(Action::Jump), None);
        assert_eq!(b.action(KeyCode::KeyW), Some(Action::MoveForward));
        assert_eq!(
            b.action(KeyCode::Space),
            None,
            "takeover must not swap old keys"
        );
        b.rebind(Action::Jump, KeyCode::KeyJ).unwrap();
        assert_eq!(b.action(KeyCode::KeyJ), Some(Action::Jump));
    }
    #[test]
    fn strict_settings_roundtrip_and_invalid_data() {
        let mut s = ClientSettings::default();
        s.audio.music = 0.24;
        s.video.fullscreen = true;
        s.show_helmet = false;
        s.bindings
            .rebind(Action::MoveForward, KeyCode::KeyI)
            .unwrap();
        assert_eq!(ClientSettings::from_json(&s.to_json()).unwrap(), s);
        let mut v = s.to_json();
        v["version"] = json!(2);
        assert!(ClientSettings::from_json(&v).is_err());
        let mut v = s.to_json();
        v["audio"]["music"] = json!(1.1);
        assert!(ClientSettings::from_json(&v).is_err());
        let mut v = s.to_json();
        v["bindings"]["jump"] = json!("KeyI");
        assert!(ClientSettings::from_json(&v).is_err());
        let mut v = s.to_json();
        v["bindings"].as_object_mut().unwrap().remove("jump");
        assert!(
            ClientSettings::from_json(&v).is_err(),
            "missing is not explicit unbound"
        );
        let mut v = s.to_json();
        v["bindings"]["jump"] = json!(false);
        assert!(ClientSettings::from_json(&v).is_err());
        let old = ClientSettings::default().to_json();
        assert_eq!(old["bindings"]["jump"], json!("Space"));
        assert_eq!(
            ClientSettings::from_json(&old).unwrap(),
            ClientSettings::default()
        );
        s.bindings.rebind(Action::Jump, KeyCode::KeyI).unwrap();
        s.bindings.rebind(Action::Talents, KeyCode::KeyC).unwrap();
        let transferred = s.to_json();
        assert!(transferred["bindings"]["move_forward"].is_null());
        assert!(transferred["bindings"]["character"].is_null());
        assert_eq!(transferred["bindings"]["jump"], json!("KeyI"));
        assert_eq!(ClientSettings::from_json(&transferred).unwrap(), s);
        s.camera.mouse_sensitivity = f32::NAN;
        assert!(s.validate().is_err());
    }
    #[test]
    fn helmet_visibility_keeps_legacy_settings_and_validates_new_field() {
        let mut legacy = ClientSettings::default().to_json();
        legacy.as_object_mut().unwrap().remove("show_helmet");
        assert!(ClientSettings::from_json(&legacy).unwrap().show_helmet);
        legacy["show_helmet"] = json!(false);
        let hidden = ClientSettings::from_json(&legacy).unwrap();
        assert!(!hidden.show_helmet);
        assert_eq!(
            ClientSettings::from_json(&hidden.to_json()).unwrap(),
            hidden
        );
        legacy["show_helmet"] = json!("false");
        assert!(ClientSettings::from_json(&legacy).is_err());
        legacy["show_helmet"] = Value::Null;
        assert!(ClientSettings::from_json(&legacy).is_err());
    }
    #[test]
    fn language_is_optional_for_legacy_files_and_strict_when_present() {
        let mut legacy = ClientSettings::default().to_json();
        legacy.as_object_mut().unwrap().remove("locale");
        assert_eq!(
            ClientSettings::from_json(&legacy).unwrap().locale,
            Locale::ZhCn
        );

        legacy["locale"] = json!("en-US");
        let english = ClientSettings::from_json(&legacy).unwrap();
        assert_eq!(english.locale, Locale::EnUs);
        assert_eq!(english.to_json()["locale"], json!("en-US"));
        assert_eq!(
            ClientSettings::from_json(&english.to_json()).unwrap(),
            english
        );

        for invalid in [json!("unknown-locale"), json!(false), Value::Null] {
            legacy["locale"] = invalid;
            assert!(ClientSettings::from_json(&legacy).is_err());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn saves_are_isolated_backed_up_and_refuse_future_or_corrupt_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/settings-tests")
            .join(format!(
                "myth-settings-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
        let store = SettingsStore::new(&dir);
        let first = ClientSettings::default();
        assert_eq!(store.load().unwrap(), first);
        store.save(&first).unwrap();
        let original = fs::read(&store.path).unwrap();
        fs::write(dir.join("equipment-v1.json"), b"preserve equipment").unwrap();
        let mut next = first.clone();
        next.audio.master = 0.;
        next.bindings.rebind(Action::Jump, KeyCode::KeyW).unwrap();
        store.save(&next).unwrap();
        assert_eq!(store.load().unwrap(), next);
        assert_eq!(
            store.load().unwrap().bindings.key(Action::MoveForward),
            None
        );
        assert_eq!(
            fs::read(store.path.with_extension("json.bak")).unwrap(),
            original
        );
        assert_eq!(
            fs::read(dir.join("equipment-v1.json")).unwrap(),
            b"preserve equipment"
        );
        let mut unsupported_language = first.to_json();
        unsupported_language["locale"] = json!("unknown-locale");
        for bytes in [
            b"{broken".to_vec(),
            serde_json::to_vec(&json!({"format":"myth-survivors-client-settings","version":99}))
                .unwrap(),
            serde_json::to_vec(&unsupported_language).unwrap(),
        ] {
            fs::write(&store.path, &bytes).unwrap();
            assert!(store.load().is_err());
            assert!(store.save(&first).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
        // Only files explicitly made by this test are removed; no recursive deletion.
        for p in [
            &store.path,
            &store.path.with_extension("json.bak"),
            &dir.join("equipment-v1.json"),
        ] {
            fs::remove_file(p).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
}
