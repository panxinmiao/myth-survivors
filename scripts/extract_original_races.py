"""Read-only, SHA-bound race catalog and bounded executable evidence.

The output includes the native armory's code-backed race/class matrix. The
embedded CharBaseInfo parser guard is NOT the Survivors menu's allowed set.
No MPQ, user profile, process, or network access is needed. See races-source-audit.md.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess

from extract_original_equipment import PE


DEFAULT_EXE = Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe"))
RACE_OFFSET, RACE_STRIDE = 0x6CC0AC8, 88
ABILITY_OFFSET, ABILITY_STRIDE = 0x6CC61C8, 120
CLASS_OFFSET, CLASS_STRIDE = 0x6CC1C68, 144
# These names are matched against both the literal table and localization keys.
RACE_KEYS = ("human", "orc", "dwarf", "nightelf", "scourge", "tauren", "gnome", "troll")
ABILITY_KEYS = ("perception", "blood_fury", "stoneform", "shadowmeld",
                "will_of_the_forsaken", "war_stomp", "escape_artist", "berserking")
CLASS_IDS = (1, 2, 3, 4, 5, 7, 8, 9, 11)
PASSIVE_TEXT_MEANINGS = {
    0: "max_health_fraction", 1: "damage_fraction", 2: "cooldown_reduction_fraction",
    3: "movement_speed_fraction", 4: "critical_chance_fraction",
    5: "damage_reduction_fraction", 6: "health_per_second",
    7: "pickup_range_fraction", 8: "experience_fraction", 9: "gold_fraction",
    10: "luck_fraction", 11: "heal_per_kill",
}
# Ends are exclusive. These are audit annotations of the pinned instructions,
# not a claim that executing the extractor executes or behavior-tests the game.
CODE_SPANS = {
    "race_lookup": (0x145809C80, 0x145809C9F),
    "class_lookup": (0x145809CA0, 0x145809CBF),
    "racial_initial_state": (0x145917B6F, 0x145917BC6),
    "racial_cooldown": (0x14590734D, 0x145907462),
    "racial_retry": (0x14590764B, 0x145907665),
    "spell_dispatch_and_health": (0x145931A1B, 0x145931AF6),
    "buff_duration_and_gate": (0x1459325E0, 0x1459326EB),
    "shield_and_near_death_gate": (0x145934205, 0x14593434F),
    "shield_amount": (0x1459343F1, 0x145934474),
    "buff_store": (0x1459349A4, 0x145934B47),
    "buff_stats": (0x14590D8AD, 0x14590D9DC),
    "area_target_gate": (0x145931D4C, 0x145931DE7),
    "char_base_info_parse_guard": (0x145BBBF87, 0x145BBC2BD),
    "identity_class_to_race_slice": (0x145899508, 0x145899560),
    "identity_race_membership": (0x145899741, 0x145899761),
    "identity_race_default_and_store": (0x145899818, 0x145899892),
    "armory_race_membership": (0x14031F390, 0x14031F430),
    "armory_race_enabled_metadata": (0x14031FAB2, 0x14031FACA),
    "armory_race_change_action": (0x14031FC33, 0x14031FCF0),
    "class_selection_restore_and_fallback": (0x14582B6E0, 0x14582B8C3),
    "class_selection_client_caller_a": (0x14010C452, 0x14010C470),
    "class_selection_client_caller_b": (0x14010EAC6, 0x14010EAEC),
    "incoming_immunity_filter": (0x145908DC3, 0x145908E00),
    "named_shield_absorb": (0x145908E66, 0x145908EBF),
    "lethal_racial_before_revival": (0x145909837, 0x145909A8B),
    "named_shield_expiry": (0x145906325, 0x1459063EA),
    "haste_cooldown_stat": (0x14590D8DA, 0x14590DA69),
    "race_passive_stat_dispatch": (0x14590D42C, 0x14590D545),
    "area_hit_then_status": (0x145931F9F, 0x1459320DC),
    "area_center_filter": (0x1459DBE90, 0x1459DC089),
    "area_target_collection": (0x145938DB0, 0x145938F32),
    "control_apply": (0x145938500, 0x145938DB0),
    "controlled_enemy_update": (0x14595609D, 0x1459560E0),
    "control_immunity_duration": (0x1459555A5, 0x1459555B8),
    "guardian_constructor_not_boss": (0x14598266B, 0x145982683),
    "guardian_constructor_enemy_copy": (0x1459827EB, 0x145982803),
}
CONSTANTS = {
    "spell_scale": 0x145EE059C, "minimum_cooldown": 0x145EE3C50,
    "minimum_buff_duration": 0x145EE05C0, "initial_cooldown": 0x145EF0550,
    "near_death_health_fraction": 0x145EDFFC4, "buff_enemy_query_radius": 0x145EF4124,
    "boss_control_multiplier": 0x145F23EC0, "normal_control_multiplier": 0x145F23EC4,
    "maximum_control_chain_seconds": 0x145EEED5C, "control_immunity_seconds": 0x145EE02B0,
    "area_behavior_damage_factor": 0x1473328D0,
}


def location(pe, offset, size):
    return {"file_offset": hex(offset), "va": hex(pe.va(offset)), "size": size}


def slice_at(pe, offset, stride, max_count):
    pointer, count = pe.u64(offset), pe.u64(offset + 8)
    if count > max_count:
        raise ValueError(f"Unexpected slice length {count} at {offset:#x}")
    if not count:
        return []
    start = pe.ptr(pointer)
    end = start + count * stride
    if end > len(pe.data):
        raise ValueError(f"Truncated slice at {offset:#x}")
    return [start + i * stride for i in range(count)]


def localized(catalogs, key):
    result = {locale: entries[key] for locale, entries in catalogs.items()}
    return {"key": key, "text": result}


def decode_race(pe, offset, catalogs):
    race_id = pe.data[offset + 80]
    if not 1 <= race_id <= 8:
        raise ValueError(f"Unsupported race id {race_id}")
    key = RACE_KEYS[race_id - 1]
    passive_offsets = slice_at(pe, offset + 32, 8, 12)
    passive_rows = []
    for pos, at in enumerate(passive_offsets):
        tag = pe.u32(at)
        passive_rows.append({
            **location(pe, at, 8), "stat_tag": tag, "amount": pe.f32(at + 4),
            "meaning_from_description": PASSIVE_TEXT_MEANINGS.get(tag),
            "meaning_evidence_level": "source_text_correlated_with_static_value",
            "description_key": f"race.{key}.line{pos + 2}",
            "aggregation_and_clamping": None,
        })
    description_offsets = slice_at(pe, offset + 64, 16, 4)
    return {
        **location(pe, offset, RACE_STRIDE), "raw_id": race_id, "key": key,
        "literal_name": pe.string(offset), "name": localized(catalogs, f"race.{key}.name"),
        "model_keyword": pe.string(offset + 16), "ability_key": pe.string(offset + 48),
        "passives": passive_rows,
        "literal_descriptions": [pe.string(at) for at in description_offsets],
        "descriptions": [localized(catalogs, f"race.{key}.line{i + 1}")
                         for i in range(len(description_offsets))],
        "raw_hex": pe.data[offset:offset + RACE_STRIDE].hex(),
    }


def decode_ability(pe, offset, catalogs):
    key = pe.string(offset)
    # +48 is a byte-tag slice, not a UTF-8 string (most decode as control chars).
    tag_offsets = slice_at(pe, offset + 48, 1, 32)
    return {
        **location(pe, offset, ABILITY_STRIDE), "key": key,
        "literal_name": pe.string(offset + 16),
        "name": localized(catalogs, f"ability.{key}.name"), "icon": pe.string(offset + 32),
        "unresolved_byte_tags_at_48": [pe.data[at] for at in tag_offsets],
        "spell_id": pe.u32(offset + 64), "base_damage": pe.f32(offset + 68),
        "base_cooldown_seconds": pe.f32(offset + 72),
        "raw_f32_at_76": pe.f32(offset + 76), "base_area_radius": pe.f32(offset + 80),
        "raw_u32_at_84": pe.u32(offset + 84), "base_duration_seconds": pe.f32(offset + 88),
        "raw_f32_at_92": pe.f32(offset + 92), "raw_u32_at_96": pe.u32(offset + 96),
        "raw_f32_at_100": pe.f32(offset + 100), "status_tag": pe.u32(offset + 104),
        "status_amount": pe.f32(offset + 108), "raw_f32_at_112": pe.f32(offset + 112),
        "unresolved_byte_at_116": pe.data[offset + 116],
        "behavior_tag": pe.data[offset + 117],
        "raw_tail_hex": pe.data[offset + 118:offset + 120].hex(),
        "raw_hex": pe.data[offset:offset + ABILITY_STRIDE].hex(),
    }


def class_race_slices(pe, classes, address_table_va, lengths_table_va, relative):
    """Read the source's class-ID-indexed slices, retaining their source order."""
    rows = []
    for row in classes:
        index = row["raw_id"] - 1
        pointer_offset = pe.ptr(address_table_va) + index * (4 if relative else 8)
        start_va = (address_table_va + struct.unpack_from("<i", pe.data, pointer_offset)[0]
                    if relative else pe.u64(pointer_offset))
        count_offset = pe.ptr(lengths_table_va) + index * 8
        count = pe.u64(count_offset)
        if not 1 <= count <= 8:
            raise ValueError("Invalid class race-slice size")
        start = pe.ptr(start_va)
        races = list(pe.data[start:start + count])
        if any(not 1 <= race <= 8 for race in races) or len(set(races)) != count:
            raise ValueError("Invalid class race IDs")
        rows.append({
            **location(pe, start, count), "class_raw_id": row["raw_id"],
            "race_raw_ids_in_source_order": races,
            "address_lookup_kind": "relative_i32" if relative else "absolute_u64",
            "address_lookup_file_offset": hex(pointer_offset),
            "length_lookup_file_offset": hex(count_offset),
        })
    return rows


