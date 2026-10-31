//! Game publication into Menilla's shared stock UI GPU pass.
use super::WowUi;
pub(super) use menilla_assets::ui::RenderData;
use myth::renderer::graph::core::{GraphBlackboard, RenderGraph, TextureNodeId};
impl WowUi {
    pub fn set_player_portrait(&mut self, view: wgpu::TextureView) {
        self.render.set_player_portrait(view);
    }
    pub fn set_target_portrait(&mut self, view: wgpu::TextureView) {
        self.render.set_target_portrait(view);
    }
    pub fn set_character_preview(&mut self, view: wgpu::TextureView) {
        self.render.set_character_preview(view);
        self.rebuild();
    }
    pub fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        bb: GraphBlackboard,
        gamma_source: Option<TextureNodeId>,
    ) -> GraphBlackboard {
        let art = self
            .script
            .minimap_art(benilla_ui::widget::MinimapArtSlot::Mask)
            .map(|(_, art)| art);
        let mask = menilla_assets::ui::source_texture::minimap_mask_texture(
            art,
            self,
            Self::texture,
            |ui| (&mut ui.textures, &mut ui.texture_ids),
        );
        let (_, uploads) = self.font_atlas.take_uploads();
        self.render.publish_frame(
            &self.draws,
            &self.minimap_draws,
            &self.textures,
            mask,
            uploads,
        );
        self.render.wire(graph, bb, gamma_source)
    }
}
