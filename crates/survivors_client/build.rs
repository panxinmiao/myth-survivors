use std::{env, path::PathBuf, process::Command};

fn main() {
    const PIN: &str = "7a403d0506fc4958f9aedb1f358d8032e3720240";
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("../../../benilla-myth-reference");
    println!(
        "cargo:rerun-if-changed={}",
        root.join(".git/HEAD").display()
    );
    println!("cargo:rerun-if-changed={}", root.join("crates").display());
    println!(
        "cargo:rerun-if-changed={}",
        root.join("third_party/kira").display()
    );
    let output = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git is required to verify pinned benilla");
    assert!(
        output.status.success(),
        "Missing benilla checkout; see BENILLA.lock.json"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        PIN,
        "benilla checkout revision drifted; do not mix upstream versions"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .unwrap();
    assert!(
        status.status.success() && status.stdout.is_empty(),
        "Pinned benilla source has tracked changes; restore or explicitly re-pin it"
    );
    println!("cargo:rustc-env=MYTH_BENILLA_COMMIT={PIN}");
}
