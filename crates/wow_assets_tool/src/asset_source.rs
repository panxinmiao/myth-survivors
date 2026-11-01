//! Shared build-time resolution and safe staging. Reference/delete markers win.
//! Declared SoundEntries use named sound.MPQ/patch.MPQ; only the two audited,
//! SHA-qualified chain textures below use named texture.MPQ/patch.MPQ.
//! Existing supplemental policy stays exact. No runtime fallback.
use anyhow::{Context, Result, ensure};
use benilla_formats::Chain;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use survivors_client::assets::content::model::SupplementalSource;

pub fn resolve_asset(
    reference: &Chain,
    wow: &Chain,
    recovery: &SupplementalSource,
    path: &str,
) -> Result<Option<Resolved>> {
    if reference.contains(path) {
        let reference_bytes = reference.read(path)?;
        let reference_hash = hash(&reference_bytes);
        let wow_bytes = wow.read(path).ok();
        let wow_hash = wow_bytes.as_deref().map(hash);
        if wow_hash.as_deref() == Some(reference_hash.as_str()) {
            return Ok(Some(Resolved {
                bytes: wow_bytes.context("matching WoW bytes absent")?,
                kind: "wow",
                selection: "wow_same_sha256",
                archive: wow
                    .find_file_archive(path)
                    .context("WoW provenance absent")?
                    .to_owned(),
                reference_hash: Some(reference_hash),
                wow_hash,
            }));
        }
        return Ok(Some(Resolved {
            bytes: reference_bytes,
            kind: "reference",
            selection: if wow_hash.is_some() {
                "reference_override"
            } else {
                "reference_only"
            },
            archive: reference
                .find_file_archive(path)
                .context("reference provenance absent")?
                .to_owned(),
            reference_hash: Some(reference_hash),
            wow_hash,
        }));
    }
    // A present delete marker is deliberately not considered a missing file.
    if reference.find_file_archive(path).is_some() {
        return Ok(None);
    }
    if recovery.contains(reference, path) {
        let bytes = recovery.read(reference, path)?;
        return Ok(Some(Resolved {
            wow_hash: Some(hash(&bytes)),
            bytes,
            kind: "audited_wow_recovery",
            selection: "audited_exact_addition",
            archive: recovery
                .archive(reference, path)
                .context("recovery provenance absent")?,
            reference_hash: None,
        }));
    }
    Ok(None)
}

pub fn normalize(path: &str) -> Option<String> {
    let path = path.trim().replace('/', "\\");
    let parts: Vec<_> = path.split('\\').filter(|part| !part.is_empty()).collect();
    if parts.is_empty()
        || path.starts_with('\\')
        || parts.iter().any(|part| {
            matches!(*part, "." | "..")
                || part
                    .chars()
                    .any(|c| c.is_control() || ":*?{}<>|\"".contains(c))
        })
    {
        return None;
    }
    Some(parts.join("\\").to_ascii_lowercase())
}

pub fn embedded_paths(owner: &str, bytes: &[u8]) -> BTreeSet<String> {
    const EXTENSIONS: [&str; 14] = [
        ".blp", ".m2", ".mdx", ".wmo", ".wav", ".mp3", ".ogg", ".xml", ".lua", ".ttf", ".tga",
        ".adt", ".wdt", ".toc",
    ];
    const ROOTS: [&str; 13] = [
        "interface\\",
        "textures\\",
        "xtextures\\",
        "particles\\",
        "creature\\",
        "world\\",
        "character\\",
        "item\\",
        "spells\\",
        "sound\\",
        "fonts\\",
        "dbfilesclient\\",
        "environments\\",
    ];
    let mut paths = BTreeSet::new();
    for token in bytes.split(|b| !b.is_ascii_graphic() && *b != b' ' || b"\"'<>".contains(b)) {
        if token.len() < 5 || token.len() > 1024 {
            continue;
        }
        let token = String::from_utf8_lossy(token).trim().replace('/', "\\");
        let lower = token.to_ascii_lowercase();
        if !EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
            continue;
        }
        let start = ROOTS.iter().filter_map(|root| lower.find(root)).min();
        let candidate = if let Some(start) = start {
            token[start..].to_owned()
        } else if !owner.is_empty() && !token.contains('=') && !token.contains(':') {
            let parent = owner.rsplit_once('\\').map_or("", |(parent, _)| parent);
            format!("{parent}\\{token}")
        } else {
            continue;
        };
        if let Some(mut path) = normalize(&candidate) {
            if path.ends_with(".mdx") {
                path.truncate(path.len() - 4);
                path.push_str(".m2");
            }
            if path != owner {
                paths.insert(path);
            }
        }
    }
    paths
}

pub struct Resolved {
    pub bytes: Vec<u8>,
    pub kind: &'static str,
    pub selection: &'static str,
    pub archive: PathBuf,
    pub reference_hash: Option<String>,
    pub wow_hash: Option<String>,
}

pub struct DeclaredSoundSources {
    archives: Vec<Chain>,
}

