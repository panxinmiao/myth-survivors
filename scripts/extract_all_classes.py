"""Read-only, exact-SHA extraction of all original class records and effects.

Only the already audited isolated spell-amulet builder is emulated. This script
does not launch the original process, load its DLLs, or touch saves/MPQ files.
"""
import argparse
import json
import math
import re
import struct
import os
from pathlib import Path

from extract_original_equipment import PE

ROOT = Path(__file__).resolve().parents[1]
CLASSES = [
    ('warrior',1,0x6cc3180,11,[(0x700cab0,13),(0x700dc80,13),(0x700f180,14)]),
    ('paladin',2,0x6cc36a8,11,[(0x7010240,13),(0x70117d0,14),(0x70128f0,13)]),
    ('hunter',3,0x6cc3bd0,11,[(0x70137b8,13),(0x7014848,13),(0x7015840,13)]),
    ('rogue',4,0x6cc40f8,11,[(0x7016768,13),(0x7017690,13),(0x7018610,13)]),
    ('priest',5,0x6cc4620,11,[(0x7019538,13),(0x701a468,13),(0x701b5c8,13)]),
    ('shaman',7,0x6cc4b48,11,[(0x701c710,13),(0x701d638,13),(0x701e550,13)]),
    ('mage',8,0x6cc5070,13,[(0x701f5a0,13),(0x7020590,13),(0x7021540,13)]),
    ('warlock',9,0x6cc5688,12,[(0x7022790,13),(0x7023f38,14),(0x7025060,13)]),
    ('druid',11,0x6cc5c28,12,[(0x7025fd8,13),(0x7027480,14),(0x70283d8,13)]),
]
EXTRA = ['paladin','hunter','rogue','priest','shaman','warlock','druid']
MAGE_ORDER = ['frostbolt','frost_nova','blizzard','fireball','fire_blast','flamestrike',
              'arcane_missiles','arcane_explosion','cone_of_cold','blast_wave','pyroblast','ice_barrier','polymorph']
SPECIAL = {'sw_pain':'ShadowWordPain','pw_shield':'PowerWordShield','demo_shout':'DemoralizingShout'}
BEHAVIORS = {0:'Projectile',1:'RepeatedTargets',2:'SelfArea',3:'GroundArea',4:'Chain',
             5:'Melee',6:'TargetDot',7:'Execute',8:'Cone',9:'Buff',10:'Totem',11:'Reactive'}
# Literal bounded strings referenced by the original 0x14596c1c0 tooltip dispatch.
# These are templates: runtime substitutions retain their independently audited rules.
REACTIVE_TEMPLATES = {
    'polymorph': (0x147331601,321), 'call_of_flame':(0x147331985,139),
    'hunters_mark':(0x147331C6F,240), 'redemption':(0x147331D5F,194),
    'bloodrage':(0x147331E21,212), 'lightwell':(0x147331A10,177),
    'faerie_fire':(0x147331780,293), 'soul_fire':(0x1473318F5,144),
    'seal_fate':(0x147331B49,294),
}

def f32(pe, off):
    return struct.unpack_from('<f', pe.data, off)[0]

def variant(key):
    return SPECIAL.get(key, ''.join(part.title() for part in key.split('_')))

