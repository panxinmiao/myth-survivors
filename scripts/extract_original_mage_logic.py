"""SHA-guarded, read-only recovery of the original mage dispatch and constants."""
import argparse
import json
import struct
import subprocess
import os
from pathlib import Path
from extract_original_spells import extract


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', type=Path, default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument('--out', type=Path, default=Path(__file__).resolve().parents[1] / 'artifacts/content-restoration')
    args = parser.parse_args()
    result = extract(args.exe)
    b = args.exe.read_bytes()
    pe = struct.unpack_from('<I', b, 0x3c)[0]
    opt = pe + 24
    base = struct.unpack_from('<Q', b, opt + 24)[0]
    table = opt + struct.unpack_from('<H', b, pe + 20)[0]
    sections = [struct.unpack_from('<IIII', b, table + i * 40 + 8)
                for i in range(struct.unpack_from('<H', b, pe + 6)[0])]
    def raw(va):
        return next(off + va-base-rva for _, rva, n, off in sections if rva <= va-base < rva+n)
    names = {
        'cone_cos_half_angle': 0x145ee037c, 'polymorph_seconds': 0x145ee038c,
        'polymorph_pop_max_hp_fraction': 0x145ee05a4,
        'polymorph_initial_stop_seconds': 0x145ef0478,
        'polymorph_proc_probability_and_repeat_spacing': 0x145ef0790,
        'spell_scaling': 0x145ee059c,
    }
    constants = {name: {'va': hex(va), 'raw_hex': b[raw(va):raw(va)+4].hex(),
                        'f32': struct.unpack_from('<f', b, raw(va))[0]} for name, va in names.items()}
    assert abs(constants['cone_cos_half_angle']['f32']-.5) < 1e-6
    assert abs(constants['polymorph_pop_max_hp_fraction']['f32']-.15) < 1e-6
    assert abs(constants['spell_scaling']['f32']-1.4) < 1e-6
    result['constants'] = constants
    result['logic'] = {
        'dispatch': 'VA 145931a70: behavior bytes 0=projectile,1=repeated targets,2=self AoE,3=ground AoE,8=cone,9=shield,11=passive polymorph',
        'arcane_missiles': '14593283c..2868 key check selects bosses/elites if any; targets cycle; 1459346f0..4739 releases spaced .12s; base count 4, speed 20',
        'cone': '1459cf0e0: enemy distance <= scaled range; normalized dot with hero facing > .5 (120 degree full cone)',
        'shield': '1459343f1..446f: maxHP * .45 * sqrt(own damage multiplier) * 1.4 * buff strength; existing spell buff blocks repeat cast. Source tooltip says recast after shield breaks.',
        'polymorph': '145968f90..9693fd: on damage, 12% proc, at most 3 sheep, excludes bosses/guardians, 2.143*1.4 base cooldown, 10 seconds harmless, display 856 scale 1',
        'polymorph_pop': '145951649..5184f: next hit restores model, radius scaled from 7; explosion min(target maxHP*.15, 115*1.4*damage multipliers); recursive proc guard; visual spell 1449',
    }
    result['interpretation_limits'] = [
        'Myth uses its fixed-step collision and deterministic random stream; binary-identical random sequences are not claimed.',
        'Sheep wander path is a deterministic presentation-compatible approximation; source timing, limits, immunity and damage are recovered.',
        'Barrier absorb and active-buff guard are recovered. The current adapter follows the embedded until-break tooltip; buff expiration cleanup is not fully reconstructed.',
    ]
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / 'original-mage-logic.json').write_text(json.dumps(result, ensure_ascii=False, indent=2)+'\n', encoding='utf-8')
    ranges = {'mage-cone': (0x1459cf0e0,0x1459cf420), 'mage-polymorph': (0x145968f90,0x145969400),
              'mage-polymorph-pop': (0x14595162c,0x145951920), 'mage-barrier': (0x145934205,0x145934560),
              'mage-dispatch': (0x145931a5d,0x145931b1f)}
    for name, (start,end) in ranges.items():
        output = subprocess.check_output([r'C:\Program Files\LLVM\bin\llvm-objdump.exe', '-d', '--x86-asm-syntax=intel',
            '--no-show-raw-insn', f'--start-address={start:#x}', f'--stop-address={end:#x}', str(args.exe)])
        (args.out / f'{name}-disassembly.txt').write_bytes(output)
    print(json.dumps({'records':len(result['records']), 'sha256':result['sha256'], 'output':str(args.out)}))


if __name__ == '__main__':
    main()
