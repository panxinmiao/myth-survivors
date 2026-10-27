//! Headless adapter for the same Myth egui renderer and game UI used natively.
//! It owns no window and makes no gameplay writes; command intents are returned.
use myth::{
    egui::{egui, Renderer, RendererOptions, ScreenDescriptor},
    prelude::*,
    renderer::graph::core::{
        context::ExecuteContext,
        node::PassNode,
        types::{RenderTargetOps, TextureNodeId},
        GraphBlackboard, RenderGraph,
    },
};

pub struct CaptureUi {
    pub context: egui::Context,
    renderer: Renderer,
    primitives: Vec<egui::ClippedPrimitive>,
    textures: egui::TexturesDelta,
    screen: ScreenDescriptor,
}
impl CaptureUi {
    pub fn register_preview(
        &mut self,
        engine: &Engine,
        view: &wgpu::TextureView,
    ) -> egui::TextureId {
        self.renderer.register_native_texture(
            &engine.renderer.wgpu_ctx().unwrap().device,
            view,
            wgpu::FilterMode::Linear,
        )
    }
    pub fn new(engine: &Engine, size: (u32, u32)) -> Self {
        let gpu = engine.renderer.wgpu_ctx().expect("headless GPU");
        Self {
            context: egui::Context::default(),
            renderer: Renderer::new(
                &gpu.device,
                gpu.surface_view_format,
                RendererOptions::default(),
            ),
            primitives: Vec::new(),
            textures: Default::default(),
            screen: ScreenDescriptor {
                size_in_pixels: [size.0, size.1],
                pixels_per_point: 1.,
            },
        }
    }
    pub fn frame(
        &mut self,
        time: f64,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut egui::Ui) -> crate::ui::Intent,
    ) -> crate::ui::Intent {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(
                    self.screen.size_in_pixels[0] as f32,
                    self.screen.size_in_pixels[1] as f32,
                ),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut intent = None;
        let output = self.context.run_ui(input, |root| {
            let value = draw(root);
            if intent.is_none() {
                intent = Some(value);
            }
        });
        self.textures.append(output.textures_delta);
        self.primitives = self.context.tessellate(output.shapes, 1.);
        intent.unwrap_or_default()
    }
    pub fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        bb: GraphBlackboard,
    ) -> GraphBlackboard {
        let surface_out = graph.add_pass("Survivors headless egui", |builder| {
            let target = builder.mutate_texture(bb.surface_out, "Survivors captured UI");
            (CaptureNode { ui: self, target }, target)
        });
        GraphBlackboard { surface_out, ..bb }
    }
    pub fn upload(&mut self, engine: &Engine) {
        let gpu = engine.renderer.wgpu_ctx().expect("headless GPU");
        for (id, delta) in &self.textures.set {
            self.renderer
                .update_texture(&gpu.device, &gpu.queue, *id, delta);
        }
        self.renderer
            .update_buffers(&gpu.device, &gpu.queue, &self.primitives, &self.screen);
    }
}
struct CaptureNode<'a> {
    ui: &'a mut CaptureUi,
    target: TextureNodeId,
}
impl<'a> PassNode<'a> for CaptureNode<'a> {
    fn execute(&self, ctx: &ExecuteContext, encoder: &mut wgpu::CommandEncoder) {
        let Some(color) = ctx.get_color_attachment(self.target, RenderTargetOps::Load, None) else {
            return;
        };
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Survivors captured UI"),
            color_attachments: &[Some(color)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.ui.renderer.render(
            &mut pass.forget_lifetime(),
            &self.ui.primitives,
            &self.ui.screen,
        );
    }
    fn after_submit(&mut self) {
        self.ui.textures.set.clear();
        for id in self.ui.textures.free.drain(..) {
            self.ui.renderer.free_texture(&id);
        }
    }
}
