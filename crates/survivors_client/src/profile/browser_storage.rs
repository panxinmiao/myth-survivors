//! Browser-owned documents. A single localStorage replacement commits primary
//! and exact previous bytes together; Web Locks serialize browser game sessions.
use serde_json::{json, Value};
use std::{io, path::Path};

const FORMAT: &str = "myth-survivors-browser-document";
const MAX_CONTENT_BYTES: usize = 256 * 1024;
const MAX_ENVELOPE_BYTES: usize = MAX_CONTENT_BYTES * 12 + 1024;

struct Document {
    current: String,
    backup: Option<String>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn decode(text: &str) -> io::Result<Document> {
    if text.len() > MAX_ENVELOPE_BYTES {
        return Err(invalid("oversized browser save envelope"));
    }
    let value: Value = serde_json::from_str(text).map_err(|error| invalid(error.to_string()))?;
    if value["format"] != FORMAT || value["version"] != 1 {
        return Err(invalid("unsupported browser save envelope"));
    }
    let current = value["current"]
        .as_str()
        .ok_or_else(|| invalid("missing browser save primary"))?;
    let backup = match value.get("backup") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid("invalid browser save backup")),
    };
    if current.len() > MAX_CONTENT_BYTES
        || backup
            .as_ref()
            .is_some_and(|text| text.len() > MAX_CONTENT_BYTES)
    {
        return Err(invalid("oversized browser save document"));
    }
    Ok(Document {
        current: current.into(),
        backup,
    })
}

fn encode(bytes: &[u8], previous: Option<Document>) -> io::Result<String> {
    if bytes.len() > MAX_CONTENT_BYTES {
        return Err(invalid("oversized browser save document"));
    }
    let current = std::str::from_utf8(bytes).map_err(|error| invalid(error.to_string()))?;
    // Account/settings schema validation is performed by their existing reader;
    // this envelope preserves exact UTF-8 bytes, including legacy formatting.
    serde_json::to_string(&json!({"format":FORMAT,"version":1,"current":current,
        "backup":previous.map(|document|document.current)}))
    .map_err(|error| invalid(error.to_string()))
}

fn normalized(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut components = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." if components.last().is_some_and(|part| *part != "..") => {
                components.pop();
            }
            _ => components.push(part),
        }
    }
    components.join("/")
}

fn location(path: &Path) -> (String, bool) {
    let path = normalized(path);
    let (path, backup) = path
        .strip_suffix(".bak")
        .map_or((path.as_str(), false), |path| (path, true));
    let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
    let default_directory =
        normalized(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/profile"));
    let namespace = if directory == default_directory || directory == "browser/default" {
        "default"
    } else {
        directory
    };
    (format!("myth-survivors.web.v1/{namespace}/{name}"), backup)
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeSet,
    };

    thread_local! {
        static AUTHORIZED: Cell<bool> = const {Cell::new(false)};
        static WRITERS: RefCell<BTreeSet<String>> = const {RefCell::new(BTreeSet::new())};
    }

    pub(crate) fn authorize_session() {
        AUTHORIZED.set(true);
    }

    pub(crate) struct WriterGuard(String);
    impl Drop for WriterGuard {
        fn drop(&mut self) {
            WRITERS.with_borrow_mut(|writers| {
                writers.remove(&self.0);
            });
        }
    }
    pub(crate) fn writer(path: &Path) -> io::Result<WriterGuard> {
        if !AUTHORIZED.get() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Browser profile is read-only: the exclusive Web Lock was not acquired",
            ));
        }
        let key = location(path).0;
        if !WRITERS.with_borrow_mut(|writers| writers.insert(key.clone())) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Browser save writer is already active",
            ));
        }
        Ok(WriterGuard(key))
    }

    fn storage() -> io::Result<web_sys::Storage> {
        web_sys::window()
            .ok_or_else(|| io::Error::other("Browser window unavailable"))?
            .local_storage()
            .map_err(|error| io::Error::other(format!("Browser storage unavailable: {error:?}")))?
            .ok_or_else(|| io::Error::other("Browser localStorage unavailable"))
    }

    pub(crate) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let (key, backup) = location(path);
        let Some(text) = storage()?
            .get_item(&key)
            .map_err(|error| io::Error::other(format!("Browser save read failed: {error:?}")))?
        else {
            return Ok(None);
        };
        let document = decode(&text)?;
        Ok(if backup {
            document.backup
        } else {
            Some(document.current)
        }
        .map(String::into_bytes))
    }

    pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
        if !AUTHORIZED.get() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Browser profile is read-only: the exclusive Web Lock was not acquired",
            ));
        }
        let (key, backup) = location(path);
        if backup {
            return Err(invalid("browser backups are committed with their primary"));
        }
        let storage = storage()?;
        let previous = storage
            .get_item(&key)
            .map_err(|error| io::Error::other(format!("Browser save read failed: {error:?}")))?
            .map(|text| decode(&text))
            .transpose()?;
        let text = encode(bytes, previous)?;
        // setItem is one atomic storage operation. If quota/security rejects it,
        // neither the primary nor backup is modified and the error reaches UI.
        storage
            .set_item(&key, &text)
            .map_err(|error| io::Error::other(format!("Browser save commit failed: {error:?}")))
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{authorize_session, read, replace, writer, WriterGuard};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_keeps_exact_previous_document_and_rejects_future_or_corrupt_data() {
        let old = b"{\n  \"version\": 4, \"classes\": {}\n}\n";
        let first = decode(&encode(old, None).unwrap()).unwrap();
        assert_eq!(first.current.as_bytes(), old);
        assert!(first.backup.is_none());
        let next =
            decode(&encode(br#"{"version":4,"classes":{"1":{}}}"#, Some(first)).unwrap()).unwrap();
        assert_eq!(next.backup.unwrap().as_bytes(), old);
        assert!(decode("{broken").is_err());
        assert!(decode(r#"{"format":"myth-survivors-browser-document","version":2,"current":"{}","backup":null}"#).is_err());
        assert!(decode(r#"{"format":"myth-survivors-browser-document","version":1,"current":false,"backup":null}"#).is_err());
        assert!(encode(&vec![b'a'; MAX_CONTENT_BYTES + 1], None).is_err());
    }

    #[test]
    fn default_keys_are_stable_across_native_build_paths_and_backups_share_one_envelope() {
        let native = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../artifacts/profile/client-settings.json");
        assert_eq!(
            location(&native).0,
            location(Path::new("browser/default/client-settings.json")).0
        );
        let primary = location(Path::new("browser/default/equipment-v1.json"));
        let backup = location(Path::new("browser/default/equipment-v1.json.bak"));
        assert_eq!(primary.0, backup.0);
        assert!(!primary.1 && backup.1);
        assert_ne!(
            primary.0,
            location(Path::new("browser/isolated-test/equipment-v1.json")).0
        );
    }
}