def matrix_audit(pe, classes):
    # Actual embedded parser guards, NOT a hard-coded classic-WoW gameplay policy.
    offsets = (0x73B0216, 0x73B021C, 0x73B0221, 0x73B0227,
               0x73B022C, 0x73B0231, 0x73B0235, 0x73B0239, 0x73B023F)
    guards = [{**location(pe, start, end - start), "race_raw_id": i + 1,
               "shipped_class_raw_ids": list(pe.data[start:end])}
              for i, (start, end) in enumerate(zip(offsets, offsets[1:]))]
    identity = class_race_slices(pe, classes, 0x14702E308, 0x14702E338, True)
    armory = class_race_slices(pe, classes, 0x145F29838, 0x145F297E0, True)
    selection = class_race_slices(pe, classes, 0x146CCC2F0, 0x146CCC298, False)
    values = lambda rows: [r["race_raw_ids_in_source_order"] for r in rows]
    if values(identity) != values(armory) or values(armory) != values(selection):
        raise ValueError("Original identity, armory and class-selection race tables disagree")
    allowed = [[race in row["race_raw_ids_in_source_order"] for row in armory]
               for race in range(1, 9)]
    # Decode the immediate in `mov r10d, 0x9a`, not a presumed WoW faction list.
    faction_mask_offset = pe.ptr(0x14582B7B1)
    faction_mask = pe.u32(faction_mask_offset)
    return {
        "status": "confirmed_by_native_armory_membership_and_class_selection_static_code",
        "race_ids": list(range(1, 9)), "class_ids": [c["raw_id"] for c in classes],
        "allowed": allowed,
        "evidence_level": "manual_static_instruction_analysis_of_sha_bound_executable",
        "unknown_is_not_false": True,
        "embedded_char_base_info_parser_guard": guards,
        "guard_evidence": "char_base_info_parse_guard",
        "guard_warning": (
            "This guard verifies required DBC pairs and permits extra patch rows. It includes "
            "Dwarf Mage (3,8), which the pinned benilla character-create code explicitly removes. "
            "Neither the guard nor benilla's policy proves the original Survivors menu's policy."
        ),
        "original_identity_construction_path": {
            "status": "static_code_enforces_membership_main_menu_call_chain_unconfirmed",
            "class_to_race_slices": identity,
            "allowed": allowed,
            "invalid_requested_race_policy": "first_race_in_class_slice",
            "evidence": ["identity_class_to_race_slice", "identity_race_membership",
                         "identity_race_default_and_store"],
            "scope": "This path resolves class/race text, verifies membership and constructs an identity named Tester. Its relation to the ordinary menu is not yet established.",
        },
        "native_armory": {
            "class_to_race_slices": armory,
            "function_start_va": "0x14031e760", "function_end_va_exclusive": "0x14032128e",
            "source_path_literal": "crates\\wenilla-rogue-app\\src\\screens\\armory.rs",
            "source_path_va": "0x145f24bc8",
            "membership_controls_enabled_state": True,
            "race_change_action_requires": "allowed_and_not_current_race",
            "evidence": ["armory_race_membership", "armory_race_enabled_metadata", "armory_race_change_action"],
        },
        "selection_change_policy": {
            "class_to_race_slices": selection,
            "saved_class_appearance": "restore_race_gender_and_five_customization_bytes",
            "without_saved_class_appearance": ["keep_current_race_if_allowed",
                "otherwise_first_allowed_race_of_current_faction", "otherwise_first_allowed_race"],
            "gender_without_saved_class_appearance": "preserve",
            "customization_without_saved_class_appearance": "reset_all_five_bytes_to_zero",
            "faction_mask": {**location(pe, faction_mask_offset, 4), "value": faction_mask,
                             "alliance_race_ids": [r for r in range(1, 9) if faction_mask & (1 << r)]},
            "saved_appearance_validation_before_restore": None,
            "evidence": ["class_selection_restore_and_fallback", "class_selection_client_caller_a",
                         "class_selection_client_caller_b"],
        },
        "required_followup": "Integration tests for all 40 legal and 32 illegal pairs; native interaction acceptance remains separate from this static contract.",
    }


