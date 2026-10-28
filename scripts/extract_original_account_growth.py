"""Read-only account-growth catalog extraction from the SHA-pinned original EXE.

Static tables, constructor constants and audited purchase/reset execution paths
are evidence, not an implementation of the game. No source process is executed
and no player profile is opened. LLVM only disassembles bounded source ranges.
Output is restricted to ignored artifacts.
"""
import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess

from extract_original_equipment import PE, EXPECTED_SHA


DEFAULT_EXE = Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe"))
ARTIFACT_ROOT = Path(__file__).resolve().parents[1] / "artifacts"
PERK_TABLE = 0x7033300
PERK_KEYS = (
    "rerolls", "banish", "skip", "opening", "veteran", "keen", "companion",
    "leash", "paws", "instinct_gold", "instinct_wisps", "instinct_runes", "second",
)
COMPANION_TABLE = 0x70396C8
COMPANION_KEYS = (
    "squirrel", "rabbit", "macaw", "owl", "frog", "kingsnake", "darter", "whelp",
    "zergling", "chicken", "roach", "panda", "sapphiron", "zulian_tiger", "drakonid",
    "eye_of_cthun", "stitches", "doomguard", "devilsaur", "ogre", "gordok", "azure_whelp",
)
CONSTRUCTOR_START = 0x1458C54E0
CONSTRUCTOR_END = 0x1458CA61F
TRANSLATE = 0x1458DFF90


def require(condition, message):
    if not condition:
        raise ValueError(message)


def checked_bytes(pe, offset, size):
    require(offset >= 0 and size >= 0 and offset + size <= len(pe.data), "Out-of-bounds source read")
    return pe.data[offset:offset + size]


def string_value(pe, pointer, length):
    require(0 <= length <= 4096, "Invalid string length")
    if not pointer:
        require(length == 0, "Null pointer with nonzero string length")
        return None
    return checked_bytes(pe, pe.ptr(pointer), length).decode("utf-8", errors="strict")


def string_field(pe, offset):
    raw = checked_bytes(pe, offset, 16)
    pointer, length = struct.unpack("<QQ", raw)
    value = string_value(pe, pointer, length)
    return {"field_offset": hex(offset), "pointer_va": hex(pointer), "byte_length": length,
            "value": value, "raw_hex": raw.hex(), "evidence": "static_literal"}


def translated(catalogs, value):
    return {language: catalog.get(value) for language, catalog in catalogs.items()}


def slice_field(pe, offset, stride, max_count):
    pointer, count = struct.unpack("<QQ", checked_bytes(pe, offset, 16))
    require(0 < count <= max_count, "Invalid slice count")
    start = pe.ptr(pointer)
    checked_bytes(pe, start, count * stride)
    return start, count, {"field_offset": hex(offset), "pointer_va": hex(pointer),
                          "file_offset": hex(start), "count": count, "stride": stride,
                          "raw_hex": pe.data[offset:offset + 16].hex()}


def extract_perks(pe, catalogs):
    result = []
    for index, expected_key in enumerate(PERK_KEYS):
        off = PERK_TABLE + index * 120
        raw = checked_bytes(pe, off, 120)
        fields = {name: string_field(pe, off + relative) for name, relative in (
            ("key", 0), ("name", 16), ("icon", 32),
            ("achievement_prerequisite_key", 80), ("perk_prerequisite_key", 96))}
        require(fields["key"]["value"] == expected_key, "Unexpected perk table order")
        costs_at, costs_count, costs_source = slice_field(pe, off + 48, 4, 8)
        text_at, text_count, text_source = slice_field(pe, off + 64, 16, 8)
        require(costs_count == text_count, "Perk costs/descriptions rank mismatch")
        descriptions = [string_field(pe, text_at + i * 16) for i in range(text_count)]
        result.append({
            "index": index, "key": expected_key, "file_offset": hex(off), "va": hex(pe.va(off)),
            "record_size": 120, "raw_hex": raw.hex(), "fields": fields,
            "name_localized": translated(catalogs, fields["name"]["value"]),
            "costs_raw": [pe.u32(costs_at + i * 4) for i in range(costs_count)],
            "cost_slice": costs_source, "description_slice": text_source,
            "rank_descriptions": [{**item, "localized": translated(catalogs, item["value"])}
                                  for item in descriptions],
            "tail_112_raw_u64": pe.u64(off + 112),
            "tail_112_semantics": "unknown; do not use as a gameplay flag",
            "runtime_status": "not_recovered",
        })
    return result


def extract_companions(pe, catalogs):
    result = []
    for index, expected_key in enumerate(COMPANION_KEYS):
        off = COMPANION_TABLE + index * 96
        raw = checked_bytes(pe, off, 96)
        fields = {name: string_field(pe, off + relative) for name, relative in (
            ("key", 0), ("name", 16), ("model_directory", 32), ("icon", 48),
            ("achievement_prerequisite_key", 64))}
        require(fields["key"]["value"] == expected_key, "Unexpected companion table order")
        result.append({
            "index": index, "key": expected_key, "file_offset": hex(off), "va": hex(pe.va(off)),
            "record_size": 96, "raw_hex": raw.hex(), "fields": fields,
            "name_localized": translated(catalogs, fields["name"]["value"]),
            "tail_80_u32": pe.u32(off + 80), "tail_84_f32": pe.f32(off + 84),
            "tail_88_u32": pe.u32(off + 88), "tail_92_u32": pe.u32(off + 92),
            "tail_interpretation": "display-id/scale/id candidates; consumer not traced here",
            "runtime_status": "pickup_behavior_and_asset_closure_not_recovered",
        })
    return result


@dataclass(frozen=True)
class Instruction:
    va: int
    opcode: str
    operands: str
    comment: str


def parse_disassembly(text):
    rows = []
    for line in text.splitlines():
        match = re.match(r"^\s*([0-9a-fA-F]+):\s+([a-z][a-z0-9]*)\s*(.*)$", line)
        if not match:
            continue
        operands, _, comment = match[3].partition("#")
        rows.append(Instruction(int(match[1], 16), match[2], operands.strip(), comment.strip()))
    require(bool(rows), "No LLVM instructions found")
    return rows


