//! Actual mover facts for the shared source listener policy. No camera/body hybrid.
use super::*;
use menilla_world::sound::host::CharacterListener;

impl WowWorld {
    pub(crate) fn source_listener_character(
        &self,
        snapshot: &Snapshot,
    ) -> Option<CharacterListener> {
        let body = self.hero_form.as_ref().or(self.hero.as_ref())?;
        let model = if self.hero_form.is_some() {
            self.enemy_assets
                .get(&body.role)
                .unwrap_or(&self.monster_asset)
        } else {
            &self.mage_asset
        };
        Some(CharacterListener {
            feet: Vec3::new(
                snapshot.hero.position.x,
                snapshot.hero.ground_y + snapshot.hero.jump.height,
                snapshot.hero.position.z,
            ),
            facing: snapshot.hero.locomotion.facing,
            height: menilla_world::runtime::camera::model_pivot_height(
                &model.decoded,
                body.scale,
                false,
            ),
            active: snapshot.phase != Phase::Menu,
            detached: false,
        })
    }
}
