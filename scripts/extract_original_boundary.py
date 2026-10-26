"""Read-only SHA-checked boundary GO and placement constants; no game execution."""
import argparse
import hashlib
import json
import math
import struct
import os
from pathlib import Path
from extract_original_equipment import PE


def extract(path):
    p = PE(path)
    def f(va):
        return p.f32(p.ptr(va))
    entry, display, scale = struct.unpack_from('<IIf', p.data, p.ptr(0x147330008))
    assert (entry, display, scale) == (9013, 4831, 1.0)
    constants = {name: {'va': hex(va), 'f32': f(va), 'bytes': p.data[p.ptr(va):p.ptr(va)+4].hex()}
                 for name, va in [('radius_margin', 0x145ee038c), ('tau', 0x145ee3c54), ('spacing', 0x145edff10)]}
    assert constants['radius_margin']['f32'] == 10. and constants['spacing']['f32'] == 12.
    ranges = [('circular-placement', 0x14591b715, 0x14591b8a7),
              ('object-submission', 0x14591b3a3, 0x14591b43b)]
    return {'source': {'path': str(path), 'sha256': p.sha, 'read_only': True},
            'object': {'record_va': '0x147330008', 'entry': entry, 'display': display, 'scale': scale},
            'constants': constants,
            'functions': [{'label': label, 'start': hex(a), 'end_exclusive': hex(z),
                           'sha256': hashlib.sha256(p.data[p.ptr(a):p.ptr(a)+z-a]).hexdigest()}
                          for label, a, z in ranges],
            'interpretation': {'radius': 'zone.radius + 10', 'count': 'ceil(TAU * radius / 12)',
                               'position_wow': 'centre + radius * (cos(i*TAU/count), sin(i*TAU/count))',
                               'terrain': 'original ground sampling; Myth uses imported ADT ground',
                               'elwynn_count': math.ceil(constants['tau']['f32'] * 130 / 12),
                               'coverage': 'circular Elwynn; polygonal other zones are outside the current port'}}


if __name__ == '__main__':
    ap = argparse.ArgumentParser()
    ap.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    ap.add_argument('--output', type=Path, default=Path('artifacts/world-feedback/boundary-source.json'))
    args = ap.parse_args()
    result = extract(args.exe)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, ensure_ascii=False, indent=2)+'\n', encoding='utf8')
    print('Read original boundary GO', result['object'], 'beacons', result['interpretation']['elwynn_count'])