def register(name):
    aliases = {"eax": "rax", "ebx": "rbx", "ecx": "rcx", "edx": "rdx",
               "esi": "rsi", "edi": "rdi", "r8d": "r8", "r9d": "r9",
               "r10d": "r10", "r11d": "r11", "r12d": "r12", "r13d": "r13",
               "r14d": "r14", "r15d": "r15"}
    return aliases.get(name, name)


def stack_operand(operand):
    match = re.fullmatch(r"(byte|dword|qword) ptr \[rbp(?: ([+-]) (0x[0-9a-f]+))?\]", operand)
    if not match:
        return None
    offset = int(match[3], 16) if match[3] else 0
    return (offset if match[2] != "-" else -offset), {"byte": 1, "dword": 4, "qword": 8}[match[1]]


class ConstantWrites:
    """Bounded straight-line constant tracker, deliberately not an x86 emulator.

    Unknown reads overwrite known values. Calls invalidate volatile registers.
    Branches and conditional assignments are rejected when extracting constants.
    The source constructor blocks selected below contain only MOV/LEA setup.
    """
    def __init__(self):
        self.registers = {}
        self.cells = {}
        self.origins = {}

    def get(self, operand):
        if re.fullmatch(r"-?0x[0-9a-f]+", operand):
            return int(operand, 16)
        stack = stack_operand(operand)
        if stack:
            return self.value(*stack, required=False)
        return self.registers.get(register(operand))

    def value(self, offset, size, required=True):
        if any(offset + i not in self.cells for i in range(size)):
            require(not required, f"Unknown stack bytes at {offset:#x}+{size}")
            return None
        return int.from_bytes(bytes(self.cells[offset + i] for i in range(size)), "little")

    def apply(self, instruction):
        op = instruction.opcode
        args = instruction.operands.split(", ", 1)
        if op in ("lea", "mov", "movabs") and len(args) == 2:
            dest, source = args
            if op == "lea":
                literal = re.match(r"0x([0-9a-f]+)", instruction.comment)
                value = int(literal[1], 16) if literal and source.startswith("[rip ") else None
            else:
                value = self.get(source)
            stack = stack_operand(dest)
            if stack:
                offset, size = stack
                data = (value % (1 << (size * 8))).to_bytes(size, "little") if value is not None else None
                for i in range(size):
                    self.cells.pop(offset + i, None)
                    self.origins.pop(offset + i, None)
                    if data is not None:
                        self.cells[offset + i] = data[i]
                        self.origins[offset + i] = instruction.va
            elif re.fullmatch(r"[re][a-z0-9]+", dest):
                self.registers[register(dest)] = value
        elif op == "call":
            for name in ("rax", "rcx", "rdx", "r8", "r9", "r10", "r11"):
                self.registers[name] = None
        elif op.startswith("j") or op.startswith("cmov"):
            raise ValueError("Control flow is not supported by the constant block reader")
        elif op != "nop":
            raise ValueError(f"Unsupported constant instruction: {op}")

    def source(self, offset, size):
        return sorted({hex(self.origins[offset + i]) for i in range(size) if offset + i in self.origins})


def block(instructions, start, end):
    selected = [row for row in instructions if start <= row.va < end]
    require(bool(selected) and selected[0].va == start, f"Missing instruction boundary {start:#x}")
    return selected


def constant_block(instructions, start, end):
    state = ConstantWrites()
    for row in block(instructions, start, end):
        state.apply(row)
    return state


def translation_calls(pe, instructions, start, end):
    """Collect literal arguments passed to the translator, never its return value."""
    state = ConstantWrites()
    result = []
    for row in block(instructions, start, end):
        if row.opcode == "call" and row.operands.startswith(hex(TRANSLATE)):
            pointer, length = state.registers.get("rcx"), state.registers.get("rdx")
            require(isinstance(pointer, int) and isinstance(length, int), "Unresolved literal translation argument")
            result.append({"value": string_value(pe, pointer, length), "pointer_va": hex(pointer),
                           "file_offset": hex(pe.ptr(pointer)), "byte_length": length,
                           "call_va": hex(row.va), "evidence": "localization_text_only"})
        if row.opcode in ("mov", "movabs", "lea", "call", "nop"):
            state.apply(row)
        elif row.opcode in ("test", "cmp") or row.opcode.startswith("cmov"):
            # We collect call inputs only; conditional output selection is not executed.
            if row.opcode.startswith("cmov"):
                state.registers[register(row.operands.split(", ")[0])] = None
        else:
            raise ValueError(f"Unexpected translator preamble instruction: {row.opcode}")
    return result


def span_evidence(pe, start, end):
    off = pe.ptr(start)
    data = checked_bytes(pe, off, end - start)
    return {"start_va": hex(start), "end_va_exclusive": hex(end), "file_offset": hex(off),
            "size": len(data), "sha256": hashlib.sha256(data).hexdigest(), "raw_hex": data.hex()}


def extract_fixed_achievements(pe, catalogs, instructions):
    rows = []
    ranges = (
        ("feats", 3, 21, 0x1458C7B5A, 0x1458C873F, 0x1458C874F, 0x1458C91DB),
        ("lifetime", 4, 12, 0x1458C91E9, 0x1458C9888, 0x1458C9898, 0x1458C9E7B),
    )
    for group, group_tag, count, text_start, text_end, start, end in ranges:
        texts = translation_calls(pe, instructions, text_start, text_end)
        require(len(texts) == count * 2, "Unexpected achievement text argument count")
        state = constant_block(instructions, start, end)
        for i in range(count):
            at = -24 + i * 80
            pointer, length = state.value(at, 8), state.value(at + 8, 8)
            icon = string_value(pe, state.value(at + 48, 8), state.value(at + 56, 8))
            condition = {"tag_raw": state.value(at + 68, 1),
                         "outer_tag_raw": 9 if group == "feats" else 8,
                         "payload_known_bytes": [state.cells.get(at + 69 + j) for j in range(11)],
                         "u32_at_plus_72": state.value(at + 72, 4, required=False),
                         "u64_at_plus_72": state.value(at + 72, 8, required=False),
                         "field_instruction_vas": state.source(at + 68, 12),
                         "runtime_evaluation": "not_recovered"}
            rows.append({
                "key": string_value(pe, pointer, length), "key_source_va": hex(pointer),
                "key_file_offset": hex(pe.ptr(pointer)), "key_byte_length": length,
                "group": group, "group_tag_raw": group_tag, "constructor_index": i,
                "stack_record_offset": at, "constructor_record_size": 80,
                "constructor_range": [hex(start), hex(end)],
                "name": {**texts[i * 2], "localized": translated(catalogs, texts[i * 2]["value"])},
                "description": {**texts[i * 2 + 1], "localized": translated(catalogs, texts[i * 2 + 1]["value"])},
                "icon": icon, "reward_points_constructor": state.value(at + 64, 4),
                "points_instruction_vas": state.source(at + 64, 4), "condition": condition,
                "evidence": "constructor_constants; condition payload is not runtime evaluation",
            })
    require(len(rows) == 33 and len({row["key"] for row in rows}) == 33, "Duplicate/missing fixed achievements")
    return rows


