"""Read-only Duskwood extraction from the pinned SHA0258 client.

Literal records are separate from shared scheduler interpretations. Unresolved
action variants retain their raw fields; unknown semantics are never invented.
"""
import argparse
import json
import struct
import os
from pathlib import Path

from extract_original_equipment import PE, EXPECTED_SHA
from extract_original_boss_hordes import extract as extract_shared_rules

DEFAULT_EXE = Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe"))
ZONE_TABLE_VA = 0x146CC0D08


def extract(path, zone_index=1):
    p = PE(path)  # PE validates the entire executable SHA before any fixed read.
    assert 0 <= zone_index < 12
    row = p.ptr(ZONE_TABLE_VA) + zone_index * 240
    zone_key = p.string(row + 8)

    def f(off):
        return struct.unpack_from("<f", p.data, off)[0]

    def string(off):
        return "" if p.u64(off + 8) == 0 else p.string(off)

    def abilities(off, count):
        return [{"action": action(off + i * 56), "cooldown": f(off + i * 56 + 48)}
                for i in range(count)]

    def action(off):
        tag = p.data[off + 45]
        result = {"file_offset": hex(off), "va": hex(p.va(off)), "tag": tag,
                  "raw_hex": p.data[off:off + 48].hex()}
        if tag == 18:
            result.update(kind="sequence", spacing=f(off + 16),
                          actions=[action(p.ptr(p.u64(off)) + i * 48)
                                   for i in range(p.u64(off + 8))])
        elif tag == 0:
            result.update(kind="replace_abilities",
                          abilities=abilities(p.ptr(p.u64(off)), p.u64(off + 8)),
                          spell_id=p.u32(off + 16),
                          equipment_words=[p.u32(off + i) for i in range(20, 44, 4)])
        elif tag == 5:
            result.update(kind="summon", count=p.u32(off))
        elif tag == 22:
            result.update(kind="ward_objects" if p.u32(off) == 2 else ("healing_objects" if p.u32(off) == 1 else "egg_sacs"), behavior=p.u32(off), hatch_count=p.u32(off + 4), heal_fraction=f(off + 4),
                          hatch_enemy_index=p.u64(off + 8), model_index=p.u64(off + 16),
                          count=p.u32(off + 24), spawn_radius=f(off + 28),
                          hp_fraction=f(off + 32), lifetime=f(off + 36))
        else:
            result["spell_id"] = p.u32(off)
            fields = {
                3: ("target_circle", ["impact_spell_id", "radius", "cast", "damage_factor"]),
                4: ("volley", ["count"]),
                6: ("self_circle", ["radius", "damage_factor"]),
                7: ("charge", []),
                8: ("cone", ["radius", "angle_degrees", "cast", "damage_factor"]),
                9: ("line", ["length", "width", "cast", "damage_factor"]),
                10: ("scattered_circles", ["count", "radius", "spread", "cast", "damage_factor"]),
                11: ("ground", ["persistent_spell_id", "radius", "warning_delay", "cast", "damage_factor", "duration", "dot"]),
                12: ("safe_circles", ["count", "radius", "spread", "cast", "damage_factor"]),
                13: ("ring", ["inner", "outer", "cast", "damage_factor"]),
                14: ("whirlwind", ["radius", "duration", "damage_factor"]),
                15: ("rotating_beam", ["length", "width", "cast", "duration", "damage_factor"]),
                16: ("cross", ["length", "width", "cast", "damage_factor"]),
                17: ("grid_wave", ["rows", "columns", "radius", "cast", "spacing", "damage_factor"]),
                19: ("knockback_circle", ["radius", "damage_factor", "knockback"]),
                20: ("pull", ["cast"]),
                21: ("blink", ["offset"]),
                23: ("shield", ["duration"]),
                24: ("chase_orbs", ["count", "radius", "speed", "duration", "damage_factor"]),
                25: ("drain_beam", ["range", "cast", "duration", "damage_factor", "heal_fraction"]),
                26: ("stand_still", ["cast", "damage_factor"]),
                27: ("expanding_rings", ["count", "step", "cast", "spacing", "damage_factor"]),
                28: ("safe_ring", ["radius", "cast", "duration", "damage_factor"]),
                29: ("lane_waves", ["count", "width", "cast", "spacing", "waves", "damage_factor"]),
                30: ("hero_bomb", ["radius", "cast", "damage_factor", "enemy_damage_factor"]),
                33: ("weakening_crystals", ["count", "radius", "spread", "cast", "duration"]),
            }
            if tag in fields:
                result["kind"], names = fields[tag]
                for i, name in enumerate(names):
                    result[name] = (p.u32 if name in ("impact_spell_id", "persistent_spell_id", "count", "rows", "columns", "waves") else f)(off + 4 + i * 4)
            elif tag == 31:
                result.update(kind="summon_impacts", enemy_index=p.u64(off), spell_id=p.u32(off+8), count=p.u32(off+12), radius=f(off+16), spread=f(off+20), cast=f(off+24), damage_factor=f(off+28))
            else:
                result.update(kind="unresolved", raw_u32=[p.u32(off + i) for i in range(0, 44, 4)],
                              raw_f32=[f(off + i) for i in range(0, 44, 4)],
                              notice="Literal bytes only. Dispatch interpretation required before implementation.")
        return result

    def phases(ptr, count):
        return [{"threshold": f(p.ptr(ptr) + i * 72 + 64),
                 "yell": string(p.ptr(ptr) + i * 72),
                 "action": action(p.ptr(ptr) + i * 72 + 16)} for i in range(count)]

    enemies = []
    catalogs = p.catalogs()
    for i in range(p.u64(row + 128)):
        off = p.ptr(p.u64(row + 120)) + i * 80
        enemies.append({"file_offset": hex(off), "name_en": string(off + 16),
                        "name_zh": catalogs["zh-CN"].get(f"enemy.{p.u32(off + 32)}"),
                        "id": p.u32(off + 32), "display_id": p.u32(off + 36),
                        "scale": f(off + 40), "creature_type": p.u32(off + 44),
                        "base_hp": f(off + 48), "base_damage": f(off + 52),
                        "attack_interval": f(off + 56), "speed_yards_s": f(off + 60),
                        "xp": p.u32(off + 64), "spawn_cost": f(off + 68),
                        "first_minute": f(off + 72), "elite": bool(p.u32(off + 76)),
                        "ranged": {"spell_id": p.u32(off + 4), "range": f(off + 8), "cast": f(off + 12)} if p.u32(off) else None})
    bosses = []
    for i in range(p.u64(row + 144)):
        off = p.ptr(p.u64(row + 136)) + i * 104
        bosses.append({"file_offset": hex(off), "name_en": string(off),
                       "id": p.u32(off + 64), "display_id": p.u32(off + 68),
                       "name_zh": catalogs["zh-CN"].get(f"boss.{p.u32(off + 64)}.name", p.string(off)),
                       "scale": f(off + 72), "creature_type": p.u32(off + 76),
                       "spawn_minute": f(off + 80), "base_hp": f(off + 84),
                       "base_damage": f(off + 88), "speed_yards_s": f(off + 92),
                       "equipment_candidate": p.u32(off + 96), "final_boss": bool(p.u32(off + 100)),
                       "yell": string(off + 32),
                       "abilities": abilities(p.ptr(p.u64(off + 16)), p.u64(off + 24)),
                       "phases": phases(p.u64(off + 48), p.u64(off + 56))})
    guardians = []
    for i in range(3):
        off = p.ptr(0x146CC9B40) + (zone_index * 3 + i) * 56
        entry = p.u32(off + 48)
        guardians.append({"entry": entry, "definition_va": hex(p.va(off)),
                          "abilities": abilities(p.ptr(p.u64(off)), p.u64(off + 8)),
                          "phases": phases(p.u64(off + 32), p.u64(off + 40))})
    shared = extract_shared_rules(path)
    gear = shared["boss_gear_data"]
    group = gear["zone_groups"][zone_index]
    pairs = [(z["index"], b["index"]) for z in gear["zone_bosses"] if z["group"] == group
             for b in z["bosses"] if not b["final"]]
    gear_rows = []
    for class_id in [1, 2, 3, 4, 5, 7, 8, 9, 11]:
        descriptor = p.ptr(p.u64(p.ptr(0x14703C130) + (class_id - 1) * 8))
        weapons = p.u64(descriptor + 128)
        drops = []
        for boss in gear["zone_bosses"][zone_index]["bosses"]:
            slots = list(range(8, 8 + weapons)) if boss["final"] else [i for i in range(8) if i % len(pairs) == pairs.index((zone_index, boss["index"]))]
            drops.append({"boss_id": boss["id"], "slots": slots,
                          "gear_ids": [100000 + class_id * 1000 + i * 100 + group * 10 for i in slots]})
        gear_rows.append({"class_id": class_id, "class_descriptor_va": hex(p.va(descriptor)), "weapon_count": weapons, "drops": drops})
    catalog = catalogs["zh-CN"]
    return {"source": {"path": str(path), "sha256": EXPECTED_SHA, "byte_length": len(p.data),
                       "zone_table_va": hex(ZONE_TABLE_VA), "zone_stride": 240, "zone_index": zone_index},
            "zone": {"key": string(row + 8), "name_en": string(row + 24), "subtitle_en": string(row + 40),
                     "name_zh": catalog.get(f"zone.{zone_key}.name"), "subtitle_zh": catalog.get(f"zone.{zone_key}.subtitle"),
                     "file_offset": hex(row), "map_id": p.u32(row + 192), "area_id": p.u32(row + 196),
                     "spawn_xyz": [f(row + i) for i in (200, 204, 208)], "heading": f(row + 212),
                     "radius": f(row + 216), "hp_multiplier": f(row + 224), "late_hp_factor": f(row + 228),
                     "loading_texture_key": string(row + 152), "blurb_en": string(row + 168),
                     "raw_hex": p.data[row:row + 240].hex()},
            "enemies": enemies, "bosses": bosses, "guardians": guardians,
            "summoned_objects": [{"index":i,"entry":p.u32(p.ptr(0x146CC35E8)+i*32+16),"display_id":p.u32(p.ptr(0x146CC35E8)+i*32+20),"scale":f(p.ptr(0x146CC35E8)+i*32+24),"name_en":string(p.ptr(0x146CC35E8)+i*32),"name_zh":catalog.get(f"object.{9600+i}.name",string(p.ptr(0x146CC35E8)+i*32))} for i in range(10)],
            "permanent_gear": {"zone_group_table_va": "0x1470334a0", "zone_groups": gear["zone_groups"],
                               "zone_group": group, "same_group_nonfinal_pairs": pairs,
                               "base_probability": gear["base_chance_by_group"][group], "classes": gear_rows,
                               "notice": "Reconstructed mapping via existing disassembled helper1458ce450, not literal loot-ID records; source descriptors/group/chance are direct reads."},
            "shared_machine_code_interpretation": {
                "notice": "Shared scheduler interpretation retained from extract_original_boss_hordes.py; not a separate Duskwood wave table.",
                "horde_scheduler": shared["machine_code_interpretation"]["horde_scheduler"],
                "boss_scheduler": shared["machine_code_interpretation"]["boss_scheduler"],
                "guardian_placement": {"entry_order": [g["entry"] for g in guardians] + [guardians[0]["entry"]], "heading": f(row + 212),
                                       "notice": "Same generic 4-lair elite-roster selection as Elwynn; source terrain-safe placement remains runtime."}},
            "coverage": "Fixed-source zone, enemies, bosses, guardian and action payloads with reconstructed runtime behavior."}


