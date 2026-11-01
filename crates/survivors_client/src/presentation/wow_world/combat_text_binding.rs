//! Actual model namepoint binding; no Core collision-radius height substitute.
use super::*;
use menilla_assets::source_attachments::Endpoint;
impl WowWorld {
    pub(crate) fn nameplate_pose(
        &self,
        engine: &Engine,
        library: &crate::presentation::wow_attachments::AttachmentLibrary,
        owner: Option<u64>,
    ) -> Option<(Vec3, Vec3, bool)> {
        let actor = self.source_kit_actor(owner)?;
        let scene = engine.scene_manager.active_scene()?;
        let feet = scene
            .world_transform(actor.root)?
            .transform_point3(Vec3::ZERO);
        let name = self
            .attachment_frame(
                engine,
                library,
                owner,
                Endpoint::NamePoint { mounted: false },
            )?
            .w_axis
            .truncate();
        Some((feet, name, self.source_body_visible(engine, owner)))
    }
    pub(crate) fn combat_text_anchor(
        &self,
        engine: &Engine,
        library: &crate::presentation::wow_attachments::AttachmentLibrary,
        target: u64,
    ) -> Option<Vec3> {
        self.attachment_frame(
            engine,
            library,
            Some(target),
            Endpoint::NamePoint { mounted: false },
        )
        .map(|matrix| matrix.w_axis.truncate())
    }
}
