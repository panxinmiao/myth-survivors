//! Source AutoShot's weapon visual fallback and ItemDisplayInfo ammo models.
//! Adapted from pinned benilla entities/missile.rs::ensure_ammo_model.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
#[path = "ammunition/release.rs"]
mod release;
pub(super) use release::{enqueue, launch, ReleaseQueue};

pub(super) fn load(
    fx: &mut BenillaEffects,
    chain: &mut Chain,
    visuals: &bf::SpellVisualCatalog,
) -> Result<()> {
    let items = bf::load_item_display_catalog(chain)?;
    let mut ammo = BTreeMap::new();
    for display in [5996, 5998] {
        let row = items
            .get(display)
            .context("source AutoShot ammo display missing")?;
        let (directory, column) = if row.model[0].is_some() {
            ("Weapon", 0)
        } else {
            ("Ammo", 1)
        };
        let model = row.model[column]
            .as_deref()
            .context("source ammo model missing")?;
        let path = format!("Item\\ObjectComponents\\{directory}\\{model}");
        let skin = row.model_texture[column]
            .as_ref()
            .map(|name| format!("Item\\ObjectComponents\\{directory}\\{name}.blp"));
        ammo.insert(display, fx.load_model_skin(chain, &path, skin.as_deref())?);
    }
    for quality in 0..6 {
        let weapon = crate::assets::content::class_weapon(3, 0, quality)
            .context("source Hunter weapon missing")?;
        let row = items
            .get(weapon.display_id)
            .context("source Hunter item display missing")?;
        let ammo_display = if weapon.item_class == 2 && weapon.subclass == 3 {
            5998
        } else {
            5996
        };
        let mut spell = Spell::default();
        if let Some(stages) = visuals.stages(row.spell_visual) {
            for (stage, kit) in [(Stage::Cast, stages.cast), (Stage::Impact, stages.impact)] {
                if let Some(kit) = visuals.kit(kit) {
                    for (attachment, effect) in kit.effects() {
                        if let Some(path) = visuals.effect_path(effect) {
                            let model = fx.load_model(chain, path)?;
                            spell.bindings.push(Binding {
                                stage,
                                model,
                                attachment,
                            });
                        }
                    }
                }
            }
        }
        spell.bindings.push(Binding {
            stage: Stage::Missile,
            model: ammo[&ammo_display],
            attachment: u16::MAX,
        });
        spell.source = json!({"spell_id":75,"visual_id":0,"weapon_display":weapon.display_id,
            "weapon_visual":row.spell_visual,"ammo_display":ammo_display,"ammo_inventory_type":24,
            "routing":"source class/subclass selects ammo; actual display selects weapon visual",
            "release_adapter":"visual GO queue uses source $BWR/$CSL/$CSR/$CST marker; source one-shot/0.25s fallback; core deadline unchanged"});
        fx.auto_shot_weapons.insert(weapon.display_id, spell);
    }
    Ok(())
}

pub(super) fn select(fx: &mut BenillaEffects, snapshot: &Snapshot) {
    if snapshot.class_id != survivors_core::ClassId::Hunter {
        return;
    }
    if let Some(spell) = crate::presentation::class_presentation::primary_weapon(snapshot)
        .and_then(|weapon| fx.auto_shot_weapons.get(&weapon.display_id))
    {
        fx.spells[index(SkillId::AutoShot)] = spell.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads original Hunter item, spell visual and ammo M2/BLP resources"]
    fn installed_hunter_auto_shot_uses_actual_ammo_and_weapon_visual() {
        let fx = BenillaEffects::load(Path::new(r"Data")).unwrap();
        for quality in 0..6 {
            let weapon = crate::assets::content::class_weapon(3, 0, quality).unwrap();
            let spell = &fx.auto_shot_weapons[&weapon.display_id];
            assert_eq!(spell.source["ammo_display"], 5996);
            let missile = spell
                .bindings
                .iter()
                .find(|b| b.stage == Stage::Missile)
                .unwrap();
            let model = &fx.models[missile.model];
            assert!(model
                .path
                .to_ascii_lowercase()
                .ends_with("arrowflight_01.m2"));
            assert!(!model.meshes.is_empty());
            assert!(model.meshes.iter().any(|m| {
                fx.texture_paths[m.texture]
                    .to_ascii_lowercase()
                    .ends_with("arrow_a_01brown.blp")
            }));
        }
    }
}
