//! Verify the accepted formats/UI/Lua provider without pinning unrelated backend work.
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git is required to verify the menilla provider");
    assert!(
        output.status.success(),
        "menilla provider git check failed: {args:?}"
    );
    String::from_utf8(output.stdout)
        .expect("git output must be UTF-8")
        .trim()
        .to_owned()
}

fn collect_sources(base: &Path, directory: &Path, files: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).expect("read pinned source directory") {
        let path = entry.expect("read provider source entry").path();
        if path.is_dir() {
            collect_sources(base, &path, files);
        } else if path.is_file() {
            files.insert(
                path.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

pub fn verify() {
    let manifest = env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let game = Path::new(&manifest).join("../..");
    let lock_path = game.join("MENILLA.lock.json");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    let pin: serde_json::Value =
        serde_json::from_slice(&fs::read(&lock_path).expect("missing MENILLA.lock.json"))
            .expect("parse MENILLA.lock.json");
    let provider = game.join(pin["provider_path"].as_str().expect("provider_path"));
    let commit = pin["provider_commit"].as_str().expect("provider_commit");
    let ancestor = Command::new("git")
        .arg("-C")
        .arg(&provider)
        .args(["merge-base", "--is-ancestor", commit, "HEAD"])
        .status()
        .expect("git is required to verify the menilla provider commit");
    assert!(
        ancestor.success(),
        "menilla must contain the pinned provider commit"
    );

    let mut git_files = vec![git(&provider, &["rev-parse", "--git-path", "HEAD"])];
    let branch = Command::new("git")
        .arg("-C")
        .arg(&provider)
        .args(["symbolic-ref", "-q", "HEAD"])
        .output()
        .unwrap();
    if branch.status.success() {
        let name = String::from_utf8(branch.stdout).unwrap();
        git_files.push(git(&provider, &["rev-parse", "--git-path", name.trim()]));
    }
    git_files.push(git(&provider, &["rev-parse", "--git-path", "packed-refs"]));
    for file in git_files {
        let path = Path::new(&file);
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            provider.join(path)
        };
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }

    let workspace_path = provider.join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", workspace_path.display());
    let workspace = fs::read_to_string(&workspace_path).expect("read menilla workspace manifest");
    let section = workspace
        .lines()
        .skip_while(|line| line.trim() != "[workspace.package]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .collect::<Vec<_>>();
    for field in ["version", "edition", "license"] {
        let value = section
            .iter()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == field)
                    .then(|| value.trim().strip_prefix('"')?.split('"').next())
                    .flatten()
            })
            .expect("menilla workspace.package must use string values");
        assert_eq!(
            Some(value),
            pin["workspace_package"][field].as_str(),
            "menilla inherited package field drifted: {field}"
        );
    }

    let dependency_lines = workspace
        .lines()
        .skip_while(|line| line.trim() != "[workspace.dependencies]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .map(str::trim)
        .collect::<BTreeSet<_>>();
    for line in pin["workspace_dependency_lines"]
        .as_array()
        .expect("pinned inherited dependencies")
    {
        assert!(
            dependency_lines.contains(line.as_str().unwrap()),
            "menilla inherited dependency drifted: {line}"
        );
    }

    let files = pin["files"].as_object().expect("pinned provider files");
    let mut actual = BTreeSet::new();
    let mut expected = BTreeSet::new();
    for source in pin["source_roots"].as_array().expect("source_roots") {
        let source = source.as_str().expect("source root path");
        let directory = provider.join(source);
        println!("cargo:rerun-if-changed={}", directory.display());
        collect_sources(&provider, &directory, &mut actual);
        let prefix = format!("{source}/");
        expected.extend(
            files
                .keys()
                .filter(|path| path.starts_with(&prefix))
                .cloned(),
        );
    }
    assert_eq!(
        actual, expected,
        "menilla provider source inventory drifted; explicitly re-pin the batch"
    );
    for (relative, digest) in files {
        let path = provider.join(relative);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("read pinned provider file: {relative}"));
        let normalized = text.replace("\r\n", "\n");
        assert_eq!(
            format!("{:x}", Sha256::digest(normalized.as_bytes())),
            digest.as_str().unwrap(),
            "menilla provider file drifted: {relative}; explicitly re-pin the batch"
        );
    }
    println!("cargo:rustc-env=MYTH_MENILLA_COMMIT={commit}");
}
