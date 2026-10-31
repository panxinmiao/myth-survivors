//! Game-owned external images use the shared stock UI host publication path.
use super::WowUi;
use myth::renderer::graph::core::{GraphBlackboard, RenderGraph, TextureNodeId};
impl WowUi {
    pub fn set_player_portrait(&mut self, view: wgpu::TextureView) {
        self.backend.set_player_portrait(view);
    }
    pub fn set_target_portrait(&mut self, view: wgpu::TextureView) {
        self.backend.set_target_portrait(view);
    }
    pub fn set_character_preview(&mut self, view: wgpu::TextureView) {
        self.backend.set_character_preview(view);
    }
    pub fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        bb: GraphBlackboard,
        gamma_source: Option<TextureNodeId>,
    ) -> GraphBlackboard {
        self.backend.wire(graph, bb, gamma_source)
    }
}
