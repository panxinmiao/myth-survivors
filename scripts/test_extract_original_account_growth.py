"""Extraction boundary tests; optional real-EXE checks never open a player save."""
import hashlib
import json
import os
from pathlib import Path
import struct
import tempfile
import unittest

from extract_original_account_growth import (
    ARTIFACT_ROOT, DEFAULT_EXE, EXPECTED_SHA, ConstantWrites, Instruction,
    checked_bytes, extract, parse_disassembly, relative_jump_table, require_instruction, slice_field, string_field,
)
from extract_original_equipment import PE


class MemoryFixture:
    def __init__(self, data):
        self.data = data

    def ptr(self, va):
        if not 0x1000 <= va < 0x1000 + len(self.data):
            raise ValueError("Pointer outside fixture")
        return va - 0x1000


def ins(address, opcode, operands, comment=""):
    return Instruction(address, opcode, operands, comment)


class ReaderBoundaryTests(unittest.TestCase):
    def test_wrong_executable_sha_is_rejected_before_pe_parsing(self):
        ARTIFACT_ROOT.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=ARTIFACT_ROOT) as folder:
            path = Path(folder) / "unsupported.exe"
            path.write_bytes(b"not a PE, also not the supported source")
            with self.assertRaisesRegex(ValueError, "Unsupported executable SHA256"):
                PE(path)

    def test_string_field_preserves_offsets_and_exact_utf8(self):
        fixture = MemoryFixture(struct.pack("<QQ", 0x1010, 6) + "中文".encode("utf-8"))
        field = string_field(fixture, 0)
        self.assertEqual(field["value"], "中文")
        self.assertEqual(field["byte_length"], 6)
        self.assertEqual(field["pointer_va"], "0x1010")

    def test_null_optional_is_not_empty_string_or_invalid_nonzero_slice(self):
        self.assertIsNone(string_field(MemoryFixture(bytes(16)), 0)["value"])
        with self.assertRaisesRegex(ValueError, "Null pointer"):
            string_field(MemoryFixture(struct.pack("<QQ", 0, 1)), 0)

    def test_bounds_and_invalid_utf8_fail_closed(self):
        for offset, size in ((-1, 1), (1, -1), (0, 18)):
            with self.subTest(offset=offset, size=size), self.assertRaises(ValueError):
                checked_bytes(MemoryFixture(bytes(17)), offset, size)
        with self.assertRaises(UnicodeDecodeError):
            string_field(MemoryFixture(struct.pack("<QQ", 0x1010, 1) + b"\xff"), 0)

    def test_slice_count_and_range_are_bounded(self):
        for pointer, count in ((0x1010, 0), (0x1010, 9), (0x1010, 2), (0, 1)):
            with self.subTest(pointer=pointer, count=count), self.assertRaises(ValueError):
                slice_field(MemoryFixture(struct.pack("<QQ", pointer, count) + bytes(4)), 0, 4, 8)

    def test_unknown_load_invalidates_old_constant(self):
        state = ConstantWrites()
        for row in (
            ins(1, "mov", "eax, 0xa"), ins(2, "mov", "dword ptr [rbp + 0x20], eax"),
            ins(3, "mov", "rax, qword ptr [rbp + 0x90]"), ins(4, "mov", "qword ptr [rbp + 0x20], rax"),
        ):
            state.apply(row)
        self.assertIsNone(state.value(0x20, 4, required=False))

    def test_partial_union_payload_is_not_filled_with_zero(self):
        state = ConstantWrites()
        state.apply(ins(1, "mov", "byte ptr [rbp + 0x2c], 0x8"))
        state.apply(ins(2, "mov", "dword ptr [rbp + 0x30], 0x9c4"))
        self.assertEqual(state.value(0x30, 4), 2500)
        self.assertIsNone(state.value(0x30, 8, required=False))
        self.assertNotIn(0x2d, state.cells)
        with self.assertRaisesRegex(ValueError, "Unknown stack bytes"):
            state.value(0x2c, 12)

    def test_calls_clear_volatile_registers(self):
        state = ConstantWrites()
        state.apply(ins(1, "mov", "eax, 0x19"))
        state.apply(ins(2, "call", "0x1458dff90"))
        state.apply(ins(3, "mov", "dword ptr [rbp], eax"))
        self.assertIsNone(state.value(0, 4, required=False))

    def test_control_flow_cannot_masquerade_as_constant_data(self):
        for op in ("jne", "cmove", "add", "xor"):
            with self.subTest(op=op), self.assertRaises(ValueError):
                ConstantWrites().apply(ins(1, op, "rax, 0x1"))

    def test_llvm_input_retains_negative_offset_and_pointer_reference(self):
        rows = parse_disassembly("140001000: lea rax, [rip + 0x20] # 0x140001027\n140001007: mov qword ptr [rbp - 0x18], rax")
        state = ConstantWrites()
        for row in rows:
            state.apply(row)
        self.assertEqual(state.value(-24, 8), 0x140001027)
        self.assertEqual(state.source(-24, 8), ["0x140001007"])

    def test_execution_anchor_requires_exact_address_opcode_and_operands(self):
        rows = [ins(0x1000, "cmp", "ebx, 0x1")]
        self.assertEqual(require_instruction(rows, 0x1000, "cmp", "ebx, 0x1")["va"], "0x1000")
        for address, opcode, operands in ((0x1001, "cmp", "ebx, 0x1"),
                                           (0x1000, "mov", "ebx, 0x1"),
                                           (0x1000, "cmp", "ebx, 0x2")):
            with self.subTest(address=address, opcode=opcode, operands=operands), self.assertRaisesRegex(ValueError, "instruction mismatch"):
                require_instruction(rows, address, opcode, operands)

    def test_relative_branch_table_is_signed_and_bounded(self):
        table = relative_jump_table(MemoryFixture(struct.pack("<ii", -16, 20)), 0x1000, 2, 0xff0, 0x1020)
        self.assertEqual(table["targets"], ["0xff0", "0x1014"])
        for count, lower, upper in ((0, 0xff0, 0x1020), (33, 0xff0, 0x1020), (2, 0xff1, 0x1020), (2, 0xff0, 0x1014)):
            with self.subTest(count=count, lower=lower, upper=upper), self.assertRaises(ValueError):
                relative_jump_table(MemoryFixture(struct.pack("<ii", -16, 20)), 0x1000, count, lower, upper)


