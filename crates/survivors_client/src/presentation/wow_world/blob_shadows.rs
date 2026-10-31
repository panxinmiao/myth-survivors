//! Actual Game unit instances for the shared source blob-shadow host.
use super::*;
use menilla_world::runtime::source_blob_shadow::BlobSubject;

impl WowWorld {
    /// Source world-decal rung2; caller merges this into the existing far FX
    /// lane before liquids, after the source target-ring rung.
    pub(crate) fn source_blob_frame(
        &mut self,
        engine: &Engine,
        texture: usize,
    ) -> menilla_assets::effects::FxFrame {
        let Some(scene) = engine.scene_manager.active_scene() else {
            return Default::default();
        };
        let mut subjects = Vec::new();
        if let Some(hero) = &self.hero {
            subjects.push(BlobSubject {
                root: hero.root,
                model: &self.mage_asset.decoded,
                alpha: hero.body.alpha() * self.camera_rig.self_fade_alpha(),
                mount: None,
                drawn: self.inspection.is_none()
                    && self.source_renderer.body_visible(scene, hero.root),
            });
        }
        for actor in self
            .enemies
            .values()
            .chain(self.summons.values())
            .chain(self.talent_pet.iter())
            .chain(self.hero_form.iter())
            .chain(self.corpses.values().map(|corpse| &corpse.actor))
        {
            let model = self
                .enemy_assets
                .get(&actor.role)
                .unwrap_or(&self.monster_asset);
            let hero_form = self
                .hero_form
                .as_ref()
                .is_some_and(|form| form.root == actor.root);
            subjects.push(BlobSubject {
                root: actor.root,
                model: &model.decoded,
                alpha: actor.body.alpha()
                    * if hero_form {
                        self.camera_rig.self_fade_alpha()
                    } else {
                        1.
                    },
                mount: None,
                drawn: self.inspection.is_none()
                    && self.source_renderer.body_visible(scene, actor.root),
            });
        }
        self.blob_shadows.sync(scene, subjects);
        self.blob_shadows.frame(
            texture,
            self.camera_eye,
            self.camera_target - self.camera_eye,
        )
    }
}
