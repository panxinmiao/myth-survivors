"""Read-only Warrior records from the archived, SHA-bound original executable.

This script extracts numeric records and localized descriptions.
The game implements the runtime behavior.
"""
import argparse
import json
import math
import os
from pathlib import Path
from extract_original_equipment import PE

KEYS = ['cleave', 'whirlwind', 'thunder_clap', 'mortal_strike', 'execute',
        'demo_shout', 'battle_shout', 'bloodthirst', 'rend', 'shield_slam', 'bloodrage']
VARIANTS = ['Cleave', 'Whirlwind', 'ThunderClap', 'MortalStrike', 'Execute',
            'DemoralizingShout', 'BattleShout', 'Bloodthirst', 'Rend', 'ShieldSlam', 'Bloodrage']

def extract(path):
    pe = PE(path)
    zh = pe.catalogs()['zh-CN']
    spells = []
    for index, key in enumerate(KEYS):
        off = 0x6CC3180 + 120 * index
        assert pe.string(off) == key
        cats = pe.ptr(pe.u64(off+48))
        row = {'key':key, 'variant': VARIANTS[index], 'name':pe.string(off+16),
               'name_zh':zh.get('ability.'+key+'.name'), 'icon':pe.string(off+32),
               'file_offset':hex(off), 'record_size':120,
               'upgrade_tags':list(pe.data[cats:cats+pe.u64(off+56)]),
               'behavior_bytes':list(pe.data[off+116:off+120]),
               'raw_hex':pe.data[off:off+120].hex()}
        for name, delta in [('spell_id',64),('targets',84),('ticks',92),('unknown100',100),('status',104)]: row[name]=pe.u32(off+delta)
        for name, delta in [('damage',68),('cooldown',72),('range',76),('radius',80),('duration',88),('speed',96),('status_amount',108),('status_duration',112)]: row[name]=pe.f32(off+delta)
        spells.append(row)
    talents = []
    for tree, (start, count) in enumerate([(0x700CAB0,13),(0x700DC80,13),(0x700F180,14)]):
        for n in range(count):
            off=start+n*160
            key,name,icon,description=[pe.string(off+d) for d in [0,16,32,64]]
            ep=pe.ptr(pe.u64(off+48)); effects=[]
            for i in range(pe.u64(off+56)):
                at=ep+i*64; tag=pe.u32(at)
                effect={'tag':tag,'va':hex(pe.va(at)), 'raw_u32':[pe.u32(at+k*4) for k in range(16)],'raw_f32':[v if math.isfinite(v) else None for k in range(16) for v in [pe.f32(at+k*4)]]}
                if tag==36:effect.update(kind='stat',value=pe.f32(at+4),stat=pe.u32(at+8))
                if tag==37:
                    effect.update(kind='spell_modifier',value=pe.f32(at+32),modifier=pe.u32(at+36),filter=pe.u32(at+8))
                    if effect['filter']==1:effect['skills']=[pe.string(at+16)]
                    if effect['filter']==2:
                        array=pe.ptr(pe.u64(at+16));effect['skills']=[pe.string(array+k*16)for k in range(pe.u64(at+24))]
                effects.append(effect)
            talents.append({'index':len(talents),'tree':tree,'key':key,'name':name,'name_zh':zh.get(name,name),'icon':icon,
                'description':description,'description_zh':zh.get(description,description),
                'prerequisite':pe.string(off-48) if pe.u64(off-48) else None,
                'row':pe.data[off+104],'column':pe.data[off+105],'max_rank':pe.data[off+106],
                'file_offset':hex(off-48),'raw_hex':pe.data[off-48:off+112].hex(),'effects':effects})
    assert len(talents)==40 and talents[-1]['key']=='titan'
    c=pe.ptr(pe.u64(pe.ptr(0x14703C2A0))); weapon=pe.ptr(pe.u64(c+0x78))
    pvp=pe.ptr(pe.u64(pe.ptr(0x14703C188))); pvp_weapon=pe.ptr(pe.u64(pvp+32))
    assert pe.u64(c+0x80)==1 and pe.u64(pvp+40)==1
    base=pe.ptr(pe.u64(weapon+0x58)); weapon_base=[(pe.u32(base+i*8),pe.f32(base+i*8+4))for i in range(pe.u64(weapon+0x60))]
    gear=[]
    for quality in range(6):
        for slot in range(9):
            if quality<5:
                display=pe.u32(c+0x88+(quality*8+slot)*4) if slot<8 else pe.u32(weapon+0x78+quality*4)
                name=zh[f'set.warrior.{quality}'] if slot<8 else zh[f'weapon.warrior.0.{quality}']
            else:
                display=pe.u32(pvp+48+slot*4) if slot<8 else pe.u32(pvp_weapon)
                display=display or pe.u32(c+0xE8+slot*4)
                name=zh['set.pvp.'+pe.string(pvp)] if slot<8 else zh['weapon.pvp.'+pe.string(pvp_weapon+8)]
            gear.append({'id':101000+slot*100+quality*10,'class_id':1,'slot_index':slot,'quality':quality,'display_id':display,'name_zh':name})
    return {'source':str(path),'source_sha256':pe.sha,'read_only':True,'class_id':1,'spells':spells,'talents':talents,
            'gear':gear,'weapon_base_stats':weapon_base,
            'interpretation_limits':['Raw numeric records, locale descriptions and prerequisites are direct extraction.',
                'Runtime target selection, timer quantization and spatial movement are Myth adapters unless a dispatch proof is cited.',
                'Talent effects retain their complete 64-byte raw records; unknown fields are not silently labeled.']}

