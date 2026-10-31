"""SHA0258 complete zone extraction and deterministic renderer-free tables.

No installation or save is modified. Unknown action records are retained and
rejected by the companion action generator rather than silently discarded.
"""
import argparse,json,re,math
from pathlib import Path
from extract_duskwood import extract,DEFAULT_EXE
ROOT=Path(__file__).resolve().parents[1]
REGIONS=['Elwynn','Duskwood','WarsongGulch','Ungoro','ArathiBasin','Feralas','GurubashiArena','ScarletMonastery','AlteracValley','BlackrockMountain','AhnQiraj','Naxxramas']
# Map.dbc directory names verified by map_source_probe against the actual MPQs.
MAP_DIRS={0:'Azeroth',1:'Kalimdor',489:'PVPZone03',529:'PVPZone04',189:'MonasteryInstances',30:'PVPZone01',533:'Stratholme Raid'}
BOSS_NAMES=[['Hogger','MotherFang','RhahkZor','MrSmite','EdwinVanCleef'],['Naraxis','MorLadim','Stitches','Lupos','MorbentFel'],['DoomguardCommander','MannorothsHerald','Varimathras','LordHelnurath','LordKazzak'],['RavasaurMatriarch','Uhkloc','Larkorwi','TyrantDevilsaur','KingMosh'],['Kovork','NimarTheSlayer','MarezCowl','LordFalconcrest','LordAlidenPerenolde'],['ZevrimThornhoof','AlzzinTheWildshaper','TendrisWarpwood','Immolthar','KingGordok'],['HighPriestessJeklik','HighPriestVenoxis','BloodlordMandokir','JindoTheHexxer','HakkarTheSoulflayer'],['HoundmasterLoksey','ArcanistDoan','Herod','ScarletCommanderMograine','HighInquisitorWhitemane'],['KorrakTheBloodrager','IvusTheForestLord','LokholarTheIceLord','GlaciusTheFrozenTitan','Azuregos'],['GeneralAngerforge','WarchiefRendBlackhand','EmperorDagranThaurissan','MajordomoExecutus','Nefarian'],['Kurinnaxx','GeneralRajaxx','PrincessHuhuran','OssirianTheUnscarred','Cthun'],['AnubRekhan','NothThePlaguebringer','Patchwerk','Sapphiron','KelThuzad']]
def num(v):
 if math.isinf(v):return 'f32::INFINITY' if v>0 else 'f32::NEG_INFINITY'
 s=format(v,'.7g');return s if '.' in s or 'e' in s else s+'.0'
def q(v):return json.dumps(v,ensure_ascii=False)
def key(v):return re.sub(r'(?<!^)(?=[A-Z])','_',v).lower()
def enum(name,variants,default=False):
 return '#[derive(Clone, Copy, Debug, '+('Default, ' if default else '')+'PartialEq, Eq, PartialOrd, Ord, Hash)]\npub enum '+name+' {\n'+''.join(('    #[default]\n' if default and i==0 else '')+'    '+v+',\n' for i,v in enumerate(variants))+'}\n'
def matchfn(name,ret,values,variants=REGIONS):
 prefix='#[allow(clippy::approx_constant)] // Exact SHA0258 zone headings, not calculated PI angles.\n' if name=='heading' else ''
 return prefix+'pub const fn '+name+'(self) -> '+ret+' { match self { '+','.join('Self::'+v+'=>'+x for v,x in zip(variants,values))+' } }\n'

def guardian_pattern(guardians):
 entries=[g['entry'] for g in guardians]
 ordered=sorted(set(entries))
 if len(ordered)>=3 and ordered==list(range(ordered[0],ordered[-1]+1)):
  return str(ordered[0])+'..='+str(ordered[-1])
 return '|'.join(map(str,entries))
