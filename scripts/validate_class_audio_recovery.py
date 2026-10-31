"""Hash and fully decode exact-path runtime audio recoveries; emit pinned Rust data."""
from concurrent.futures import ThreadPoolExecutor
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import re

ROOT = Path(__file__).resolve().parents[1]
REPORT = ROOT / "artifacts/all-content/class-audio-recovery-probe.json"
OUTPUT = ROOT / "artifacts/all-content/class-audio-recovery-manifest.json"
RUST = ROOT / "crates/survivors_client/src/assets/content/model/class_audio_data.rs"


def inspect(row):
    recovery = row.get("recovery")
    if not recovery:
        return row
    path = Path(recovery["export_path"])
    if not path.is_absolute():
        path = ROOT / path
    raw = path.read_bytes()
    assert len(raw) == recovery["bytes"]
    recovery["sha256"] = hashlib.sha256(raw).hexdigest()
    probe = subprocess.run(["ffprobe", "-v", "error", "-show_format", "-show_streams",
                            "-of", "json", str(path)], capture_output=True, text=True)
    recovery["container_probe"] = {"exit_code": probe.returncode, "stderr": probe.stderr,
                                    "data": json.loads(probe.stdout or "{}")}
    # Decode the complete file to PCM. Hash the decoded bytes as further evidence;
    # there is no timestamp/duration truncation and no generated fallback sound.
    decode = subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", str(path),
                             "-map", "0:a:0", "-vn", "-c:a", "pcm_s16le", "-f", "s16le", "-"],
                            capture_output=True)
    recovery["pcm_decode"] = {"exit_code": decode.returncode,
                               "stderr": decode.stderr.decode("utf-8", errors="replace"),
                               "bytes": len(decode.stdout),
                               "sha256": hashlib.sha256(decode.stdout).hexdigest()}
    recovery["valid"] = (probe.returncode == 0 and not probe.stderr.strip()
                         and decode.returncode == 0 and not decode.stderr.strip()
                         and len(decode.stdout) > 0)
    return row


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--voices', action='store_true')
    args = parser.parse_args()
    report_path = ROOT / "artifacts/all-content/creature-voice-recovery-probe.json" if args.voices else REPORT
    output_path = ROOT / "artifacts/all-content/creature-voice-recovery-manifest.json" if args.voices else OUTPUT
    rust_path = ROOT / "crates/survivors_client/src/assets/content/model/creature_voice_audio_data.rs" if args.voices else RUST
    input_path = ROOT / ("artifacts/all-content/creature-voice-extra-missing.json" if args.voices else "artifacts/all-content/missing-class-audio-runtime.json")
    prefix = "CREATURE_VOICE" if args.voices else "CLASS"
    report = json.loads(report_path.read_text(encoding="utf-8-sig"))
    source = (ROOT / "crates/survivors_client/src/assets/content/model/supplemental.rs").read_text(encoding='utf-8')
    start = source.index('pub const SUPPLEMENTAL_ASSET_PATHS')
    allowlist = {p.lower() for p in re.findall(r'r"([^"]+)"', source[start:source.index('\n];', start)])}
    for row in report['files']:
        row['already_allowlisted_before_recovery'] = row['path'].lower() in allowlist
        row['eligible_for_runtime_allowlist'] = not args.voices or any(
            ref['scope'] in {'region_actor', 'source_pet_resource_coverage'}
            for ref in row['runtime_diagnostic']['references'])
    with ThreadPoolExecutor(max_workers=4) as executor:
        report["files"] = list(executor.map(inspect, report["files"]))
    report["input_sha256"] = hashlib.sha256(
        input_path.read_bytes()).hexdigest()
    report["scope"] = "Exact file recovery and full PCM decode; no live scheduling/mixing or listening claim."
    report["summary"] = {
        "requested": len(report["files"]),
        "already_allowlisted": sum(row['already_allowlisted_before_recovery'] for row in report['files']),
        "within_active_catalog_scope": sum(row['eligible_for_runtime_allowlist'] for row in report['files']),
        "original_missing": sum(not row["original_available"] for row in report["files"]),
        "recovered_sound_mpq": sum(row.get("recovery", {}).get("archive_name") == "sound.MPQ" for row in report["files"]),
        "recovered_patch_mpq": sum(row.get("recovery", {}).get("archive_name") == "patch.MPQ" for row in report["files"]),
        "pcm_valid": sum(row.get("recovery", {}).get("valid", False) for row in report["files"]),
    }
    output_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    lines = [f"// Exact original runtime paths from {output_path.name}.",
             "// Original MPQs missing; each named archive payload passed SHA-256 and full PCM decoding."]
    for name, archive in [(f"{prefix}_SOUND_MPQ", "sound.MPQ"), (f"{prefix}_PATCH_MPQ", "patch.MPQ")]:
        lines.append(f"pub const {name}: &[(&str, &str)] = &[")
        for row in report["files"]:
            rec = row.get("recovery", {})
            if row['eligible_for_runtime_allowlist'] and rec.get("archive_name") == archive and rec.get("valid"):
                lines.append(f'    (r"{row["path"]}", "{rec["sha256"]}"),')
        lines.append("];")
    rust_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(json.dumps(report["summary"]))


if __name__ == "__main__":
    main()
