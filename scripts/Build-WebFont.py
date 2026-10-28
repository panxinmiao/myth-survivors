#!/usr/bin/env python3
"""Reproduce the OFL browser CJK fallback (requires fonttools==4.60.1).

Downloads only a pinned official Google Fonts source; never reads installed
Windows/WoW fonts or modifies an asset MPQ. The full upstream font is kept in
ignored artifacts/, while the static derivative and license are distributable.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import urllib.request

from fontTools import __version__ as fonttools_version
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont


COMMIT = "a85815a42757630ce188fdad368c2dfc444d4773"
BASE = f"https://raw.githubusercontent.com/google/fonts/{COMMIT}/ofl/notosanssc/"
SOURCES = {
    "NotoSansSC[wght].ttf": (
        "NotoSansSC%5Bwght%5D.ttf",
        "fb0637bafbcd804fe32152370a1225990745b4bc",
    ),
    "OFL.txt": ("OFL.txt", "1c9f43281b8f216c5461fe9ac729afbade7724e4"),
}
RANGES = (
    (0x0020, 0x024F), (0x2000, 0x206F), (0x20A0, 0x20CF),
    (0x2100, 0x214F), (0x2190, 0x21FF), (0x2500, 0x25FF),
    (0x2E80, 0x30FF), (0x31C0, 0x31EF),
    (0x4E00, 0x9FFF), (0xF900, 0xFAFF), (0xFE00, 0xFE1F),
    (0xFE30, 0xFE4F), (0xFF00, 0xFFEF),
)
FAMILY = "Myth Survivors Sans SC"
OUTPUT = "MythSurvivorsSansSC-Regular.ttf"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def git_blob(data: bytes) -> str:
    return hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()


def source(directory: Path, filename: str) -> bytes:
    encoded, expected_blob = SOURCES[filename]
    target = directory / filename
    if target.is_file():
        data = target.read_bytes()
    else:
        print(f"Downloading pinned official source: {filename}", flush=True)
        with urllib.request.urlopen(BASE + encoded, timeout=60) as response:
            data = response.read()
    if git_blob(data) != expected_blob:
        raise ValueError(f"Upstream Git blob mismatch for {filename}")
    target.write_bytes(data)
    return data


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path(__file__).resolve().parent.parent
    parser.add_argument("--source-dir", type=Path, default=root / "artifacts/font-source")
    parser.add_argument("--output-dir", type=Path, default=root / "web/fonts")
    args = parser.parse_args()
    if fonttools_version != "4.60.1":
        raise ValueError(f"Expected fonttools 4.60.1 for reproducibility, got {fonttools_version}")
    args.source_dir.mkdir(parents=True, exist_ok=True)
    args.output_dir.mkdir(parents=True, exist_ok=True)
    original = source(args.source_dir, "NotoSansSC[wght].ttf")
    license_bytes = source(args.source_dir, "OFL.txt")

    font = TTFont(args.source_dir / "NotoSansSC[wght].ttf", recalcTimestamp=False)
    options = subset.Options()
    options.hinting = False  # fontdue does not execute TrueType hinting programs.
    options.layout_features = []  # UI uses horizontal glyph rasterization only.
    options.name_IDs = ["*"]  # Preserve copyright, authors and OFL metadata.
    options.name_legacy = True
    options.name_languages = ["*"]
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(unicodes={cp for lo, hi in RANGES for cp in range(lo, hi + 1)})
    subsetter.subset(font)
    font = instantiateVariableFont(font, {"wght": 400}, inplace=True, optimize=True)
    names = {
        1: FAMILY, 2: "Regular", 3: "MythSurvivorsSansSC-Regular-OFL-v1",
        4: f"{FAMILY} Regular", 6: "MythSurvivorsSansSC-Regular",
        16: FAMILY, 17: "Regular", 18: f"{FAMILY} Regular",
    }
    table = font["name"]
    for record in list(table.names):
        if record.nameID in names:
            table.setName(names[record.nameID], record.nameID, record.platformID,
                          record.platEncID, record.langID)
    for name_id, value in names.items():
        table.setName(value, name_id, 3, 1, 0x409)
    font.save(args.output_dir / OUTPUT, reorderTables=True)
    font.close()
    output = (args.output_dir / OUTPUT).read_bytes()
    if len(output) > 12 * 1024 * 1024:
        raise ValueError("Browser fallback exceeded the 12 MiB budget")
    check = TTFont(args.output_dir / OUTPUT, recalcTimestamp=False)
    cmap = check.getBestCmap()
    required = "艾泽拉斯幸存者法术天赋装备等级地图经验金币开始设置恢复急速嗜血"
    missing = sorted(set(required) - {chr(cp) for cp in cmap})
    if missing:
        raise ValueError(f"Missing representative Chinese UI glyphs: {''.join(missing)}")
    check.close()
    (args.output_dir / "OFL.txt").write_bytes(license_bytes)
    provenance = {
        "family": FAMILY,
        "file": OUTPUT,
        "license": "SIL Open Font License 1.1 (OFL.txt)",
        "upstream_family": "Noto Sans SC",
        "upstream_repository": "https://github.com/google/fonts",
        "upstream_commit": COMMIT,
        "upstream_url": BASE + SOURCES["NotoSansSC[wght].ttf"][0],
        "upstream_git_blob_sha1": SOURCES["NotoSansSC[wght].ttf"][1],
        "upstream_sha256": sha256(original),
        "upstream_license_sha256": sha256(license_bytes),
        "derivation": "Static weight 400; Unicode subset; remove hinting/layout; rename family. Original copyright/license metadata retained.",
        "unicode_ranges": [f"U+{lo:04X}-{hi:04X}" for lo, hi in RANGES],
        "cmap_codepoints": len(cmap),
        "basic_cjk_codepoints": sum(0x4E00 <= cp <= 0x9FFF for cp in cmap),
        "upstream_missing_basic_cjk": [f"U+{cp:04X}" for cp in range(0x4E00, 0xA000) if cp not in cmap],
        "weight": 400,
        "fonttools_version": fonttools_version,
        "reproduce": "python -m pip install fonttools==4.60.1 && python scripts/Build-WebFont.py",
        "bytes": len(output),
        "sha256": sha256(output),
    }
    (args.output_dir / "provenance.json").write_text(
        json.dumps(provenance, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"output": str(args.output_dir / OUTPUT),
                      "bytes": len(output), "cmap_codepoints": len(cmap),
                      "sha256": sha256(output)}, indent=2))


if __name__ == "__main__":
    main()
