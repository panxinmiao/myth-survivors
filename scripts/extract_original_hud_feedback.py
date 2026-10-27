"""Read-only, SHA-bound source labels for the movable tally and loot toast.

This recovers text/data identity, not the original UI source or tween timing.
Use the preserved old reference EXE; PE rejects the newer installed executable.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path

from extract_original_equipment import PE


def write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    pe = PE(args.exe)
    catalogs = pe.catalogs()
    keys = ["hud.kills", "hud.gold", "hud.gold_cache", "hud.loot", "hud.new_in_collection", "hud.already_collected", "opt.hudTally", "opt.hudTally.tip", "opt.hudLoot", "opt.hudLoot.tip"]
    rows = {key: {language: data[key] for language, data in catalogs.items()} for key in keys}
    evidence = {
        "exe": str(args.exe), "sha256": pe.sha, "read_only": True,
        "catalog_offset": "0x728f50d", "labels": rows,
        "limits": "Original client custom HUD labels. Panel geometry, safe initial placement, normalized persistence and toast timing are Myth adaptations; not recovered source parameters.",
    }
    write(args.root / "artifacts/battlefield-feedback/original-hud-labels.json", evidence)
    # Source catalogs now have one owner: survivors_i18n. This diagnostic subset
    # is evidence only and cannot recreate a second runtime translation table.
    print(json.dumps({"sha256": pe.sha, "hud_labels": len(rows),
                      "runtime_catalog": "crates/survivors_i18n/locales/source-{locale}.json"}))



if __name__ == "__main__":
    main()
