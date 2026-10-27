"""SHA-bound original region-unlock and unsealed save schema evidence.

Does not read or modify a user's save. Instruction addresses are audited against
the archived executable, not inferred from localized descriptions.
"""
import os
from pathlib import Path
import argparse
import json
from extract_original_equipment import PE


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument('--output', type=Path, default=Path('artifacts/all-content/region-progression-source.json'))
    args = parser.parse_args()
    pe = PE(args.exe)
    source = json.loads(Path('artifacts/content-expansion/all-regions-source.json').read_text('utf8'))
    assert pe.data[pe.ptr(0x146CCBB80):pe.ptr(0x146CCBB80)+13] == b'\x05open|\xc0\x01|\xc0\x01\n\0'
    assert pe.data[pe.ptr(0x146CCBC22):pe.ptr(0x146CCBC22)+13] == b'\x05beat|\xc0\x01|\xc0\x01\n\0'
    rows = []
    for index, item in enumerate(source):
        off = pe.ptr(0x146CC0D08 + index * 240)
        assert pe.string(off + 8) == item['zone']['key']
        prev = source[index-1] if index else None
        last = prev['bosses'][-1] if prev else None
        rows.append({'index': index, 'key': item['zone']['key'], 'name_zh': item['zone']['name_zh'],
                     'initially_open': index == 0, 'required_completed_zone': prev['zone']['key'] if prev else None,
                     'required_boss': {'id': last['id'], 'name_en': last['name_en'], 'name_zh': last['name_zh'],
                                       'final_boss': last['final_boss'], 'spawn_minute': last['spawn_minute']} if last else None})
    result = {'source_sha256': pe.sha, 'source_exe': str(args.exe), 'regions': rows,
              'scope': 'per class, shared between heroes of the same class',
              'unlock_routine': {'va': '0x1458901a0', 'lookup_zone': '0x1458095e0',
                  'rule': 'For completed source index i <= 10, set that class unlocked_count to max(existing, i+2); next source row i+1.',
                  'source_record': {'stride': 16, 'class_u8_offset': 0, 'unlocked_count_u64_offset': 8},
                  'persistence_call': '0x145831e10', 'guardians_requirement': None,
                  'call_sites': ['0x14587c213','0x14588ae53','0x145897746']},
              'picker_locked_label': {'va': '0x14032e868', 'rule': 'previous region (index-1), last 104-byte boss record'},
              'unsealed_save_records': {
                  'open': {'format': 'open|<class numeric u8>|<highest-unlocked-zone key>\\n', 'template_va':'0x146ccbb80',
                           'serializer_va':'0x145832fe5', 'zone_rule':'clamp(unlocked_count,1,12)-1 mapped to source zone key'},
                  'beat': {'format':'beat|<class numeric u8>|<comma-separated completed zone keys>\\n', 'template_va':'0x146ccbc22',
                           'serializer_va':'0x1458343a0', 'filter_helper_va':'0x1459c64c0', 'separator_va':'0x146ccb280'}},
              'limits':['Unsealed record schema only; RSE1 envelope not decoded or imported.',
                        'Call site gating includes run outcome and co-op synchronization; only unlock routine and serialization fully decoded here.',
                        'No original user save was read or changed. Do not synthesize previously earned class progress from gear discovery.']}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2)+'\n', encoding='utf8')
    print(args.output)


if __name__ == '__main__':
    main()
