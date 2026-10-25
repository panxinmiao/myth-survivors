"""Read-only extraction of the pinned client's compiled Elwynn content tables.

The original client and player saves are never written or executed. This is a
version-bound PE data extractor, not a source-code recovery claim.
"""
import os
from pathlib import Path
import argparse
import hashlib
import json
import struct

EXPECTED_SHA = "0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c"


def extract(exe):
    data = exe.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != EXPECTED_SHA:
        raise ValueError(f"Unsupported client SHA256 {digest}; do not reuse offsets after an update")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    optional = pe + 24
    image_base = struct.unpack_from("<Q", data, optional + 24)[0]
    sections = []
    section_table = optional + struct.unpack_from("<H", data, pe + 20)[0]
    for index in range(struct.unpack_from("<H", data, pe + 6)[0]):
        off = section_table + index * 40
        name = data[off:off + 8].rstrip(b"\0").decode("ascii")
        virtual_size, rva, size, raw = struct.unpack_from("<IIII", data, off + 8)
        sections.append((name, rva, raw, size, virtual_size))

    def pointer(va):
        rva = va - image_base
        for _, start, raw, size, _ in sections:
            if start <= rva < start + size:
                return raw + rva - start
        raise ValueError(f"Pointer outside file sections: {va:#x}")

    def string(off):
        ptr, length = struct.unpack_from("<QQ", data, off)
        raw = pointer(ptr)
        return data[raw:raw + length].decode("utf-8")

    def f(off):
        return round(struct.unpack_from("<f", data, off)[0], 6)

    def u(off):
        return struct.unpack_from("<I", data, off)[0]

    zone = 0x6CBF910
    enemy_ptr, enemy_count = struct.unpack_from("<QQ", data, zone + 112)
    boss_ptr, boss_count = struct.unpack_from("<QQ", data, zone + 128)
    enemy_base, boss_base = pointer(enemy_ptr), pointer(boss_ptr)
    assert (enemy_base, enemy_count, boss_base, boss_count) == (0x6CB3D00, 12, 0x6CB4A00, 5)
    catalogs = {}
    for lang, offset in {"en": 0x703BAAE, "zh-CN": 0x728F50D}.items():
        catalogs[lang], _ = json.JSONDecoder().raw_decode(data[offset:].decode("utf-8", errors="replace"))
    enemies = []
    for index in range(enemy_count):
        off = enemy_base + 80 * index
        ident = u(off + 32)
        enemies.append({
            "id": ident, "name": string(off + 16), "name_zh": catalogs["zh-CN"][f"enemy.{ident}"],
            "file_offset": hex(off), "record_size": 80,
            "display_id": u(off + 36), "scale": f(off + 40), "creature_type": u(off + 44),
            "hp": f(off + 48), "damage": f(off + 52), "attack_interval": f(off + 56),
            "speed": f(off + 60), "xp": u(off + 64), "spawn_cost": f(off + 68),
            "first_minute": f(off + 72), "elite": bool(u(off + 76)),
            "ranged": None if u(off) == 0 else {
                "spell_id": u(off + 4), "range": f(off + 8), "cast_time": f(off + 12)
            },
            "raw_hex": data[off:off + 80].hex(),
        })
    bosses = []
    for index in range(boss_count):
        off = boss_base + 104 * index
        ident = u(off + 64)
        spells_ptr, spell_count = struct.unpack_from("<QQ", data, off + 16)
        phases_ptr, phase_count = struct.unpack_from("<QQ", data, off + 48)
        bosses.append({
            "id": ident, "name": string(off), "name_zh": catalogs["zh-CN"][f"boss.{ident}.name"],
            "file_offset": hex(off), "record_size": 104,
            "display_id": u(off + 68), "scale": f(off + 72), "creature_type": u(off + 76),
            "spawn_minutes": f(off + 80), "spawn_seconds": f(off + 80) * 60,
            "hp": f(off + 84), "damage": f(off + 88), "speed": f(off + 92),
            "weapon_display_candidate": u(off + 96), "final_flag": bool(u(off + 100)),
            "yell": string(off + 32), "yell_zh": catalogs["zh-CN"][f"boss.{ident}.yell"],
            "ability_table_offset": hex(pointer(spells_ptr)), "ability_count": spell_count,
            "phase_table_offset": hex(pointer(phases_ptr)) if phase_count else None,
            "phase_count": phase_count, "raw_hex": data[off:off + 104].hex(),
        })
    strings = {key: {lang: catalog.get(key) for lang, catalog in catalogs.items()}
               for key in catalogs["en"]
               if any(term in key.lower() for term in ("boss", "victory", "defeat", "endless", "horde", "density", "minute", "cleared", "run over", "surviv"))}
    def floats(va, count=1):
        return [f(pointer(va) + i * 4) for i in range(count)]

    # movabs rax,0x0064006400640064 in the default profile constructor.
    # The immediate is extracted; its path into Game fields is a manual xref.
    default_difficulty_off = pointer(0x145837B95)
    assert data[default_difficulty_off:default_difficulty_off + 2] == b"\x48\xb8"
    default_difficulty = dict(zip(
        ("density_percent", "hp_percent", "damage_percent", "speed_percent"),
        struct.unpack_from("<4H", data, default_difficulty_off + 2)))
    assert list(default_difficulty.values()) == [100, 100, 100, 100]

    # These formulas are a manual interpretation of the saved LLVM disassembly,
    # not executable source recovered from the binary. Their constants below are
    # re-read from the exact pinned PE on each extraction.
    upgrade_tables = {
        "damage": floats(0x14700CF08, 5),
        "cooldown": floats(0x14700CF38, 5),
        "targets": [u(pointer(0x14700CF68) + i * 4) for i in range(5)],
        "area": floats(0x14700CF98, 5),
        "duration": floats(0x14700CFC8, 5),
    }
    assert upgrade_tables["damage"] == [0.18, 0.25, 0.34, 0.46, 0.65]
    assert floats(0x14732F310, 4) == [0.0, 0.0, 2.0, 1.0]
    assert floats(0x145F6DB00)[0] == 50.0
    assert floats(0x145EDFFC0)[0] == 6.0
    assert floats(0x145EF0790)[0] == 0.12
    logic = {
        "scope": "Single player, Elwynn, normal run, default 100% modifiers; co-op, talents and endless are outside these formulas",
        "default_difficulty": {
            **default_difficulty,
            "source": "Default profile constructor instruction immediate, not player save data",
            "packed_immediate_va": "0x145837b97",
            "field_path": "Profile+0x30 -> Menu+0x1198 -> pending run Menu+0x1520 -> RunConfig+0x118 -> Game+0x2c8 (density), +0x2ca (HP), +0x2cc (damage), +0x2ce (speed)",
            "constructor": "0x145837b95 loads four u16 values 100; 0x145837b9f writes Profile+0x30. The constructor also creates Hero / elwynn default strings.",
            "parser_fallback": "0x145829d98 also uses the packed four-100 immediate when parsing does not yield four values",
            "boss_hp_note": "The 5.75 boss HP factor at 0x14594bfd9 is separate from HP-percent/100 and applies on the ordinary single-player path",
            "evidence_va": ["0x145837b95", "0x145837b9f", "0x145829d98", "0x14588cb03", "0x14588cb68", "0x1458851f4", "0x1458853cf", "0x14588e7e0", "0x14588e8ef", "0x1459179a6", "0x1459179b3", "0x14594e047", "0x14594e2c5", "0x14594e2cc", "0x14594e2da", "0x14594be65", "0x14594bfd9"],
            "evidence_files": ["profile-default-disassembly.txt", "difficulty-parser-disassembly.txt", "menu-profile-disassembly.txt", "menu-run-config-disassembly.txt", "run-config-disassembly.txt", "run-init-disassembly.txt", "enemy-spawn-disassembly.txt", "boss-spawn-disassembly.txt"],
        },
        "method": "Formula and control-flow semantics are manually interpreted from saved LLVM disassembly. The extractor re-reads tables/constants and validates the pinned executable; it does not automatically recover functions or original source code.",
        "spawn": {
            "minutes": "elapsed_seconds / 60",
            "ordinary_eligibility": "not elite and minutes >= first_minute",
            "ordinary_weight": "min(1 + 0.5 * max(minutes - first_minute, 0), 4) / spawn_cost",
            "budget_rate": "(0.9 + 0.32*m + 0.025*m*m) * 0.6 * density_factor * boss_factor * kill_activity_multiplier",
            "boss_factor": {"no_active_boss": 1, "active_regular_boss": 0.45, "active_final_boss": 0.30},
            "kill_activity": "on non-elite kill: activity += spawn_cost; each update: activity *= exp(-dt/12)",
            "kill_activity_multiplier": "clamp((activity/12*1.25)/max(base_rate_before_activity,0.001),1,3)",
            "budget_accounting": "budget += dt*rate; only while budget>=1 and fewer than 8 successful spawns this update: draw weighted enemy afresh; if chosen cost>budget, exit immediately with budget unchanged; otherwise attempt spawn and spend cost only on success",
            "budget_unaffordable_candidate": "No negative budget and no saved pending candidate. The selected index is local and discarded when the loop exits. No weighted-selection RNG is consumed while budget<1.",
            "budget_affordability_evidence": "0x14595f75f/763 checks budget>=1; 0x14595f78f calls selector; 0x14595f7aa loads definition+0x44 cost; 0x14595f7b1 compares cost to budget and 0x14595f7b8 ja exits; 0x14595f7e1 subtracts only after successful spawn. Selector 0x14594b6e0..0x14594b8ab returns an index and updates RNG, with no pending-candidate storage.",
            "budget_frequency_note": "At a small update dt, repeated draws when budget is near 1 can favor cheap enemies in the budget path. This observation does not authorize altering the original branch; minimum-density, horde and elite sources must be assessed separately. Original update cadence and complete horde geometry are not established here.",
            "budget_failure": "if the spawn helper fails: budget=min(current_budget, selected_enemy_spawn_cost), then leave the budget loop; no fixed 32 cap in this original path",
            "ordinary_and_elite_spawn_alive_cap": "clamp(trunc(50*density_factor),50,120); count ALL living actors, including bosses and elites; this guard is in ordinary/elite spawn helper, not scheduled-boss spawn helper",
            "alive_cap_base": floats(0x145F6DB00)[0],
            "alive_cap_min": 50,
            "alive_cap_max": 120,
            "minimum_ordinary_alive": "floor(min((4+1.6*m)*density_factor*boss_factor,36*density_factor))",
            "minimum_count_scope": "Only living ordinary non-elite actors with an ordinary-definition pointer; excludes bosses and elites",
            "minimum_catchup_limit_per_update": "3*ceil(density_factor)",
            "elite_first_seconds": floats(0x14732F300)[0],
            "elite_interval_seconds": "max(55-2.5*m,25)",
            "elite_selection": "uniform among elite entries with m >= first_minute; reschedule even when eligible set is empty",
            "horde_first_seconds": 60,
            "horde_interval_seconds": "max(60-1.5*m,35)",
            "horde_patterns": "four patterns, exclude last pattern; geometry and burst-size formulas not fully recovered",
            "boss_schedule": "ordered table; if m >= next.spawn_minutes, spawn and advance next index; no previous-boss death requirement",
            "rune_first_seconds": floats(0x14732F300, 2)[1],
            "rune_interval_seconds": 45,
            "cache_first_seconds": 60,
            "cache_interval_seconds": 70,
            "evidence_va": ["0x14595f120", "0x1459d65f0", "0x1459cc180", "0x1459cc360", "0x145917fbf", "0x145917ff5", "0x1459509f6", "0x14594df7d", "0x14594e047", "0x14594e17c", "0x14595f6de", "0x14595f7f9", "0x14595f97f"],
            "evidence_files": ["spawn-disassembly.txt", "spawn-annotated.txt", "spawn-selection-disassembly.txt", "enemy-spawn-disassembly.txt", "run-init-disassembly.txt"],
        },
        "combat_scaling": {
            "z": "zone_hp_multiplier * run_hp_multiplier",
            "run_hp_multiplier_default": floats(0x14732F310, 4)[3],
            "ordinary_hp": "base_hp * 4.95 * (1+.10*m+.036*m*m+.00704*m*m*m) * z * hp_difficulty_factor",
            "elite_hp": "base_hp * 4.80 * (1+.10*m+.036*m*m+.00594*m*m*m) * z * hp_difficulty_factor",
            "ordinary_damage": "base_damage * 1.25 * (1+.07*m+.015*m*m+.0002*m*m*m) * sqrt(z) * damage_difficulty_factor",
            "elite_damage": "base_damage * (1+.07*m+.015*m*m+.0002*m*m*m) * sqrt(z) * damage_difficulty_factor",
            "ordinary_and_elite_speed": "base_speed * 1.05 * speed_difficulty_factor",
            "ordinary_and_elite_attack_interval": "content attack_interval; initial attack delay is half interval",
            "ordinary_and_elite_melee_reach": "1.2*scale+2.2",
            "boss_hp": "base_hp * 5.75 * z * hp_difficulty_factor",
            "boss_damage": "base_damage * sqrt(z) * damage_difficulty_factor",
            "boss_speed": "base_speed * speed_difficulty_factor",
            "boss_attack_interval_seconds": 2,
            "boss_initial_attack_delay_seconds": 1,
            "boss_melee_reach": "min(1.5*scale+3.5,9)",
            "scale_semantics": "direct OBJECT_FIELD_SCALE_X; bounding radius=.5*scale and combat reach=1.5*scale in packet; do not multiply DBC scale a second time",
            "evidence_va": ["0x14594e268", "0x145985db0", "0x145985e00", "0x14594bc00", "0x14594d1a5", "0x14591839c"],
        },
        "drops": {
            "ordinary_xp": "stochastic_round(base_xp * 1.65 / density_factor)",
            "elite_xp": "base_xp",
            "boss_xp": "60 + 20 * bosses_killed_including_this_one",
            "boss_gold": "40 + 20 * bosses_killed_including_this_one",
            "xp_drop_multiplier": floats(0x14732F560)[0],
            "evidence_va": ["0x1459509b3", "0x145950a3e", "0x1459506a8", "0x1459507b3"],
            "scope_note": "These are pickup payloads, before racial/talent multipliers when collected",
        },
        "xp_pickups": {
            "unpulled_limit": 45,
            "merge": "When at least 45 unpulled XP pickups exist, add new payload to the unpulled XP pickup nearest to the new drop position; preserve that pickup's position and creation time. Pulled pickups and non-XP pickup kinds are excluded from the count and merge candidates.",
            "base_magnet_radius": floats(0x145F0F9BC)[0],
            "human_magnet_note": "Human race effects are tag8:+.10 XP and tag9:+.20; neither changes the base pickup radius. Equipment/talents may modify Game+0x4a8.",
            "auto_pull_after_seconds": floats(0x145EDFFC0)[0],
            "auto_pull_condition": "age>6 seconds and GUID not in the helper's reservation list; this bypasses magnet distance. The list is built from Game+0x968 records of kind1 with matching pickup GUID and starts empty for the single-player run. Full multiplayer reservation semantics are not claimed.",
            "near_pull_speed": floats(0x145F23884)[0],
            "automatic_pull_speed": floats(0x145FABC1C)[0],
            "minimum_pull_duration_seconds": floats(0x145EF0790)[0],
            "arrival": "At pull start, arrival=now+max(distance/(automatic?32:24),.12); once now>=arrival, grant the payload without another player-distance test",
            "xp_received_single_player": "max(roundf(payload*hero_xp_multiplier),1); Human without other modifiers has hero_xp_multiplier=1.1",
            "evidence_va": ["0x1459544f3", "0x1459545d0", "0x145954c17", "0x1459548e2", "0x14590d449", "0x14590dad8", "0x14595db51", "0x14595dc20", "0x14595dcd3", "0x14595dce3", "0x14595dd03", "0x14595e078", "0x14595e610", "0x1459cf4b0"],
            "evidence_files": ["enemy-update-disassembly.txt", "player-stats-disassembly.txt", "run-init-disassembly.txt", "pickup-reserved-disassembly.txt"],
        },
        "player_growth": {
            "mage_base_hp": f(pointer(0x146CC33B8) + 128),
            "hp_per_level": floats(0x145F0F9BC)[0],
            "damage_per_level": floats(0x145F04450)[0],
            "base_regen_per_second": floats(0x145EF4140)[0],
            "regen_per_level": floats(0x145EE0108)[0],
            "xp_needed": "roundf(5 + 4*(level-1) + .35*(level-1)^2)",
            "max_level": 99,
            "levelup_heal": "20% of new max_hp",
            "evidence_va": ["0x14590d389", "0x14590d545", "0x14590d5bf", "0x14591db30", "0x14591e0d0"],
            "scope_note": "Base growth before race, equipment, talents, curses and other modifiers. Human race does not change base HP growth.",
        },
        "spell_upgrades": {
            "rarities": {str(q): {lang: catalog.get(f"rarity.{q}") for lang, catalog in catalogs.items()} for q in range(6)},
            "rarity_semantics": "Normal cards q=0..4; q=5 is PvP, not an extra normal rarity",
            "trait_tags": {"0": "damage", "1": "cooldown", "2": "targets", "3": "area", "4": "duration"},
            "tables": upgrade_tables,
            "initial_state": {"rank": 1, "damage_multiplier": 1, "cooldown_multiplier": 1, "bonus_targets": 0, "area_multiplier": 1, "duration_multiplier": 1, "trait_counts": [0, 0, 0, 0, 0]},
            "damage": "damage_mult *= 1 + damage_table[q]/(1+.5*prior_damage_trait_count)",
            "cooldown": "cooldown_mult -= max((cooldown_mult-.2)/.8,0)*cooldown_table[q]",
            "targets": "bonus_targets += min(target_table[q],max(12-bonus_targets,0)); some special non-mage skills use smaller caps",
            "area": "area_mult += max((5-area_mult)*.25,0)*area_table[q]",
            "duration": "duration_mult += max((6-duration_mult)/5,0)*duration_table[q]",
            "rank_and_auto_damage": "For EACH trait: rank+=1, apply selected trait, increment its trait counter, damage_mult *= 1 + .04/(1+.125*max(rank-2,0))",
            "rank_storage": "u32; no rank-8 cap in the selection-commit path",
            "new_spell_rarity": "q0 unchanged; q>=1 multiply damage by 1+damage_table[q-1] for damaging spells (other spell types may receive cooldown bonus)",
            "trait_selection": "filter definition's byte-array categories for applicability and useful delta; uniform shuffle; take one trait for q0..3 or two for q4",
            "runtime_radius": "r=base_radius*area_mult*talent_area_mult*hero_area_mult; if r>70: r=70+10*log1p((r-70)/10)",
            "runtime_damage": "base_damage*1.4*damage_mult*talent_damage_mult*hero_damage_mult*kind_factor; plus optional talent max-HP contribution before hero_damage_mult",
            "runtime_kind_factors_2_through_8": floats(0x1473328D0, 7),
            "runtime_kind_factor_default": 1,
            "runtime_duration": "base_duration*1.4*duration_mult*talent_duration_mult",
            "runtime_cooldown": "base_cooldown*1.4*cooldown_mult*talent_cooldown_mult*hero_cooldown_mult (before minimum cooldown limits)",
            "ground_aoe_ticks": "max(roundf(effective_duration/max(base_duration,.01)*max(base_ticks,1)),1)",
            "ground_aoe_tick_damage": "runtime_damage/max(base_ticks,1); divide by base ticks, NOT effective ticks",
            "ground_aoe_interval": "effective_duration/effective_ticks; first tick=cast_time+.25; expire=cast_time+effective_duration+.30",
            "ground_aoe_base_examples": {
                "flamestrike": {"duration": 8.4, "ticks": 4, "interval": 2.1, "tick_damage": 12.39},
                "blizzard": {"duration": 9.8, "ticks": 10, "interval": 0.98, "tick_damage": 6.09},
            },
            "fire_blast_targets": "Cast kind1: uniformly shuffle the in-range candidates, then emit requested_target_count targets by cycling candidate[i % candidate_count]. A single remaining candidate can therefore receive multiple hits. This does not apply to kind0 Fireball/Frostbolt, which use nearest candidates truncated to min(requested,count).",
            "fire_blast_hit_interval_seconds": floats(0x145EF0790)[0],
            "fire_blast_hit_timing": "Hit i is dispatched with delay i*.12 seconds, beginning with i=0",
            "fire_blast_evidence_va": ["0x145932811", "0x145932836", "0x1458a8f80", "0x14593460f", "0x145934631", "0x1459d7170", "0x1459d71a7", "0x1459346fd", "0x1459348a8", "0x145934391"],
            "fire_blast_evidence_files": ["spell-cast-disassembly.txt", "spell-repeat-targets-disassembly.txt", "spell-shuffle-targets-disassembly.txt"],
            "evidence_va": ["0x14597e730", "0x14597ec0b", "0x14597f083", "0x14597f040", "0x145854230", "0x1459978d0", "0x145979ba1", "0x145979c40", "0x145807350", "0x1458297be", "0x145931a5d", "0x14593255d", "0x145934062", "0x14593413d"],
        },
        "victory": {
            "condition": "A dead boss with final_flag=true sets final_boss_killed; when Playing and not Endless, that flag changes phase to Victory",
            "does_not_require": ["all earlier bosses dead", "all ordinary enemies dead", "an independent elapsed >= 960 check"],
            "clock": "elapsed += dt while Playing, with no 960-second clamp; final boss first spawns at 960, then combat and ordinary spawns continue until its death",
            "evidence_va": ["0x14595094f", "0x145950976", "0x1459202c0", "0x1459202fe", "0x145919336", "0x14591933e"],
            "literal_victory_va": "0x14732f7c9",
        },
    }
    return {
        "source": str(exe), "sha256": digest, "read_only": True,
        "version_guard": "Exact SHA256 required; pointer and table-length assertions required",
        "image_base": hex(image_base), "content_source_path": r"crates\wenilla-rogue\src\content.rs",
        "zone": {"key": string(zone), "name": string(zone + 16), "subtitle": string(zone + 32),
                 "file_offset": hex(zone), "enemy_count": enemy_count, "boss_count": boss_count,
                 "spawn_xyz": [f(zone + 192), f(zone + 196), f(zone + 200)],
                 "radius": f(zone + 208), "hp_multiplier": f(zone + 216), "late_hp_factor": f(zone + 220)},
        "enemies": enemies, "bosses": bosses, "strings": strings, "logic": logic,
        "interpretation": {
            "direct": "Record bytes, names/IDs, source pointers, count, times, all numerical fields are extracted from original PE .rdata, not community source",
            "field_semantics": "HP, damage, speed, attack interval, XP, spawn cost, introduction time, scaling and final flag cross-checked against machine code; see evidence VA and disassembly",
            "logic_semantics": "The formulas and branch descriptions in logic are manual machine-code interpretations carried forward by this extractor, not automatically decompiled functions",
            "important_correction": "Enemy +68 is spawn_cost, not gold. Earlier draft JSON used the wrong label gold; corrected after budget-consumption xref.",
            "not_yet_recovered": ["boss ability and phase enum semantics", "horde geometry and burst-size details", "full talent/equipment/curse interactions", "card rarity probability distribution", "complete per-skill casting implementation"],
        },
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--out", type=Path, default=Path(__file__).resolve().parents[1] / "artifacts/encounter-restoration/original-encounter.json")
    args = parser.parse_args()
    result = extract(args.exe)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"out": str(args.out), "sha256": result["sha256"], "enemies": len(result["enemies"]), "bosses": len(result["bosses"])}))


if __name__ == "__main__":
    main()