def runtime_audit(pe):
    constants = {key: {**location(pe, pe.ptr(va), 4), "value": pe.f32(pe.ptr(va))}
                 for key, va in CONSTANTS.items()}
    spans = {key: {**location(pe, pe.ptr(start), end - start), "end_va_exclusive": hex(end),
                   "bytes_sha256": hashlib.sha256(pe.data[pe.ptr(start):pe.ptr(end)]).hexdigest()}
             for key, (start, end) in CODE_SPANS.items()}
    control_table = 0x147332DFC
    control_branches = {str(tag): hex(control_table + struct.unpack_from(
        "<i", pe.data, pe.ptr(control_table) + tag * 4)[0]) for tag in (2, 3)}
    return {
        "evidence_level": "manual_static_instruction_analysis_of_sha_bound_executable",
        "constants": constants, "instruction_spans": spans,
        "shared_dispatcher": {
            "initial_cooldown_seconds": constants["initial_cooldown"]["value"],
            "failed_cast_retry_seconds": .5,
            "successful_cooldown_formula": "max(0.25, base_cooldown * 1.4 * own_cooldown * talent_cooldown * global_cooldown)",
            "buff_duration_formula": "max(0.1, base_duration * 1.4 * own_duration * talent_duration)",
            "evidence": ["racial_initial_state", "racial_cooldown", "racial_retry", "buff_duration_and_gate"],
        },
        "trigger_gates": {
            "perception": {"kind": "eligible_enemies_within_30", "evidence": "buff_duration_and_gate"},
            "blood_fury": {"kind": "eligible_enemies_within_30", "evidence": "buff_duration_and_gate"},
            "berserking": {"kind": "eligible_enemies_within_30", "evidence": "buff_duration_and_gate"},
            "stoneform": {"kind": "no_active_buff_of_same_spell_id", "requires_nearby_enemy": False,
                          "evidence": "shield_and_near_death_gate"},
            "shadowmeld": {"kind": "current_health_lte_fraction_of_max_health", "fraction": .35,
                           "requires_nearby_enemy": False, "evidence": "shield_and_near_death_gate"},
            "will_of_the_forsaken": {"kind": "current_health_lte_fraction_of_max_health", "fraction": .35,
                                     "requires_nearby_enemy": False, "evidence": "shield_and_near_death_gate"},
            "war_stomp": {"kind": "nonempty_area_target_query", "final_area_formula": "see area_control.radius_formula",
                           "evidence": "area_target_gate"},
            "escape_artist": {"kind": "nonempty_area_target_query", "final_area_formula": "see area_control.radius_formula",
                               "evidence": "area_target_gate"},
        },
        "shield": {
            "amount_formula": "max_health * status_amount * own_effect_strength * 1.4 * sqrt(own_damage * talent_damage) * (1 + global_buff_strength)",
            "default_max_health_fraction_before_modifiers": .42,
            "base_duration_is_not_stun_or_root_duration": True,
            "owner_model": "one_named_spell_pool_plus_other_absorbs",
            "replace": "subtract_previous_named_remaining_before_adding_new_amount",
            "incoming_damage": "consume_named_pool_before_other_absorbs",
            "expiry": "subtract_only_remaining_named_pool_if_expired_spell_matches_owner",
            "evidence": ["spell_dispatch_and_health", "shield_and_near_death_gate", "shield_amount",
                         "named_shield_absorb", "named_shield_expiry"],
        },
        "damage_buffs": {
            "stored_amount": "status_amount * own_effect_strength",
            "stat_contribution": "stored_amount * (1 + global_buff_strength)",
            "same_spell_behavior": "replace_refresh_instead_of_stacking",
            "evidence": ["buff_store", "buff_stats"],
        },
        "low_health_immunity": {
            "active_filter_order": "return_before_reduction_shields_hurt_reactions_and_damage",
            "lethal_fallback": "if_racial_ready_set_hp_to_1_then_try_shared_racial_cast_restore_lethal_hp_on_failure",
            "lethal_fallback_order": "before_class_death_prevention_and_revival",
            "regular_low_health_trigger_still_applies": True,
            "evidence": ["incoming_immunity_filter", "lethal_racial_before_revival"],
        },
        "haste": {
            "aggregation": "passive_haste_plus_active_status_9_amount_times_1_plus_buff_strength",
            "cooldown_factor": "1 / (1 + haste)",
            "new_racial_cooldown": "assigned_after_buff_stats_refresh_so_berserking_affects_its_own_next_cooldown",
            "already_pending_cooldowns": "not_rescaled_by_buff_stat_refresh",
            "evidence": ["haste_cooldown_stat", "racial_cooldown", "race_passive_stat_dispatch"],
        },
        "area_control": {
            "damage_formula": "base_damage * 1.4 * own_damage * talent_damage * 0.5 * global_damage",
            "radius_formula": "r=base_radius*own_area*talent_area*global_area; if r>70 then 70+10*log1p((r-70)/10)",
            "target_filter": "all_alive_nonexcluded_enemy_centers_with_distance_squared_lte_radius_squared",
            "target_count_limit": None,
            "target_count_limit_is_unbounded": True,
            "query_argument_8": "empty_exclusion_slice_pointer_not_target_limit",
            "order": "distance_sorted_damage_then_control",
            "status_jump_table": {**location(pe, pe.ptr(control_table), 16), "branches": control_branches},
            "status_duration_formula": "status_amount * own_effect_strength * (0.25 if boss_state_present else 1)",
            "guardian_duration_multiplier": 1.0,
            "guardian_boss_state_constructor": {**location(pe, pe.ptr(0x14598266B), 8),
                "instruction_hex": pe.data[pe.ptr(0x14598266B):pe.ptr(0x145982673)].hex(),
                "enemy_boss_field_offset": "0x18", "boss_state_value": -1,
                "separate_guardian_field_offset": "0x58"},
            "maximum_continuous_control_seconds": 3.0,
            "immunity_after_control_seconds": 2.0,
            "controlled_ordinary_actor": "skip_movement_and_attack_update",
            "boss_ability_cancellation": None,
            "evidence": ["spell_dispatch_and_health", "area_target_gate", "area_target_collection",
                "area_center_filter", "area_hit_then_status", "control_apply", "controlled_enemy_update",
                "control_immunity_duration", "guardian_constructor_not_boss", "guardian_constructor_enemy_copy"],
        },
        "passive_aggregation": {
            "haste_tag": 2,
            "haste_is_additive_before_reciprocal_cooldown_factor": True,
            "pickup_tag": 7,
            "pickup_formula": "pickup_multiplier *= 1 + amount",
            "other_tags": "add_amount_to_corresponding_stat",
            "evidence": ["race_passive_stat_dispatch", "haste_cooldown_stat"],
        },
        "unknowns": {
            "exact_semantics_of_byte_116_and_byte_tag_slice": None,
            "native_client_interaction_validation": None,
        },
    }


