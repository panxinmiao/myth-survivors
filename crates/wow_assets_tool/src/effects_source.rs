//! Audit the spell DBC identities. The current client reads M2/BLP directly into
//! BenillaEffects; the importer no longer owns a second particle/render pipeline.

use anyhow::{Context, Result};
use benilla_formats::{load_spell_catalog, load_spell_visual_catalog, Chain};
use serde_json::{json, Value};

pub fn describe(chain: &mut Chain) -> Result<Value> {
    let spells = load_spell_catalog(chain)?;
    let visuals = load_spell_visual_catalog(chain)?;
    let mut skills = serde_json::Map::new();
    for (key, id) in [
        ("frostbolt", 116),
        ("frost_nova", 122),
        ("blizzard", 10),
        ("fireball", 133),
        ("fire_blast", 2136),
        ("flamestrike", 2120),
    ] {
        let spell = spells
            .get(id)
            .with_context(|| format!("Spell.dbc lacks {id}"))?;
        let stages = visuals
            .stages(spell.visual)
            .with_context(|| format!("SpellVisual.dbc lacks {} for spell {id}", spell.visual))?;
        let stage_effects = [("precast",stages.precast),("cast",stages.cast),
            ("impact",stages.impact),("state",stages.state),("channel",stages.channel),
            ("area",stages.area_kit)].into_iter().filter_map(|(name,id)|
                visuals.kit(id).map(|kit|json!({"stage":name,"kit_id":id,
                    "effects":kit.effects().map(|(attachment,effect)|json!({
                        "attachment":attachment,"effect_id":effect,
                        "path":visuals.effect_path(effect)})).collect::<Vec<_>>(),
                    "char_procs":kit.char_procs().map(|p|json!({"type":p.ty,"params":p.params})).collect::<Vec<_>>()
                }))).collect::<Vec<_>>();
        skills.insert(
            key.into(),
            json!({
                "spell_id":id,"spell_name":spell.name,"visual_id":spell.visual,
                "source_speed":spell.speed,
                "channeled":spell.tooltip_channeled(),
                "area_gate":stages.area_gate,"missile_gate":stages.missile_gate,
                "stage_effects":stage_effects,
                "kit_ids":{"precast":stages.precast,"cast":stages.cast,"impact":stages.impact,
                    "state":stages.state,"channel":stages.channel,"area":stages.area_kit},
                "missile_effect_id":stages.missile_model,"area_effect_id":stages.area_effect,
                "missile_path":visuals.effect_path(stages.missile_model),
                "area_path":visuals.effect_path(stages.area_effect)
            }),
        );
    }
    Ok(json!({
        "schema_version":1,
        "runtime":"survivors_client::benilla_effects loads source MPQ directly",
        "tables":["DBFilesClient\\Spell.dbc","DBFilesClient\\SpellVisual.dbc",
            "DBFilesClient\\SpellVisualKit.dbc","DBFilesClient\\SpellVisualEffectName.dbc"],
        "skills":skills,
        "generated_effect_cache":false
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads the user-supplied original client MPQs"]
    fn original_fire_spell_identities_and_visuals() {
        let mut chain =
            benilla_formats::Chain::open(std::path::Path::new(r"Data"))
                .unwrap();
        let report = super::describe(&mut chain).unwrap();
        for (key, id, name) in [
            ("fireball", 133, "Fireball"),
            ("fire_blast", 2136, "Fire Blast"),
            ("flamestrike", 2120, "Flamestrike"),
        ] {
            assert_eq!(report["skills"][key]["spell_id"], id);
            assert_eq!(report["skills"][key]["spell_name"], name);
            assert!(report["skills"][key]["visual_id"].as_u64().unwrap() > 0);
        }
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
}
