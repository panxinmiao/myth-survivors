"""Read the pinned original client's compiled mage spell records, without executing it."""
import argparse
import hashlib
import json
import struct
import os
from pathlib import Path

EXPECTED_SHA = "0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c"
TABLE = 0x6CC5070
STRIDE = 120
KEYS = ["fireball", "frostbolt", "arcane_missiles", "frost_nova", "arcane_explosion",
        "blizzard", "flamestrike", "fire_blast", "cone_of_cold", "blast_wave",
        "pyroblast", "ice_barrier", "polymorph"]


def extract(exe):
    data = exe.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != EXPECTED_SHA:
        raise ValueError(f"Unrecognized original client SHA256: {digest}")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    optional = pe + 24
    image_base = struct.unpack_from("<Q", data, optional + 24)[0]
    table = optional + struct.unpack_from("<H", data, pe + 20)[0]
    sections = [struct.unpack_from("<IIII", data, table + i * 40 + 8)
                for i in range(struct.unpack_from("<H", data, pe + 6)[0])]

    def raw(va):
        for _, rva, size, offset in sections:
            if rva <= va - image_base < rva + size:
                return offset + va - image_base - rva
        raise ValueError(f"Invalid pointer: {va:#x}")

    def span(offset):
        pointer, length = struct.unpack_from("<QQ", data, offset)
        assert length < 1024
        begin = raw(pointer)
        return data[begin:begin + length]

    records = []
    for index, key in enumerate(KEYS):
        offset = TABLE + index * STRIDE
        assert span(offset).decode() == key
        u = lambda delta: struct.unpack_from("<I", data, offset + delta)[0]
        f = lambda delta: round(struct.unpack_from("<f", data, offset + delta)[0], 6)
        records.append({
            "key": key, "name": span(offset + 16).decode(),
            "icon": span(offset + 32).decode(), "file_offset": hex(offset),
            "record_size": STRIDE, "upgrade_category_bytes": list(span(offset + 48)),
            "spell_id": u(64), "nominal_damage": f(68), "cooldown": f(72),
            "range": f(76), "radius": f(80), "target_count": u(84),
            "duration": f(88), "tick_count": u(92), "projectile_speed": f(96),
            "unknown_100": u(100), "status_tag": u(104), "status_amount": f(108),
            "status_duration": f(112), "behavior_bytes": list(data[offset + 116:offset + 120]),
            "raw_hex": data[offset:offset + STRIDE].hex(),
        })
    return {
        "source": str(exe), "sha256": digest, "read_only": True,
        "table_offset": hex(TABLE), "record_size": STRIDE, "records": records,
        "evidence": "Original PE pointer-based records, exact SHA and all 13 keys verified.",
        "interpretation_limits": [
            "Numeric values are directly extracted; field names are interpretations of coherent layout and spell behavior.",
            "Area nominal_damage appears to be the total across tick_count, not damage per tick; caller logic must verify this.",
            "These are base definitions, not the full runtime formula: hero growth, equipment, rarity and talents may modify them.",
            "Packed behavior/status/category bytes are retained without claiming all enum meanings are recovered.",
        ],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--out", type=Path, default=Path(__file__).resolve().parents[1] / "artifacts/encounter-restoration/original-mage-spells.json")
    args = parser.parse_args()
    result = extract(args.exe)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"out": str(args.out), "records": len(result["records"]), "sha256": result["sha256"]}))
