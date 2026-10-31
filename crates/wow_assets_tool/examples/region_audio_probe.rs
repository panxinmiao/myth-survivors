//! Exact original AreaTable/ZoneMusic/SoundAmbience/WMOAreaTable audio closure.
//! This inventories possible subzones; it does not claim the avatar entered each one.
use anyhow::{ensure, Result};
use benilla_formats as bf;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use survivors_client::assets::content::native_region::RegionIdentity;

fn main() -> Result<()> {
    let mut chain = bf::Chain::open(Path::new("Data"))?;
    // Audio recovery deliberately bypasses local patch re-encodes. The exact
    // original SoundEntries path must exist in the official sound.MPQ itself.
    let args: Vec<_> = std::env::args().collect();
    let source_archive = if args.iter().any(|arg| arg == "--patch-only") {
        "patch.MPQ"
    } else {
        "sound.MPQ"
    };
    let supplement = bf::Chain::open(
        &Path::new("WoW-1.12.1/Data").join(source_archive),
    )?;
    let export = args.iter().any(|arg| arg == "--export-missing-sound");
    let area_table = bf::load_area_table_catalog(&mut chain)?;
    let audio = bf::load_area_sound_catalog(&mut chain)?;
    let sounds = bf::load_sound_kit_catalog(&mut chain)?;
    let wmo = chain.read(r"DBFilesClient\WMOAreaTable.dbc")?;
    let u32at = |bytes: &[u8], o| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    ensure!(&wmo[..4] == b"WDBC", "invalid WMOAreaTable");
    let record_count = u32at(&wmo, 4) as usize;
    let record_size = u32at(&wmo, 12) as usize;
    ensure!(
        record_size >= 80 && 20 + record_count * record_size <= wmo.len(),
        "invalid WMOAreaTable bounds"
    );
    let mut owners = BTreeMap::<u32, Vec<String>>::new();
    let mut regions = Vec::new();
    for region in RegionIdentity::ALL {
        let top = area_table
            .top_zone(region.area_id())
            .unwrap_or(region.area_id());
        let ids: BTreeSet<_> = area_table
            .rows_in_order()
            .filter(|(id, row)| {
                row.map_id == region.map_id() && area_table.top_zone(*id) == Some(top)
            })
            .map(|(id, _)| id)
            .chain([region.area_id()])
            .collect();
        let mut areas = Vec::new();
        for id in &ids {
            let Some(raw) = audio.area(*id) else {
                continue;
            };
            let Some(resolved) = audio.resolve(*id) else {
                continue;
            };
            let music = resolved.music.map(|m| {
                for (phase,kit) in m.sounds.into_iter().enumerate().filter(|(_,id)|*id!=0) { owners.entry(kit).or_default().push(format!("{}:area:{id}:music:{phase}",region.key())); }
                json!({"id":m.id,"set_name":m.set_name,"sounds_day_night":m.sounds,"silence_min_ms":m.silence_min,"silence_max_ms":m.silence_max})
            });
            let ambience = resolved.ambience.map(|a| {
                for (phase, kit) in a.kits.into_iter().enumerate().filter(|(_, id)| *id != 0) {
                    owners
                        .entry(kit)
                        .or_default()
                        .push(format!("{}:area:{id}:ambience:{phase}", region.key()));
                }
                json!({"id":a.id,"kits_day_night":a.kits})
            });
            let intro = resolved.intro.map(|i| {
                if i.sound_id!=0 { owners.entry(i.sound_id).or_default().push(format!("{}:area:{id}:intro",region.key())); }
                json!({"id":i.id,"kit":i.sound_id,"priority":i.priority,"min_delay_minutes":i.min_delay_minutes})
            });
            areas.push(json!({"area_id":id,"name":raw.name,"parent":raw.parent,"raw_music":raw.zone_music,"raw_ambience":raw.ambience,"raw_intro":raw.intro_sound,"music":music,"ambience":ambience,"intro":intro,"sound_provider_dry_underwater":resolved.sound_provider}));
        }
        let mut interiors = Vec::new();
        for row in wmo[20..20 + record_count * record_size].chunks_exact(record_size) {
            let at = |column: usize| u32at(row, column * 4);
            if !ids.contains(&at(10)) {
                continue;
            }
            let owner = format!(
                "{}:wmo:{}:nameset:{}:group:{}",
                region.key(),
                at(1),
                at(2),
                at(3)
            );
            if let Some(m) = audio.zone_music(at(7)) {
                for kit in m.sounds.into_iter().filter(|id| *id != 0) {
                    owners
                        .entry(kit)
                        .or_default()
                        .push(owner.clone() + ":music");
                }
            }
            if let Some(a) = audio.ambience_row(at(6)) {
                for kit in a.kits.into_iter().filter(|id| *id != 0) {
                    owners
                        .entry(kit)
                        .or_default()
                        .push(owner.clone() + ":ambience");
                }
            }
            if let Some(i) = audio.intro(at(8)) {
                if i.sound_id != 0 {
                    owners
                        .entry(i.sound_id)
                        .or_default()
                        .push(owner.clone() + ":intro");
                }
            }
            interiors.push(json!({"id":at(0),"wmo_id":at(1),"name_set":at(2),"group_id":at(3),"sound_provider_dry_underwater":[at(4),at(5)],"ambience_id":at(6),"music_id":at(7),"intro_id":at(8),"area_id":at(10)}));
        }
        regions.push(json!({"region":region.key(),"map_id":region.map_id(),"source_area_id":region.area_id(),"top_area_id":top,"areas":areas,"possible_wmo_overrides":interiors}));
    }
    let mut kits = Vec::new();
    let mut missing = Vec::new();
    for (id, owners) in owners {
        let Some(kit) = sounds.get(id) else {
            missing.push(json!({"kit":id,"error":"SoundEntries row missing","owners":owners}));
            continue;
        };
        let files: Vec<Value> = kit.files.iter().map(|(path,weight)| {
            match chain.read(path) {
                Ok(bytes)=>json!({"path":path,"weight":weight,"bytes":bytes.len(),"archive":chain.find_file_archive(path),"available":true}),
                Err(e)=>{
                    let supplemental = match supplement.read(path) {
                        Ok(bytes)=> {
                            let export_path = if export {
                                let destination = Path::new("artifacts/all-content/audio-recovered").join(source_archive).join(path.replace('\\', "/"));
                                if let Some(parent) = destination.parent() { std::fs::create_dir_all(parent).unwrap(); }
                                std::fs::write(&destination, &bytes).unwrap();
                                Some(destination)
                            } else { None };
                            json!({"available":true,"bytes":bytes.len(),"archive":supplement.find_file_archive(path),"export_path":export_path})
                        },
                        Err(e)=>json!({"available":false,"error":e.to_string()})
                    };
                    let row=json!({"path":path,"weight":weight,"available":false,"error":e.to_string(),"supplemental":supplemental});missing.push(row.clone());row
                }
            }
        }).collect();
        kits.push(json!({"id":id,"name":kit.name,"sound_type":kit.sound_type,"volume":kit.volume,"flags":kit.flags,"min_distance":kit.min_distance,"distance_cutoff":kit.distance_cutoff,"eax_def":kit.eax_def,"owners":owners,"files":files}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"regions":regions,"kits":kits,"missing":missing,"supplemental_source_archive":source_archive,"supplemental_audio_policy":"exact same path from this single explicit archive only, no patch-3/4 re-encodes","scope":"source area and child-area rows plus WMO overrides associated with those AreaTable IDs; possible subzones, not proof of active in-bounds geometry or audible playback","file_validation":"MPQ exact-path read only; no decoder/listening acceptance"})
        )?
    );
    Ok(())
}
