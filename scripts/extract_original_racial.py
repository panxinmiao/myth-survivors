"""SHA-guarded, read-only Human racial table extraction and pinned code evidence."""
import os
from pathlib import Path
import argparse
import json
import subprocess
from extract_original_equipment import PE


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    ap.add_argument('--out', type=Path, default=Path('artifacts/progression-restoration'))
    args = ap.parse_args()
    p = PE(args.exe)
    off = p.ptr(0x146CC75C8)
    assert p.string(off) == 'perception'
    zh = p.catalogs()['zh-CN']
    record = {
        'key': p.string(off), 'name': p.string(off + 16),
        'name_zh': zh['ability.perception.name'], 'icon': p.string(off + 32),
        'va': hex(p.va(off)), 'file_offset': hex(off), 'record_size': 120,
        'spell_id': p.u32(off + 64), 'base_cooldown': p.f32(off + 72),
        'base_duration': p.f32(off + 88), 'status_tag': p.u32(off + 104),
        'status_amount': p.f32(off + 108), 'racial_flag': p.data[off + 116],
        'behavior_tag': p.data[off + 117], 'raw_hex': p.data[off:off + 120].hex(),
    }
    assert (record['spell_id'], record['base_cooldown'], record['base_duration'],
            record['status_tag'], record['status_amount'], record['behavior_tag']) == (20600, 30., 10., 8, .15, 9)
    passives = []
    for i in range(2):
        at = p.ptr(0x146CC1854) + i * 8
        passives.append({'va': hex(p.va(at)), 'stat_tag': p.u32(at), 'amount': p.f32(at + 4)})
    result = {
        'source': {'path': str(args.exe), 'sha256': p.sha, 'read_only': True},
        'human': record, 'human_passives': passives,
        'source_text': {key: zh[key] for key in ['race.human.name', 'race.human.line1', 'race.human.line2', 'race.human.line3']},
        'runtime': {
            'initial_cooldown': .5, 'failed_retry_seconds': .5,
            'successful_cooldown': 'max(.25, base_cooldown * 1.4 * own_cooldown_multiplier * talent_cooldown_multiplier * global_cooldown_multiplier)',
            'default_cooldown_seconds': 42.,
            'duration': 'max(.1, base_duration * 1.4 * own_duration_multiplier * talent_duration_multiplier)',
            'default_duration_seconds': 14.,
            'cast_gate': 'Needs a nonempty eligible enemy query within 30 yards; paused/pre-movement game update does not advance the racial timer.',
            'magnitude': 'A status-tag8 record stores .15 * own_effect_strength. While active, player-stat recomputation adds stored_amount * (1 + global_buff_strength) to the damage accumulator.',
            'stacking': 'Same spell ID is refreshed/replaced, not stacked into repeated damage bonuses.',
            'authority': 'The source English/Chinese introduction says 30/10; actual dispatcher applies the explicit global 1.4 scaling. Cooldown HUD must read runtime state, not a synthetic modulo timer.',
        },
        'proof': {
            'initial_state': '145917b6f..145917b89 stores the race skill runtime; 145917b80 copies [cooldown .5, multiplier1] from 145ef0550.',
            'auto_cast': '14590734d..14590745a decrements Game+42c, dispatches Game+420, then computes successful cooldown using base+48, own+434, talent+45c, global+498 and 145ee059c=1.4.',
            'retry': '14590765b writes 3f000000 (.5) after a failed cast.',
            'duration': '1459325e0..145932606 scales record+58 by 1.4 and runtime+20/+48; clamp .1.',
            'target_gate': '145932631..14593269b queries 145938db0 with constant145ef4124=30, count8; an empty result returns without a buff. Query reads Game+578 enemy vector.',
            'status': 'status8 jump table147332c9c selects145934a84; amount=record+6c times runtime+50;145934aa2..145934b3a inserts/refreshed ID and recomputes stats.',
            'stats': '14590d8ad checks expiration;14590d939..949 adds status8 amount*(1+buff_strength) to damage accumulator later stored Game+494.',
            'passives': '146cc1854 stores tag8 .1 and tag9 .2, matching Human Spirit experience +10% and Diplomacy gold +20%.',
        },
        'boundaries': ['Only the fixed Human player is restored here. Other racial records and multiplayer filtering are not claimed.',
                       'Nearby-enemy query semantics beyond ordinary living target eligibility were not fully decoded.'],
    }
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / 'racial-human-original.json').write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
    ranges = {
        'racial-runtime-cooldown': (0x14590734D, 0x145907462),
        'racial-initial-state': (0x145917B6F, 0x145917BC6),
        'racial-stat-buff': (0x14590D854, 0x14590D984),
    }
    for name, (start, end) in ranges.items():
        output = subprocess.check_output([r'C:\Program Files\LLVM\bin\llvm-objdump.exe', '-d', '--x86-asm-syntax=intel',
            '--no-show-raw-insn', f'--start-address={start:#x}', f'--stop-address={end:#x}', str(args.exe)])
        (args.out / f'{name}.txt').write_bytes(output)
    print(f'Human racial data and runtime proof exported: {p.sha}')


if __name__ == '__main__':
    main()
