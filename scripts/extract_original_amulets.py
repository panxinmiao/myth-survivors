"""Read-only extraction of the sixteen shared amulets and their typed effects."""
import os
from pathlib import Path
import json
import argparse
import struct
from extract_original_equipment import PE

def rust_f32(value):
    """Shortest significant decimal that round-trips to the original f32 bits."""
    source = struct.pack('<f', value)
    for precision in range(1, 10):
        literal = format(value, f'.{precision}g')
        if struct.pack('<f', float(literal)) == source:
            return literal if '.' in literal or 'e' in literal else literal + '.0'
    raise ValueError(f'Cannot represent finite source f32: {value!r}')

parser = argparse.ArgumentParser()
parser.add_argument('--write-rust', action='store_true', help='Regenerate the literal Rust data table')
args = parser.parse_args()
ROOT = Path(__file__).resolve().parents[1]
pe = PE(Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
catalog = pe.catalogs()['zh-CN']
rows = []
for i in range(16):
    off = 0x70054F0 + i * 80
    key = pe.string(off)
    effects = []
    start = pe.ptr(pe.u64(off + 48))
    for j in range(pe.u64(off + 56)):
        e = start + j * 64
        effects.append({'file_offset': hex(e), 'tag': pe.u32(e),
                        'words': [pe.u32(e + k * 4) for k in range(16)],
                        'floats': [pe.f32(e + k * 4) for k in range(16)]})
    rows.append({'index': i, 'key': key, 'name_en': pe.string(off + 16),
                 'name_zh': catalog['amulet.' + key], 'icon': pe.string(off + 32),
                 'quality': pe.u64(off + 64), 'scaling_tier': pe.u64(off + 72),
                 'effects': effects})
out = ROOT / 'artifacts/progression-restoration/amulets-source.json'
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps({'source_sha256': pe.sha, 'table': 'file 0x70054f0, stride80',
    'offer': '0x14597c917 new category weight2.5; 0x14597c96f upgrade category1.0; new quality luck+0.5; filter 0x1459c4480 exact category',
    'rank_scale': '0x14583d200: 3-2*(1-0.5*[.6,.5,.35,.25,.2][tier])^(rank-1)',
    'effect_scale': '0x1459e0ef0/0x1458551a0: stat and proc magnitude only; target count floor(value*scale+.0001); cheat death unchanged',
    'choice_economy': {'paid_reroll': '0x145981ea0: shared free pool then min(u32::MAX,100*3^paid_count)', 'skip_base_gold': '0x14597e580: max(10,cache_cost>>2)', 'skip_actual_gold': '0x145920470: round(base*gold_gain_multiplier)', 'skip_unlock': {'record_file_offset':'0x70333f0', 'key':pe.string(0x70333f0), 'cost':[pe.u32(pe.ptr(pe.u64(0x7033420)))], 'requirement':pe.string(0x7033440)}},
    'amulets': rows}, ensure_ascii=False, indent=2), encoding='utf8')
print(out)

if args.write_rust:
    proc_names={4:'CriticalSplash',6:'Chain',9:'CriticalBurn',11:'DeathExplosion',19:'CheatDeath',37:'ExtraTarget'}
    out_rows=['use crate::*;','// Generated from the SHA-bound original client; see extract_original_amulets.py.','pub const AMULETS: [AmuletDefinition; 16] = [']
    for row in rows:
        modifiers=[(e['words'][2],e['floats'][1]) for e in row['effects'] if e['tag']==36]
        special=[e for e in row['effects'] if e['tag']!=36]
        assert len(special)<=1
        proc=proc_names[special[0]['tag']] if special else 'None'
        mods=', '.join(f'({tag}, {rust_f32(value)})' for tag,value in modifiers)
        out_rows.append(f"    AmuletDefinition {{ quality: {row['quality']}, scaling_tier: {row['scaling_tier']}, modifiers: &[{mods}], proc: AmuletProc::{proc} }},")
    out_rows+= ['];','pub(crate) const AMULET_JEWELRY: [JewelryDefinition; 16] = [']
    for row in rows:
        fields=', '.join(f'{k}: {json.dumps(row[k],ensure_ascii=False)}' for k in ('key','name_en','name_zh','icon'))
        out_rows.append('    JewelryDefinition { '+fields+', kind: JewelryKind::Amulet, effect: JewelryEffect::Amulet, base_value: 1.0 },')
    out_rows.append('];')
    (ROOT/'crates/survivors_core/src/content/generated/shared_amulets.rs').write_text('\n'.join(out_rows)+'\n',encoding='utf8')