def instruction_immediate(instructions, va):
    row = next((row for row in instructions if row.va == va), None)
    require(row is not None and row.opcode in ("mov", "movabs"), f"Missing constant assignment {va:#x}")
    value = row.operands.rsplit(", ", 1)[-1]
    require(re.fullmatch(r"-?0x[0-9a-f]+", value) is not None, f"Nonliteral assignment {va:#x}")
    return int(value, 16)


def format_prefix(pe, va):
    off = pe.ptr(va)
    size = pe.data[off]
    raw = checked_bytes(pe, off, size + 3)
    require(raw[-2:] == b"\xc0\x00", "Unexpected single-argument Rust format encoding")
    return {"prefix": raw[1:-2].decode("ascii"), "va": hex(va),
            "file_offset": hex(off), "raw_hex": raw.hex()}


def text_evidence(pe, catalogs, text):
    """Verify a catalog text also occurs in the nearby source literal pool."""
    encoded = text.encode("utf-8")
    offset = pe.data.find(encoded, 0x7032900, 0x7038000)
    require(offset >= 0 and text in catalogs["en"], f"Missing source text: {text}")
    return {"value": text, "file_offset": hex(offset), "byte_length": len(encoded),
            "localized": translated(catalogs, text), "evidence": "localization_text_only"}


def extract_parameterized_achievements(pe, catalogs, instructions):
    """Expand source loops; preserve dynamic condition payloads as unresolved.

    This describes catalog construction only. In particular, classlast's zone
    index 10 must not be silently changed to the last current region (11).
    """
    result = []
    formats = {name: format_prefix(pe, va) for name, va in (
        ("zone", 0x147035E30), ("zone9", 0x147035DE7), ("class", 0x147035006),
        ("classlast", 0x14703503F), ("pieces", 0x147035C23))}
    for name, fmt in formats.items():
        require(fmt["prefix"] == name + ":", "Unexpected achievement key prefix")
    region_table, icon_table, points_table = (pe.ptr(va) for va in (0x146CC0D08, 0x147035D18, 0x147035E60))
    require(instruction_immediate(instructions, 0x1458C6048) == 25, "Unexpected zone9 points")
    for index in range(12):
        off = region_table + index * 240
        key = pe.string(off + 8)
        for category, condition_tag, points, name_template, description in (
            ("zone", 0, pe.u32(points_table + index * 4), None, "Defeat {boss} in {zone} with any class."),
            ("zone9", 1, instruction_immediate(instructions, 0x1458C6048),
             "Champion of {zone}", "Defeat {boss} in {zone} with all nine classes."),
        ):
            result.append({
                "key": formats[category]["prefix"] + key, "key_format": formats[category],
                "group": "zones", "group_tag_raw": 0, "region_index_raw": index,
                "region_key_source": string_field(pe, off + 8), "region_name_source": string_field(pe, off + 24),
                "name_template": text_evidence(pe, catalogs, name_template) if name_template else None,
                "description_template": text_evidence(pe, catalogs, description),
                "icon_source": string_field(pe, icon_table + index * 16),
                "reward_points_constructor": points,
                "points_source": ({"file_offset": hex(points_table + index * 4), "raw_hex": pe.data[points_table + index * 4:points_table + index * 4 + 4].hex()}
                                  if category == "zone" else {"instruction_va": "0x1458c6048"}),
                "condition": {"tag_raw": condition_tag, "region_index_raw": index, "runtime_evaluation": "not_recovered"},
                "constructor_range": ["0x1458c552b", "0x1458c60d2"],
                "evidence": "parameterized_constructor",
            })
    class_table = pe.ptr(0x146CC3058)
    for index in range(9):
        off = class_table + index * 144
        key, raw_id = pe.string(off + 16), pe.data[off + 140]
        for category, condition_tag, points_va, title, description in (
            ("class", 2, 0x1458C645D, "{class} Victorious", "Win a run with a {class}."),
            ("classlast", 3, 0x1458C69B0, "{class} of the Scarab Wall", "Defeat {boss} at {zone} with a {class}."),
        ):
            condition = {"tag_raw": condition_tag, "class_id_raw": raw_id, "runtime_evaluation": "not_recovered"}
            if category == "classlast":
                condition["region_index_raw"] = instruction_immediate(instructions, 0x1458C69C6)
            result.append({
                "key": formats[category]["prefix"] + key, "key_format": formats[category],
                "group": "classes", "group_tag_raw": 1, "class_key_source": string_field(pe, off + 16),
                "name_template": text_evidence(pe, catalogs, title),
                "description_template": text_evidence(pe, catalogs, description),
                "icon_source": string_field(pe, off + 96), "reward_points_constructor": instruction_immediate(instructions, points_va),
                "points_source": {"instruction_va": hex(points_va)}, "condition": condition,
                "constructor_range": ["0x1458c60d2", "0x1458c69f4"], "evidence": "parameterized_constructor",
            })
    # These keys are built by MOV immediates rather than stored as string slices.
    key_parts = {
        "talents:1": [(0x1458C6A11, 8), (0x1458C6A25, 1)],
        "talents:9": [(0x1458C6A11, 8), (0x1458C6C21, 1)],
        "pieces:all": [(0x1458C72B5, 8), (0x1458C72C9, 2)],
        "legendaryset": [(0x1458C74DF, 8), (0x1458C74F3, 4)],
        "codex:50": [(0x1458C7706, 8)],
        "codex:100": [(0x1458C793F, 8), (0x1458C7953, 1)],
    }
    extra = (
        ("talents:1", "classes", 1, 0x1458C6B60, 0x1458C6B7E, 0x1458C6B82, "Fully Talented", "Earn all {n} talent points with one class."),
        ("talents:9", "classes", 1, 0x1458C6D5C, 0x1458C6D7A, 0x1458C6D7E, "Master of All", "Earn all {n} talent points with every class."),
        ("pieces:all", "collection", 2, 0x1458C742C, 0x1458C744A, None, "The Whole Armory", "Collect every piece of gear of every class."),
        ("legendaryset", "collection", 2, 0x1458C7657, 0x1458C7675, None, "Legendary", "Collect every legendary piece of one class."),
        ("codex:50", "collection", 2, 0x1458C7882, 0x1458C78A0, 0x1458C78A4, "Jeweler's Eye", "See half of the codex's rings, trinkets and amulets."),
        ("codex:100", "collection", 2, 0x1458C7AC1, 0x1458C7ADF, 0x1458C7AE3, "Every Bauble", "See every ring, trinket and amulet in the codex."),
    )
    for key, group, group_tag, points_va, tag_va, payload_va, title, description in extra:
        decoded = b"".join(instruction_immediate(instructions, va).to_bytes(size, "little") for va, size in key_parts[key]).decode("ascii")
        require(decoded == key, "Constructed achievement key mismatch")
        result.append({
            "key": decoded, "key_instruction_vas": [hex(va) for va, _ in key_parts[key]],
            "group": group, "group_tag_raw": group_tag,
            "name": text_evidence(pe, catalogs, title), "description": text_evidence(pe, catalogs, description),
            "reward_points_constructor": instruction_immediate(instructions, points_va),
            "points_source": {"instruction_va": hex(points_va)},
            "condition": {"tag_raw": instruction_immediate(instructions, tag_va), "tag_instruction_va": hex(tag_va),
                          "parameter_raw": instruction_immediate(instructions, payload_va) if payload_va is not None else None,
                          "parameter_instruction_va": hex(payload_va) if payload_va is not None else None,
                          "parameter_status": "constructor constant" if payload_va is not None else "not recovered; collection total may be computed",
                          "runtime_evaluation": "not_recovered"},
            "evidence": "constructor_constants",
        })
    # Three collection threshold/name/points tuples are assembled on the stack.
    piece_state = constant_block(instructions, 0x1458C6E7E, 0x1458C6EFC)
    for index, name in enumerate(("Collector", "Hoarder", "Curator")):
        at = -24 + index * 48
        threshold = piece_state.value(at + 16, 8)
        result.append({
            "key": formats["pieces"]["prefix"] + str(threshold), "key_format": formats["pieces"],
            "group": "collection", "group_tag_raw": 2, "name": text_evidence(pe, catalogs, name),
            "description_template": text_evidence(pe, catalogs, "Collect {n} pieces of gear, of any class."),
            "icon": string_value(pe, piece_state.value(at + 32, 8), piece_state.value(at + 40, 8)),
            "reward_points_constructor": piece_state.value(at + 24, 4),
            "points_instruction_vas": piece_state.source(at + 24, 4),
            "condition": {"tag_raw": 5, "parameter_raw": threshold,
                          "parameter_instruction_vas": piece_state.source(at + 16, 8), "runtime_evaluation": "not_recovered"},
            "constructor_range": ["0x1458c6e7e", "0x1458c71cf"], "evidence": "parameterized_constructor",
        })
    require(len(result) == 51, "Unexpected parameterized achievement count")
    return result


