"""Reproduce the read-only UI catalog extraction for the SHA-pinned client.

This only reads the executable. No original process or profile is touched.
The runtime subset deliberately excludes numeric gameplay values: descriptions
substitute the current survivors_core UpgradeChoice/SkillSnapshot fields.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path

from extract_original_equipment import PE

PREFIXES = (
    "Strikes ", "Fires {n} missiles", "Hits every enemy", "Lands on the thickest",
    "{place}: every enemy", "Absorbs the next", "Your spells have a {p}% chance to turn",
    "Slows them by", "Roots them for", "the healthiest", "the {n} healthiest",
    "{dmg} {school}", " Bosses and elites", "; bosses for", "armory.", "zone.",
)
SPELL_FIELDS = (
    "key", "class_key", "skill_key", "skill_name_zh", "name_zh", "icon",
    "skill_icon", "description_zh", "playable",
)


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    pe = PE(args.exe)
    catalog = pe.catalogs()["zh-CN"]
    evidence = args.root / "artifacts/ui-combat-restoration"
    runtime = args.root / "crates/survivors_client/src/ui/survivors_ui"
    selected = {key: value for key, value in catalog.items() if key.startswith(PREFIXES)}
    target = evidence / "original-detail-zh-CN.json"
    write_json(evidence / "original-zh-CN-catalog.json", catalog)
    write_json(target, selected)
    write_json(evidence / "ui-source-extraction.json", {
        "exe": str(args.exe), "sha256": pe.sha,
        "catalog_offset": "0x728f50d", "catalog_entries": len(catalog),
        "selected_entries": len(selected),
        "selected_catalog_sha256": hashlib.sha256(target.read_bytes()).hexdigest(),
        "method": "PE.catalogs; read-only embedded UTF-8 locale extraction",
        "numbers": "UpgradeChoice.preview and core definitions; no client combat state",
    })
    necklaces = evidence / "spell-amulets-catalog.json"
    if necklaces.exists():
        rows = json.loads(necklaces.read_text(encoding="utf-8"))
        assert len(rows) == 103
        assert len({row["key"] for row in rows}) == 103
        assert all(row.get("skill_icon") and row.get("description_zh") for row in rows)
        write_json(runtime / "original-spell-amulets.json", [
            {key: row[key] for key in SPELL_FIELDS} for row in rows
        ])
    print(f"UI source subset: {len(selected)} / {len(catalog)} strings; SHA {pe.sha}")


if __name__ == "__main__":
    main()
