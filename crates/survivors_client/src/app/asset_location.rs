//! Executable-anchored bundle discovery. Working directory and WOW_DATA are not
//! implicit asset sources; original data is a deliberate `--data` override.
use std::path::{Path, PathBuf};

const BUNDLE: &str = "myth-survivors.mpq";
const PACK: &str = "assets/packs/myth-survivors.mpq";

pub(super) fn resolve(explicit: Option<PathBuf>) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = explicit {
        // Preserve CLI-relative paths and let the source loader report errors;
        // an invalid explicit path must never select another installation.
        return Ok(path);
    }
    let executable = std::env::current_exe()?;
    let development = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("client manifest belongs to the game workspace");
    select(None, &executable, development, Path::is_file).map_err(Into::into)
}

fn select(
    explicit: Option<PathBuf>,
    executable: &Path,
    development: &Path,
    is_file: impl Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    let directory = executable
        .parent()
        .ok_or("Executable has no parent directory")?;
    let mut candidates = vec![directory.join(BUNDLE), directory.join(PACK)];
    // A Cargo target may be redirected or contain an architecture component.
    // Only a recognized game checkout is an ancestor anchor, never arbitrary
    // current-directory or drive-root assets bearing the same filename.
    for ancestor in directory.ancestors().skip(1) {
        if is_file(&ancestor.join("Cargo.toml"))
            && is_file(&ancestor.join("crates/survivors_client/Cargo.toml"))
        {
            candidates.push(ancestor.join(PACK));
        }
    }
    let development_pack = development.join(PACK);
    if !candidates.contains(&development_pack) {
        candidates.push(development_pack);
    }
    if let Some(path) = candidates.iter().find(|path| is_file(path)) {
        return Ok(path.clone());
    }
    Err(format!(
        "Game asset bundle not found. Run scripts/Build-Assets.ps1 in the game workspace, or place {BUNDLE} beside the EXE (also supported: assets/packs/{BUNDLE} beside the EXE). For an intentional development source use --data PATH. WOW_DATA is no longer an implicit override. Checked: {}",
        candidates.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn fixture() -> (PathBuf, PathBuf, PathBuf) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("__asset_location_fixture__");
        let project = root.join("checkout");
        let executable = project.join("target/release/myth-survivors.exe");
        (root, project, executable)
    }

    #[test]
    fn exe_adjacent_portable_bundle_precedes_every_other_anchor() {
        let (_, project, exe) = fixture();
        let adjacent = exe.parent().unwrap().join(BUNDLE);
        let files = BTreeSet::from([
            adjacent.clone(),
            exe.parent().unwrap().join(PACK),
            project.join(PACK),
            project.join("Cargo.toml"),
            project.join("crates/survivors_client/Cargo.toml"),
        ]);
        assert_eq!(
            select(None, &exe, &project, |p| files.contains(p)).unwrap(),
            adjacent
        );
    }

    #[test]
    fn portable_assets_directory_precedes_the_checkout_bundle() {
        let (_, project, exe) = fixture();
        let portable = exe.parent().unwrap().join(PACK);
        let files = BTreeSet::from([portable.clone(), project.join(PACK)]);
        assert_eq!(
            select(None, &exe, &project, |p| files.contains(p)).unwrap(),
            portable
        );
    }

    #[test]
    fn cargo_executable_finds_its_checkout_without_using_working_directory() {
        let (root, project, _) = fixture();
        let files = BTreeSet::from([
            project.join(PACK),
            project.join("Cargo.toml"),
            project.join("crates/survivors_client/Cargo.toml"),
        ]);
        for layout in [
            "target/release",
            "target/debug",
            "target/x86_64-pc-windows-msvc/release",
        ] {
            let exe = project.join(layout).join("myth-survivors.exe");
            let unrelated_development = root.join("other-checkout");
            assert_eq!(
                select(None, &exe, &unrelated_development, |p| files.contains(p)).unwrap(),
                project.join(PACK)
            );
        }
    }

    #[test]
    fn separate_target_directory_can_use_the_compile_time_development_anchor() {
        let (root, project, _) = fixture();
        let exe = root.join("shared-target/release/myth-survivors.exe");
        let bundle = project.join(PACK);
        assert_eq!(
            select(None, &exe, &project, |p| p == bundle).unwrap(),
            bundle
        );
    }

    #[test]
    fn unrelated_cwd_and_legacy_source_do_not_hide_a_missing_bundle() {
        let (root, project, exe) = fixture();
        // These files may exist in the launching process' cwd or WOW_DATA, but
        // neither is an input to discovery. No global environment is mutated.
        let files = BTreeSet::from([
            root.join("unrelated-cwd").join(PACK),
            root.join("original-client/Data/patch.MPQ"),
        ]);
        let error = select(None, &exe, &project, |p| files.contains(p)).unwrap_err();
        assert!(error.contains("Build-Assets.ps1"));
        assert!(error.contains("WOW_DATA is no longer an implicit override"));
    }

    #[test]
    fn explicit_source_wins_and_an_invalid_override_never_falls_back() {
        let (root, project, exe) = fixture();
        for explicit in [
            root.join("original-client/Data"),
            PathBuf::from("missing-explicit.mpq"),
        ] {
            assert_eq!(
                select(Some(explicit.clone()), &exe, &project, |_| true).unwrap(),
                explicit
            );
        }
    }
}
