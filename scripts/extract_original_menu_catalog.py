"""Read-only menu presentation records from the SHA-bound archived client.

Catalog visibility does not confer implementation, ownership or region unlocks.
Raw class ids and zone art keys are extracted records, not inferred from icons.
"""
import argparse
import json
import os
from pathlib import Path

from extract_original_equipment import PE


def extract(path):
    pe = PE(path)
    zh = pe.catalogs()["zh-CN"]
    classes = []
    for index in range(9):
        offset = 0x6CC1C68 + index * 144
        key = pe.string(offset)
        classes.append({
            "raw": pe.data[offset + 124], "key": key,
            "name": zh[f"class.{key}.name"],
            "icon": pe.string(offset + 80),
            "color": pe.string(offset + 64),
            "blurb": zh[f"class.{key}.blurb"],
            "file_offset": hex(offset),
        })
    assert [row["raw"] for row in classes] == [1, 2, 3, 4, 5, 7, 8, 9, 11]
    regions = []
    for index in range(12):
        offset = pe.ptr(0x146CC0D08) + index * 240
        key = pe.string(offset + 8)
        art_key = pe.string(offset + 152)
        regions.append({
            "raw": index, "key": key, "name": zh[f"zone.{key}.name"],
            "art": f"Interface\\Glues\\LoadingScreens\\{art_key}.blp",
            "subtitle": zh[f"zone.{key}.subtitle"],
            "blurb": zh[f"zone.{key}.blurb"],
            "file_offset": hex(offset),
        })
    assert [row["key"] for row in regions] == [
        "elwynn", "duskwood", "wsg", "ungoro", "ab", "feralas",
        "arena", "sm", "av", "brm", "aq", "naxx",
    ]
    return {
        "source": str(path), "source_sha256": pe.sha, "read_only": True,
        "classes": classes, "regions": regions,
        "interpretation_limits": [
            "Class icons/colors/text and region art keys are literal source records.",
            "Availability is supplied by Myth core ClassId/RegionId, never by this catalog.",
            "Reusing zone loading art as a menu backdrop is a Myth presentation choice; this does not reproduce the original forest backdrop.",
        ],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--output", type=Path, default=Path("crates/survivors_client/src/ui/survivors_ui/original-menu-catalog.json"))
    args = parser.parse_args()
    data = extract(args.exe)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"classes": len(data["classes"]), "regions": len(data["regions"]), "sha256": data["source_sha256"]}))
