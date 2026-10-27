"""SHA-bound, read-only Mage talent table and progression extraction.

The effect enum records are retained alongside the decoded data so every
numeric claim can be checked against the exact installed client.
"""
import os
from pathlib import Path
import argparse
import json
from extract_original_equipment import PE


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument('--output', type=Path, default=Path('artifacts/progression-restoration/talents-original.json'))
    parser.add_argument('--rust', type=Path, default=Path('crates/survivors_core/src/content/classes/mage/talents.rs'))
    args = parser.parse_args()
    pe = PE(args.exe)
    zh = pe.catalogs()['zh-CN']
    nodes = []
    for tree, start in enumerate([0x701F5A0, 0x7020590, 0x7021540]):
        for n in range(13):
            off = start + n * 160
            key, name, icon, description = (pe.string(off + i) for i in [0, 16, 32, 64])
            prerequisite = pe.string(off - 48) if pe.u64(off - 48) else None
            effects = pe.ptr(pe.u64(off + 48))
            records = []
            for j in range(pe.u64(off + 56)):
                at = effects + j * 64
                raw = [pe.u32(at + k * 4) for k in range(16)]
                record = {'file_offset': hex(at), 'va': hex(pe.va(at)), 'tag': raw[0], 'raw_u32': raw}
                if raw[0] == 36:
                    record.update(kind='stat', value=pe.f32(at + 4), stat=raw[2])
                if raw[0] == 37:
                    record.update(kind='spell_modifier', value=pe.f32(at + 32), modifier=raw[9], filter=raw[2])
                    if raw[2] == 1:
                        record['skill'] = pe.string(at + 16)
                    if raw[2] == 2:
                        array = pe.ptr(pe.u64(at + 16))
                        record['skills'] = [pe.string(array + k * 16) for k in range(pe.u64(at + 24))]
                records.append(record)
            nodes.append({'index': len(nodes), 'tree': tree, 'key': key, 'name': name,
                          'name_zh': zh.get(name, name), 'icon': icon, 'description': description,
                          'description_zh': zh.get(description, description), 'prerequisite': prerequisite,
                          'row': pe.data[off + 104], 'column': pe.data[off + 105],
                          'max_rank': pe.data[off + 106], 'file_offset': hex(off - 48),
                          'effects': records})
    result = {'source_sha256': pe.sha, 'read_only': True, 'class_id': 8, 'nodes': nodes,
              'tree_backgrounds': [f'Interface\\TalentFrame\\Mage{tree}-{part}.blp'
                                   for tree in ['Arcane', 'Fire', 'Frost']
                                   for part in ['TopLeft', 'TopRight', 'BottomLeft', 'BottomRight']],
              'pet': {'record_va': '0x14702a6e0', 'creature_id': 9517, 'display_id': 110,
                      'scale': .55, 'base_damage': 50.0, 'attack_period_seconds': 2.2, 'spell_id': 116,
                      'spatial_adapter': 'Myth follows hero at lateral offset 2.4 and selects nearest target in 30; these spatial rules have not been recovered from machine code.'},
              'proc_proofs': {'dispatch_va': '0x1459439b4; jump table 0x147332e9c',
                             'ignite': '145944812..866 derives four ticks from duration4; 14594555a..610 carries residual damage, 145946800..848 adds .8*newHitDamage and refreshes',
                             'hot_streak': '14594518d..1a3 saturating fire-crit counter4; 145945200..219 rolling one-second timestamps and capacity2',
                             'pyroclasm': '145943acf rolling one-second capacity3, .25*killedMaxHP in radius6; guards recursive secondary damage',
                             'arcane_bounce': '145944872; source radius constant 145ee038c=10',
                             'free_cast': 'tag0 Arcane Explosion chance.3; tag26 Frost Nova period8; no extra spell slot'},
              'rules': {'points_cap': 51, 'loadouts': 3, 'next_point_cost': '80 + 15 * earned_points',
                        'rank_gate': 'sum of ranks strictly below target row in the same tree >= row * 5',
                        'milestone_links': '20-point node requires the 10-point node; 30 requires 20',
                        'settlement': 'round((elapsed/60*12 + floor(kills/density_factor)*.1 + bosses*40 + win*200) * (1+zone_index*1.6/11))',
                        'points_va': '0x14582b948..0x14582ba95',
                        'settlement_va': '0x145889e2a..0x145889fda',
                        'rank_gate_va': '0x14585737b..0x14585753c',
                        'notes': 'Difficulty and catch-up multipliers are applied after zone rounding. Current single-class Elwynn port uses defaults 1.0.'}}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding='utf8')
    q = lambda s: json.dumps(s, ensure_ascii=False)
    rust = ['// Generated by scripts/extract_original_talents.py. Source SHA is in talents-original.json.',
            'use crate::TalentDefinition;', 'pub const TALENTS: [TalentDefinition; 39] = [']
    for n in nodes:
        prerequisite = next((str(x['index']) for x in nodes if x['key'] == n['prerequisite']), None)
        value = next((e.get('value') for e in n['effects'] if 'value' in e), None)
        if value is None:
            first = n['effects'][0]
            tag = first['tag']
            at = int(first['file_offset'], 16)
            value = pe.f32(at + (8 if tag == 9 else 4)) if tag in [0, 4, 8, 9, 11] else 0.0
        rust.append('    TalentDefinition { index: %d, tree: %d, row: %d, column: %d, max_rank: %d, key: %s, name_zh: %s, icon: %s, description_zh: %s, prerequisite: %s, primary_value: %s },' %
                    (n['index'], n['tree'], n['row'], n['column'], n['max_rank'], q(n['key']), q(n['name_zh']), q(n['icon']), q(n['description_zh']),
                     'Some('+prerequisite+')' if prerequisite else 'None', repr(float(value))))
    rust.append('];')
    args.rust.parent.mkdir(parents=True, exist_ok=True)
    args.rust.write_text('\n'.join(rust)+'\n', encoding='utf8')


if __name__ == '__main__':
    main()