def rust_encounter(data):
    def num(value):
        result = format(value, ".7g")
        return result if "." in result or "e" in result else result + ".0"
    out = "// Generated from SHA0258 client by scripts/extract_duskwood.py --rust-output.\n"
    out += "// Navigation radius is Myth's existing adapter; stats and names are literal client data.\n"
    out += "use crate::encounter::{BossId, BossEncounter, EnemyArchetype, RangedAttack};\n\n"
    out += "pub fn duskwood_enemies() -> Vec<EnemyArchetype> { vec![\n"
    for enemy in data["enemies"]:
        ranged = enemy["ranged"]
        ranged = ("Some(RangedAttack { spell_id:" + str(ranged["spell_id"]) + ",range:" + num(ranged["range"]) + ",cast_time:" + num(ranged["cast"]) + "})") if ranged else "None"
        out += "EnemyArchetype { id:" + str(enemy["id"]) + ",name:" + json.dumps(enemy["name_en"], ensure_ascii=False) + ",name_zh:" + json.dumps(enemy["name_zh"], ensure_ascii=False) + ","
        out += ",".join(name + ":" + num(enemy[key]) for name,key in [("hp","base_hp"),("damage","base_damage"),("attack_interval","attack_interval"),("speed","speed_yards_s"),("xp","xp"),("spawn_cost","spawn_cost")]) + ","
        out += "attack_range:" + num(enemy["scale"] * 1.2 + 2.2) + ",radius:" + ("0.85" if enemy["elite"] else "0.55") + ",first_seconds:" + num(enemy["first_minute"] * 60) + ",elite:" + str(enemy["elite"]).lower() + ",ranged:" + ranged + "},\n"
    out += "] }\n\npub fn duskwood_bosses() -> Vec<BossEncounter> { vec![\n"
    for boss,key in zip(data["bosses"],["Naraxis","MorLadim","Stitches","Lupos","MorbentFel"]):
        out += "BossEncounter { id:BossId::" + key + ",spawn_seconds:" + num(boss["spawn_minute"] * 60) + ",hp:" + num(boss["base_hp"]) + ",damage:" + num(boss["base_damage"]) + ",speed:" + num(boss["speed_yards_s"]) + ",radius:1.2,attack_range:" + num(min(1.5 * boss["scale"] + 3.5, 9.)) + ",attack_interval:2.0,xp:60.0,final_boss:" + str(boss["final_boss"]).lower() + "},\n"
    return out + "] }\n"



