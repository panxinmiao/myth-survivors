//! Current installed source transforms and the game's confirmed ground projection.
use super::{wow_attachments::AttachmentLibrary, wow_world::WowWorld};
use menilla_assets::source_attachments::Endpoint;
use menilla_world::sound::space::SoundSpace;
use myth::prelude::Engine;

pub(crate) struct WorldSoundSpace<'a> {
    pub world: &'a WowWorld,
    pub engine: &'a Engine,
    pub attachments: &'a AttachmentLibrary,
}

impl SoundSpace for WorldSoundSpace<'_> {
    fn unit_origin(&self, owner: Option<u64>) -> Option<[f32; 3]> {
        self.world.source_unit_origin(self.engine, owner)
    }

    fn ground_origin(&self, point: [f32; 2]) -> [f32; 3] {
        let point = survivors_core::Vec2::new(point[0], point[1]);
        [point.x, self.world.ground(point), point.z]
    }

    fn attachment(&self, owner: Option<u64>, tag: u32) -> Option<[f32; 3]> {
        let tag = u16::try_from(tag).ok()?;
        self.world
            .attachment_frame(self.engine, self.attachments, owner, Endpoint::Spell(tag))
            .map(|pose| pose.w_axis.truncate().to_array())
    }
}
