//! Actual model namepoint binding; no Core collision-radius height substitute.
use super::*;
use menilla_assets::source_attachments::Endpoint;
impl WowWorld {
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
