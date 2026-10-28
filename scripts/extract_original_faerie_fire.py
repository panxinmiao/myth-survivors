"""Read-only, SHA-bound Faerie Fire mark and visual evidence.

Instruction-span annotations are manual control-flow readings, not recovered
source code. This does not read a player profile or alter the original client.
"""
import argparse
import json
from pathlib import Path
import subprocess

from extract_original_equipment import PE


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(
        "AzerothSurvivors.exe"))
    parser.add_argument("--out", type=Path, default=Path("artifacts/faerie-fire-fix"))
    parser.add_argument("--objdump", type=Path, default=Path(
        "C:/Program Files/LLVM/bin/llvm-objdump.exe"))
    args = parser.parse_args()
    pe = PE(args.exe)
    constants = {
        name: {"va": hex(va), "value": pe.f32(pe.ptr(va))}
        for name, va in [
            ("mark_retention_range_multiplier", 0x145EE0338),
            ("tokens_per_second_and_capacity", 0x145EE55C0),
            ("hit_fraction_multiplier", 0x145EF4140),
            ("hit_fraction_maximum", 0x145EE05A0),
        ]
    }
    assert [item["value"] for item in constants.values()] == [1.5, 4., 0.8, 1.2]
    spans = {
        "mark-update": (0x145965FA6, 0x145966720),
        "mark-validity": (0x1459D0390, 0x1459D04DB),
        "mark-valid-target": (0x145964400, 0x1459644DF),
        "mark-add": (0x14596BDF0, 0x14596BF03),
        "mark-aura": (0x145962610, 0x145962BB0),
        "mark-candidates": (0x145969A70, 0x145969C8B),
        "mark-hit": (0x1459511B6, 0x1459515A1),
    }
    args.out.mkdir(parents=True, exist_ok=True)
    for name, (start, end) in spans.items():
        output = subprocess.check_output([
            str(args.objdump), "-d", "--x86-asm-syntax=intel", "--no-show-raw-insn",
            f"--start-address={start:#x}", f"--stop-address={end:#x}", str(args.exe)])
        (args.out / f"{name}.asm.txt").write_bytes(output)
    evidence = {
        "source": str(args.exe), "sha256": pe.sha, "read_only": True,
        "constants": constants,
        "manual_control_flow": [
            "14596be3f seeds a newly marked target with four tokens.",
            "145966004 and 1459660bc refill/cap mark tokens at four.",
            "1459d03ed delegates live/in-range retention to 145964400; 1459644cc multiplies range by 1.5.",
            "145966533 only replaces a marked target when the new target's special/elite rank is strictly higher.",
            "14596be91 sends spell 770 on mark creation; 14596bee8 and 1459666e7 maintain aura 770 through helper145962610.",
            "145962696..14596274a searches existing aura slots before adding; the false branch removes the matching spell ID.",
            "1459511c4..1459511d5 consumes one mark token per triggering hit.",
            "1459513bc..145951406 computes min(incoming hit * min(sqrt(upgrade/passive damage) * .8, 1.2), Faerie Fire damage).",
            "14595143d..14595144f limits the neighbouring-hit iteration to two targets.",
            "1459514bf sends spell 8921 with the marked enemy as caster and each neighbour as target; this is distinct from aura 770.",
        ],
        "limits": "Bounded static disassembly and constants from the pinned PE. No original runtime instrumentation; target/aura interpretations are cross-checked against game fields and existing source dispatch evidence.",
    }
    path = args.out / "source-evidence.json"
    path.write_text(json.dumps(evidence, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    print(json.dumps({"output": str(path), "sha256": pe.sha, "constants": constants}))


if __name__ == "__main__":
    main()
