"""Read-only, SHA-guarded extraction of the installed client's boss action tables.

Tables are decoded automatically. Rules in `machine_code_interpretation` are an
explicit human interpretation of the preserved LLVM disassembly, not decompilation.
The installed game and player saves are never opened for writing.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import struct

SHA = '0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c'
BASE = 0x140001400


def extract(exe):
    b = exe.read_bytes()
    assert hashlib.sha256(b).hexdigest() == SHA, 'Unsupported original executable SHA256'
    def u(o): return struct.unpack_from('<I', b, o)[0]
    def f(o): return struct.unpack_from('<f', b, o)[0]
    def q(o): return struct.unpack_from('<Q', b, o)[0]
    def string(o): return b[q(o)-BASE:q(o)-BASE+q(o+8)].decode('utf8')
    def abilities(o, n):
        return [dict(action=action(o+i*56), cooldown=f(o+i*56+48)) for i in range(n)]
    def action(o):
        tag=b[o+45]
        r={'raw_offset':hex(o), 'tag':tag, 'raw_hex':b[o:o+48].hex()}
        if tag==18:
            r.update(kind='sequence', spacing=f(o+16), actions=[action(q(o)-BASE+i*48) for i in range(q(o+8))])
        elif tag==0:
            r.update(kind='replace_abilities', abilities=abilities(q(o)-BASE,q(o+8)), spell_id=u(o+16), equipment_words=[u(o+i) for i in range(20,44,4)])
        elif tag==5: r.update(kind='summon', count=u(o))
        elif tag==22:
            r.update(kind='egg_sacs', behavior=u(o), hatch_count=u(o+4), hatch_enemy_index=q(o+8), model_index=q(o+16), count=u(o+24), spawn_radius=f(o+28), hp_fraction=f(o+32), lifetime=f(o+36))
        else:
            r['spell_id']=u(o)
            fields={3:('target_circle',['impact_spell_id','radius','cast','damage_factor']),6:('self_circle',['radius','damage_factor']),7:('charge',[]),8:('cone',['radius','angle_degrees','cast','damage_factor']),10:('scattered_circles',['count','radius','spread','cast','damage_factor']),13:('ring',['inner','outer','cast','damage_factor']),14:('whirlwind',['radius','duration','damage_factor']),19:('knockback_circle',['radius','damage_factor','knockback']),21:('blink',['offset'])}
            kind,names=fields[tag]
            r['kind']=kind
            for i,name in enumerate(names): r[name]=u(o+4+i*4) if name in ('impact_spell_id','count') else f(o+4+i*4)
        return r
    bosses=[]
    for i in range(5):
        o=0x6cb4a00+i*104
        phases=[]
        for j in range(q(o+56)):
            p=q(o+48)-BASE+j*72
            phases.append(dict(yell=string(p),threshold=f(p+64),action=action(p+16)))
        bosses.append(dict(id=u(o+64),name=string(o),display_id=u(o+68),scale=f(o+72),abilities=abilities(q(o+16)-BASE,q(o+24)),phases=phases))
    # These vectors are embedded data; the mapping from zone/boss to equipment
    # IDs is a manual reconstruction of 1458ce450 / 1459c3340 / 1459c95f0.
    groups=list(struct.unpack_from('<12Q',b,0x1470334a0-BASE))
    chances=list(struct.unpack_from('<6f',b,0x147035f1c-BASE))
    zone_bosses=[]
    for i in range(12):
        o=0x146cc0d08-BASE+i*240
        p=q(o+136)-BASE
        zone_bosses.append(dict(index=i,key=string(o+8),group=groups[i],bosses=[dict(index=j,id=u(p+j*104+64),final=bool(b[p+j*104+100])) for j in range(q(o+144))]))
    mage=q(0x14703c130-BASE+7*8)-BASE
    weapon_count=q(mage+128)
    pairs=[(z['index'],x['index']) for z in zone_bosses if z['group']==groups[0] for x in z['bosses'] if not x['final']]
    mage_loot=[]
    for boss in zone_bosses[0]['bosses']:
        slots=list(range(8,8+weapon_count)) if boss['final'] else [i for i in range(8) if i%len(pairs)==pairs.index((0,boss['index']))]
        mage_loot.append(dict(boss_id=boss['id'],gear_ids=[108000+slot*100+min(groups[0],5)*10 for slot in slots],base_probability=chances[groups[0]]))
    return dict(source=dict(path=str(exe),sha256=SHA,byte_length=len(b)),bosses=bosses,
        boss_gear_data=dict(zone_groups=groups,base_chance_by_group=chances,mage_weapon_count=weapon_count,zone_bosses=zone_bosses,elwynn_mage_candidates=mage_loot,mapping_notice='IDs reconstructed from the preserved helper machine code; not a literal loot ID table.'),
        machine_code_interpretation={
            'notice':'Manually interpreted x64 machine code; tables above are automatic structure reads.',
            'boss_scheduler':dict(va='0x145957b54..0x145958134',initial_cd_factor=.6,phase_replacement_cd='0.5*base_cd+1 (0x1459d65a0)',enrage_below_hp_fraction=.3,enrage_damage_factor=1.4,enrage_speed_factor=1.25,enrage_cooldown_factor=.7,phase_compare='strictly below; once per phase bit',cast_recovery=.4,physical_lock='0x1459563b2 skips AI/cooldown subtraction while actor+0x1c8 > now; separate from ability lock actor+0x48'),
            'action_dispatch':dict(va='0x14592c190..0x1459315f2',self_circle_cast=1.3,charge_cast=1,charge_speed=40,charge_extra_distance=6,charge_damage_factor=2,charge_width='clamp(model_scale*1.2,4,7)',whirlwind_cast=1,whirlwind_tick=.5,summon_radius=5,summon_types='600,600,601 repeated',scattered_circle_stagger=.35),
            'whirlwind':dict(va='0x14592ce03 / 0x145925d78 / 0x1458f7470',physical_lock=1,duration=2.5,tick=.5,pulses=5,expiration='exclusive; no sixth hit at end',speed_factor=1.35,center='follows living owner'),
            'egg_hatch':dict(va='0x145959bc8..0x145959c46',count=2,enemy_id=600,radius=1.5,model=dict(entry=9600,display=10056,scale=.7,table_va='0x146cc35e8'),condition='egg and owner alive at expiration; killing egg prevents hatch; owner death removes egg'),
            'double_cast':dict(va='0x145906e41..0x145907218',stat='Game+0x4c8',trigger='Only after successful ordinary automatic cast',extra_count='floor(p)+Bernoulli(fract(p)) when no active-effect tag24',special_effect='tag24 sums an integer K; fractional trials continue until first failure or K+1 successes',timing='Immediate same-frame calls of 0x1459317f0; skill record copied again for each extra cast; ordinary cooldown settled once afterward',guard='Game+0x92c=1 around all extra casts, cleared at 0x14590713a; suppresses recursive equipment triggers',imports='0x145d14697 -> floorf; 0x145d14661 -> truncf; positive p fraction is p-truncf(p)',evidence='player-auto-cast.txt'),
            'gear_settlement':dict(va='0x14587aeb2..0x14587af3a',timing='Each app update after Game.update, while Game exists, without win/loss predicate',drain='App+0x6a0/+0x6a8/+0x6b0 is Game+0x690 vector because Game starts at App+0x10; replace with empty vector before calling grant helper',grant_va='0x145872850',ownership='Sorted permanent owned-ID set searched/deduplicated and inserted at 0x145872a77..0x145872b23',persistence='Profile save helper 0x145831e10 called at0x14587321b when grant changes profile',scope='Verified human mage current mode; helper also contains race-dependent ID transforms not claimed fully ported',evidence=['gear-settlement-update-entry.txt','gear-settlement.txt','gear-grant-profile.txt']),
            'soulstone_revival':dict(va='0x145909cc3..0x145909f27',charge_field='Game+0x554; consume one on lethal damage',health_fraction=f(0x145ee037c-BASE),revival_visual_spell=21169,invulnerability='No immunity buff added by this branch; the separate active-effect tag19 path above can add immunity and must not be conflated with Soulstone',pulse=dict(filter_va='0x1459cf8c0',condition='alive and squared planar distance strictly less than radius_squared',radius_squared=f(0x14732f66c-BASE),base_damage=f(0x145f043e0-BASE),multiplier='Game+0x494 global damage factor',spell_id=15237,school=1,critical=False),evidence=['hero-damage-revival.txt','revival-area-filter.txt']),
            'boss_permanent_gear':dict(va='0x14594b8f0..0x14594bb92',candidates='0x1458ce450; non-final armor slot i in 0..8 where i % same-group-nonfinal-boss-count == boss-pair-index; final boss all class weapon slots starting at8',id='100000+class_id*1000+slot*100+min(zone_group,5)*10',chance='(base_chance_by_group+keen_rank*0.05)*difficulty_factor; independent draw per candidate',difficulty_factor='min(1+0.05*(hp_percent-100)/100+0.4*(damage_percent-100)/100+0.6*(speed_percent-100)/100+2*(density_percent-100)/100,2)',normal_factor=1,recipient='Game+0x690 pending permanent gear IDs; not a run jewelry offer and not a random gear-quality roll',profile_bonus='Game+0x2a0 derives from profile key keen (0x1458c3546..0x1458c355b), written aggregate+0x28 at0x1458c3899, copied through Menu14f8 / RunConfigf0; not in-run jewelry luck',evidence=['boss-loot-disassembly.txt','boss-loot-table.txt','boss-loot-pair-items.txt','boss-loot-zone-pairs.txt','profile-drop-bonus.txt']),
            'horde_scheduler':dict(va='0x14595fdaa..0x1459614b9',first_seconds=60,interval='max(60-1.5*minute,35)',selection='uniform four patterns excluding previous',count_factor='0.6*density_percent/100 in normal single player',enemy_filter='available ordinary candidates with spawn_cost<=1.2; fallback all available ordinary candidates',filter_va='0x1459ccb40',
                patterns=[dict(id=0,kind='surround',count='max(floor((12+2.5*m)*factor),1)',radius=26,angle='i/count*TAU',fallback='radius -= 2 until 8'),dict(id=1,kind='rush',count='max(floor((10+2*m)*factor),1)',enemy='fastest eligible',radius=34,spacing=2.6,rows=2,distance='2*actual_spawn_distance+12',speed_multiplier=1.4,formation='columns=ceil(count/2),row spacing4; crossing target opposite side',fallback='radius -= 2 until 14'),dict(id=2,kind='frontal_arc',count='max(floor((10+2*m)*factor),1)',radius=30,angle='movement_heading-1.2+(i+.5)*2.4/count; random heading when velocity²<=4',fallback='radius -= 2 until 10'),dict(id=3,kind='cluster',count='max(floor((5+.8*m)*factor),2)',radius=32,placement='angle=i*2.4, radius=1+1.6*sqrt(i) about random anchor',enemy='normal weighted choice',fallback='anchor radius -= 2 until 14')]),
        })


def rust_content(data):
    spell_ids=set()
    def visit(value):
        if isinstance(value,dict):
            for key,item in value.items():
                if key in ('spell_id','impact_spell_id') and item: spell_ids.add(item)
                visit(item)
        elif isinstance(value,list):
            for item in value: visit(item)
    visit(data['bosses'])
    def number(v):
        s=format(v,'.7g')
        return s if '.' in s else s+'.0'
    def ability(v): return 'Ability{cooldown:'+number(v['cooldown'])+',action:'+action(v['action'])+'}'
    def action(x):
        kind=x['kind']
        value=lambda key:number(x[key])
        if kind=='sequence': return 'Action::Sequence{spacing:'+value('spacing')+',actions:vec!['+','.join(action(v)for v in x['actions'])+']}'
        if kind=='replace_abilities': return 'Action::Replace{spell:'+str(x['spell_id'])+',main:'+str(x['equipment_words'][3])+',off:'+str(x['equipment_words'][5])+',abilities:vec!['+','.join(ability(v)for v in x['abilities'])+']}'
        if kind=='summon': return 'Action::Summon('+str(x['count'])+')'
        if kind=='egg_sacs': return 'Action::Eggs{entry:9600,hatch_index:0,'+','.join(n+':'+(str(x[n])if n in ['count','hatch_count']else value(n))for n in ['count','hp_fraction','lifetime','hatch_count'])+',radius:'+value('spawn_radius')+'}'
        variants={'self_circle':('Circle',['radius','damage_factor']),'knockback_circle':('Circle',['radius','damage_factor','knockback']),'cone':('Cone',['radius','angle_degrees','cast','damage_factor']),'target_circle':('Target',['impact_spell_id','radius','cast','damage_factor']),'scattered_circles':('Scatter',['count','radius','spread','cast','damage_factor']),'ring':('Ring',['inner','outer','cast','damage_factor']),'whirlwind':('Whirl',['radius','duration','damage_factor']),'charge':('Charge',[]),'blink':('Blink',['offset'])}
        variant,names=variants[kind]
        out='Action::'+variant+'{spell:'+str(x['spell_id'])
        for name in names:
            field={'damage_factor':'mult','angle_degrees':'angle','impact_spell_id':'impact'}.get(name,name)
            out+=','+field+':'+(str(x[name])if name in ['impact_spell_id','count']else value(name))
        if kind=='self_circle': out+=',knockback:0.0'
        return out+'}'
    ids=['Hogger','MotherFang','RhahkZor','MrSmite','EdwinVanCleef']
    s='// Extracted fixed-client records; see scripts/extract_original_boss_hordes.py.\n'
    s+='pub const BOSS_VISUAL_SPELLS:&[u32]=&['+','.join(map(str,sorted(spell_ids)))+'];\n'
    s+='fn original_abilities(id:BossId)->Vec<Ability>{match id{\n'
    for ident,boss in zip(ids,data['bosses']): s+='BossId::'+ident+'=>vec!['+','.join(ability(v)for v in boss['abilities'])+'],\n'
    s+='}}\nfn original_phases(id:BossId)->Vec<PhaseAction>{match id{\n'
    for ident,boss in zip(ids,data['bosses']): s+='BossId::'+ident+'=>vec!['+','.join('PhaseAction{threshold:'+number(v['threshold'])+',action:'+action(v['action'])+'}'for v in boss['phases'])+'],\n'
    return s+'}}\n'


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('--exe',type=Path,default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
    p.add_argument('--output',type=Path,default=Path('artifacts/content-restoration/original-boss-hordes.json'))
    p.add_argument('--rust-output',type=Path,help='Optional generated boss_horde_data.rs; requires explicit output path')
    args=p.parse_args()
    data=extract(args.exe)
    args.output.parent.mkdir(parents=True,exist_ok=True)
    args.output.write_text(json.dumps(data,ensure_ascii=False,indent=2)+'\n',encoding='utf8')
    if args.rust_output: args.rust_output.write_text(rust_content(data),encoding='utf8')
    print(f'Extracted {len(data["bosses"])} boss records -> {args.output}')
