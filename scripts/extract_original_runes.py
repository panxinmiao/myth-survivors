"""Read-only, exact-SHA extraction of battlefield runes from the reference PE.

The output distinguishes literal table/immediate values from machine-code analysis.
The original executable, profiles and game process are never modified or launched.
"""
import os
from pathlib import Path
import argparse
import json
import subprocess

from extract_original_equipment import PE, EXPECTED_SHA


def extract(pe):
    catalogs = pe.catalogs()

    def scalar(va):
        offset = pe.ptr(va)
        return {"va": hex(va), "file_offset": hex(offset),
                "bytes": pe.data[offset:offset + 4].hex(), "value": pe.f32(offset)}

    constants = {name: scalar(va) for name, va in {
        "first_spawn_seconds": 0x14732F304,
        "spawn_interval_seconds": 0x146165F24,
        "spawn_distance_min": 0x145EE56B8,
        "spawn_distance_max": 0x145EE05BC,
        "pickup_radius": 0x145EEED5C,
        "speed_bonus": 0x145EE0378,
        "damage_bonus_and_restore_fraction": 0x145EE037C,
        "berserking_duration": 0x14732F5F0,
        "speed_duration": 0x14732F5F4,
    }.items()}
    assert [v["value"] for v in constants.values()] == [40, 45, 15, 40, 3, .6, .5, 15, 10]

    runes = []
    # Entry immediates and MOVABS packed display_id/scale from the kind jump table.
    for name, kind, entry_va, display_instruction, spell_instruction, spell_prefix in [
        ("speed", 3, 0x14595491D, 0x145954921, 0x1459640C9, bytes.fromhex("bb")),
        ("berserk", 4, 0x145954949, 0x14595494D, 0x145963ED2, bytes.fromhex("bb")),
        ("restore", 5, 0x145954907, 0x14595490B, 0x145964073, bytes.fromhex("41b8")),
    ]:
        display_offset = pe.ptr(display_instruction)
        assert pe.data[display_offset:display_offset + 2] == bytes.fromhex("49bf")
        spell_offset = pe.ptr(spell_instruction)
        assert pe.data[spell_offset:spell_offset + len(spell_prefix)] == spell_prefix
        record = {
            "key": name, "source_kind": kind,
            "name_en": catalogs["en"]["object.rune_" + name],
            "name_zh": catalogs["zh-CN"]["object.rune_" + name],
            "object_entry": pe.u32(pe.ptr(entry_va)),
            "gameobject_display_id": pe.u32(display_offset + 2),
            "model_scale": pe.f32(display_offset + 6),
            "spell_id": pe.u32(spell_offset + len(spell_prefix)),
            "entry_immediate_va": hex(entry_va),
            "display_instruction_va": hex(display_instruction),
            "display_instruction_bytes": pe.data[display_offset:display_offset + 10].hex(),
            "spell_instruction_va": hex(spell_instruction),
            "spell_instruction_bytes": pe.data[spell_offset:spell_offset + len(spell_prefix) + 4].hex(),
        }
        record.update({
            "speed": {"effect": "movement_speed_additive", "magnitude": constants["speed_bonus"]["value"],
                      "duration_seconds": constants["speed_duration"]["value"]},
            "berserk": {"effect": "global_damage_additive", "magnitude": constants["damage_bonus_and_restore_fraction"]["value"],
                        "duration_seconds": constants["berserking_duration"]["value"]},
            "restore": {"effect": "instant_heal_fraction_of_max_hp", "magnitude": constants["damage_bonus_and_restore_fraction"]["value"],
                        "duration_seconds": 0},
        }[name])
        runes.append(record)
    assert [(r["object_entry"], r["gameobject_display_id"], r["spell_id"]) for r in runes] == [
        (9006, 5931, 23451), (9007, 5995, 23505), (9008, 5991, 23493)]
    return {
        "source_sha256": pe.sha,
        "source_scope": "Pinned older original-client reference, not the currently installed newer build; not recovered Rust source.",
        "constants": constants,
        "runes": runes,
        "code_analysis": {
            "schedule": {"va": "0x1459615d1..0x1459615ea", "rule": "When now >= next, next=now+45 before capacity check."},
            "cap": {"va": "0x1459616e0..0x1459616f9", "rule": "Count pickup kinds 3..5; skip when count > 1.", "max_pickups": 2},
            "selection": {"va": "0x1459616ff..0x145961778", "rule": "Uniform random integer in 0..3 with rejection, then map to kind 3..5."},
            "placement": {"va": "0x14596177c..0x1459617b7", "rule": "Call terrain/nav position helper 0x14594e960 with 15 and 40, then spawn 0x1459540e0."},
            "no_expiration": {"va": "0x145954b88..0x145954bdf", "rule": "Pickup record stride0x48, optional expiry flag +0x18 initialized to 0."},
            "pickup": {"va": "0x14595e006..0x14595e03e", "rule": "Planar distance <=3; rune kinds bypass XP/gold pull and timed collection branches."},
            "restore": {"va": "0x145963ef3..0x145963f49", "rule": "min(current_hp + max_hp*.5,max_hp); heal log emitted only if positive."},
            "refresh": {"va": "0x1459640f0..0x14596415d;0x145964261", "rule": "Remove matching spell IDs then insert status0 record with now+duration."},
            "speed_stats": {"va": "0x14590d8fb..0x14590d925", "rule": "Spell23451 adds .6 to movement speed accumulator, no buff-strength multiplier."},
            "berserking_stats": {"va": "0x14590d952..0x14590d960", "rule": "Spell23505 adds .5 to global damage accumulator, no buff-strength multiplier."},
        },
        "myth_adaptations": [
            "60Hz integer rule clock and existing deterministic seeded RNG; not original PRNG stream reproduction.",
            "12 placement attempts against imported collision/ground; reject outside arena and preserve 15..40 distance.",
            "Snapshot/event publication replaces original ECS/network aura and gameobject dispatch.",
            "At most one collection event per object; renderer owns no damage/healing/timers.",
        ],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path,
                        default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--output", type=Path,
                        default=Path("artifacts/rune-restoration/original-runes.json"))
    parser.add_argument("--objdump", type=Path, help="Optional LLVM objdump for bounded supporting disassembly")
    args = parser.parse_args()
    pe = PE(args.exe)  # Refuses every hash except EXPECTED_SHA before following addresses.
    result = extract(pe)
    result["source_path"] = str(args.exe.resolve())
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if args.objdump:
        for name, start, stop in [
            ("rune-spawn", 0x1459615D1, 0x1459617C8),
            ("rune-object-mappings", 0x1459548F0, 0x145954A06),
            ("rune-object-record", 0x145954B88, 0x145954BE8),
            ("rune-pickup", 0x14595DCA0, 0x14595E350),
            ("rune-activation", 0x145963E80, 0x1459643A0),
            ("rune-stats", 0x14590D8A0, 0x14590D9A0),
        ]:
            output = subprocess.run([
                str(args.objdump), "-d", "--x86-asm-syntax=intel", "--no-show-raw-insn",
                f"--start-address={hex(start)}", f"--stop-address={hex(stop)}", str(args.exe),
            ], check=True, capture_output=True).stdout
            args.output.with_name(name + ".txt").write_bytes(output)
    print(f"Extracted 3 battlefield runes from exact SHA256 {EXPECTED_SHA} to {args.output}")


if __name__ == "__main__":
    main()
