//! Read-only exact-path audit of the final runtime audio miss list.
//! Build with existing benilla_formats/serde_json rlibs when Cargo is occupied.
use benilla_formats::Chain;
use serde_json::json;
use std::path::Path;

fn main() {
    let voices = std::env::args().any(|arg| arg == "--voices");
    let original_path = Path::new("Data");
    let base = Path::new("WoW-1.12.1/Data");
    let original = Chain::open(original_path).expect("original MPQs");
    // Open individual named archives, never the compatible client's patch chain.
    let sound = Chain::open(&base.join("sound.MPQ")).expect("named sound.MPQ");
    let patch = Chain::open(&base.join("patch.MPQ")).expect("named patch.MPQ");
    let input = if voices {
        "artifacts/all-content/creature-voice-extra-missing.json"
    } else {
        "artifacts/all-content/missing-class-audio-runtime.json"
    };
    let missing: serde_json::Value =
        serde_json::from_slice(&std::fs::read(input).unwrap()).unwrap();
    let entries: Vec<(String, serde_json::Value)> = if voices {
        missing
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["path"].as_str().unwrap().to_owned(), row.clone()))
            .collect()
    } else {
        missing
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    let mut rows = Vec::new();
    for (key, diagnostic) in entries {
        let path = diagnostic
            .as_str()
            .and_then(|s| s.strip_prefix("reading "))
            .and_then(|s| s.split_once(": file not in patch chain:"))
            .map_or(key.as_str(), |(path, _)| path);
        assert!(path.to_ascii_lowercase().starts_with("sound\\"));
        assert!(!path.split(['/', '\\']).any(|part| part == ".."));
        let original_result = original.read(path);
        let mut row = json!({"path":path,"runtime_diagnostic":diagnostic,
            "original_available":original_result.is_ok(),
            "original_archive":original.find_file_archive(path),
            "original_error":original_result.as_ref().err().map(ToString::to_string),
            "attempts":[]});
        // A present primary entry, including a delete marker, remains authoritative.
        if original_result.is_err() && original.find_file_archive(path).is_none() {
            for (name, archive) in [("sound.MPQ", &sound), ("patch.MPQ", &patch)] {
                match archive.read(path) {
                    Ok(bytes) => {
                        let destination = Path::new(if voices {
                            "artifacts/all-content/creature-voice-recovered"
                        } else {
                            "artifacts/all-content/class-audio-recovered"
                        })
                        .join(name)
                        .join(path.replace('\\', "/"));
                        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
                        std::fs::write(&destination, &bytes).unwrap();
                        row["attempts"].as_array_mut().unwrap().push(json!({
                            "archive":base.join(name),"available":true,"bytes":bytes.len()}));
                        row["recovery"] = json!({"archive":base.join(name),"archive_name":name,
                            "bytes":bytes.len(),"export_path":destination});
                        break;
                    }
                    Err(error) => row["attempts"].as_array_mut().unwrap().push(json!({
                        "archive":base.join(name),"available":false,"error":error.to_string()})),
                }
            }
        }
        rows.push(row);
    }
    println!("{}", serde_json::to_string_pretty(&json!({
        "original_data":original_path,"compatible_data":base,
        "source_report":input,
        "policy":"Exact original requested path; named sound.MPQ then named patch.MPQ only; no patch-2/3/4/5 search, DBC replacement, or basename substitution",
        "files":rows,
    })).unwrap());
}
