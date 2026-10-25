"""Read-only audit of the nine missing human Mage collection items.

No profile/client mutation. Faction variants are explicit: a human catalog
enumerates Alliance quality 5; Horde quality 6 is a separate visual variant.
"""
import os
from pathlib import Path
import json
from extract_original_equipment import PE


def main():
    pe = PE(Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    zh = pe.catalogs()['zh-CN']
    mage = pe.ptr(pe.u64(pe.ptr(0x14703C2A0) + 7 * 8))
    pvp = pe.ptr(pe.u64(pe.ptr(0x14703C188) + 7 * 8))
    assert pe.va(pvp) == 0x14703A3B8
    weapons = pe.ptr(pe.u64(pvp + 32))
    assert pe.u64(pvp + 40) == 1 and pe.u64(mage + 0x80) == 1
    staff = pe.ptr(pe.u64(mage + 0x78))
    bases = [(0x147039CDC, 2), (0x147039CEC, 2), (0x147039CFC, 2),
             (0x147039D0C, 2), (0x147039D1C, 2), (0x147039D2C, 1),
             (0x147039D34, 1), (0x147039D3C, 3),
             (pe.u64(staff + 0x58), pe.u64(staff + 0x60))]
    base_scale = pe.f32(pe.ptr(0x14733B43C) + 5 * 4) * .7
    affix_scale = pe.f32(pe.ptr(0x14733B4A8) + 5 * 4) * .7
    factions = []
    for faction in range(2):
        quality = 5 + faction
        name = pe.string(pvp + faction * 16)
        items = []
        for slot in range(9):
            raw_display = pe.u32(pvp + 48 + faction * 32 + slot * 4) if slot < 8 else pe.u32(weapons + faction * 24)
            display = raw_display or pe.u32(mage + 0xE8 + slot * 4)
            base_ptr, count = bases[slot]
            stats = []
            for j in range(count):
                pos = pe.ptr(base_ptr) + j * 8
                tag = pe.u32(pos)
                value = pe.f32(pos + 4) * base_scale
                stats.append({'tag': tag, 'value': int(value + .5) if tag == 2 else value})
            for j in range(2):
                pos = pe.ptr(0x147039D54) + (slot % 8) * 16 + j * 8
                tag = pe.u32(pos)
                value = pe.f32(pos + 4) * affix_scale
                stats.append({'tag': tag, 'value': int(value + .5) if tag == 2 else value})
            weapon_name = pe.string(weapons + faction * 24 + 8)
            items.append({'id': 108000 + slot * 100 + quality * 10, 'slot_index': slot,
                          'quality_id': quality, 'normalized_stat_tier': 5,
                          'name_zh': zh['set.pvp.' + name] if slot < 8 else zh['weapon.pvp.' + weapon_name],
                          'display_raw': raw_display, 'display_id': display,
                          'display_fallback_tier': None if raw_display else 3,
                          'stats': stats, 'legendary_extra': None})
        factions.append({'faction': ['Alliance', 'Horde'][faction], 'items': items})
    result = {'source_sha256': pe.sha, 'read_only': True, 'class_id': 8,
              'ordinary_count': 45, 'alliance_additional_count': 9, 'human_catalog_count': 54,
              'pvp_record_va': hex(pe.va(pvp)), 'weapon_record_va': hex(pe.va(weapons)),
              'base_scale': base_scale, 'affix_scale': affix_scale, 'factions': factions,
              'source_rules': {
                  'decode': '1458d0246 accepts quality 0..6; 1458d026e..02aa normalizes quality 6 to stat tier 5 and selects faction index 1',
                  'class_pvp_table': '1458d1440..1458d1455 lookup table 14703c188[class-1]',
                  'armor_display': '1458d063f..666; missing PvP display uses ordinary tier 3 at class+e8',
                  'weapon_display': '1458d0695..06eb; one source PvP weapon per Mage faction',
                  'scales': '1459df660/1459dfae0; six entries at14733b43c/14733b4a8',
                  'legendary_extra': '1458d0e1f branches unless normalized tier == 4; no legendary extra at PvP tier5',
                  'boundary': 'Myth human catalog includes Alliance quality5. Horde records are extracted for evidence only; race/faction switching is not implemented.'}}
    out = Path('artifacts/progression-restoration/talents-gear-pvp.json')
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding='utf8')
    assert factions[0]['items'][-1]['display_id'] == 31764
    assert factions[0]['items'][3]['display_id'] == 34046
    print(f'{out}: 54 human entries, 9 Alliance additions; source hash verified')


if __name__ == '__main__':
    main()