def decode_effect(pe, raw, read=None):
    read = read or (lambda va,n: pe.data[pe.ptr(va):pe.ptr(va)+n])
    def text_at(ptr,length):
        if not 0 < length < 128:raise ValueError('Not a bounded source skill string')
        value=bytes(read(ptr,length)).decode('utf8')
        if not re.fullmatch(r'[a-z][a-z0-9_]*',value):raise ValueError('Not a skill key')
        return value
    words=list(struct.unpack('<16I',raw))
    floats=[v if math.isfinite(v) else None for v in struct.unpack('<16f',raw)]
    out={'tag':raw[0],'discriminator_word':words[0],
         'raw_hex':raw.hex(),'raw_u32':words,'raw_f32':floats,'skills':[],'strings':[],
         'filter_fields':[]}
    for at in range(8,49,8):
        ptr,length=struct.unpack_from('<QQ',raw,at)
        try:
            value=text_at(ptr,length)
            out['strings'].append({'offset':at,'value':value})
        except (ValueError,UnicodeDecodeError,IndexError):
            pass
        # SpellFilter has a byte discriminant plus aligned str/slice payload.
        # Validate every decoded key, so a pointer-array is never mistaken for
        # a two-byte string. Preserve offsets and raw fields for dispatch audit.
        filter_word=words[at//4-2]
        if filter_word not in (1,2):continue
        try:
            if filter_word==1:skills=[text_at(ptr,length)]
            else:
                if not 0<length<=103:raise ValueError('Invalid skill filter count')
                skills=[text_at(*struct.unpack('<QQ',bytes(read(ptr+i*16,16))))for i in range(length)]
            out['filter_fields'].append({'offset':at-8,'tag':filter_word,'skills':skills})
            out['skills'].extend(s for s in skills if s not in out['skills'])
        except (ValueError,UnicodeDecodeError,IndexError):pass
    if raw[0]==36:
        out.update(kind='stat',value=floats[1],stat=words[2])
    if raw[0]==37:
        out.update(kind='spell_modifier',value=floats[8],modifier=words[9],filter=words[2])
    return out

def effect_record(pe, off):
    out=decode_effect(pe,pe.data[off:off+64])
    out.update(file_offset=hex(off),va=hex(pe.va(off)))
    return out

def primary_value(t):
    # Presentation projections already proven by the existing Mage/Warrior path.
    # Keep unfamiliar layouts explicit instead of guessing from translated text.
    if t['key']=='summon_infernal':
        # Non-linear rank projection is handled by the runtime description:
        # 1 + .2 * (rank - 1), not primary_value * rank.
        return 0.,None
    effects=t['effects']
    first=effects[0];tag=first['tag']
    if tag==18:return first['raw_f32'][1],None
    value=next((e['value']for e in effects if 'value'in e),None)
    if value is not None:return value,None
    candidates=[e for e in effects if e['tag']not in (25,27,28,29)]
    if candidates:
        first=candidates[0];tag=first['tag']
        if tag==1:return float(first['raw_u32'][1]),None
        index={0:1,3:1,4:1,5:1,6:2,7:1,8:3,9:2,10:1,11:1,13:1,17:1,18:1,19:1,21:1}.get(tag)
        if index is not None:return first['raw_f32'][index],None
    return 0.,('Special source tooltip projection is not yet identified'if '{v}'in t['description']else None)

def rust_string(s):
    return json.dumps(s,ensure_ascii=False)

def source_effect(e):
    strings=', '.join('('+str(v['offset'])+','+rust_string(v['value'])+')'for v in e['strings'])
    skills=', '.join(rust_string(v)for v in e['skills'])
    return 'SourceEffect { tag: '+str(e['tag'])+', words: '+str(e['raw_u32'])+', skills: &['+skills+'], strings: &['+strings+'] }'

def amulets(pe, out):
    from extract_original_spell_amulets import Builder, START
    builder=Builder(pe);zh=pe.catalogs()['zh-CN']
    rows=[]
    def read(va,n):
        try:return builder.uc.mem_read(va,n)
        except Exception as error:raise ValueError('Effect address is not mapped')from error
    for c in out['classes']:
        for s in c['spells']:
            r=builder.run(int(s['file_offset'],16))
            r['effects']=[decode_effect(pe,bytes.fromhex(e['raw_hex']),read)for e in r['effects']]
            r.update(key='legendary:'+s['key'],class_id=c['class_id'],class_key=c['key'],
                     skill_key=s['key'],variant=s['variant'],stable_index=s['stable_index'],
                     spell_record_va=s['va'],quality=4,scaling_tier=4)
            r['name_en']=r['prefix_en']+': '+s['name']
            r['prefix_zh']=zh.get(r['prefix_en'],r['prefix_en'])
            r['name_zh']=r['prefix_zh']+': '+s['name_zh']
            rows.append(r)
    out['spell_amulets']=rows
    out['spell_amulet_builder']={'start':hex(START),'end':'0x14583ea8c',
        'method':'Isolated Unicorn pure builder; approved allocation and localization hooks only; original executable never launched.'}

def pets(pe,out):
    refs={}
    for c in out['classes']:
        for t in c['talents']:
            for e in t['effects']:
                if e['tag']not in (29,33,34):continue
                n=2 if e['tag']==29 else 4;w=e['raw_u32'];va=w[n]|w[n+1]<<32
                refs.setdefault(va,[]).append({'class_id':c['class_id'],'talent':t['key'],'effect_tag':e['tag']})
    # Succubus is in the same contiguous source catalog, selected by the legion
    # mechanic rather than a direct individual Talent Effect pointer.
    refs.setdefault(0x14702a928,[])
    rows=[]
    for va,uses in sorted(refs.items()):
        off=pe.ptr(va);raw=pe.data[off:off+64]
        rows.append({'source_va':hex(va),'file_offset':hex(off),'raw_hex':raw.hex(),
                     'name':pe.string(off),'icon':pe.string(off+16)if pe.u64(off+24)else None,
                     'creature_id':pe.u32(off+32),'display_id':pe.u32(off+36),
                     'scale':f32(pe,off+40),'damage':f32(pe,off+44),'period':f32(pe,off+48),
                     'spell_id':pe.u32(off+52),'school':raw[56],'kind':raw[57],'references':uses})
    out['pets']=rows

def generate_presentations(out):
    q=rust_string
    rows=['// Generated by extract_all_classes.py from the exact-SHA class equipment tables.',
          '// Cosmetic fallback only: these do not grant equipment ownership or gameplay stats.',
          '#![allow(clippy::excessive_precision)]',
          '#[derive(Clone,Copy,Debug,PartialEq,Eq)]',
          'pub struct WeaponPresentation { pub display_id:u32, pub item_class:u32, pub subclass:u32, pub inventory_type:u32, pub material:u32 }']
    def weapon(c,wi,quality):
        w=c['weapons'][wi];disp=next(g['display_id']for g in c['gear']if g['slot_index']==8+wi and g['quality']==quality)
        override=quality==4 and w['legendary_override_present']==1
        return 'WeaponPresentation {'+', '.join(f'{k}: {v}'for k,v in dict(display_id=disp,item_class=w['item_class'],
            subclass=w['legendary_subclass']if override else w['subclass'],inventory_type=w['inventory_type'],
            material=1 if override else w['material']).items())+'}'
    for c in out['classes']:
        prefix=c['key'].upper()
        rows.append(f'const {prefix}_STARTER_WEAPONS: &[WeaponPresentation] = &['+', '.join(weapon(c,i,0)for i in range(len(c['weapons'])))+'];')
        rows.append(f'const {prefix}_WEAPONS: &[[WeaponPresentation;6]] = &['+', '.join('['+', '.join(weapon(c,i,r)for r in range(6))+']'for i in range(len(c['weapons'])))+'];')
    rows.append('pub fn class_outfit(class_id:u8)->Option<([u32;8], &\'static [WeaponPresentation])> { Some(match class_id {')
    rows.extend(f'{c["class_id"]} => ({c["starter_armor_displays"]}, {c["key"].upper()}_STARTER_WEAPONS),'for c in out['classes'])
    rows.extend(['_ => return None,','}) }',
        'pub fn class_weapon(class_id:u8, weapon_index:usize, quality:u8)->Option<WeaponPresentation> {',
        'let table=match class_id {'])
    rows.extend(f'{c["class_id"]} => {c["key"].upper()}_WEAPONS,'for c in out['classes'])
    rows.extend(['_ => return None,','}; table.get(weapon_index)?.get(usize::from(quality)).copied()','}'])
    (ROOT/'crates/wow_import/src/model/class_outfits.rs').write_text('\n'.join(rows)+'\n',encoding='utf8')
    rows=['// Generated exact 64-byte source pet definitions. Special pet kinds interpret damage differently.',
          '#![allow(clippy::excessive_precision)]','#[derive(Clone,Copy,Debug,PartialEq)]',
          "pub struct SourcePetDefinition { pub source_va:u64, pub name:&'static str, pub icon:Option<&'static str>, pub creature_id:u32, pub display_id:u32, pub scale:f32, pub damage:f32, pub period:f32, pub spell_id:u32, pub school:u8, pub kind:u8 }",
          'pub const SOURCE_PETS: &[SourcePetDefinition] = &[']
    for p in out['pets']:
        fields=[f'source_va:{p["source_va"]}',f'name:{q(p["name"])}','icon:'+('Some('+q(p['icon'])+')'if p['icon']else'None')]
        fields += [f'{n}:{p[n]}'for n in ('creature_id','display_id','scale','damage','period','spell_id','school','kind')]
        rows.append('SourcePetDefinition {'+', '.join(fields)+'},')
    (ROOT/'crates/survivors_core/src/class_pets_data.rs').write_text('\n'.join(rows+["];",'']),encoding='utf8')

def generate_rust(out):
    root=ROOT/'crates/survivors_core/src';q=rust_string
    extra=[s for cls in EXTRA for c in out['classes']if c['key']==cls for s in c['spells']]
    rows=['// Generated by extract_all_classes.py; full raw evidence in classes-source.json.',
          '#![allow(clippy::excessive_precision)]','use super::{SpellDefinition,SpellBehavior};',
          'pub const EXTRA_SPELLS: [SpellDefinition;79] = [']
    for s in extra:
        fields=[f'{name}: {q(s[name])}'for name in ('key','name_zh','icon')]
        fields += [f'{name}: {s[name]}'for name in ('spell_id','targets','ticks','status')]
        fields += [f'{name}: {float(s[name])!r}'for name in ('damage','cooldown','range','radius','duration','speed','status_amount','status_duration')]
        fields += [f'behavior: SpellBehavior::{s["behavior"]}',f'upgrade_tags: &{s["upgrade_tags"]}']
        rows.append('SpellDefinition {'+', '.join(fields)+'},')
    (root/'all_class_spells.rs').write_text('\n'.join(rows+["];",'']) ,encoding='utf8')
    rows=['// Generated source talent definitions; effects are in all_class_effects.rs.',
          '#![allow(clippy::excessive_precision)]','use super::TalentDefinition;']
    for c in out['classes']:
        if c['key']not in EXTRA:continue
        ts=c['talents'];rows.append(f'pub const {c["key"].upper()}_TALENTS: [TalentDefinition;{len(ts)}] = [')
        for t in ts:
            v,note=primary_value(t);t['primary_value']=v;t['unresolved_projection']=note
            prior=next((n['index']for n in ts if n['key']==t['prerequisite']),None)
            fields=[f'{n}: {t[n]}'for n in ('index','tree','row','column','max_rank')]
            fields += [f'{n}: {q(t[n])}'for n in ('key','name_zh','icon','description_zh')]
            fields += [f'prerequisite: '+('Some('+str(prior)+')'if prior is not None else'None'),f'primary_value: {float(v)!r}']
            rows.append('TalentDefinition {'+', '.join(fields)+'},')
        rows.append('];')
    (root/'extra_talents_data.rs').write_text('\n'.join(rows)+ '\n',encoding='utf8')
    rows=['// Generated exact source Effect payloads. tag is byte 0; words[0] preserves packed flags.',
          'use super::SourceEffect;', 'pub const TALENT_EFFECTS: &[(u8,usize,&[SourceEffect])] = &[']
    for c in out['classes']:
        for t in c['talents']:
            rows.append(f'({c["class_id"]},{t["index"]},&['+', '.join(source_effect(e)for e in t['effects'])+']),')
    (root/'all_class_effects.rs').write_text('\n'.join(rows+["];",'']) ,encoding='utf8')
    gear_rows=['// Generated original class gear displays, names and weapon base stats.','# ![allow(clippy::excessive_precision)]'.replace('# !','#!')]
    for c in out['classes']:
        gs=c['gear'];nw=len(c['weapons']);gear_rows.append(f'pub mod {c["key"]} {{')
        armor=[[next(g['display_id']for g in gs if g['slot_index']==s and g['quality']==quality)for s in range(8)]for quality in range(6)]
        wdisp=[[next(g['display_id']for g in gs if g['slot_index']==8+w and g['quality']==quality)for quality in range(6)]for w in range(nw)]
        wnames=[[next(g['name_zh']for g in gs if g['slot_index']==8+w and g['quality']==quality)for quality in range(6)]for w in range(nw)]
        snames=[next(g['name_zh']for g in gs if g['slot_index']==0 and g['quality']==quality)for quality in range(6)]
        gear_rows.append(f'pub const ARMOR_DISPLAYS: [[u32;8];6] = {armor};')
        gear_rows.append(f'pub const WEAPON_DISPLAYS: [[u32;6];{nw}] = {wdisp};')
        gear_rows.append('pub const SET_NAMES: [&str;6] = ['+', '.join(q(n)for n in snames)+'];')
        gear_rows.append(f'pub const WEAPON_NAMES: [[&str;6];{nw}] = ['+', '.join('['+', '.join(q(n)for n in row)+']'for row in wnames)+'];')
        gear_rows.append('pub const WEAPON_BASE: &[&[(u8,f32)]] = &['+', '.join('&['+', '.join(f'({e["tag"]},{float(e["value"])!r})'for e in w['base_stats'])+']'for w in c['weapons'])+'];')
        gear_rows.append('}')
    (root/'all_class_gear_data.rs').write_text('\n'.join(gear_rows)+'\n',encoding='utf8')
    if 'spell_amulets'in out:
        rows=['// Generated by the SHA-bound isolated original spell-amulet builder.',
              '#![allow(clippy::excessive_precision)]',
              'use super::{SpellAmuletDefinition,SpellAmuletProc,JewelryDefinition,JewelryKind,JewelryEffect};',
              'use crate::SourceEffect;']
        extra=sorted((a for a in out['spell_amulets']if a['class_key']in EXTRA),key=lambda a:a['stable_index'])
        rows.append('pub const EXTRA_SPELL_AMULET_DEFINITIONS: [SpellAmuletDefinition;79] = [')
        for a in extra:
            mods=', '.join(f'({e["modifier"]},{float(e["value"])!r})'for e in a['effects']if e['tag']==37)
            rows.append(f'SpellAmuletDefinition {{ skill:crate::SkillId::{a["variant"]}, modifiers:&[{mods}], proc:SpellAmuletProc::None }},')
        rows.extend(['];','pub const EXTRA_SPELL_AMULET_JEWELRY: [JewelryDefinition;79] = ['])
        for a in extra:
            fields=', '.join(f'{k}:{q(a[k])}'for k in ('key','name_en','name_zh','icon'))
            rows.append('JewelryDefinition {'+fields+', kind:JewelryKind::Amulet, effect:JewelryEffect::Amulet, base_value:1.0 },')
        rows.extend(['];','pub const EXTRA_SPELL_AMULET_EFFECTS: &[(crate::SkillId,&[SourceEffect])] = &['])
        for a in extra:rows.append(f'(crate::SkillId::{a["variant"]},&['+', '.join(source_effect(e)for e in a['effects'])+']),')
        (root/'all_class_amulets.rs').write_text('\n'.join(rows+["];",'']),encoding='utf8')

def spells(pe,zh,base,count,cid,cls):
    out=[]
    for i in range(count):
        off=base+i*120;key=pe.string(off);tags=pe.ptr(pe.u64(off+48))
        row={'key':key,'variant':variant(key),'class_id':cid,'class_key':cls,
             'name':pe.string(off+16),'name_zh':zh['ability.'+key+'.name'],
             'icon':pe.string(off+32),'file_offset':hex(off),'va':hex(pe.va(off)),
             'raw_hex':pe.data[off:off+120].hex(),'upgrade_tags':list(pe.data[tags:tags+pe.u64(off+56)]),
             'behavior_bytes':list(pe.data[off+116:off+120])}
        for name,delta in [('spell_id',64),('targets',84),('ticks',92),('unknown100',100),('status',104)]:row[name]=pe.u32(off+delta)
        # Keep the historic raw name for consumers, with the now-proven source
        # interpretation alongside it. Only the two totems author this field.
        row['periodic_spell_id']=row['unknown100']
        if row['periodic_spell_id']:
            row['periodic_spell_source']={'record_offset':'0x64','read_vas':['0x1459379bf','0x145937d07'],
                'artifact':'artifacts/encounter-restoration/spell-cast-disassembly.txt'}
        for name,delta in [('damage',68),('cooldown',72),('range',76),('radius',80),('duration',88),('speed',96),('status_amount',108),('status_duration',112)]:row[name]=f32(pe,off+delta)
        row['behavior']=BEHAVIORS[row['behavior_bytes'][1]]
        if key=='ice_barrier':row['behavior']='Barrier'
        if key=='polymorph':row['behavior']='Polymorph'
        if key in REACTIVE_TEMPLATES:
            va,size=REACTIVE_TEMPLATES[key];at=pe.ptr(va)
            template=pe.data[at:at+size].decode('utf8')
            row['description_template']=template
            row['description_template_zh']=zh.get(template,template)
            row['description_template_source']={'function_va':'0x14596c1c0','string_va':hex(va),'byte_length':size}
        out.append(row)
    return out

def talents(pe,zh,trees):
    out=[]
    for tree,(start,count) in enumerate(trees):
        for i in range(count):
            off=start+i*160;key,name,icon,desc=[pe.string(off+d)for d in [0,16,32,64]]
            at=pe.ptr(pe.u64(off+48));effects=[effect_record(pe,at+j*64)for j in range(pe.u64(off+56))]
            out.append({'index':len(out),'tree':tree,'key':key,'name':name,'name_zh':zh.get(name,name),
                        'icon':icon,'description':desc,'description_zh':zh.get(desc,desc),
                        'prerequisite':pe.string(off-48)if pe.u64(off-48)else None,
                        'row':pe.data[off+104],'column':pe.data[off+105],'max_rank':pe.data[off+106],
                        'file_offset':hex(off-48),'raw_hex':pe.data[off-48:off+112].hex(),'effects':effects})
    keys={t['key']for t in out}
    assert all(t['prerequisite']in keys or t['prerequisite']is None for t in out)
    assert all(t['row']<=6 and t['column']<=3 and 1<=t['max_rank']<=5 for t in out)
    for t in out:
        if t['key']=='summon_infernal':
            t['tooltip_rank_values']=[1.,1.2,1.4]
            t['tooltip_projection_source']={'function_range':'0x145946ee5..0x145946f35',
                'formula':'1 + 0.2 * saturating_sub(rank, 1)',
                'artifact':'artifacts/progression-restoration/talents-hit-procs.txt'}
    return out

def auxiliary_spells(pe):
    # Not part of the selectable 103-skill catalog. Priest Effect26 references
    # this separate literal SkillDefinition immediately after the racial table.
    rows=spells(pe,pe.catalogs()['zh-CN'],0x6cc6588,1,5,'priest')
    assert rows[0]['key']=='penance'
    rows[0]['source_role']='Priest capstone Effect26; not an upgrade-pool or spell-amulet entry'
    return rows

def gear(pe,zh,cid,cls):
    c=pe.ptr(pe.u64(pe.ptr(0x14703C2A0)+(cid-1)*8))
    pvp=pe.ptr(pe.u64(pe.ptr(0x14703C188)+(cid-1)*8))
    weapons=pe.ptr(pe.u64(c+0x78));nw=pe.u64(c+0x80)
    pw=pe.ptr(pe.u64(pvp+32));assert pe.u64(pvp+40)==nw
    wrows=[]
    for wi in range(nw):
        w=weapons+wi*144;bp=pe.ptr(pe.u64(w+0x58))
        wrows.append({'index':wi,'file_offset':hex(w),'raw_hex':pe.data[w:w+144].hex(),
                      'legendary_override_present':pe.u32(w),'legendary_subclass':pe.u32(w+4),
                      'item_class':pe.u32(w+0x68),'subclass':pe.u32(w+0x6c),
                      'inventory_type':pe.u32(w+0x70),'material':pe.u32(w+0x74),
                      'displays':[pe.u32(w+0x78+q*4)for q in range(5)],
                      'names':[pe.string(w+8+q*16)for q in range(5)],
                      'base_stats':[{'tag':pe.u32(bp+j*8),'value':f32(pe,bp+j*8+4)}for j in range(pe.u64(w+0x60))]})
    result=[]
    armor_bases=[(0x147039CDC,2),(0x147039CEC,2),(0x147039CFC,2),(0x147039D0C,2),
                 (0x147039D1C,2),(0x147039D2C,1),(0x147039D34,1),(0x147039D3C,3)]
    for slot in range(8+nw):
        wi=slot-8
        if slot<8:
            bp,bc=armor_bases[slot];bp=pe.ptr(bp)
            base=[{'tag':pe.u32(bp+j*8),'value':f32(pe,bp+j*8+4)}for j in range(bc)]
        else:base=wrows[wi]['base_stats']
        ap=pe.ptr(0x147039D54)+(slot%8)*16
        affix=[{'tag':pe.u32(ap+j*8),'value':f32(pe,ap+j*8+4)}for j in range(2)]
        for q in range(6):
            if q<5:
                disp=pe.u32(c+0x88+(q*8+slot)*4)if slot<8 else wrows[wi]['displays'][q]
                en=pe.string(c+q*24)if slot<8 else wrows[wi]['names'][q]
                name=zh.get(f'set.{cls}.{q}',en)if slot<8 else zh.get(f'weapon.{cls}.{wi}.{q}',en)
                raw_disp=disp
            else:
                raw_disp=pe.u32(pvp+48+slot*4)if slot<8 else pe.u32(pw+wi*48)
                disp=raw_disp or (pe.u32(c+0xE8+slot*4)if slot<8 else wrows[wi]['displays'][3])
                en=pe.string(pvp)if slot<8 else pe.string(pw+wi*48+8)
                name=zh.get(('set.pvp.'if slot<8 else'weapon.pvp.')+en,en)
            result.append({'id':100000+cid*1000+slot*100+q*10,'class_id':cid,'slot_index':slot,
                           'inventory_slot':([0,2,4,5,6,7,8,9][slot]if slot<8 else (15 if wi==0 else 16)),
                           'quality':q,'name_en':en,'name_zh':name,'display_raw':raw_disp,'display_id':disp,
                           'base_stats':base,'affix_stats':affix if q else[],
                           'base_scale':f32(pe,pe.ptr(0x14733B43C)+q*4)*.7,
                           'affix_scale':f32(pe,pe.ptr(0x14733B4A8)+q*4)*.7})
    return result,wrows,{'class_gear_va':hex(pe.va(c)),'class_pvp_va':hex(pe.va(pvp)),
                        'starter_armor_displays':[pe.u32(c+0x88+i*4)for i in range(8)],'weapon_count':nw}

def extract(pe,path):
    zh=pe.catalogs()['zh-CN'];rows=[]
    for i,(cls,cid,base,count,trees)in enumerate(CLASSES):
        off=0x6cc1c68+i*144;assert pe.string(off)==cls and pe.data[off+124]==cid
        ss=spells(pe,zh,base,count,cid,cls);gg,ww,meta=gear(pe,zh,cid,cls)
        rows.append({'class_id':cid,'key':cls,'name':pe.string(off+16),'name_zh':zh[f'class.{cls}.name'],
                     'class_record_offset':hex(off),'class_record_raw_hex':pe.data[off:off+128].hex(),
                     'base_hp':f32(pe,off+112),'class_stat_116_raw':f32(pe,off+116),'class_stat_120_raw':f32(pe,off+120),
                     'power_type_raw':pe.data[off+125],'initial_skill':pe.string(off+48),
                     'icon':pe.string(off+80),'color':pe.string(off+64),'blurb_zh':zh[f'class.{cls}.blurb'],
                     'spells':ss,'talents':talents(pe,zh,trees),'gear':gg,'weapons':ww,**meta})
    by_key={s['key']:s for c in rows for s in c['spells']}
    stable=MAGE_ORDER+[s['key']for s in rows[0]['spells']]+[s['key']for cls in EXTRA for c in rows if c['key']==cls for s in c['spells']]
    assert len(stable)==len(set(stable))==103
    for index,key in enumerate(stable):by_key[key]['stable_index']=index
    return {'source':str(path),'source_sha256':pe.sha,'read_only':True,'classes':rows,
            'auxiliary_spells':auxiliary_spells(pe),
            'stable_skill_order':stable,'interpretation_limits':[
                'Record bytes and numeric values are directly extracted; class_stat_116/120 remain unlabeled pending dispatch proof.',
                'Behavior byte 8 includes cone_of_cold and mind_flay; shared tag does not establish identical spatial/runtime behavior.',
                'Weapon source includes the second Rogue/Shaman equipment slot; those catalogs have 60 entries, not 54.',
                'Power type is the literal class record byte; class resource gameplay requires its original dispatch.',
            ]}

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe',type=Path,default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    parser.add_argument('--output',type=Path,default=ROOT/'crates/survivors_core/src/classes-source.json')
    parser.add_argument('--skip-amulets',action='store_true')
    args=parser.parse_args();pe=PE(args.exe);out=extract(pe,args.exe)
    pets(pe,out)
    if not args.skip_amulets:amulets(pe,out)
    generate_rust(out)
    generate_presentations(out)
    args.output.parent.mkdir(parents=True,exist_ok=True)
    args.output.write_text(json.dumps(out,ensure_ascii=False,indent=2)+'\n',encoding='utf8')
    print(json.dumps({'classes':len(out['classes']),'skills':len(out['stable_skill_order']),
                     'talents':sum(len(c['talents'])for c in out['classes']),
                     'gear':sum(len(c['gear'])for c in out['classes'])}))

if __name__=='__main__':main()