def identity(data,name,native=False):
 out=enum(name,REGIONS,True)+'impl '+name+' {\npub const ALL:[Self;12]=['+','.join('Self::'+v for v in REGIONS)+'];\n'
 out+='pub const fn raw(self)->u8{self as u8}\npub const fn from_raw(raw:u8)->Option<Self>{match raw{'+','.join(str(i)+'=>Some(Self::'+v+')' for i,v in enumerate(REGIONS))+',_=>None}}\n'
 out+='pub fn from_key(key:&str)->Option<Self>{Self::ALL.into_iter().find(|v|v.key()==key)}\n'
 for field,ret,values in [('key',"&'static str",[q(d['zone']['key']) for d in data]),('name_zh',"&'static str",[q(d['zone']['name_zh']) for d in data]),('heading','f32',[num(d['zone']['heading']) for d in data]),('battlefield_radius','f32',[num(d['zone']['radius']) for d in data])]:out+=matchfn(field,ret,values)
 if native:
  for field,ret,values in [('center_wow','[f32;3]',['['+','.join(num(x) for x in d['zone']['spawn_xyz'])+']' for d in data]),('map_id','u32',[str(d['zone']['map_id']) for d in data]),('area_id','u32',[str(d['zone']['area_id']) for d in data]),('map_directory',"&'static str",[q(MAP_DIRS[d['zone']['map_id']]) for d in data]),('loading_texture',"&'static str",[q(d['zone']['loading_texture_key']) for d in data]),('title',"&'static str",[q(d['zone']['name_en']+' — '+d['zone']['subtitle_en']) for d in data]),('source_record',"&'static str",[q('SHA0258 zone row '+d['zone']['file_offset']) for d in data])]:out+=matchfn(field,ret,values)
  out+='fn static_asset_key(self,category:&str,index:usize,stem:&str)->String{if self==Self::Elwynn{format!("{category}/{index}-{stem}")}else{format!("{category}/{}/{index}-{stem}",self.key())}}\n'
 else:
  for field,ret,values in [('hp_multiplier','f32',[num(d['zone']['hp_multiplier']) for d in data]),('late_hp_factor','f32',[num(d['zone']['late_hp_factor']) for d in data]),('gear_quality','u8',[str(d['permanent_gear']['zone_group']) for d in data]),('gear_drop_chance','f32',[num(d['permanent_gear']['base_probability']) for d in data]),('gear_drop_slots','[usize;5]',['['+','.join(str(b['slots'][0]) for b in d['permanent_gear']['classes'][0]['drops'])+']' for d in data]),('guardian_entries','[u32;3]',['['+','.join(str(g['entry']) for g in d['guardians'])+']' for d in data])]:out+=matchfn(field,ret,values)
 return out+'}\n'
def encounters(data):
 out='// Generated by extract_all_regions.py; literal fixed SHA0258 tables.\nuse super::{BossId,BossEncounter,EnemyArchetype,RangedAttack};\nuse crate::RegionId;\n'
 for what in ['enemies','bosses']:
  out+='pub fn region_'+what+'(id:RegionId)->Vec<'+('EnemyArchetype' if what=='enemies' else 'BossEncounter')+'>{match id{\n'
  for i,d in enumerate(data):
   out+='RegionId::'+REGIONS[i]+'=>vec![\n'
   for j,x in enumerate(d[what]):
    if what=='enemies':
     r=x['ranged'];r=('Some(RangedAttack{spell_id:'+str(r['spell_id'])+',range:'+num(r['range'])+',cast_time:'+num(r['cast'])+'})') if r else 'None'
     out+='EnemyArchetype{id:'+str(x['id'])+',name:'+q(x['name_en'])+',name_zh:'+q(x['name_zh'])+','+','.join(n+':'+num(x[k]) for n,k in [('hp','base_hp'),('damage','base_damage'),('attack_interval','attack_interval'),('speed','speed_yards_s'),('xp','xp'),('spawn_cost','spawn_cost')])+',attack_range:'+num(x['scale']*1.2+2.2)+',radius:'+('0.85' if x['elite'] else '0.55')+',first_seconds:'+num(x['first_minute']*60)+',elite:'+str(x['elite']).lower()+',ranged:'+r+'},\n'
    else:out+='BossEncounter{id:BossId::'+BOSS_NAMES[i][j]+',spawn_seconds:'+num(x['spawn_minute']*60)+',hp:'+num(x['base_hp'])+',damage:'+num(x['base_damage'])+',speed:'+num(x['speed_yards_s'])+',radius:1.2,attack_range:'+num(min(x['scale']*1.5+3.5,9))+',attack_interval:2.0,xp:60.0,final_boss:'+str(x['final_boss']).lower()+'},\n'
   out+='],\n'
  out+='}}\n'
 out+='pub const fn actor_scale(entry:u32)->f32{match entry{'+','.join(str(x['id'])+'=>'+num(x['scale']) for d in data for x in d['enemies']+d['bosses'])+',_=>1.0}}\n'
 return out