/// Audited unit-behaviors node: only these two actual SpellChainEffects paths
/// may be added from the named stock texture.MPQ, then named patch.MPQ.
pub const DECLARED_CHAIN_TEXTURES: [(&str, &str); 2] = [
    (
        r"textures\spellchaineffects\manabeam.blp",
        "c3ba5c110a949b35de8ffac365485611a93d710813baadc1ac8021345a940092",
    ),
    (
        r"textures\spellchaineffects\soulbeam.blp",
        "6e81d1c8e227e9c592f00da7a70f0555c65a0c7e98e9d6fb784f73a3938ff91e",
    ),
];
pub struct DeclaredChainTextureSources {
    archives: Vec<Chain>,
}
impl DeclaredChainTextureSources {
    pub fn handles(path: &str) -> bool {
        DECLARED_CHAIN_TEXTURES
            .iter()
            .any(|(candidate, _)| candidate.eq_ignore_ascii_case(&path.replace('/', "\\")))
    }
    pub fn open(wow_data: &Path) -> Result<Self> {
        let mut archives = Vec::new();
        for name in ["texture.MPQ", "patch.MPQ"] {
            let path = wow_data.join(name);
            if path.is_file() {
                archives.push(Chain::open(&path)?);
            }
        }
        ensure!(
            !archives.is_empty(),
            "no named texture.MPQ/patch.MPQ inputs"
        );
        Ok(Self { archives })
    }
    pub fn resolve(&self, reference: &Chain, path: &str) -> Result<Option<Resolved>> {
        ensure!(
            Self::handles(path),
            "not an audited exact chain texture: {path}"
        );
        let expected_hash = DECLARED_CHAIN_TEXTURES
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(&path.replace('/', "\\")))
            .unwrap()
            .1;
        if reference.contains(path) {
            let bytes = reference.read(path)?;
            benilla_blp::decode(&bytes)?;
            return Ok(Some(Resolved {
                reference_hash: Some(hash(&bytes)),
                wow_hash: None,
                bytes,
                kind: "reference",
                selection: "reference_chain_texture_dependency",
                archive: reference
                    .find_file_archive(path)
                    .context("reference texture archive absent")?
                    .to_owned(),
            }));
        }
        if reference.find_file_archive(path).is_some() {
            return Ok(None);
        }
        for archive in &self.archives {
            if archive.contains(path) {
                let bytes = archive.read(path)?;
                benilla_blp::decode(&bytes)?;
                let digest = hash(&bytes);
                ensure!(
                    digest == expected_hash,
                    "audited stock chain texture bytes changed: {path}"
                );
                return Ok(Some(Resolved {
                    reference_hash: None,
                    wow_hash: Some(digest),
                    bytes,
                    kind: "wow_declared_chain_texture",
                    selection: "source_chain_texture_exact_addition",
                    archive: archive
                        .find_file_archive(path)
                        .context("declared texture archive absent")?
                        .to_owned(),
                }));
            }
            if archive.find_file_archive(path).is_some() {
                return Ok(None);
            }
        }
        Ok(None)
    }
}
impl DeclaredSoundSources {
    pub fn open(wow_data: &Path) -> Result<Self> {
        let mut archives = Vec::new();
        for name in ["sound.MPQ", "patch.MPQ"] {
            let path = wow_data.join(name);
            if path.is_file() {
                archives.push(
                    Chain::open(&path)
                        .with_context(|| format!("named stock sound input {}", path.display()))?,
                );
            }
        }
        ensure!(
            !archives.is_empty(),
            "no named sound.MPQ or patch.MPQ in {}",
            wow_data.display()
        );
        Ok(Self { archives })
    }
    pub fn resolve(&self, reference: &Chain, path: &str) -> Result<Option<Resolved>> {
        ensure!(
            path.replace('/', "\\")
                .to_ascii_lowercase()
                .starts_with("sound\\"),
            "not a declared exact sound path: {path}"
        );
        if reference.contains(path) {
            let bytes = reference.read(path)?;
            ensure!(!bytes.is_empty(), "empty original sound: {path}");
            return Ok(Some(Resolved {
                reference_hash: Some(hash(&bytes)),
                wow_hash: None,
                bytes,
                kind: "reference",
                selection: "reference_sound_dependency",
                archive: reference
                    .find_file_archive(path)
                    .context("reference sound provenance absent")?
                    .to_owned(),
            }));
        }
        // A reference delete marker is authoritative; never resurrect it.
        if reference.find_file_archive(path).is_some() {
            return Ok(None);
        }
        for archive in &self.archives {
            if archive.contains(path) {
                let bytes = archive.read(path)?;
                ensure!(!bytes.is_empty(), "empty named stock sound: {path}");
                return Ok(Some(Resolved {
                    reference_hash: None,
                    wow_hash: Some(hash(&bytes)),
                    bytes,
                    kind: "wow_declared_sound_dependency",
                    selection: "source_soundkit_exact_addition",
                    archive: archive
                        .find_file_archive(path)
                        .context("declared sound provenance absent")?
                        .to_owned(),
                }));
            }
            if archive.find_file_archive(path).is_some() {
                return Ok(None);
            }
        }
        Ok(None)
    }
}

pub fn canonical_destination(path: &Path) -> Result<PathBuf> {
    let mut ancestor = std::path::absolute(path)?;
    let mut names = Vec::new();
    while !ancestor.exists() {
        names.push(
            ancestor
                .file_name()
                .context("output has no existing ancestor")?
                .to_owned(),
        );
        ensure!(ancestor.pop(), "output has no existing ancestor");
    }
    let mut destination = std::fs::canonicalize(ancestor)?;
    for name in names.into_iter().rev() {
        ensure!(
            name != "." && name != "..",
            "output must not contain parent traversal"
        );
        destination.push(name);
    }
    Ok(destination)
}

pub fn stage(root: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        canonical_destination(path)?.starts_with(root),
        "stage path escapes output root: {}",
        path.display()
    );
    if path.exists() {
        ensure!(
            std::fs::read(path)? == bytes,
            "staging has different bytes: {}; use a fresh staging directory",
            path.display()
        );
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().context("stage parent absent")?)?;
    std::fs::write(path, bytes).with_context(|| format!("staging {}", path.display()))
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn stage_path(root: &Path, path: &str) -> PathBuf {
    path.split('\\')
        .fold(root.to_owned(), |path, part| path.join(part))
}
