use std::{env, io, path::PathBuf, process::Command};

mod menilla_pin;

fn main() {
    menilla_pin::verify();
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
    embed_windows_icon();
}

fn embed_windows_icon() {
    println!("cargo:rerun-if-env-changed=RC");
    for file in ["app-icon.rc", "app-icon.ico", "app-icon.png"] {
        println!("cargo:rerun-if-changed=resources/{file}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let resources = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("resources");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app-icon.res");
    for compiler in resource_compilers() {
        let result = Command::new(&compiler)
            .current_dir(&resources)
            .args(["/nologo", "/FO"])
            .arg(&output)
            .arg("app-icon.rc")
            .output();
        match result {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => panic!(
                "Cannot run icon resource compiler {}: {error}",
                compiler.display()
            ),
            Ok(result) => {
                assert!(
                    result.status.success(),
                    "Icon compilation failed with {}:\n{}\n{}",
                    compiler.display(),
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
                println!(
                    "cargo:rustc-link-arg-bin=myth-survivors={}",
                    output.display()
                );
                return;
            }
        }
    }
    panic!("A Windows resource compiler is required for the application icon. Install the Windows SDK or LLVM, or set RC to rc.exe/llvm-rc.exe.");
}

fn resource_compilers() -> Vec<PathBuf> {
    if let Some(compiler) = env::var_os("RC") {
        return vec![compiler.into()];
    }
    let mut compilers = vec![PathBuf::from("rc.exe")];
    if let Some(program_files) = env::var_os("ProgramFiles(x86)") {
        let sdk = PathBuf::from(program_files).join("Windows Kits/10/bin");
        if let Ok(entries) = std::fs::read_dir(sdk) {
            let mut installed: Vec<_> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path().join("x64/rc.exe"))
                .filter(|path| path.is_file())
                .collect();
            installed.sort();
            compilers.extend(installed.into_iter().rev());
        }
    }
    compilers.push("llvm-rc.exe".into());
    compilers
}
