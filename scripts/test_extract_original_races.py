"""Decoder safeguards plus optional pinned-EXE regression (no original launch)."""
import hashlib
import json
import os
from pathlib import Path
import struct
import unittest
from unittest.mock import patch

from extract_original_equipment import PE
from extract_original_races import DEFAULT_EXE, class_race_slices, decode_ability, decode_race, extract, slice_at


class TinyPE(PE):
    """Synthetic in-memory PE reader; production PE's SHA guard stays untouched."""
    def __init__(self):
        self.base = 0x140000000
        self.data = bytearray(2048)
        self.sections = [(0, 0, len(self.data), len(self.data))]
        self.cursor = 512

    def text(self, record_offset, value):
        raw = value.encode("utf-8")
        struct.pack_into("<QQ", self.data, record_offset, self.base + self.cursor, len(raw))
        self.data[self.cursor:self.cursor + len(raw)] = raw
        self.cursor += len(raw)


class DecoderSafetyTests(unittest.TestCase):
    def test_wrong_executable_sha_is_rejected_before_parsing(self):
        with patch.object(Path, "read_bytes", return_value=b"not the pinned executable"):
            with self.assertRaisesRegex(ValueError, "Unsupported executable SHA256"):
                extract(Path("wrong.exe"))

    def test_unbounded_and_truncated_slices_fail(self):
        pe = TinyPE()
        struct.pack_into("<QQ", pe.data, 0, pe.base + 128, 100)
        with self.assertRaisesRegex(ValueError, "Unexpected slice length"):
            slice_at(pe, 0, 8, 12)
        struct.pack_into("<QQ", pe.data, 0, pe.base + 2044, 2)
        with self.assertRaisesRegex(ValueError, "Truncated slice"):
            slice_at(pe, 0, 8, 12)

    def test_race_description_is_a_slice_of_strings(self):
        pe = TinyPE()
        pe.text(0, "Human")
        pe.text(16, "HUMAN")
        pe.text(48, "perception")
        struct.pack_into("<QQ", pe.data, 32, pe.base + 128, 1)
        struct.pack_into("<If", pe.data, 128, 8, .1)
        struct.pack_into("<QQ", pe.data, 64, pe.base + 144, 2)
        pe.text(144, "- first description")
        pe.text(160, "- second description")
        pe.data[80] = 1
        catalog = {"race.human.name": "Human", "race.human.line1": "first", "race.human.line2": "second"}
        row = decode_race(pe, 0, {"en": catalog, "zh-CN": catalog})
        self.assertEqual(row["literal_descriptions"], ["- first description", "- second description"])
        self.assertEqual(row["passives"][0]["stat_tag"], 8)
        self.assertIsNone(row["passives"][0]["aggregation_and_clamping"])

    def test_ability_tag_bytes_are_not_text_or_boolean(self):
        pe = TinyPE()
        pe.text(0, "shadowmeld")
        pe.text(16, "Shadowmeld")
        pe.text(32, "Ability_Ambush")
        struct.pack_into("<QQ", pe.data, 48, pe.base + 256, 2)
        pe.data[256:258] = bytes([1, 4])
        pe.data[116] = 5
        pe.data[117] = 9
        row = decode_ability(pe, 0, {"en": {"ability.shadowmeld.name": "Shadowmeld"}})
        self.assertEqual(row["unresolved_byte_tags_at_48"], [1, 4])
        self.assertEqual(row["unresolved_byte_at_116"], 5)
        self.assertNotIn("racial_flag", row)

    def test_relative_and_absolute_matrix_slices_reject_invalid_races(self):
        pe = TinyPE()
        struct.pack_into("<i", pe.data, 0, 128)
        struct.pack_into("<Q", pe.data, 16, pe.base + 128)
        struct.pack_into("<Q", pe.data, 32, 2)
        pe.data[128:130] = bytes([1, 7])
        for address, relative in ((pe.base, True), (pe.base + 16, False)):
            rows = class_race_slices(pe, [{"raw_id": 1}], address, pe.base + 32, relative)
            self.assertEqual(rows[0]["race_raw_ids_in_source_order"], [1, 7])
        pe.data[129] = 1
        with self.assertRaisesRegex(ValueError, "Invalid class race IDs"):
            class_race_slices(pe, [{"raw_id": 1}], pe.base, pe.base + 32, True)


SOURCE = Path(os.environ.get("SURVIVORS_SOURCE_EXE", str(DEFAULT_EXE)))


