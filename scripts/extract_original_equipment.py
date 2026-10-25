"""Read-only, SHA-bound extraction of the installed client's equipment content.

No original process is started and no save/profile is read or written.
"""
import os
from pathlib import Path
import argparse
import hashlib
import json
import struct

EXPECTED_SHA = "0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c"
EFFECTS = ["damage", "cooldown_haste", "max_health", "crit_chance", "crit_damage",
           "reduction_and_health", "health_and_reduction", "regeneration", "area",
           "double_cast", "movement_speed", "pickup_range", "experience", "gold",
           "luck", "heal_on_kill", "revivals", "buff_strength", "lifesteal", "dot_haste"]


class PE:
    def __init__(self, path):
        self.data = path.read_bytes()
        self.sha = hashlib.sha256(self.data).hexdigest()
        if self.sha != EXPECTED_SHA:
            raise ValueError(f"Unsupported executable SHA256: {self.sha}")
        header = struct.unpack_from("<I", self.data, 0x3C)[0]
        optional = header + 24
        self.base = struct.unpack_from("<Q", self.data, optional + 24)[0]
        table = optional + struct.unpack_from("<H", self.data, header + 20)[0]
        self.sections = []
        for i in range(struct.unpack_from("<H", self.data, header + 6)[0]):
            off = table + 40 * i
            size_v, rva, size, raw = struct.unpack_from("<IIII", self.data, off + 8)
            self.sections.append((rva, raw, size, size_v))

    def ptr(self, va):
        for start, raw, size, _ in self.sections:
            if start <= va - self.base < start + size:
                return raw + va - self.base - start
        raise ValueError(hex(va))

    def va(self, offset):
        for start, raw, size, _ in self.sections:
            if raw <= offset < raw + size:
                return self.base + start + offset - raw
        raise ValueError(hex(offset))

    def u32(self, off):
        return struct.unpack_from("<I", self.data, off)[0]

    def u64(self, off):
        return struct.unpack_from("<Q", self.data, off)[0]

    def f32(self, off):
        return round(struct.unpack_from("<f", self.data, off)[0], 7)

    def string(self, off):
        start, size = self.u64(off), self.u64(off + 8)
        if size > 4096:
            raise ValueError("not a string")
        start = self.ptr(start)
        return self.data[start:start+size].decode("utf8")

    def catalogs(self):
        return {lang: json.JSONDecoder().raw_decode(self.data[off:].decode("utf8", errors="replace"))[0]
                for lang, off in {"en": 0x703BAAE, "zh-CN": 0x728F50D}.items()}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument("--output", type=Path, default=Path("artifacts/content-restoration/original-equipment.json"))
    parser.add_argument("--probe", action="store_true")
    args = parser.parse_args()
    pe = PE(args.exe)
    catalogs = pe.catalogs()
    strings = {k: {lang: catalog.get(k) for lang, catalog in catalogs.items()}
               for k in catalogs["en"] if any(word in k.lower() for word in
               ("equipment", "equip", "gear", "chest", "cache", "loot", "trinket", "slot", "item."))}
    if args.probe:
        print(json.dumps(strings, ensure_ascii=False, indent=2))
        return
    jewelry = []
    for i in range(23):
        off = 0x7004290 + i * 72
        key = pe.string(off)
        effect = pe.data[off + 68]
        jewelry.append({"index": i, "file_offset": hex(off), "va": hex(pe.va(off)),
                        "key": key, "name_en": pe.string(off + 16),
                        "name_zh": catalogs["zh-CN"].get("jewel." + key),
                        "icon": pe.string(off + 32), "description_template": pe.string(off + 48),
                        "base_value": pe.f32(off + 64), "effect_tag": effect,
                        "effect": EFFECTS[effect], "kind": ["ring", "trinket"][pe.data[off + 69]]})
    assert jewelry[0]["key"] == "accuria" and jewelry[-1]["key"] == "star_of_mystaria"
    amulets = []
    for i in range(16):
        off = 0x70054F0 + i * 80
        effects = pe.ptr(pe.u64(off + 48))
        key = pe.string(off)
        rows = []
        for j in range(pe.u64(off + 56)):
            e = effects + j * 64
            row = {"file_offset": hex(e), "tag": pe.u32(e),
                   "raw_u32": [pe.u32(e + k * 4) for k in range(16)]}
            if row["tag"] == 36:
                row.update({"kind": "stat_modifier", "value": pe.f32(e + 4), "stat_tag": pe.u32(e + 8)})
            rows.append(row)
        amulets.append({"index": i, "file_offset": hex(off), "key": key,
                        "name_en": pe.string(off + 16), "name_zh": catalogs["zh-CN"].get("amulet." + key),
                        "icon": pe.string(off + 32), "category_raw": pe.u64(off + 64),
                        "tier_raw": pe.u64(off + 72), "effects": rows})
    scales = [pe.f32(pe.ptr(0x146CCCA50) + i * 4) for i in range(5)]
    assert scales == [1.0, 1.4, 1.8, 2.4000001, 3.2]
    mage_class = pe.ptr(pe.u64(pe.ptr(0x14703C2A0) + 7 * 8))
    assert mage_class == 0x70384B8
    staff = pe.ptr(pe.u64(mage_class + 0x78))
    slots = list(pe.data[pe.ptr(0x147039CD4):pe.ptr(0x147039CD4)+8]) + [15]
    bases = [(0x147039CDC, 2),(0x147039CEC,2),(0x147039CFC,2),(0x147039D0C,2),
             (0x147039D1C,2),(0x147039D2C,1),(0x147039D34,1),(0x147039D3C,3),
             (pe.u64(staff+0x58),pe.u64(staff+0x60))]
    gear = []
    for slot, (stats, count) in enumerate(bases):
        stat = pe.ptr(stats)
        affix = pe.ptr(0x147039D54) + (slot % 8)*16
        for quality in range(5):
            gear.append({"id":108000+slot*100+quality*10,"class_id":8,"slot_index":slot,
                         "inventory_slot":slots[slot],"quality":quality,
                         "name_zh":catalogs["zh-CN"].get(f"set.mage.{quality}") if slot<8 else catalogs["zh-CN"].get(f"weapon.mage.0.{quality}"),
                         "name_en":pe.string(mage_class+quality*24) if slot<8 else pe.string(staff+8+quality*16),
                         "display_id":pe.u32(mage_class+0x88+(quality*8+slot)*4) if slot<8 else pe.u32(staff+0x78+quality*4),
                         "base_stats":[{"tag":pe.u32(stat+j*8),"value":pe.f32(stat+j*8+4)}for j in range(count)],
                         "affix_stats":[{"tag":pe.u32(affix+j*8),"value":pe.f32(affix+j*8+4)}for j in range(2)] if quality else [],
                         "base_scale":pe.f32(pe.ptr(0x14733B43C)+quality*4)*.7,
                         "affix_scale":pe.f32(pe.ptr(0x14733B4A8)+quality*4)*.7,
                         "legendary_extra":({"tag":12,"value":0.042}if slot<8 else {"tag":11,"value":1})if quality==4 else None})
    result = {"source_sha256": pe.sha, "source": str(args.exe),
              "read_only": True, "jewelry": jewelry, "amulets": amulets,
              "mage_permanent_gear":gear,
              "rules": {
                  "ring_slots": 2, "trinket_slots": 2, "amulet_slots": 1,
                  "quality_scales": scales, "new_item_multiplier": 1.5,
                  "rank_diminishing": 0.08, "health_integration_steps": 16,
                  "revival_capacity": 2, "double_cast_capacity": 0.6,
                  "offer_existing_weight": 2.0, "offer_new_weight": 0.5,
                  "quality_weights":"x=1+luck+min(level*.01,.3)+source_bonus; [60,25*x,10*x*x,4*x*x*x,x*x*x*x]",
                  "cache_first_seconds":60,"cache_interval_seconds":70,"cache_timed_cap":3,
                  "cache_timed_cap_count":"Counts every existing kind-2 paid-cache pickup, including elite drops; this gate applies only to timed spawning. VA 0x14596183c..0x145961964; elite kind2 VA 0x145950cad.",
                  "cache_cost":20,"cache_next_cost":"trunc(cost*1.3+5)","cache_purchase_radius":3,
                  "cache_spawn_radius":[18,50],"cache_spawn_attempts":12,
                  "gold_normal_chance":".165/(density/100)","gold_normal_amount":[2,3,4],
                  "gold_elite_amount":15,"elite_reward":"purchased cache",
                  "jewelry_dot_eligibility":"Only source spell kind 6 (target DoT), VA 0x14597c580; none of the thirteen restored Mage spells qualifies.",
                  "derived_damage_reduction_cap":0.6,"derived_movement_multiplier_cap":2.2,
                  "soulstone_revival":"Consume charge, restore .5*maxHP; noncritical 200*globalDamage pulse at distance^2<144, spell15237; no Soulstone invulnerability. VA 0x145909cc3..0x145909ef9, range helper 0x1459cf8c0.",
                  "elwynn_boss_gear_ids":[108000,108100,108200,108300,108800],
                  "elwynn_boss_gear_probability":0.6,
                  "permanent_drop_meta_bonus":".05*keen rank; distinct from jewelry luck. New Myth profile has no keen upgrade.",
                  "boss_loot_table":"0x1458ce450; death rolls at 0x14594b8f0",
                  "gear_persistence":"AppUpdate 0x14587aeb2..0x14587af35 drains drops every frame; 0x145872850 deduplicates and grants to profile, then saves. No win/loss gate and no auto-equip.",
                  "gear_generator":"0x1458d01d5..0x1458d0f39", "gear_base_scaling":"0x1459df660",
                  "gear_affix_scaling":"0x1459dfae0", "gear_stat_application":"0x14590d57f..0x14590d7da",
                  "source_functions": {"offer": "0x14597c67d..0x14597ceff",
                    "increment": "0x14583be70..0x14583c4e5", "commit": "0x14597e730..0x14598081a",
                    "derived_stats": "0x14590dd40..0x14590df40"},
                  "status": "Jewelry formulas, slots, and normal Mage permanent gear restored. Amulet records are extracted only; their non-stat behavior and loot-pool participation remain outside the implementation."},
              "strings": strings}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