def legendary_records(path):
    # Execute only the existing isolated pure builder, against this fixed SHA.
    from extract_original_spell_amulets import Builder
    pe=PE(path); builder=Builder(pe); zh=pe.catalogs()['zh-CN']; rows=[]
    for i,key in enumerate(KEYS):
        off=0x6CC3180+i*120; r=builder.run(off)
        r.update(key='legendary:'+key,skill_key=key,variant=VARIANTS[i],class_id=1,
                 spell_record_va=hex(pe.va(off)),name_en=r['prefix_en']+': '+pe.string(off+16),
                 name_zh=zh.get(r['prefix_en'],r['prefix_en'])+': '+zh['ability.'+key+'.name'])
        rows.append(r)
    return rows

def legendary_rust(rows,root):
    import struct
    q=lambda s:json.dumps(s,ensure_ascii=False)
    defs=[]; jewelry=[]; extras=[]
    def proc(e):
        w=e['words'];f=lambda n:repr(struct.unpack_from('<f',bytes.fromhex(e['raw_hex']),n*4)[0])
        if e['tag']==18:
            assert w[4]==1, 'Shield trigger must be first hit, not kill or critical hit'
        return {4:lambda:f'Splash {{ fraction: {f(1)}, radius: {f(2)} }}',
                8:lambda:f'Stun {{ chance: {f(1)}, seconds: {f(3)} }}',
                9:lambda:f'Burn {{ fraction: {f(2)}, seconds: {f(3)}, spell_id: {w[1]} }}',
                10:lambda:f'KillReset {{ interval: {f(1)} }}',
                11:lambda:f'BleedDeathExplosion {{ fraction: {f(1)}, radius: {f(2)}, spell_id: {w[3]}, cap: {w[4]} }}',
                18:lambda:f'FirstHitShield {{ fraction: {f(1)}, cap: {f(2)} }}'}[e['tag']]()
    for r in rows:
        mods=', '.join(f"({e['modifier']}, {float(e['value'])!r})" for e in r['effects'] if e['tag']==37)
        effects=[e for e in r['effects']if e['tag']!=37]
        primary=proc(effects[0]) if effects else 'None'
        if len(effects)>1:
            extras.append(f"crate::SkillId::{r['variant']} => &["+', '.join('SpellAmuletProc::'+proc(e)for e in effects[1:])+'],')
        defs.append(f"SpellAmuletDefinition {{ skill: crate::SkillId::{r['variant']}, modifiers: &[{mods}], proc: SpellAmuletProc::{primary} }},")
        jewelry.append('JewelryDefinition {'+', '.join(f'{k}: {q(r[k])}'for k in ['key','name_en','name_zh','icon'])+', kind: JewelryKind::Amulet, effect: JewelryEffect::Amulet, base_value: 1.0 },')
    # Keep every effect, including Execute Effect4 and Bloodthirst Effect18.
    # Preserve the full decimal expansion of extracted f32 payloads for audit.
    source_float_allow='// Exact source f32 payloads, retained without decimal shortening.\n#[allow(clippy::excessive_precision)]\n'
    (root/'necklaces.rs').write_text('// Generated by extract_second_class.py, isolated SHA-bound original builder.\n'
        +'use crate::{SpellAmuletDefinition, SpellAmuletProc, JewelryDefinition, JewelryKind, JewelryEffect, SourceEffect, SkillId};\n'+source_float_allow+'pub const DEFINITIONS: [SpellAmuletDefinition;11] = [\n'+'\n'.join(defs)+'\n];\n'
        +'pub const JEWELRY: [JewelryDefinition;11] = [\n'+'\n'.join(jewelry)+'\n];\n'
        +'pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &[];\n'+source_float_allow+"pub(crate) fn extra_procs(skill:crate::SkillId)->&'static [SpellAmuletProc] {\nmatch skill {\n"+'\n'.join(extras)+'\n_ => &[],\n}\n}\n',encoding='utf8')