def extract(path):
    pe = PE(path)  # mandatory exact SHA check before any address is interpreted
    catalogs = pe.catalogs()
    races = [decode_race(pe, RACE_OFFSET + i * RACE_STRIDE, catalogs) for i in range(8)]
    abilities = [decode_ability(pe, ABILITY_OFFSET + i * ABILITY_STRIDE, catalogs) for i in range(8)]
    classes = []
    for i in range(9):
        at = CLASS_OFFSET + i * CLASS_STRIDE
        key = pe.string(at)
        classes.append({**location(pe, at, CLASS_STRIDE), "key": key,
                        "raw_id": pe.data[at + 124], "name": localized(catalogs, f"class.{key}.name")})
    if tuple(row["key"] for row in races) != RACE_KEYS:
        raise ValueError("Race table order changed")
    if tuple(row["key"] for row in abilities) != ABILITY_KEYS:
        raise ValueError("Ability table order changed")
    if tuple(row["raw_id"] for row in classes) != CLASS_IDS:
        raise ValueError("Class ID table changed")
    for race, ability in zip(races, abilities):
        if race["ability_key"] != ability["key"]:
            raise ValueError("Race-to-ability link mismatch")
    return {
        "schema_version": 1,
        "source": {"path": str(path), "sha256": pe.sha, "read_only": True},
        "evidence_levels": ["static_record", "source_text_correlated_with_static_value",
                            "manual_static_instruction_analysis_of_sha_bound_executable", "unknown"],
        "races": races, "abilities": abilities, "classes": classes,
        "race_class_matrix": matrix_audit(pe, classes), "runtime": runtime_audit(pe),
        "interpretation_limits": [
            "Null means unconfirmed; it does not mean disabled or zero.",
            "This is extraction and static analysis, not native UI or gameplay acceptance.",
            "Descriptions are preserved literally even when executable scaling differs.",
            "No generated row changes Myth runtime availability, profiles, or assets.",
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    parser.add_argument("--output", type=Path, default=Path("artifacts/race-contract/original-races.json"))
    parser.add_argument("--disassemble", type=Path, metavar="LLVM_OBJDUMP",
                        help="Optionally export pinned instruction spans with this llvm-objdump executable")
    args = parser.parse_args()
    if args.output.resolve() == args.exe.resolve():
        parser.error("Output must not overwrite the source executable")
    result = extract(args.exe)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if args.disassemble:
        for key, (start, end) in CODE_SPANS.items():
            output = subprocess.check_output([
                str(args.disassemble), "-d", "--x86-asm-syntax=intel", "--no-show-raw-insn",
                f"--start-address={start:#x}", f"--stop-address={end:#x}", str(args.exe),
            ])
            (args.output.parent / f"{key}.txt").write_bytes(output)
    print(json.dumps({"races": len(result["races"]), "abilities": len(result["abilities"]),
                      "source_sha256": result["source"]["sha256"],
                      "matrix_status": result["race_class_matrix"]["status"], "output": str(args.output)}))


if __name__ == "__main__":
    main()