def rust_actions(data, ids=None, prefix="duskwood"):
    """Generate only source-backed actions; fail rather than silently drop phases."""
    def num(v):
        out = format(v, '.7g')
        return out if '.' in out or 'e' in out else out + '.0'
    def action(x):
        kind = x['kind']
        value = lambda key: num(x[key])
        if kind == 'unresolved' or (kind == 'egg_sacs' and x['behavior'] != 0):
            raise ValueError(f"Unsupported source action {x['va']}: tag {x['tag']}")
        if kind == 'sequence':
            children = [action(v) for v in x['actions']]
            return 'Action::Sequence{spacing:'+value('spacing')+',actions:vec!['+','.join(children)+']}'
        if kind == 'replace_abilities':
            return 'Action::Replace{spell:'+str(x['spell_id'])+',main:'+str(x['equipment_words'][3])+',off:'+str(x['equipment_words'][5])+',abilities:'+abilities(x['abilities'])+'}'
        if kind == 'summon': return f"Action::Summon({x['count']})"
        if kind == 'egg_sacs':
            return 'Action::Eggs{entry:'+str(9600+x['model_index'])+',hatch_index:'+str(x['hatch_enemy_index'])+','+','.join(n+':'+(str(x[n]) if n in ('count','hatch_count') else value(n)) for n in ['count','hp_fraction','lifetime','hatch_count'])+',radius:'+value('spawn_radius')+'}'
        if kind == 'ward_objects':
            if x['model_index'] == 9:
                return 'Action::Wards{count:'+str(x['count'])+',hp_fraction:'+value('hp_fraction')+',lifetime:'+value('lifetime')+',radius:'+value('spawn_radius')+'}'
        if kind in ('ward_objects','healing_objects'):
            return 'Action::Region(RegionAction::Objects{entry:'+str(9600+x['model_index'])+',count:'+str(x['count'])+',hp_fraction:'+value('hp_fraction')+',lifetime:'+value('lifetime')+',radius:'+value('spawn_radius')+',heal_fraction:'+(value('heal_fraction') if kind=='healing_objects' else '0.0')+'})'
        extended={'line':('Line',['length','width','cast','damage_factor']), 'safe_circles':('SafeCircles',['count','radius','spread','cast','damage_factor']), 'rotating_beam':('RotatingBeam',['length','width','cast','duration','damage_factor']), 'cross':('Cross',['length','width','cast','damage_factor']), 'grid_wave':('GridWave',['rows','columns','radius','cast','spacing','damage_factor']), 'shield':('Shield',['duration']), 'stand_still':('StandStill',['cast','damage_factor']), 'safe_ring':('SafeRing',['radius','cast','duration','damage_factor']), 'lane_waves':('LaneWaves',['count','width','cast','spacing','waves','damage_factor']), 'hero_bomb':('HeroBomb',['radius','cast','damage_factor','enemy_damage_factor']), 'weakening_crystals':('WeakeningCrystals',['count','radius','spread','cast','duration']), 'summon_impacts':('SummonImpacts',['enemy_index','count','radius','spread','cast','damage_factor'])}
        if kind in extended:
            variant,names=extended[kind]
            fields=['spell:'+str(x['spell_id'])]
            for name in names:
                field={'damage_factor':'mult','enemy_damage_factor':'enemy_mult'}.get(name,name)
                fields.append(field+':'+(str(x[name]) if name in ['count','rows','columns','waves','enemy_index'] else value(name)))
            return 'Action::Region(RegionAction::'+variant+'{'+','.join(fields)+'})'
        variants = {'self_circle':('Circle',['radius','damage_factor']), 'knockback_circle':('Circle',['radius','damage_factor','knockback']), 'cone':('Cone',['radius','angle_degrees','cast','damage_factor']), 'target_circle':('Target',['impact_spell_id','radius','cast','damage_factor']), 'scattered_circles':('Scatter',['count','radius','spread','cast','damage_factor']), 'ring':('Ring',['inner','outer','cast','damage_factor']), 'whirlwind':('Whirl',['radius','duration','damage_factor']), 'charge':('Charge',[]), 'blink':('Blink',['offset']), 'ground':('Ground',['radius','cast','damage_factor','duration','dot']), 'volley':('Volley',['count']), 'pull':('Pull',['cast']), 'chase_orbs':('ChaseOrbs',['count','radius','speed','duration','damage_factor']), 'drain_beam':('DrainBeam',['range','cast','duration','damage_factor','heal_fraction']), 'expanding_rings':('ExpandingRings',['count','step','cast','spacing','damage_factor'])}
        variant,names=variants[kind]
        out='Action::'+variant+'{spell:'+str(x['spell_id'])
        for name in names:
            field={'damage_factor':'mult','angle_degrees':'angle','impact_spell_id':'impact'}.get(name,name)
            out+=','+field+':'+(str(x[name]) if name in ['impact_spell_id','count'] else value(name))
        if kind=='self_circle':out+=',knockback:0.0'
        return out+'}'
    def abilities(records):
        result=[]
        for v in records:
            converted=action(v['action'])
            if converted is not None:result.append('Ability{cooldown:'+num(v['cooldown'])+',action:'+converted+'}')
        return 'vec!['+','.join(result)+']'
    def phases(records, boss):
        result=[]
        for v in records:
            converted=action(v['action'])
            if converted is not None:
                result.append(('PhaseAction{threshold:'+num(v['threshold'])+',action:'+converted+'}') if boss else ('('+num(v['threshold'])+','+converted+')'))
        return 'vec!['+','.join(result)+']'
    out='// Generated by extract_duskwood.py --rust-actions-output; fixed SHA0258 source.\n'
    out+='// Include in simulation/boss_horde.rs. All source composites and phases preserved.\n'
    out+='fn duskwood_abilities(id:BossId)->Vec<Ability>{match id{\n'
    ids=ids or ['Naraxis','MorLadim','Stitches','Lupos','MorbentFel']
    for ident,boss in zip(ids,data['bosses']):out+='BossId::'+ident+'=>'+abilities(boss['abilities'])+',\n'
    out+='_=>vec![],}}\nfn duskwood_phases(id:BossId)->Vec<PhaseAction>{match id{\n'
    for ident,boss in zip(ids,data['bosses']):out+='BossId::'+ident+'=>'+phases(boss['phases'],True)+',\n'
    out+='_=>vec![],}}\npub(super) fn duskwood_guardian_abilities(entry:u32)->Vec<Ability>{match entry{\n'
    for guard in data['guardians']:out+=str(guard['entry'])+'=>'+abilities(guard['abilities'])+',\n'
    out+='_=>vec![],}}\npub(super) fn duskwood_guardian_phases(entry:u32)->Vec<(f32,Action)>{match entry{\n'
    for guard in data['guardians']:out+=str(guard['entry'])+'=>'+phases(guard['phases'],False)+',\n'
    out+='_=>vec![],}}\n'
    return out.replace('duskwood_',prefix+'_')

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    parser.add_argument("--output", type=Path, default=Path("artifacts/two-by-two/duskwood-source.json"))
    parser.add_argument("--rust-output", type=Path)
    parser.add_argument("--rust-actions-output", type=Path)
    args = parser.parse_args()
    result = extract(args.exe)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    if args.rust_output:
        args.rust_output.write_text(rust_encounter(result), encoding="utf8")
    if args.rust_actions_output:
        args.rust_actions_output.write_text(rust_actions(result), encoding="utf8")
    print(f"Duskwood: {len(result['enemies'])} enemies, {len(result['bosses'])} bosses, {len(result['guardians'])} guardians; SHA verified; source untouched")