def disassemble(path, objdump, start=CONSTRUCTOR_START, end=CONSTRUCTOR_END):
    result = subprocess.run([str(objdump), "-d", "--x86-asm-syntax=intel", "--no-show-raw-insn",
                             f"--start-address={start:#x}", f"--stop-address={end:#x}",
                             str(path)], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return result.stdout.decode("utf-8", errors="strict")


def require_instruction(instructions, va, opcode, operands):
    row = next((row for row in instructions if row.va == va), None)
    require(row is not None and row.opcode == opcode and row.operands == operands,
            f"Execution evidence instruction mismatch at {va:#x}")
    return {"va": hex(va), "opcode": row.opcode, "operands": row.operands}


def extract_execution_rules(pe, path, objdump):
    """Audited control/data-flow contracts, backed by exact instruction anchors.

    These are static execution-path findings, not execution of the original
    process. Unknown gameplay consumers and persistence atomicity stay unknown.
    """
    ranges = {
        "perk_cost_validation_commit_modifiers": (0x1458C1E70, 0x1458C3B7E),
        "balance": (0x1458D48F0, 0x1458D4C0F),
        "confirmed_event": (0x14588C0E3, 0x14588C138),
        "reset_guard_clear": (0x14588C138, 0x14588C1A8),
        "reset_finish": (0x14588CB7C, 0x14588CB92),
        "reset_ui_limit": (0x140346850, 0x140346862),
        "configuration_copy": (0x145816520, 0x145816901),
    }
    spans, instructions = {}, []
    for key, (start, end) in ranges.items():
        text = disassemble(path, objdump, start, end)
        rows = parse_disassembly(text)
        instructions.extend(rows)
        spans[key] = {**span_evidence(pe, start, end), "disassembly": text}
    anchors = [
        (0x1458C1EE5, "mov", "rdx, qword ptr [rax + 0x38]"),
        (0x1458C1EEC, "cmovb", "rcx, rdx"),
        (0x1458C1EF5, "mov", "rax, qword ptr [rax + 0x30]"),
        (0x1458C1F70, "add", "r8d, dword ptr [rax + 4*rdx]"),
        (0x1458C1F77, "cmp", "rcx, rdx"),
        (0x1458C21F3, "cmp", "r14b, byte ptr [rax + 0x38]"),
        (0x1458C226F, "mov", "rdx, qword ptr [rax + 0x50]"),
        (0x1458C2388, "cmp", "byte ptr [r13 + rbx + 0x18], 0x0"),
        (0x1458C2461, "cmp", "al, byte ptr [r14 + 0x18]"),
        (0x1458C2881, "cmp", "dword ptr [rbp + 0x70], ecx"),
        (0x1458C2884, "setbe", "r13b"),
        (0x1458C2A84, "mov", "qword ptr [r15 + 0x10], rax"),
        (0x1458C2ACD, "mov", "qword ptr [rdi + 0x10], rax"),
        (0x1458D4A86, "mov", "eax, dword ptr [rax + 0x68]"),
        (0x1458D4BCE, "sub", "esi, r14d"),
        (0x1458D4BD1, "cmovb", "esi, eax"),
        (0x14588C122, "test", "al, al"),
        (0x14588C138, "mov", "ebx, dword ptr [rsi + 0x1160]"),
        (0x14588C13E, "cmp", "ebx, 0x1"),
        (0x14588C147, "mov", "r14, qword ptr [rsi + 0x1098]"),
        (0x14588C14E, "test", "r14, r14"),
        (0x14588C165, "mov", "qword ptr [rsi + 0x1098], 0x0"),
        (0x14588CB7C, "inc", "ebx"),
        (0x14588CB7E, "mov", "dword ptr [rsi + 0x1160], ebx"),
        (0x140346850, "mov", "eax, 0x2"),
        (0x14034685C, "sub", "eax, dword ptr [rcx + 0x1c8]"),
        (0x1458C387D, "setne", "byte ptr [rdi + 0x2e]"),
        (0x1458C3885, "setne", "byte ptr [rdi + 0x2f]"),
        (0x1458C3892, "mov", "dword ptr [rdi + 0x20], r8d"),
        (0x1458C3896, "mov", "dword ptr [rdi + 0x24], edx"),
        (0x145816867, "movups", "xmmword ptr [rsi + 0x170], xmm2"),
    ]
    verified = [require_instruction(instructions, *anchor) for anchor in anchors]
    limit = instruction_immediate(instructions, 0x140346850)
    require(limit == 2, "Unexpected reset limit")
    return {
        "evidence": "audited_static_execution_path",
        "process_execution_validated": False,
        "perk_costs": {
            "semantics": "incremental_per_rank",
            "spent_formula": "sum(costs[0:min(rank, costs.len)])",
            "function_va": "0x1458c1e70",
            "includes_tabard_costs": True,
        },
        "available_points": {
            "formula": "max(0, sum(reward points for catalog keys in completed achievement set) - perk_and_tabard_spend)",
            "function_va": "0x1458d48f0",
            "award_storage": "completed keys are the input; no separate balance credit is added here",
        },
        "confirmation": {
            "validator_va": "0x1458c2060", "commit_va": "0x1458c2980",
            "rejects_unknown_perks": True, "rejects_rank_above_cost_count": True,
            "increased_rank_requires_achievement_key": True,
            "required_perk_must_have_positive_draft_rank": True,
            "confirmed_ranks_cannot_decrease_without_reset": True,
            "confirmed_tabards_must_be_retained": True,
            "draft_total_spend_must_not_exceed_achievement_points": True,
            "mutation": "valid candidate replaces perk vector and tabard vector; invalid candidate is discarded",
            "persistence_dispatch_va": "0x14588c12d",
            "persistence_function_va": "0x145831e10",
            "disk_atomicity_and_crash_recovery": "not_recovered",
        },
        "reset": {
            "maximum_successful_resets": limit,
            "requires_nonempty_confirmed_perk_vector": True,
            "guard": "used_resets <= 1 and confirmed perk vector length > 0",
            "mutation": "clear confirmed perk vector length, free its key strings, increment used_resets, dispatch persistence",
            "tabard_vector": "unchanged by reset branch",
            "refund": "perk spend disappears from derived balance; tabard spend remains",
            "profile_offsets": {"perks": "0xf0", "tabards": "0x108", "used_resets": "0x1c8"},
            "app_profile_base_offset": "0xf98",
            "guard_va": "0x14588c138", "finish_va": "0x14588cb7c",
        },
        "run_modifier_mapping": {
            "builder_va": "0x1458c3320", "source_profile_perks_offset": "0xf0",
            "rerolls": {"output_offset": "0x20", "type": "u32", "value": "stored perk rank; zero if absent"},
            "banish": {"output_offset": "0x24", "type": "u32", "value": "stored perk rank; zero if absent"},
            "skip": {"output_offset": "0x2e", "type": "bool", "value": "stored rank != 0"},
            "opening": {"output_offset": "0x2f", "type": "bool", "value": "stored rank != 0"},
            "configuration_copy": {"call_va": "0x1458166b5", "destination_offset": "0x150", "size": 48},
            "remaining_unknown": "base rerolls, action consumption, banish pool mutation and first-hand four-card consumer",
        },
        "instruction_anchors": verified, "spans": spans,
    }


def relative_jump_table(pe, va, count, lower, upper):
    """Decode signed table-relative branches, rejecting targets outside the audited function."""
    require(0 < count <= 32, "Invalid jump-table count")
    raw = checked_bytes(pe, pe.ptr(va), count * 4)
    targets = [va + offset for offset in struct.unpack(f"<{count}i", raw)]
    require(all(lower <= target < upper for target in targets), "Jump target outside audited function")
    return {"va": hex(va), "raw_hex": raw.hex(), "targets": [hex(target) for target in targets]}


def extract_achievement_execution(pe, path, objdump, achievements):
    """Static predicate/producer contracts. Deliberately not a runnable achievement engine.

    Record-level completeness separates recovered comparisons from untraced fact
    producers. The original program is never executed and player files are not read.
    """
    ranges = {
        "numeric_predicate": (0x1458CBD90, 0x1458CD285),
        "challenge_predicate": (0x1458CD400, 0x1458CD986),
        "general_award_scan": (0x1458CD9F0, 0x1458CDFC5),
        "completed_key_insert": (0x145832670, 0x14583283E),
        "award_and_notification_insert": (0x14582A8B0, 0x14582AAC2),
        "run_commit": (0x14588F7F0, 0x14588FD6F),
        "native_summary": (0x14581D7B0, 0x14581DD84),
        "challenge_facts": (0x145890BC0, 0x145890DB7),
        "settlement": (0x145889CE0, 0x14588B0A4),
        "new_run_checkpoint_reset": (0x145896947, 0x145896997),
        "gold_grant": (0x145920470, 0x1459205C1),
        "other_gold_grants": (0x1458D7E8F, 0x1458D7EA3),
        "gold_grant_in_update": (0x1458FA37B, 0x1458FA392),
    }
    spans, instructions = {}, []
    for key, (start, end) in ranges.items():
        assembly = disassemble(path, objdump, start, end)
        instructions.extend(parse_disassembly(assembly))
        spans[key] = {**span_evidence(pe, start, end), "disassembly": assembly}
    anchors = [
        (0x1458CC67E, "mov", "rcx, qword ptr [rsi + 0xe8]"),
        (0x1458CC711, "imul", "rcx, r9, 0x8e"),
        (0x1458CC86C, "mov", "rdx, qword ptr [r8 + 0x50]"),
        (0x1458CC870, "mov", "rcx, qword ptr [rsi + 0x40]"),
        (0x1458CC9AF, "movzx", "ecx, byte ptr [r8 + 0x49]"),
        (0x1458CC9B8, "mov", "rcx, qword ptr [rsi + 8*rcx + 0x190]"),
        (0x1458CD265, "mov", "qword ptr [rax + 0x8], rcx"),
        (0x1458CD4FD, "cmp", "dword ptr [rbx + 0x54], 0x0"),
        (0x1458CD50E, "movss", "xmm6, dword ptr [rbx + 0x48]"),
        (0x1458CD51B, "ucomiss", "xmm0, xmm6"),
        (0x1458CD6AB, "cmp", "dword ptr [rbp + 0x4c], eax"),
        (0x1458CD6C9, "cmp", "byte ptr [rbp + 0x77], 0x0"),
        (0x1458CD6DE, "ucomiss", "xmm6, xmm0"),
        (0x1458CD781, "cmp", "dword ptr [rbp + 0x48], 0x3"),
        (0x1458CD8CB, "cmp", "dl, 0x2"),
        (0x1458CD8DF, "cmp", "dl, 0x2"),
        (0x1458CD8FD, "cmp", "byte ptr [r12 + rcx + 0x8], 0x0"),
        (0x1458CD90A, "cmp", "byte ptr [r12 + rcx + 0xa], 0x0"),
        (0x1458CDDB5, "mov", "qword ptr [r15 + 0x1b0], rcx"),
        (0x1458CDDC3, "mov", "qword ptr [r15 + 0x1b8], rax"),
        (0x1458CDF44, "cmp", "dword ptr [rbp - 0x50], 0x1"),
        (0x1458CDF52, "cmp", "qword ptr [rbp - 0x48], rax"),
        (0x145832747, "je", "0x1458327bd <.text+0x58317bd>"),
        (0x1458327BD, "xor", "eax, eax"),
        (0x145832824, "mov", "qword ptr [r15 + 0xb8], r14"),
        (0x14583282B, "mov", "al, 0x1"),
        (0x14588F8EE, "sub", "ecx, dword ptr [rsi + 0x17cc]"),
        (0x14588F8F4, "cmovb", "ecx, edx"),
        (0x14588F905, "cmovb", "rcx, r8"),
        (0x14588F90C, "sub", "r9d, dword ptr [rsi + 0x17d0]"),
        (0x14588F99F, "mov", "dword ptr [rsi + 0x17d0], r14d"),
        (0x14588F9B3, "mov", "dword ptr [rsi + 0x17dc], r15d"),
        (0x145889D66, "add", "al, -0x6"),
        (0x145889D68, "cmp", "al, -0x5"),
        (0x14588AE0E, "cmp", "byte ptr [r14 + 0x180a], 0x0"),
        (0x14588AE2A, "mov", "byte ptr [r14 + 0x180a], 0x1"),
        (0x14588AE93, "inc", "dword ptr [rax + rdx - 0x10]"),
        (0x14588AE97, "add", "dword ptr [rax + rdx - 0xc], r15d"),
        (0x14588AEB5, "mov", "qword ptr [r14 + 0x1148], rax"),
        (0x14588AECA, "mov", "qword ptr [r14 + 0x1150], rax"),
        (0x145896947, "mov", "byte ptr [rsi + 0x180a], 0x0"),
        (0x145896978, "movups", "xmmword ptr [rsi + 0x17cc], xmm0"),
        (0x14589697F, "mov", "dword ptr [rsi + 0x17dc], 0x0"),
        (0x14581D848, "mov", "eax, dword ptr [rdx + 0x7ac]"),
        (0x14581D8CA, "mov", "eax, dword ptr [rdx + 0x2e0]"),
        (0x14592058D, "mov", "dword ptr [rsi + 0x500], ecx"),
        (0x145920593, "add", "dword ptr [rsi + 0x7ac], eax"),
        (0x1458D7E9D, "add", "dword ptr [rsi + 0x7ac], eax"),
        (0x1458FA38B, "add", "dword ptr [r13 + 0x7ac], eax"),
    ]
    verified = [require_instruction(instructions, *row) for row in anchors]
    tables = {
        "outer_tag": relative_jump_table(pe, 0x14703C518, 10, 0x1458CBD90, 0x1458CD285),
        "challenge_tag_8_to_14_else_7": relative_jump_table(pe, 0x14703C540, 8, 0x1458CD400, 0x1458CD986),
        "kill_condition_tag_0_to_7": relative_jump_table(pe, 0x14703C560, 8, 0x1458CD400, 0x1458CD986),
    }
    constants = {}
    for name, va in (("lairs_seconds", 0x147032DD4), ("adventure_threshold", 0x14702C5E0),
                     ("kill_divisor_scale", 0x145EE03C0)):
        raw = checked_bytes(pe, pe.ptr(va), 4)
        constants[name] = {"va": hex(va), "raw_hex": raw.hex(), "f32": struct.unpack("<f", raw)[0]}
    require(constants["lairs_seconds"]["f32"] == 480.0, "Unexpected guardian challenge duration")
    ordinary = {
        0: "any (class_id, condition.region_index_raw) in completed_pairs over source nine class IDs; required=1",
        1: "count source nine class IDs whose (class_id, condition.region_index_raw) is in completed_pairs; required=9",
        2: "any (condition.class_id_raw, region) in completed_pairs for region=0..11; required=1",
        3: "(condition.class_id_raw, condition.region_index_raw) in completed_pairs; required=1",
        4: "count source classes whose stored talent XP buys 51 points; required=condition.parameter_raw; full producer audit pending",
        5: "profile owned gear ID vector length >= condition.parameter_raw; pieces:all constructor threshold still unknown",
        6: "dynamic per-class legendary gear iterator helpers found; reduction and constructor total not fully recovered",
        7: "profile seen jewelry key vector length >= ceil(142 * condition.parameter_raw / 100)",
        8: "profile lifetime_u64[condition.tag_raw] >= condition.u64_at_plus_72",
    }
    challenge = {
        0: "any kill row: entry == payload_u32_54 and kind_u8_9 != 2 and spell_u32_4 == payload_u32_50",
        1: "any kill row: entry == payload_u32_54 and kind_u8_9 != 2 and spell_u32_4 != 0 and byte_8 == payload_byte_4d",
        2: "any kill row: entry == payload_u32_54 and byte_8 == payload_byte_4d",
        3: "any kill row: entry == payload_u32_54 and kind_u8_9 == 1 and byte_8 == 0",
        4: "any kill row: entry == payload_u32_54 and kind_u8_9 == 2",
        5: "any kill row: entry == payload_u32_54 and byte_a != 0",
        6: "any kill row: entry == payload_u32_54 and kind_u8_9 != 2 and spell_u32_4 in [324,467,20925]",
        7: "payload_u32_54 absent from facts.id_set and any kill row has entry == payload_u32_54",
        8: "facts.normalized_kills_u32 >= payload_u32_50",
        9: "facts.guardians_u32 > 3 and facts.elapsed_f32 <= 480.0",
        10: "facts.victory and facts.elapsed_f32 >= float(payload_u32_50)",
        11: "facts.victory and facts.zero_configuration_block",
        12: "facts.victory and facts.cache_counter_u32 == 0",
        13: "facts.victory and facts.adventure_multiplier_f32 >= 1.999899983406067",
        14: "any pair row: u32_0 == payload_u32_54 and u32_4 == payload_u32_50",
    }
    contracts = {}
    for item in achievements:
        condition = item["condition"]
        outer = condition.get("outer_tag_raw", condition["tag_raw"])
        inner = condition["tag_raw"]
        known = outer in (0, 1, 2, 3, 7, 8) or (outer == 5 and item["key"] != "pieces:all")
        status = "static_predicate_recovered" if known else "partial_consumer_fact_producers_unresolved"
        if outer in (4, 6) or item["key"] == "pieces:all":
            status = "partial_dynamic_collection_or_xp_rule"
        formula = challenge[inner] if outer == 9 else ordinary[outer]
        contracts[item["key"]] = {"outer_tag": outer, "inner_tag": inner if outer >= 8 else None,
                                   "status": status, "comparison": formula,
                                   "function_va": "0x1458cd400" if outer == 9 else "0x1458cbd90"}
        condition["runtime_evaluation"] = status
        condition["execution_contract_key"] = item["key"]
    return {
        "evidence": "audited_static_execution_path", "process_execution_validated": False,
        "record_contracts": contracts, "jump_tables": tables, "constants": constants,
        "final_catalog_record": {"stride": 112, "outer_tag_offset": "0x48", "class_or_lifetime_tag_offset": "0x49",
                                 "challenge_inner_tag_offset": "0x4c", "payload_offset": "0x50", "points_offset": "0x68"},
        "profile_inputs": {
            "completed_keys": {"vector_offset": "0xa8", "stride": 24, "sorted_unique": True},
            "completed_pairs": {"vector_offset": "0xd8", "stride": 16, "class_offset": 0, "region_offset": 8},
            "owned_gear_count_offset": "0x40", "seen_jewelry_count_offset": "0xa0",
            "lifetime": {name: hex(0x190 + 8 * index) for index, name in enumerate(("kills", "gold", "guardians", "bosses", "runs", "wins", "caches"))},
            "class_ids": [1, 2, 3, 4, 5, 7, 8, 9, 11],
        },
        "run_facts": {
            "builder_va": "0x145890bc0", "summary_va": "0x14581d7b0",
            "accepted_phase_raw": [1, 2, 3, 4, 5], "phase_names": "not_recovered",
            "elapsed": {"run_offset": "0xb9c", "summary_offset": "0x60", "facts_offset": "0x48"},
            "normalized_kills": "Rust saturating float-to-u32(summary.kills / (run.u16_at_2c8 / 100.0))",
            "kill_counts_are_normalized_for_challenge_not_lifetime": True,
            "zero_configuration_block": {"run_offset": "0x2e0", "byte_length": 76, "comparison": "all 19 u32 words == 0",
                                         "facts_offset": "0x59", "producer_semantics": "not_recovered; do not substitute current empty gear slots"},
            "cache_counter": {"run_offset": "0x7b0", "summary_offset": "0x78", "facts_offset": "0x54",
                              "producer_semantics": "counter consumption traced; whether paid-only is not yet recovered"},
            "kill_record": {"stride": 12, "fields": {"0": "entry_u32", "4": "spell_u32", "8": "unresolved byte", "9": "unresolved kind byte", "10": "unresolved bool"},
                            "producer_semantics": "not_recovered; do not label kind 2 as pet/reflection without producer proof"},
            "pair_record_and_id_set": "8-byte pair vector and u32 ID vector comparisons recovered; event producers untraced",
        },
        "lifetime_commit": {
            "function_va": "0x14588f7f0", "profile_base_in_app": "0xf98",
            "fields": [
                {"name": name, "run_offset": hex(run), "summary_offset": hex(summary), "checkpoint_app_offset": hex(checkpoint), "profile_offset": hex(profile)}
                for name, run, summary, checkpoint, profile in (
                    ("kills", 0x79C, 0x68, 0x17CC, 0x190), ("gold", 0x7AC, 0x6C, 0x17D0, 0x198),
                    ("guardians", 0x7A4, 0x70, 0x17D4, 0x1A0), ("bosses", 0x7A8, 0x74, 0x17D8, 0x1A8),
                    ("caches", 0x7B0, 0x78, 0x17DC, 0x1C0))],
            "formula": "delta=current_u32.saturating_sub(previous_u32); total_u64=total_u64.saturating_add(delta); previous=current",
            "checkpoint_reset_range": ["0x145896947", "0x145896997"],
            "same_snapshot_is_idempotent_while_checkpoint_retained": True,
            "decreasing_snapshot": "adds zero but replaces previous; a later increase can count again (not a monotonic high-water mark)",
            "gold": {"wallet_run_offset": "0x500", "gross_run_offset": "0x7ac",
                     "verified_credit_vas": ["0x14592058d", "0x145920593", "0x1458d7e9d", "0x1458fa38b"],
                     "scope": "three credit paths add the same awarded amount to wallet and gross; cumulative predicate reads gross, not wallet",
                     "remaining": "all spend/reset/overflow paths not exhaustively traced"},
            "save_call_va": "0x14588fc6b", "save_function_va": "0x145831e10",
            "disk_atomicity_reload_checkpoint_and_crash_recovery": "not_recovered",
        },
        "runs_and_wins": {
            "settlement_function_va": "0x145889ce0", "accepted_phase_raw": [1, 2, 3, 4, 5],
            "once_flag_app_offset": "0x180a", "set_once_va": "0x14588ae2a", "reset_once_va": "0x145896947",
            "history_record": {"stride": 56, "identity_offset": "0x18", "runs_offset": "0x28", "wins_offset": "0x2c"},
            "mutation": "once per retained run flag: matching history row runs += 1; wins += summary victory bool; account u64 totals saturating-add under valid identity gate",
            "reconciliation_va": "0x1458cdda0", "reconciliation": "account runs/wins = max(existing, sum corresponding u32 history counters)",
            "remaining": "raw phase names and all voluntary-exit/restart caller paths not recovered; no claim that opening a run earns a run",
        },
        "award_transaction": {
            "scan_va": "0x1458cd9f0", "challenge_scan_va": "0x1458cd400",
            "general_condition": "skip completed key; predicate result tag==1 and current>=required",
            "insert_va": "0x145832670", "insert_semantics": "sorted unique key insert returns false if existing and true only after insertion",
            "notification_va": "0x14582a8b0", "notification_semantics": "timestamp notification inserted only when key insertion was new and caller requested notification",
            "award_value": "no separate point credit: available points recomputed from completed catalog keys",
            "completed_pair_backfill": "general scan infers earlier regions 0..<min(unlocked_count-1,12) when class unlocked_count>=2; this is an original migration path, not proof of new Myth wins",
            "win_pair_insert": "run commit inserts summary(class,region) when summary victory bool is true",
            "remaining": "full caller schedule and crash-atomic persistence not recovered",
        },
        "instruction_anchors": verified, "spans": spans,
    }


def extract(path, objdump):
    pe = PE(path)  # SHA rejection precedes disassembly or output creation.
    catalogs = pe.catalogs()
    assembly = disassemble(path, objdump)
    instructions = parse_disassembly(assembly)
    fixed = extract_fixed_achievements(pe, catalogs, instructions)
    parameterized = extract_parameterized_achievements(pe, catalogs, instructions)
    achievements = parameterized + fixed
    require(len(achievements) == 84 and len({item["key"] for item in achievements}) == 84, "Unexpected catalog cardinality")
    achievement_execution = extract_achievement_execution(pe, path, objdump, achievements)
    result = {
        "schema_version": 3,
        "source": {"path": str(path), "sha256": pe.sha, "expected_sha256": EXPECTED_SHA,
                   "read_only": True, "process_started": False, "player_profiles_read": False},
        "evidence_levels": {
            "static_literal": "Exact bytes and typed slices in the pinned executable.",
            "constructor_constants": "Values stored while constructing catalog entries; not predicate execution.",
            "parameterized_constructor": "Expanded source loops/key formats; not predicate execution.",
            "localization_text_only": "Literal English/Chinese presentation text; cannot establish runtime behavior.",
            "audited_static_execution_path": "Bounded disassembly with checked instruction anchors and manually audited control/data flow; original process not run.",
            "unknown": "No behavior is inferred or supplied as a default.",
        },
        "perks": extract_perks(pe, catalogs), "companions": extract_companions(pe, catalogs),
        "achievements": achievements,
        "achievement_catalog_status": "84 entries with per-record static consumer completeness; unresolved producers explicitly retained",
        "achievement_execution": achievement_execution,
        "constructor_evidence": span_evidence(pe, CONSTRUCTOR_START, CONSTRUCTOR_END),
        "execution_rules": extract_execution_rules(pe, path, objdump),
        "unresolved": [
            "Some parameterized entries omit icon/name payloads and dynamically computed collection totals; these remain explicit unknowns.",
            "Achievement comparison consumers and snapshot/once-flag idempotency traced; dynamic collection/XP branches, challenge fact producers and full caller/phase semantics remain incomplete.",
            "Perk purchase/control flow and two-reset limit are statically traced; disk atomicity and crash recovery remain unverified.",
            "Run modifier fields are traced; action consumption, banish pool mutation and first-hand four-card consumer remain unverified.",
            "Companion tail-field consumer semantics, appearance closure, targeting/pickup/return/rest behavior.",
            "Perk rank-description values are text, not verified numerical runtime constants.",
        ],
    }
    return result, assembly


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    ap.add_argument("--output", type=Path, default=ARTIFACT_ROOT / "account-growth-source/original-account-growth.json")
    ap.add_argument("--objdump", type=Path, default=Path(shutil.which("llvm-objdump") or "C:/Program Files/LLVM/bin/llvm-objdump.exe"))
    args = ap.parse_args()
    require(args.output.resolve().is_relative_to(ARTIFACT_ROOT.resolve()), "Extraction output must remain under ignored artifacts/")
    require(args.output.resolve() != args.exe.resolve(), "Cannot overwrite source executable")
    result, assembly = extract(args.exe, args.objdump)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    args.output.with_suffix(".constructor.txt").write_text(assembly, encoding="utf-8")
    print(json.dumps({"source_sha256": result["source"]["sha256"], "perks": len(result["perks"]),
                      "companions": len(result["companions"]), "achievements": len(result["achievements"]),
                      "output": str(args.output)}, ensure_ascii=False))


if __name__ == "__main__":
    main()