@unittest.skipUnless(SOURCE.is_file(), "Pinned source EXE not present; set SURVIVORS_SOURCE_EXE")
class OriginalSourceRegressionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.before_hash = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
        cls.catalog = extract(SOURCE)
        cls.expected = json.loads((Path(__file__).parent / "fixtures/original-races.expected.json").read_text(encoding="utf-8"))

    def test_all_eight_records_match_pinned_fixture(self):
        actual = []
        for race, ability in zip(self.catalog["races"], self.catalog["abilities"]):
            actual.append({
                "id": race["raw_id"], "key": race["key"], "model": race["model_keyword"],
                "ability": race["ability_key"], "spell": ability["spell_id"],
                "cooldown": ability["base_cooldown_seconds"], "duration": ability["base_duration_seconds"],
                "status": ability["status_tag"], "amount": ability["status_amount"],
                "behavior": ability["behavior_tag"], "byte116": ability["unresolved_byte_at_116"],
                "passives": [[p["stat_tag"], p["amount"]] for p in race["passives"]],
                "description_count": len(race["descriptions"]),
            })
        self.assertEqual(actual, self.expected["races"])
        self.assertEqual([r["raw_id"] for r in self.catalog["classes"]], self.expected["class_ids"])
        self.assertEqual(self.catalog["source"]["sha256"], self.expected["source_sha256"])

    def test_matrix_does_not_promote_parser_guard_into_gameplay_policy(self):
        matrix = self.catalog["race_class_matrix"]
        expected = [[race in row for row in self.expected["identity_path_races_by_class"]]
                    for race in range(1, 9)]
        self.assertEqual(matrix["allowed"], expected)
        self.assertEqual(sum(sum(row) for row in matrix["allowed"]), 40)
        self.assertFalse(matrix["allowed"][2][6], "Native armory rejects Dwarf Mage")
        guards = [r["shipped_class_raw_ids"] for r in matrix["embedded_char_base_info_parser_guard"]]
        self.assertEqual(guards, self.expected["parser_guard_class_ids"])
        self.assertIn(8, guards[2], "The Dwarf Mage dead row must remain visible in raw evidence")

    def test_decoded_instruction_constants_and_gate_differences(self):
        runtime = self.catalog["runtime"]
        self.assertEqual({k: v["value"] for k, v in runtime["constants"].items()}, self.expected["constants"])
        for key in ("shadowmeld", "will_of_the_forsaken"):
            self.assertEqual(runtime["trigger_gates"][key]["fraction"], .35)
            self.assertFalse(runtime["trigger_gates"][key]["requires_nearby_enemy"])
        self.assertEqual(runtime["low_health_immunity"]["lethal_fallback_order"],
                         "before_class_death_prevention_and_revival")

    def test_control_dispatch_and_guardian_constructor_are_byte_backed(self):
        area = self.catalog["runtime"]["area_control"]
        self.assertEqual(area["status_jump_table"]["branches"],
                         {"2": "0x14593856a", "3": "0x14593856a"})
        self.assertEqual(area["guardian_boss_state_constructor"]["instruction_hex"],
                         "48c745e8ffffffff")
        self.assertEqual(area["guardian_duration_multiplier"], 1.0)
        self.assertEqual(area["maximum_continuous_control_seconds"], 3.0)
        self.assertEqual(area["immunity_after_control_seconds"], 2.0)
        self.assertTrue(area["target_count_limit_is_unbounded"])
        self.assertEqual(area["query_argument_8"], "empty_exclusion_slice_pointer_not_target_limit")

    def test_haste_immunity_and_named_shield_contracts_have_instruction_spans(self):
        runtime = self.catalog["runtime"]
        self.assertEqual(runtime["haste"]["cooldown_factor"], "1 / (1 + haste)")
        self.assertEqual(runtime["shield"]["incoming_damage"], "consume_named_pool_before_other_absorbs")
        self.assertEqual(runtime["low_health_immunity"]["active_filter_order"],
                         "return_before_reduction_shields_hurt_reactions_and_damage")
        for key in ("haste", "shield", "low_health_immunity", "area_control", "passive_aggregation"):
            for span_key in runtime[key]["evidence"]:
                span = runtime["instruction_spans"][span_key]
                self.assertGreater(span["size"], 0)
                self.assertEqual(len(span["bytes_sha256"]), 64)

    def test_identity_constructor_has_a_separate_code_supported_matrix(self):
        matrix = self.catalog["race_class_matrix"]
        identity = matrix["original_identity_construction_path"]
        rows = identity["class_to_race_slices"]
        self.assertEqual([r["race_raw_ids_in_source_order"] for r in rows], self.expected["identity_path_races_by_class"])
        self.assertEqual(sum(sum(row) for row in identity["allowed"]), 40)
        self.assertFalse(identity["allowed"][2][6], "identity constructor rejects Dwarf Mage")
        self.assertEqual(rows[2]["race_raw_ids_in_source_order"][0], 3, "Identity constructor's Hunter fallback is Dwarf")

    def test_native_armory_and_persistent_class_selection_independently_agree(self):
        matrix = self.catalog["race_class_matrix"]
        for key in ("native_armory", "selection_change_policy"):
            rows = matrix[key]["class_to_race_slices"]
            self.assertEqual([r["race_raw_ids_in_source_order"] for r in rows],
                             self.expected["identity_path_races_by_class"])
        self.assertTrue(matrix["native_armory"]["membership_controls_enabled_state"])
        policy = matrix["selection_change_policy"]
        self.assertEqual(policy["faction_mask"]["alliance_race_ids"], [1, 3, 4, 7])
        self.assertEqual(policy["faction_mask"]["value"], 0x9a)
        self.assertEqual(policy["without_saved_class_appearance"], self.expected["class_change_without_saved_appearance"])
        self.assertIsNone(policy["saved_appearance_validation_before_restore"])

    def test_deterministic_read_only_extraction(self):
        self.assertEqual(extract(SOURCE), self.catalog)
        self.assertEqual(hashlib.sha256(SOURCE.read_bytes()).hexdigest(), self.before_hash)


if __name__ == "__main__":
    unittest.main()
