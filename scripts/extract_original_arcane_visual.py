"""SHA-bound read-only evidence for Arcane visual GO versus delayed damage.

The numbers/records are extracted. Control-flow labels below are manual readings
of the preserved disassembly, not a claim to have recovered original source.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess

from extract_original_equipment import PE
from extract_original_spells import extract


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument('--out', type=Path, default=Path('artifacts/ui-combat-restoration'))
    args = parser.parse_args()
    pe = PE(args.exe)
    record = next(row for row in extract(args.exe)['records'] if row['key'] == 'arcane_missiles')
    constants = {name: {'va': hex(va), 'value': pe.f32(pe.ptr(va))}
                 for name, va in [('damage_index_delay', 0x145ef0790), ('projectile_speed', 0x145ee5430)]}
    assert record['spell_id'] == 7269 and record['target_count'] == 4
    assert constants['damage_index_delay']['value'] == 0.12
    assert constants['projectile_speed']['value'] == 20.0
    args.out.mkdir(parents=True, exist_ok=True)
    ranges = {
        'original-volley-dispatch': (0x1459346b6, 0x1459348e5),
        'original-projectile-dispatch': (0x14593ae90, 0x14593b467),
        'original-spell-visual-command': (0x1459b8330, 0x1459b8880),
    }
    for name, (start, end) in ranges.items():
        output = subprocess.check_output([
            r'C:\Program Files\LLVM\bin\llvm-objdump.exe', '-d', '--x86-asm-syntax=intel',
            '--no-show-raw-insn', f'--start-address={start:#x}', f'--stop-address={end:#x}', str(args.exe)])
        (args.out / f'{name}.txt').write_bytes(output)
    result = {
        'source': str(args.exe), 'sha256': pe.sha, 'read_only': True,
        'record': record, 'constants': constants,
        'manual_control_flow': [
            '1459346f0..4739 computes index*.12 and passes it as stack float to 14593ae90.',
            '145934897 loads definition+0x40 spell_id; 14593aece preserves it in edi.',
            '14593b0e3 passes edi unchanged to 1459b8330, before scheduling damage.',
            '1459b8386 initializes opcode 0x132 (SMSG_SPELL_GO); 1459b83f3 writes spell_id, and the body carries the one chosen target GUID.',
            '14593b10f..b12a immediately appends the produced GO packet to Game+0x630 queue. No volley delay is supplied to its packet constructor.',
            '7269 takes branch 14593b1cb..b299, reading speed20, and 14593b2d7..b2f7 computes target distance / speed.',
            '14593b38b adds current time to the passed .12*index; b393 adds distance/speed. b40a stores this damage timestamp separately at pending-hit+0x6c.',
        ],
        'implementation': 'All chosen Arcane targets dispatch MissileVisual on the cast tick. Existing core damage timestamps/count/critical values are unchanged. Visual arrival owns impact FX; later Hit owns floating damage text.',
        'limits': 'This proves GO dispatch vs damage scheduling in the pinned PE; end-to-end original client timing and server-network handler replay were not instrumented. Source DBC/M2 binding is checked separately by the actual MPQ client test.',
    }
    destination = args.out / 'arcane-visual-evidence.json'
    destination.write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
    print(json.dumps({'output': str(destination), 'spell_id': 7269, 'targets': 4, 'sha256': pe.sha}))


if __name__ == '__main__':
    main()