@unittest.skipUnless(os.environ.get("MYTH_VERIFY_ACCOUNT_GROWTH_SOURCE") == "1", "Opt-in pinned original EXE/LLVM source validation")
class OriginalSourceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.before = hashlib.sha256(DEFAULT_EXE.read_bytes()).hexdigest()
        cls.objdump = Path("C:/Program Files/LLVM/bin/llvm-objdump.exe")
        cls.catalog, cls.assembly = extract(DEFAULT_EXE, cls.objdump)

    def test_counts_unique_ids_and_prerequisite_references(self):
        data = self.catalog
        self.assertEqual((len(data["perks"]), len(data["companions"]), len(data["achievements"])), (13, 22, 84))
        achievements = {row["key"] for row in data["achievements"]}
        self.assertEqual(len(achievements), 84)
        for row in data["perks"] + data["companions"]:
            prerequisite = row["fields"]["achievement_prerequisite_key"]["value"]
            if prerequisite:
                self.assertIn(prerequisite, achievements)

    def test_perk_costs_and_companion_prerequisites_are_literal(self):
        perks = {row["key"]: row for row in self.catalog["perks"]}
        self.assertEqual(perks["rerolls"]["costs_raw"], [15, 25, 35])
        self.assertEqual(perks["banish"]["costs_raw"], [20, 30, 40])
        self.assertEqual(perks["second"]["costs_raw"], [150])
        self.assertEqual(perks["second"]["fields"]["perk_prerequisite_key"]["value"], "companion")
        self.assertEqual(perks["second"]["runtime_status"], "not_recovered")

    def test_constructor_values_do_not_reinterpret_current_last_region(self):
        rows = {row["key"]: row for row in self.catalog["achievements"]}
        self.assertEqual(rows["classlast:mage"]["condition"]["region_index_raw"], 10)
        self.assertEqual(rows["zone:naxx"]["reward_points_constructor"], 30)
        self.assertEqual(rows["feat:kills2500"]["reward_points_constructor"], 10)
        self.assertEqual(rows["feat:kills2500"]["condition"]["u32_at_plus_72"], 2500)
        self.assertEqual(rows["count:kills1m"]["condition"]["u64_at_plus_72"], 1000000)
        self.assertEqual(rows["talents:9"]["condition"]["parameter_raw"], 9)
        self.assertIsNone(rows["pieces:all"]["condition"]["parameter_raw"])

    def test_execution_contract_keeps_verified_rules_and_unknown_consumers_distinct(self):
        self.assertEqual(self.catalog["schema_version"], 3)
        rules = self.catalog["execution_rules"]
        self.assertEqual(rules["evidence"], "audited_static_execution_path")
        self.assertFalse(rules["process_execution_validated"])
        self.assertEqual(rules["perk_costs"]["semantics"], "incremental_per_rank")
        self.assertEqual(rules["reset"]["maximum_successful_resets"], 2)
        self.assertEqual(rules["reset"]["profile_offsets"]["used_resets"], "0x1c8")
        self.assertTrue(rules["confirmation"]["confirmed_ranks_cannot_decrease_without_reset"])
        self.assertTrue(rules["confirmation"]["draft_total_spend_must_not_exceed_achievement_points"])
        self.assertEqual(rules["confirmation"]["disk_atomicity_and_crash_recovery"], "not_recovered")
        self.assertEqual(rules["run_modifier_mapping"]["rerolls"]["output_offset"], "0x20")
        self.assertEqual(rules["run_modifier_mapping"]["banish"]["output_offset"], "0x24")
        self.assertEqual(rules["run_modifier_mapping"]["opening"]["value"], "stored rank != 0")
        self.assertTrue(rules["run_modifier_mapping"]["remaining_unknown"])
        self.assertEqual(len(rules["instruction_anchors"]), 31)
        self.assertEqual(len(rules["spans"]), 7)
        for span in rules["spans"].values():
            self.assertEqual(hashlib.sha256(bytes.fromhex(span["raw_hex"])).hexdigest(), span["sha256"])
            self.assertTrue(span["disassembly"])

    def test_achievement_dispatch_and_raw_constants_are_recovered_not_from_copy(self):
        rules = self.catalog["achievement_execution"]
        self.assertFalse(rules["process_execution_validated"])
        self.assertEqual(len(rules["record_contracts"]), 84)
        self.assertEqual(rules["constants"]["lairs_seconds"]["f32"], 480.0)
        self.assertEqual(rules["constants"]["lairs_seconds"]["raw_hex"], "0000f043")
        self.assertAlmostEqual(rules["constants"]["adventure_threshold"]["f32"], 1.9999)
        self.assertEqual(rules["jump_tables"]["outer_tag"]["targets"][8], "0x1458cc9af")
        self.assertEqual(rules["jump_tables"]["outer_tag"]["targets"][9], "0x1458cc21d")
        self.assertEqual(rules["jump_tables"]["challenge_tag_8_to_14_else_7"]["targets"][1], "0x1458cd77d")
        self.assertEqual(rules["record_contracts"]["classlast:mage"]["status"], "static_predicate_recovered")
        self.assertEqual(rules["record_contracts"]["count:gold5k"]["outer_tag"], 8)
        self.assertEqual(rules["record_contracts"]["count:gold5k"]["inner_tag"], 1)
        self.assertEqual(rules["record_contracts"]["feat:lairs"]["inner_tag"], 9)
        self.assertIn("partial", rules["record_contracts"]["feat:bare"]["status"])
        self.assertIn("partial", rules["record_contracts"]["legendaryset"]["status"])
        self.assertEqual(sum(row["status"] == "static_predicate_recovered" for row in rules["record_contracts"].values()), 59)
        self.assertEqual(len(rules["instruction_anchors"]), 49)
        self.assertEqual(len(rules["spans"]), 13)
        for span in rules["spans"].values():
            self.assertEqual(hashlib.sha256(bytes.fromhex(span["raw_hex"])).hexdigest(), span["sha256"])
            self.assertTrue(span["disassembly"])

    def test_commit_contract_keeps_wallet_and_lifetime_and_once_guard_separate(self):
        rules = self.catalog["achievement_execution"]
        commit = rules["lifetime_commit"]
        gold = next(field for field in commit["fields"] if field["name"] == "gold")
        self.assertEqual(gold["run_offset"], "0x7ac")
        self.assertNotEqual(commit["gold"]["wallet_run_offset"], gold["run_offset"])
        self.assertEqual(gold["checkpoint_app_offset"], "0x17d0")
        self.assertTrue(commit["same_snapshot_is_idempotent_while_checkpoint_retained"])
        self.assertEqual(commit["disk_atomicity_reload_checkpoint_and_crash_recovery"], "not_recovered")
        self.assertEqual(rules["runs_and_wins"]["once_flag_app_offset"], "0x180a")
        self.assertEqual(rules["runs_and_wins"]["accepted_phase_raw"], [1, 2, 3, 4, 5])
        self.assertEqual(rules["run_facts"]["zero_configuration_block"]["byte_length"], 76)
        self.assertIn("not_recovered", rules["run_facts"]["zero_configuration_block"]["producer_semantics"])
        self.assertEqual(rules["award_transaction"]["insert_va"], "0x145832670")
        self.assertIn("no separate point credit", rules["award_transaction"]["award_value"])

    def test_second_extract_is_identical_and_executable_is_unchanged(self):
        second, assembly = extract(DEFAULT_EXE, self.objdump)
        self.assertEqual(json.dumps(self.catalog, sort_keys=True), json.dumps(second, sort_keys=True))
        self.assertEqual(self.assembly, assembly)
        self.assertEqual(self.before, EXPECTED_SHA)
        self.assertEqual(hashlib.sha256(DEFAULT_EXE.read_bytes()).hexdigest(), self.before)


if __name__ == "__main__":
    unittest.main()
