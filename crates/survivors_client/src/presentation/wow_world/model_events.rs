//! Host identity and transforms for the source driver's independent shake lane.
use super::*;
use menilla_world::runtime::source_model_shakes::{ModelEntityKind, ModelShakeEvent};

impl WowWorld {
    /// Read after animation, without stealing sound, FSD, cast or missile keys.
    pub(crate) fn drain_source_model_shakes(&self, engine: &Engine) -> Vec<ModelShakeEvent> {
        let selected = self
            .hero_form
            .as_ref()
            .or(self.hero.as_ref())
            .map(|a| a.root);
        let human = self.hero.as_ref().map(|a| a.root);
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for actor in self
            .hero
            .iter()
            .chain(self.enemies.values())
            .chain(self.summons.values())
            .chain(self.talent_pet.iter())
            .chain(self.hero_form.iter())
            .chain(self.corpses.values().map(|corpse| &corpse.actor))
        {
            let pose = if Some(actor.root) == human {
                self.hero_pose.as_ref()
            } else {
                actor.source_animation.as_ref().map(|(pose, _)| pose)
            };
            let events = pose.map_or_else(Vec::new, |pose| pose.drain_model_shake_events());
            // A replaced human still drains its lane; it cannot replay on unshift.
            if Some(actor.root) == human && human != selected {
                continue;
            }
            let Some(world) =
                menilla_world::runtime::source_visibility::live_world(scene, actor.root)
            else {
                continue;
            };
            let unit_position = Vec3::from(world.translation);
            let model = if Some(actor.root) == human {
                &self.mage_asset
            } else {
                self.enemy_assets
                    .get(&actor.role)
                    .unwrap_or(&self.monster_asset)
            };
            let display = model
                .decoded
                .source_info
                .as_ref()
                .and_then(|source| source.display.clone());
            for event in events {
                let point = menilla_assets::source_attachments::event_point(
                    scene,
                    actor.root,
                    event.bone,
                    event.offset,
                    event.source_point,
                )
                .unwrap_or(unit_position);
                out.push(ModelShakeEvent {
                    kind: if Some(actor.root) == selected {
                        ModelEntityKind::Player
                    } else {
                        ModelEntityKind::Unit
                    },
                    ident: event.ident,
                    data: event.data,
                    point,
                    unit_position,
                    display: display.clone(),
                    // This host currently exposes no hover/stealth/ghost movement modes.
                    hover: false,
                    stealth: false,
                    ghost: false,
                });
            }
        }
        out
    }
}
