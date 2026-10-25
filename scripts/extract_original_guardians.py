"""SHA-guarded, read-only guardian record extraction. Machine-code interpretations retain their VAs."""
import argparse, hashlib, json, struct
import os
from pathlib import Path
from extract_original_equipment import PE
SHA='0258b8a43d9ba3170b15e5fc07a646a606eb2972a5dd6aa0e6349a07ec390e2c'
def extract(path):
 p=PE(path); assert hashlib.sha256(p.data).hexdigest()==SHA, 'Unsupported executable'
 def action(o):
  tag=p.data[o+45]; r={'va':hex(p.va(o)), 'tag':tag,'raw_hex':p.data[o:o+48].hex()}
  if tag==18:r.update(kind='sequence',spacing=p.f32(o+16),actions=[action(p.ptr(p.u64(o))+i*48) for i in range(p.u64(o+8))])
  elif tag==5:r.update(kind='summon',count=p.u32(o))
  else:
   r['spell']=p.u32(o)
   kind,names={7:('charge',[]),8:('cone',['radius','angle','cast','mult']),10:('scatter',['count','radius','spread','cast','mult']),11:('ground',['persistent_spell','radius','warning_delay','cast','mult','duration','dot']),19:('circle',['radius','mult','knockback'])}[tag]
   r['kind']=kind
   for i,n in enumerate(names):r[n]=p.u32(o+4+i*4) if n in ('count','persistent_spell') else p.f32(o+4+i*4)
  return r
 records=[]
 for entry,va in [(609,0x146cc9b40),(610,0x146cc9b78),(611,0x146cc9bb0)]:
  o=p.ptr(va);e=0x6cb3d00+(entry-600)*80
  abilities=[{'cooldown':p.f32(p.ptr(p.u64(o))+i*56+48),'action':action(p.ptr(p.u64(o))+i*56)}for i in range(p.u64(o+8))]
  phases=[]
  for i in range(p.u64(o+40)):
   a=p.ptr(p.u64(o+32))+i*72;phases.append({'threshold':p.f32(a+64),'yell':p.string(a),'action':action(a+16)})
  records.append({'entry':entry,'name':p.string(e+16),'display':p.u32(e+36),'scale':p.f32(e+40),'base_hp':p.f32(e+48),'base_damage':p.f32(e+52),'attack_interval':p.f32(e+56),'speed':p.f32(e+60),'definition_va':hex(va),'abilities':abilities,'phases':phases})
 return {'source':{'path':str(path),'sha256':SHA,'bytes':len(p.data)},'guardians':records,'machine_code_interpretation':{
  'placement':{'va':'0x14591b032..0x14591c94a','count':4,'entries':[609,610,611,609],'center_wow':[-9396,-633],'heading':1.6,'angle':'heading+PI/4+i*TAU/4','radius':120,'radial_candidates':[.70,.62,.54,.46,.38],'fallback':.50,'first_spawn_seconds':20,'terrain_adapter':'Original samples collision mask4 and ground heights; Myth uses core ground surface and obstacle collision.'},
  'state':{'va':'0x14584ced0..0x14584d1d0','wake_distance':20,'home_tolerance':3,'leash_distance':97.5,'damaged_wakes':True,'leash':'reset ability CDs to .5*base, heal full, clear statuses, return home','polymorph_immune':True},
  'health':{'va':'0x145983510','anchors':[[3,3600],[6,9000],[9,17000],[12,28000]],'early':'first_hp*(.6+.4*minute/first_minute)','later':'linear interpolate; extrapolate final segment after last nonfinal boss','formula':'max(curve*.6,base_hp*(1+.12*m+.009*m*m)*2.5)*zone_power*3*(1+.25*guardian_kills)'},
  'damage':{'va':'0x1459839d0','formula':'base_damage*(1+.08*m+.004*m*m)*sqrt(zone_power)*1.4*(1+.05*guardian_kills)'},
  'spawn':{'va':'0x145981fe0','model_scale_factor':1.35,'attack_range':'model_scale*1.2+2.2','initial_melee_and_ability_cd_factor':.5},
  'reward':{'va':'0x14595046e..0x145950677','drain_va':'0x145919c04..0x145919d13','respawn_seconds':180,'gold':'25+5*guardian_kills (count already incremented)','experience':'max(1,xp_to_next(level)-current_xp); grants one level directly, no ordinary XP orb','jewelry':'one free Guardian offer with source quality bonus .25','gear':'no permanent armor from this branch','visual_spell':8174},
  'minimap':{'identity':'guardian; lair is retained while empty','states':['dormant','awake','empty'],'guidance':'nearest occupied lair, else soonest respawn'},
  'chest':{'va':'0x1459543a0','gameobject_entry':9005,'gameobject_display':259,'scale':1.,'model_path':'World\\SkillActivated\\Containers\\TreasureChest01.mdx'},
  'coverage':'Normal single-player Elwynn; multiplayer/endless difficulty branches not claimed.'}}
def rust(data):
 def num(v):return repr(float(v))
 def a(x):
  k=x['kind']
  if k=='sequence':return 'Action::Sequence{spacing:'+num(x['spacing'])+',actions:vec!['+','.join(a(v)for v in x['actions'])+']}'
  if k=='summon':return 'Action::Summon('+str(x['count'])+')'
  names={'charge':[],'cone':['radius','angle','cast','mult'],'scatter':['count','radius','spread','cast','mult'],'circle':['radius','mult','knockback'],'ground':['radius','cast','mult','duration','dot']}[k]
  return 'Action::'+k.title()+'{spell:'+str(x['spell'])+''.join(','+n+':'+(str(x[n])if n=='count'else num(x[n]))for n in names)+'}'
 out='// Generated from SHA-checked client data by scripts/extract_original_guardians.py.\n'
 out+='fn abilities(entry:u32)->Vec<Ability>{match entry{\n'
 for g in data['guardians']:out+=str(g['entry'])+'=>vec!['+','.join('Ability{cooldown:'+num(v['cooldown'])+',action:'+a(v['action'])+'}' for v in g['abilities'])+'],\n'
 out+='_=>vec![]}}\nfn phases(entry:u32)->Vec<(f32,Action)>{match entry{\n'
 for g in data['guardians']:out+=str(g['entry'])+'=>vec!['+','.join('('+num(v['threshold'])+','+a(v['action'])+')'for v in g['phases'])+'],\n'
 return out+'_=>vec![]}}\n'
if __name__=='__main__':
 ap=argparse.ArgumentParser();ap.add_argument('--exe',type=Path,default=Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")));ap.add_argument('--output',type=Path,default=Path('artifacts/progression-restoration/guardians-source.json'));ap.add_argument('--rust-output',type=Path);args=ap.parse_args();d=extract(args.exe);args.output.write_text(json.dumps(d,ensure_ascii=False,indent=2)+'\n',encoding='utf8')
 if args.rust_output:args.rust_output.write_text(rust(d),encoding='utf8')
 print('Extracted',len(d['guardians']),'guardians; source untouched')
