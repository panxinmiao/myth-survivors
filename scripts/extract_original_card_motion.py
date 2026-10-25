"""Read-only, exact-build recovery of original native Bevy choice animations.

No client launch, save access, network, or production code generation. A bounded
Unicorn run executes only the straight-line/per-card transform arithmetic; it
cannot reach allocation, ECS, OS calls, or gameplay.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
import os
from pathlib import Path

from extract_original_equipment import PE

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "artifacts/ui-combat-restoration/python-tools"))
from unicorn import Uc, UC_ARCH_X86, UC_MODE_64  # noqa: E402
from unicorn import x86_const as reg  # noqa: E402

CONSTANTS = {
    "reveal_seconds": (0x145EE0370, [0x14005614F, 0x140056617]),
    "stagger_seconds": (0x145EE0104, [0x14002E72A]),
    "first_delay_seconds": (0x145EE0108, [0x14002E733]),
    "input_guard_seconds": (0x145EE0530, [0x1400557C0, 0x140055F14]),
    "selection_seconds": (0x145EE0534, [0x140054169, 0x140056729]),
    "hover_response_per_second": (0x145EE0594, [0x140056132]),
    "ease_cubic_coefficient": (0x145EE0598, [0x140056649]),
    "ease_quadratic_coefficient": (0x145EE059C, [0x140056656]),
    "reveal_x_scale_max": (0x145EE05A0, [0x1400566C1]),
    "reveal_y_scale_delta": (0x145EE05A4, [0x1400566D5]),
    "reveal_y_scale_start": (0x145EE05A8, [0x1400566DD]),
    "reveal_y_offset": (0x145EE05AC, [0x1400566E8]),
    "hover_scale_delta": (0x145EE05B0, [0x1400566F3]),
    "hover_y_offset": (0x145EE05B4, [0x140056707]),
    "other_selection_scale_delta": (0x145EE05B8, [0x140056767]),
    "other_selection_y_offset": (0x145EE05BC, [0x14005677B]),
    "chosen_selection_scale_delta": (0x145EE05C0, [0x140056749]),
    "chosen_selection_y_offset": (0x145EE05C4, [0x14005675D]),
    "black_shadow_y_base": (0x145EE05C8, [0x140056857]),
    "black_shadow_y_delta": (0x145EDFFC0, [0x14005684F]),
    "rim_angular_speed": (0x145EE05F0, [0x14005690C]),
    "background_breathe_frequency": (0x145EE05F4, [0x140056C89]),
    "background_breathe_amplitude": (0x145EE05F8, [0x140056C9A]),
    "rays_angular_speed": (0x145EE05C0, [0x140056E62]),
}

FUNCTIONS = {
    "cards_build": (0x14002D9C0, 0x140030725),
    "cards_rebuild_on_revision": (0x140054020, 0x1400551D0),
    "cards_interaction": (0x140055690, 0x140055F84),
    "cards_animation": (0x140055F90, 0x14005707E),
}


def verify_arithmetic(pe: PE, constants: dict) -> dict:
    uc = Uc(UC_ARCH_X86, UC_MODE_64)
    for va, size in [(0x140056000, 0x2000), (0x145EDF000, 0x3000)]:
        uc.mem_map(va, size)
        uc.mem_write(va, pe.data[pe.ptr(va):pe.ptr(va) + size])
    scratch = 0x200000000
    uc.mem_map(scratch, 0x10000)
    card, state, transform, interaction, stack = [scratch + n for n in [0, 0x100, 0x200, 0x300, 0x1000]]
    f32 = lambda x: struct.pack("<f", x)
    c = lambda name: constants[name]["value_f32"]
    clamp = lambda x: min(1., max(0., x))
    samples = []
    max_error = 0.
    for age in [0., .08, .19, .4, .63, 1.]:
        for index in range(4):
            for hover in [0., .5, 1.]:
                for selected in [None, index, (index + 1) % 4]:
                    for dt in [1. / 60., .25]:
                        uc.mem_write(scratch, bytes(0x400))
                        delay = c("first_delay_seconds") + index * c("stagger_seconds")
                        uc.mem_write(card, struct.pack("<Q", index))
                        uc.mem_write(card + 0x30, f32(delay) + f32(hover))
                        uc.mem_write(interaction, b"\x01")  # Bevy Interaction::Hovered
                        uc.mem_write(state, struct.pack("<QQIf", int(selected is not None), selected or 0, int(selected is not None), 1. - .16))
                        for name, value in {
                            "R12": card, "R10": state, "RCX": transform, "RDX": scratch + 0x400,
                            "R13": scratch + 0x410, "R8": interaction, "RBP": stack,
                        }.items():
                            uc.reg_write(getattr(reg, "UC_X86_REG_" + name), value)
                        for name, value in {
                            "XMM9": age, "XMM10": c("reveal_seconds"), "XMM13": 1.,
                            "XMM8": min(dt * c("hover_response_per_second"), 1.), "XMM6": 1.,
                        }.items():
                            uc.reg_write(getattr(reg, "UC_X86_REG_" + name), int.from_bytes(f32(value), "little"))
                        uc.emu_start(0x14005660C, 0x1400567A8, count=256)
                        assert uc.reg_read(reg.UC_X86_REG_RIP) == 0x1400567A8, "arithmetic escaped its bounded region"
                        actual = list(struct.unpack("<fff", uc.mem_read(transform + 0xC, 12)))
                        actual += list(struct.unpack("<f", uc.mem_read(card + 0x34, 4)))
                        f = lambda value: struct.unpack("<f", f32(value))[0]
                        t = clamp(f(f(f(age) - f(delay)) / c("reveal_seconds")))
                        e = 0. if t <= 0. else 1. + c("ease_cubic_coefficient") * (t - 1.) ** 3 + c("ease_quadratic_coefficient") * (t - 1.) ** 2
                        target = float(selected is None and t >= 1.)
                        h = hover + (target - hover) * min(dt * c("hover_response_per_second"), 1.)
                        sx = min(c("reveal_x_scale_max"), max(0., e)) * (1. + h * c("hover_scale_delta"))
                        sy = (c("reveal_y_scale_start") + c("reveal_y_scale_delta") * e) * (1. + h * c("hover_scale_delta"))
                        y = c("reveal_y_offset") * (1. - e) + c("hover_y_offset") * h
                        if selected is not None:
                            t_select = clamp(.16 / c("selection_seconds"))
                            prefix = "chosen" if selected == index else "other"
                            sx *= 1. + c(prefix + "_selection_scale_delta") * t_select
                            sy *= 1. + c(prefix + "_selection_scale_delta") * t_select
                            y += c(prefix + "_selection_y_offset") * t_select
                        expected = [y, sx, sy, h]
                        error = max(abs(a - b) for a, b in zip(actual, expected))
                        max_error = max(max_error, error)
                        assert error < 2e-5, (age, index, hover, selected, dt, actual, expected)
                        samples.append({"age": age, "index": index, "hover_before": hover,
                                        "selected_index": selected, "dt": dt,
                                        "binary_y_scale_x_scale_y_hover": actual,
                                        "formula_y_scale_x_scale_y_hover": expected})
    return {"method": "Unicorn executes exact PE bytes 0x14005660c..0x1400567a8 only; no calls",
            "cases": len(samples), "max_absolute_error": max_error, "samples": samples}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts/presentation-polish/original-card-motion.json")
    args = parser.parse_args()
    pe = PE(args.exe)  # exact SHA-256 guard supplied by existing audit reader
    constants = {}
    for name, (va, uses) in CONSTANTS.items():
        raw = pe.data[pe.ptr(va):pe.ptr(va) + 4]
        constants[name] = {"va": hex(va), "file_offset": hex(pe.ptr(va)), "bytes_le": raw.hex(),
                           "value_f32": struct.unpack("<f", raw)[0], "instruction_vas": list(map(hex, uses)),
                           "confidence": "high: constant with traced arithmetic use"}
    verification = verify_arithmetic(pe, constants)
    output = {"exe": str(args.exe), "sha256": pe.sha, "source_modified": False,
              "ui_implementation": "native Bevy 0.18.1 UI, original cards.rs",
              "source_path_string_va": "0x145ee0ed3", "constants": constants,
              "functions": {k: {"start_va": hex(a), "end_va": hex(b),
                  "sha256": hashlib.sha256(pe.data[pe.ptr(a):pe.ptr(b)]).hexdigest()} for k, (a, b) in FUNCTIONS.items()},
              "arithmetic_verification": verification,
              "reroll": {"confidence": "high for inspected mouse event and rebuild path",
                  "pre_exit_collapse_found": False,
                  "flow": "Interaction::Pressed -> event discriminant 3 immediately; no pending/select timestamp write; changed revision rebuilds and restarts common entry timeline",
                  "event_emit_va": "0x140055d79", "rebuild_revision_check_va": "0x140054139"},
              "shadow": {"confidence": "high: two 52-byte ShadowStyle records and Bevy field semantics",
                  "intensity": "max(smoothed_hover, 1 if selected else 0)",
                  "black": {"rgba": [0, 0, 0, .75], "offset_x": 0, "offset_y": "18+6*intensity", "spread": 0, "blur": 40},
                  "rarity": {"color": "card rarity color", "alpha": ".55*intensity", "offset_x": 0, "offset_y": 0, "spread": 4, "blur": 34},
                  "instruction_range": ["0x1400567a8", "0x1400568ac"]},
              "not_recovered": ["Complete original source or variable/function names", "Any version other than pinned SHA", "Full image generation path for Rays texture"]}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(output, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({"out": str(args.out), "sha256": pe.sha, "constants": len(constants), "verified_cases": verification["cases"], "max_error": verification["max_absolute_error"]}))


if __name__ == "__main__":
    main()
