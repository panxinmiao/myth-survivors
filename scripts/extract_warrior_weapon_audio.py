"""SHA-bound read-only source weapon sound metadata, not display/name inference."""
import argparse
import json
import os
from pathlib import Path
from extract_original_equipment import PE


def extract(path):
    pe = PE(path)
    cls = pe.ptr(pe.u64(pe.ptr(0x14703C2A0)))
    weapon = pe.ptr(pe.u64(cls + 0x78))
    assert pe.u64(cls + 0x80) == 1
    # Gear generator 1458d0cbb..d02: legendary (quality4) alone overrides
    # subclass at +4 and material=1. The PvP branch jumps here at 1458d07e5.
    assert pe.data[pe.ptr(0x1458D0CBB):pe.ptr(0x1458D0CD9)].hex() == (
        '41833f0148899dd000000075114883f904750b498d4704bb01000000eb08')
    assert (pe.u32(weapon + 0x68), pe.u32(weapon + 0x6c),
            pe.u32(weapon + 0x70), pe.u32(weapon + 0x74)) == (2, 8, 17, 1)
    assert pe.u32(weapon) == 1 and pe.u32(weapon + 4) == 5
    rows = [dict(quality=q, item_class=pe.u32(weapon+0x68),
                 subclass=pe.u32(weapon+(4 if q == 4 else 0x6c)),
                 material=1 if q == 4 else pe.u32(weapon+0x74),
                 inventory_type=pe.u32(weapon+0x70)) for q in range(6)]
    return dict(source_sha256=pe.sha, weapon_record_file_offset=hex(weapon),
                generator='0x1458d0cbb..0x1458d0d02', pvp_rejoin='0x1458d07de..0x1458d07e5',
                rows=rows, limits=['The current Myth starter uses the source tier0 weapon.',
                'This is source virtual-item metadata, not a reverse Item lookup by display.'])


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    p.add_argument('--output', type=Path, default=Path('artifacts/animation-audio/warrior-weapon-source.json'))
    args = p.parse_args()
    data = extract(args.exe)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(data, indent=2)+'\n', encoding='utf8')
    print(json.dumps(data))
