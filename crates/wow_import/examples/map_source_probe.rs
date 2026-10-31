//! Read-only source inventory; no generated proxy geometry or exported GLB.
use anyhow::{Context, Result};
use benilla_formats::{load_map_catalog, Chain, WdtReader, WowVersion};
use serde_json::json;
use std::{io::Cursor, path::Path};
use survivors_client::assets::content::native_region::RegionIdentity;

fn main() -> Result<()> {
    let data = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Data".into());
    let mut chain = Chain::open(Path::new(&data))?;
    let maps = load_map_catalog(&mut chain)?;
    let mut rows = Vec::new();
    for id in RegionIdentity::ALL {
        let dir = maps
            .directory(id.map_id())
            .context("map directory missing")?;
        let path = format!("World\\Maps\\{dir}\\{dir}.wdt");
        let wdt = WdtReader::new(Cursor::new(chain.read(&path)?), WowVersion::Classic).read()?;
        let center = id.center_wow();
        let tile = |v: f32| (32. - v / (1600. / 3.)).floor() as i32;
        let mut present = Vec::new();
        let mut missing = Vec::new();
        for x in tile(center[1] + 512.)..=tile(center[1] - 512.) {
            for y in tile(center[0] + 512.)..=tile(center[0] - 512.) {
                let p = format!("World\\Maps\\{dir}\\{dir}_{x}_{y}.adt");
                if chain.contains(&p) {
                    present.push(p);
                } else {
                    missing.push(p);
                }
            }
        }
        rows.push(
            json!({"region":id.key(),"map_id":id.map_id(),"map_directory":dir,
            "wdt":path,"is_one_object":wdt.is_one_object(),
            "global_wmo":wdt.global_wmo().map(|g|json!({"model":g.model,"position":g.position,
                "rotation":g.rotation,"doodad_set":g.doodad_set,"name_set":g.name_set})),
            "adts_present":present,"adts_missing":missing}),
        );
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}