def boss_ids(data):
 names=sum(BOSS_NAMES,[]);bosses=[b for d in data for b in d['bosses']]
 out=enum('BossId',names)+'impl BossId{\n'
 for name,subset in [('ELWYNN',names[:5]),('DUSKWOOD',names[5:10]),('ALL',names)]:out+='pub const '+name+':[Self;'+str(len(subset))+']=['+','.join('Self::'+v for v in subset)+'];\n'
 out+='pub const fn index(self)->usize{self as usize}\npub const fn stage(self)->usize{self.index()%5}\n'
 for field,ret,values in [('original_id','u32',[str(b['id']) for b in bosses]),('key',"&'static str",[q(key(n)) for n in names]),('name',"&'static str",[q(b['name_en']) for b in bosses]),('name_zh',"&'static str",[q(b['name_zh']) for b in bosses])]:out+=matchfn(field,ret,values,names)
 return out+'}\n'
def actors(data):
 out='// Generated from fixed SHA0258 zone records.\npub const REGION_ACTOR_DISPLAYS:&[(&str,u32,u32,f32)]=&[\n'
 for i,d in enumerate(data):
  for j,x in enumerate(d['bosses']):out+='('+q(key(BOSS_NAMES[i][j]))+','+str(x['id'])+','+str(x['display_id'])+','+num(x['scale'])+'),\n'
  for x in d['enemies']:out+='('+q('enemy_'+str(x['id']))+','+str(x['id'])+','+str(x['display_id'])+','+num(x['scale'])+'),\n'
 out+='];\npub fn region_actor_names(id:crate::assets::content::native_region::RegionIdentity)->&\'static [&\'static str]{match id{\n'
 for i,d in enumerate(data):
  objects=set()
  def visit(x):
   if isinstance(x,dict):
    if 'model_index' in x:objects.add('enemy_'+str(9600+x['model_index']))
    for v in x.values():visit(v)
   elif isinstance(x,list):
    for v in x:visit(v)
  visit(d['bosses']);visit(d['guardians'])
  names=[key(n) for n in BOSS_NAMES[i]]+['enemy_'+str(x['id']) for x in d['enemies']]+['sheep','water_elemental']+sorted(objects)
  out+='crate::assets::content::native_region::RegionIdentity::'+REGIONS[i]+'=>&['+','.join(q(x) for x in names)+'],\n'
 return out+'}}\n'

def actions(data):
 from extract_duskwood import rust_actions
 out='// Generated from SHA0258 by extract_all_regions.py; no unknown action is discarded.\n'
 for i,d in enumerate(data[2:],2):out+=rust_actions(d,BOSS_NAMES[i],'zone_'+d['zone']['key'])
 for suffix,ret in [('abilities','Vec<Ability>'),('phases','Vec<PhaseAction>')]:
  out+='fn all_region_'+suffix+'(id:BossId)->'+ret+'{match id.index()/5{'+','.join(str(i)+'=>zone_'+d['zone']['key']+'_'+suffix+'(id)' for i,d in enumerate(data[2:],2))+',_=>unreachable!("unsupported regional boss"),}}\n'
 for suffix,ret in [('abilities','Vec<Ability>'),('phases','Vec<(f32,Action)>')]:
  out+='pub(super) fn all_region_guardian_'+suffix+'(entry:u32)->'+ret+'{match entry{'+','.join(guardian_pattern(d['guardians'])+'=>zone_'+d['zone']['key']+'_guardian_'+suffix+'(entry)' for d in data[2:])+',_=>vec![],}}\n'
 spells=set()
 def visit(x):
  if isinstance(x,dict):
   for k,v in x.items():
    if k in ['spell_id','impact_spell_id'] and isinstance(v,int) and v:spells.add(v)
    visit(v)
  elif isinstance(x,list):
   for v in x:visit(v)
 visit(data)
 out+='pub const BOSS_VISUAL_SPELLS:&[u32]=&['+','.join(map(str,sorted(spells)))+'];\n'
 out+='fn region_object_name(entry:u32)->&\'static str {match entry{'+','.join(str(x['entry'])+'=>'+q(x['name_zh']) for x in data[0]['summoned_objects'])+',_=>"机关",}}\n'
 return out
