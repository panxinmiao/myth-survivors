//! Current source victim/attacker transforms, without a guessed target or hit.
use super::*;
use menilla_world::{effects::blood::BloodRequest, sound::contact::ContactReceipt};
impl WowWorld {
    /// Actual effect parents; mesh body PVS is independently sampled by each FX.
    pub(crate) fn source_effect_parents(
        &self,
        engine: &Engine,
    ) -> BTreeMap<Option<u64>, menilla_world::effects::host::ParentFrame> {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return BTreeMap::new();
        };
        self.source_kit_owners()
            .into_iter()
            .filter_map(|owner| {
                let root = self.source_kit_actor(owner)?.root;
                let alpha = self.source_body_alpha(owner)?;
                let frame =
                    menilla_world::effects::host::ParentFrame::from_scene(scene, root, alpha)?;
                Some((owner, frame))
            })
            .collect()
    }
    pub(crate) fn source_blood_requests(
        &self,
        engine: &Engine,
        receipts: &[ContactReceipt],
    ) -> Vec<BloodRequest> {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Vec::new();
        };
        let actor = |id| self.source_kit_actor((id != 0).then_some(id));
        receipts
            .iter()
            .filter(|receipt| receipt.result.damaging_melee())
            .filter_map(|receipt| {
                let victim = actor(receipt.result.victim)?;
                let world =
                    menilla_world::runtime::source_visibility::live_world(scene, victim.root)?;
                let model = if receipt.result.victim == 0 && self.hero_form.is_none() {
                    &self.mage_asset
                } else {
                    self.enemy_assets
                        .get(&victim.role)
                        .unwrap_or(&self.monster_asset)
                };
                let display = model
                    .decoded
                    .source_info
                    .as_ref()?
                    .display
                    .as_ref()?
                    .display_id;
                let (_, rotation, position) = world.to_scale_rotation_translation();
                let attacker_position = actor(receipt.attacker)
                    .and_then(|a| {
                        menilla_world::runtime::source_visibility::live_world(scene, a.root)
                    })
                    .map(|w| Vec3::from(w.translation));
                Some(BloodRequest {
                    victim: receipt.result.victim,
                    display,
                    victim_position: position,
                    victim_rotation: rotation,
                    attacker_position,
                    damage: receipt.result.damage,
                    connected: true,
                    crushing: receipt.result.crushing,
                })
            })
            .collect()
    }
}
