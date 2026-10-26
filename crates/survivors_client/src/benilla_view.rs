//! Composition boundary: rules -> benilla presentation -> Myth, with no rule writes.
use crate::{
    benilla_effects::BenillaEffects, wow_assets::WowPackage, wow_attachments::AttachmentLibrary,
    wow_effect_pass::WowEffectPass, wow_ui::WowUi, wow_world::WowWorld,
};
use myth::{
    prelude::*,
    renderer::graph::core::{GraphBlackboard, RenderGraph},
};
use std::{error::Error, path::Path};
use survivors_core::{Event, Snapshot};

pub struct BenillaView {
    effects: BenillaEffects,
    pass: WowEffectPass,
    telegraph_texture_base: usize,
    selection_texture_base: usize,
    attachments: AttachmentLibrary,
    pub ui: WowUi,
    pub combat_text: crate::combat_text::CombatText,
    pending: Vec<(Snapshot, Vec<Event>, f32)>,
}

impl BenillaView {
    pub fn new(
        data: &Path,
        package: &WowPackage,
        size: (u32, u32),
    ) -> Result<Self, Box<dyn Error>> {
        let effects = BenillaEffects::load(data)?;
        let mut textures = effects.textures().to_vec();
        let telegraph_texture_base = textures.len();
        textures.extend(WowWorld::telegraph_textures());
        let selection_texture_base = textures.len();
        textures.extend(WowWorld::selection_textures(data)?);
        let pass = WowEffectPass::new(textures);
        let attachments = AttachmentLibrary::load(&package.source, &package.manifest)?;
        let mut ui = WowUi::new(data, size)?;
        let center = &package.manifest["region"]["center_wow"];
        ui.set_map_origin(
            center[0].as_f64().unwrap_or(0.) as f32,
            center[1].as_f64().unwrap_or(0.) as f32,
        );
        Ok(Self {
            effects,
            pass,
            telegraph_texture_base,
            selection_texture_base,
            attachments,
            ui,
            combat_text: Default::default(),
            pending: Vec::new(),
        })
    }

    pub fn clear_run(&mut self) {
        self.effects.clear_run();
        self.combat_text = Default::default();
        self.pending.clear();
        self.ui.select_target(None);
    }
    pub fn install_region(&mut self, package: &WowPackage, attachments: AttachmentLibrary) {
        self.clear_run();
        self.attachments = attachments;
        let center = &package.manifest["region"]["center_wow"];
        self.ui.set_map_origin(
            center[0].as_f64().unwrap_or(0.) as f32,
            center[1].as_f64().unwrap_or(0.) as f32,
        );
    }
    pub fn rebind_region(
        &mut self,
        _data: &Path,
        package: &WowPackage,
    ) -> Result<(), Box<dyn Error>> {
        let attachments = AttachmentLibrary::load(&package.source, &package.manifest)?;
        self.install_region(package, attachments);
        Ok(())
    }
    pub fn queue(&mut self, state: &Snapshot, events: &[Event], dt: f32, size: (u32, u32)) {
        self.pending.push((state.clone(), events.to_vec(), dt));
        self.ui.update(state, dt, size);
    }

    /// Native calls this during render, after Myth advanced its animation and world matrices.
    /// Headless calls it after each manual Engine::update, through the same API.
    pub fn after_animation(&mut self, engine: &Engine, world: &WowWorld) {
        let (eye, target, vp) = world.view_frame(engine);
        self.effects.set_view(eye, target);
        for (snapshot, events, dt) in self.pending.drain(..) {
            self.combat_text.sync(
                &snapshot,
                &events,
                dt,
                &|actor, tag| world.attachment_frame(engine, &self.attachments, actor, tag),
                &|p| world.ground(p),
            );
            self.effects.sync(
                &snapshot,
                &events,
                dt,
                &|p| world.ground(p),
                &|actor, tag| world.attachment_frame(engine, &self.attachments, actor, tag),
            );
        }
        self.ui.set_facing(world.hero_facing());
        let mut frame = world.telegraph_frame(self.telegraph_texture_base);
        frame
            .batches
            .extend(world.selection_frame(self.selection_texture_base).batches);
        frame.batches.extend(
            self.effects
                .frame(eye, target, &|min, max| world.ground_triangles(min, max))
                .batches,
        );
        self.pass.set_frame(frame, vp.to_cols_array_2d());
    }

    pub fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        bb: GraphBlackboard,
    ) -> GraphBlackboard {
        let (bb, gamma) = self.pass.wire(graph, bb);
        self.ui.wire(graph, bb, gamma)
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"pin":"7a403d0506fc4958f9aedb1f358d8032e3720240","effects":self.effects.stats(),"combat_text":self.combat_text.stats(),"gpu":self.pass.stats(),"ui":self.ui.stats(),"attachments":self.attachments.stats(),"pose_timing":"after Myth animation, before frame composition"})
    }
    pub fn draw_combat_text(
        &mut self,
        ctx: &myth::egui::egui::Context,
        engine: &Engine,
        world: &WowWorld,
    ) {
        let (eye, target, _) = world.view_frame(engine);
        let scale = ctx.pixels_per_point();
        let hud = self
            .ui
            .pointer_regions()
            .into_iter()
            .map(|r| myth::egui::egui::Rect::from_min_max(r.min / scale, r.max / scale))
            .collect::<Vec<_>>();
        self.combat_text.draw(
            ctx,
            &crate::camera::CameraPose {
                eye,
                target,
                fov_y_degrees: crate::camera::FOV_Y_DEGREES,
            },
            ctx.content_rect(),
            &hud,
        );
    }
}