def write_tables(data):
 core=ROOT/'crates/survivors_core/src';native=ROOT/'crates/survivors_client/src/assets/content'
 p=core/'content/identity.rs';s=p.read_text(encoding='utf8');start=s.rfind('#[derive',0,s.index('pub enum RegionId'));end=s.index('impl Config',start)
 s=s[:start]+identity(data,'RegionId')+s[end:]
 old='''        if region_id == RegionId::Duskwood {
            config.zone_multiplier = 0.97;
            config.enemy_types = crate::encounter::duskwood_enemies();
            config.bosses = crate::encounter::duskwood_bosses();
        }'''
 s=s.replace(old,'''        config.zone_multiplier = region_id.hp_multiplier();
        config.battlefield_radius = Some(region_id.battlefield_radius());
        config.arena_half_size = region_id.battlefield_radius() + 16.;
        config.enemy_types = crate::encounter::region_enemies(region_id);
        config.bosses = crate::encounter::region_bosses(region_id);
        config.victory_seconds = config.bosses.last().map_or(960., |b| b.spawn_seconds);''')
 if 'config.victory_seconds = config.bosses.last()' not in s:
  s=s.replace('        config.bosses = crate::encounter::region_bosses(region_id);','        config.bosses = crate::encounter::region_bosses(region_id);\n        config.victory_seconds = config.bosses.last().map_or(960., |b| b.spawn_seconds);')
 p.write_text(s,encoding='utf8')
 p=core/'content/encounter/mod.rs';s=p.read_text(encoding='utf8');start=s.index('#[derive');end=s.index('#[derive(Clone, Debug, PartialEq)]\npub struct BossEncounter',start);s=s[:start]+boss_ids(data)+'\n'+s[end:]
 if 'mod region_data;' not in s:s+='\nmod region_data;\npub use region_data::{region_enemies,region_bosses,actor_scale};\n'
 p.write_text(s,encoding='utf8');(core/'content/encounter').mkdir(parents=True,exist_ok=True);(core/'content/encounter/region_data.rs').write_text(encounters(data),encoding='utf8')
 (core/'simulation/all_region_actions_data.rs').write_text(actions(data),encoding='utf8')
 p=native/'native_region.rs';s=p.read_text(encoding='utf8');start=s.index('#[derive');end=s.index('#[cfg(test)]',start);s=s[:start]+identity(data,'RegionIdentity',True)+'\n'+s[end:];p.write_text(s,encoding='utf8')
 (native/'region_actors.rs').write_text(actors(data),encoding='utf8')
if __name__=='__main__':
 a=argparse.ArgumentParser();a.add_argument('--source',type=Path);a.add_argument('--exe',type=Path,default=DEFAULT_EXE);a.add_argument('--write-rust',action='store_true');args=a.parse_args()
 data=json.loads(args.source.read_text(encoding='utf8')) if args.source else [extract(args.exe,i) for i in range(12)]
 if not args.source:
  out=ROOT/'artifacts/content-expansion/all-regions-source.json';out.parent.mkdir(exist_ok=True);out.write_text(json.dumps(data,ensure_ascii=False,indent=2)+'\n',encoding='utf8')
 if args.write_rust:write_tables(data)
 print(f'{len(data)} regions; {sum(len(r["bosses"]) for r in data)} bosses; {sum(len(r["enemies"]) for r in data)} enemy records')
