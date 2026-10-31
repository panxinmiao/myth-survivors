//! Composition boundary: rules -> benilla presentation -> Myth, with no rule writes.
use crate::{
    assets::wow_assets::WowPackage, presentation::benilla_effects::BenillaEffects,
    presentation::wow_attachments::AttachmentLibrary, presentation::wow_ui::WowUi,
    presentation::wow_world::WowWorld,
};
use menilla_assets::effects::{FxTexture, WowEffectPass};
use myth::{
    prelude::*,
    renderer::graph::core::{GraphBlackboard, RenderGraph},
};
use std::{error::Error, path::Path};
use survivors_core::{Event, Snapshot};

/// Application graph binding for the shared source-gamma HDR effect stream.
pub(crate) fn wire_hdr<'a>(
    pass: &'a mut WowEffectPass,
    graph: &mut RenderGraph<'a>,
    bb: GraphBlackboard,
) -> GraphBlackboard {
    let Some(color) = bb.scene_color else {
        return bb;
    };
    let (color, depth) = pass
        .wire_gamma_hdr_with_depth(graph, color, bb.scene_depth)
        .expect("source world effect graph");
    GraphBlackboard {
        scene_color: Some(color),
        scene_depth: depth,
        ..bb
    }
}

pub struct BenillaView {
    effects: BenillaEffects,
    pass: WowEffectPass,
    far_pass: WowEffectPass,
    telegraph_texture_base: usize,
    selection_texture_base: usize,
    hud_textures: Vec<FxTexture>,
    telegraph_texture_count: usize,
    attachments: AttachmentLibrary,
    pub ui: WowUi,
    pub combat_text: crate::presentation::combat_text::CombatText,
    pending: Vec<(Snapshot, Vec<Event>, f32)>,
}

/// A map transaction retains the original GPU pass alongside its runtime.
/// Rollback neither copies all pixels nor uploads the same atlas again.
pub(crate) struct RetainedEffects {
    effects: BenillaEffects,
    pass: WowEffectPass,
    far_pass: WowEffectPass,
    telegraph_texture_base: usize,
    selection_texture_base: usize,
}

impl BenillaView {
    pub fn new(
        data: &Path,
        package: &WowPackage,
        size: (u32, u32),
    ) -> Result<Self, Box<dyn Error>> {
        let mut effects = if package.region_ready() {
            BenillaEffects::load_with_source(data, &package.source)?
        } else {
            BenillaEffects::empty()
        };
        effects.load_region_doodads(&package.source, &package.manifest)?;
        let mut textures = effects.take_textures();
        let telegraph_texture_base = textures.len();
        let mut hud_textures = WowWorld::telegraph_textures();
        let telegraph_texture_count = hud_textures.len();
        textures.extend(hud_textures.iter().cloned());
        let selection_texture_base = textures.len();
        let selection = WowWorld::selection_textures(data)?;
        textures.extend(selection.iter().cloned());
        hud_textures.extend(selection);
        let far_pass = WowEffectPass::new(textures.clone());
        let pass = WowEffectPass::new(textures);
        let attachments = AttachmentLibrary::load(&package.source, &package.manifest)?;
        let mut ui = WowUi::new(data, size)?;
        ui.set_map_region(&package.manifest["region"]);
        Ok(Self {
            effects,
            pass,
            far_pass,
            telegraph_texture_base,
            selection_texture_base,
            hud_textures,
            telegraph_texture_count,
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
    pub(crate) fn textures_ready(&self) -> bool {
        self.pass.textures_ready() && self.far_pass.textures_ready()
    }
    pub(crate) fn replace_effects(&mut self, mut effects: BenillaEffects) -> RetainedEffects {
        self.pending.clear();
        let mut textures = effects.take_textures();
        let telegraph_texture_base = textures.len();
        let selection_texture_base = textures.len() + self.telegraph_texture_count;
        textures.extend(self.hud_textures.iter().cloned());
        RetainedEffects {
            effects: std::mem::replace(&mut self.effects, effects),
            far_pass: std::mem::replace(&mut self.far_pass, WowEffectPass::new(textures.clone())),
            pass: std::mem::replace(&mut self.pass, WowEffectPass::new(textures)),
            telegraph_texture_base: std::mem::replace(
                &mut self.telegraph_texture_base,
                telegraph_texture_base,
            ),
            selection_texture_base: std::mem::replace(
                &mut self.selection_texture_base,
                selection_texture_base,
            ),
        }
    }
    pub(crate) fn restore_effects(&mut self, previous: RetainedEffects) {
        self.pending.clear();
        self.effects = previous.effects;
        self.pass = previous.pass;
        self.far_pass = previous.far_pass;
        self.telegraph_texture_base = previous.telegraph_texture_base;
        self.selection_texture_base = previous.selection_texture_base;
    }
    pub fn install_region(&mut self, package: &WowPackage, attachments: AttachmentLibrary) {
        self.clear_run();
        self.attachments = attachments;
        self.ui.set_map_region(&package.manifest["region"]);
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
    pub(crate) fn prepare_actor_animations(&self, world: &mut WowWorld) {
        if world.needs_spell_release_animations() {
            world.set_spell_release_animations(self.effects.cast_animation_facts());
        }
    }
    pub fn queue(&mut self, state: &Snapshot, events: &[Event], dt: f32, size: (u32, u32)) {
        self.pending.push((state.clone(), events.to_vec(), dt));
        self.ui.update(state, dt, size);
    }

    /// Native calls this during render, after Myth advanced its animation and world matrices.
    /// Headless calls it after each manual Engine::update, through the same API.
    pub fn after_animation(&mut self, engine: &Engine, world: &mut WowWorld) {
        world.after_animation(engine);
        let (eye, target, vp) = world.view_frame(engine);
        self.effects.set_view(eye, target);
        self.effects
            .set_missile_release_frame(world.hero_missile_release_frame(engine));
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
                Some(world.source_scene()),
            );
        }
        self.ui.set_facing(world.hero_facing());
        let mut frame = world.telegraph_frame(self.telegraph_texture_base);
        frame
            .batches
            .extend(world.selection_frame(self.selection_texture_base).batches);
        let light = world.effect_frame();
        let (far, near) = self.effects.frames(
            eye,
            target,
            &|min, max| world.ground_triangles(min, max),
            Some(world.source_scene()),
            light.as_ref(),
        );
        frame.batches.extend(near.batches);
        self.pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass.set_frame(far, vp.to_cols_array_2d());
        self.pass.set_frame(frame, vp.to_cols_array_2d());
    }

    pub(crate) fn frame_parts(&mut self) -> (&mut WowEffectPass, &mut WowEffectPass, &mut WowUi) {
        (&mut self.far_pass, &mut self.pass, &mut self.ui)
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"pin":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3","effects":self.effects.stats(),"combat_text":self.combat_text.stats(),"gpu":self.pass.stats(),"far_gpu":self.far_pass.stats(),"ui":self.ui.stats(),"attachments":self.attachments.stats(),"pose_timing":"after Myth animation, before frame composition","composition":"source sky -> far effects -> liquids -> near effects -> weather/drift/glare -> FFX -> UI"})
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
            &crate::presentation::camera::CameraPose {
                eye,
                target,
                fov_y_degrees: crate::presentation::camera::FOV_Y_DEGREES,
            },
            ctx.content_rect(),
            &hud,
        );
    }
}
