//! Shared build-time exact sound resolution and existing safe staging helpers.
//! Reference bytes/delete markers win; only named stock sound.MPQ then patch.MPQ
//! can fill an explicitly declared SoundEntries path. No runtime fallback.
use anyhow::{ensure, Context, Result};
use benilla_formats::Chain;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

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