def rust(out, root):
    root.mkdir(parents=True, exist_ok=True)
    q=lambda s:json.dumps(s,ensure_ascii=False)
    rows=['// Generated by extract_second_class.py from SHA-bound archived source.', 'use crate::{SpellDefinition, SpellBehavior};', 'pub const SPELLS: [SpellDefinition;11] = [']
    behavior={2:'SelfArea',5:'Melee',6:'TargetDot',7:'Execute',9:'Buff',11:'Reactive'}
    for s in out['spells']:
        rows.append('SpellDefinition {'+', '.join(f'{n}: {q(s[n])}' for n in ['key','name_zh','icon'])+', '+', '.join(f'{n}: {s[n]}' for n in ['spell_id','targets','ticks','status'])+', '+', '.join(f'{n}: {float(s[n])!r}'for n in ['damage','cooldown','range','radius','duration','speed','status_amount','status_duration'])+f", behavior: SpellBehavior::{behavior[s['behavior_bytes'][1]]}, upgrade_tags: &{s['upgrade_tags']}"+'},')
    rows.append('];');(root/'spells.rs').write_text('\n'.join(rows)+'\n',encoding='utf8')
    rows=['// Generated by extract_second_class.py from SHA-bound archived source.','use crate::TalentDefinition;', 'pub const TALENTS: [TalentDefinition;40] = [']
    for t in out['talents']:
        first=t['effects'][0];tag=first['tag']
        value=next((e['value']for e in t['effects']if 'value'in e),first['raw_f32'][2 if tag in [6,9]else 1] if tag in [0,4,6,8,9,10,18,19]else 0.)
        # Fortified combines an absorption grant and +20% damage while shielded.
        # Its description's {v} refers to the first Effect18 (10%), not Effect36.
        if tag==18: value=first['raw_f32'][1]
        if tag==1: value=first['raw_u32'][1]
        if tag==8: value=first['raw_f32'][3]
        prior=next((n['index']for n in out['talents']if n['key']==t['prerequisite']),None)
        rows.append('TalentDefinition {'+', '.join(f'{n}: {t[n]}'for n in ['index','tree','row','column','max_rank'])+', '+', '.join(f'{n}: {q(t[n])}'for n in ['key','name_zh','icon','description_zh'])+f", prerequisite: {'Some('+str(prior)+')' if prior is not None else 'None'}, primary_value: {float(value)!r}"+'},')
    rows.append('];');(root/'talents.rs').write_text('\n'.join(rows)+'\n',encoding='utf8')
    # Keep the same uniform 2D weapon schema as every class catalog.
    rows=['// Generated by extract_second_class.py from SHA-bound archived source.','pub const ARMOR_DISPLAYS: [[u32;8];6] = [']
    for qual in range(6): rows.append(str([g['display_id'] for g in out['gear'] if g['quality']==qual and g['slot_index']<8])+',')
    weapon_displays=[g['display_id'] for g in out['gear'] if g['slot_index']==8]
    sets=','.join(q(g['name_zh']) for g in out['gear'] if g['slot_index']==0)
    weapons=','.join(q(g['name_zh']) for g in out['gear'] if g['slot_index']==8)
    stats=','.join(f'({tag},{float(value)!r})' for tag,value in out['weapon_base_stats'])
    rows += ['];', f'pub const WEAPON_DISPLAYS: [[u32;6];1] = [{weapon_displays}];',
             f'pub const SET_NAMES: [&str;6] = [{sets}];',
             f'pub const WEAPON_NAMES: [[&str;6];1] = [[{weapons}]];',
             f'pub const WEAPON_BASE: &[&[(u8,f32)]] = &[&[{stats}]];']
    (root/'gear.rs').write_text('\n'.join(rows)+'\n',encoding='utf8')


if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--exe',type=Path,default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")));parser.add_argument('--output',type=Path,default=Path('artifacts/two-by-two/warrior-source.json'));args=parser.parse_args()
    out=extract(args.exe);out['legendary_amulets']=legendary_records(args.exe);legendary_rust(out['legendary_amulets'],Path('crates/survivors_core/src/content/classes/warrior'));args.output.parent.mkdir(parents=True,exist_ok=True);args.output.write_text(json.dumps(out,ensure_ascii=False,indent=2)+'\n',encoding='utf8');rust(out,Path('crates/survivors_core/src/content/classes/warrior'))
    print(json.dumps({'sha':out['source_sha256'],'spells':len(out['spells']),'talents':len(out['talents']),'gear':len(out['gear'])}))
