//! Composition boundary: rules -> benilla presentation -> Myth, with no rule writes.
use crate::{
    assets::wow_assets::WowPackage, presentation::benilla_effects::BenillaEffects,
    presentation::wow_attachments::AttachmentLibrary, presentation::wow_ui::WowUi,
    presentation::wow_world::WowWorld,
};
use menilla_assets::effects::{FxFrame, FxTexture, WowEffectPass};
use menilla_world::effects::native::NativeEffectsRuntime;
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
    native_effects: NativeEffectsRuntime,
    native_textures: Vec<FxTexture>,
    native_texture_base: usize,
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
    native_texture_base: usize,
    native_texture_count: usize,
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
        let mut native_effects = NativeEffectsRuntime::default();
        let native_textures = native_effects.ingest_assets(&package.native_effects)?;
        let native_texture_base = textures.len();
        textures.extend(native_textures.iter().cloned());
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
            native_effects,
            native_textures,
            native_texture_base,
            telegraph_texture_count,
            attachments,
            ui,
            combat_text: Default::default(),
            pending: Vec::new(),
        })
    }

    pub fn clear_run(&mut self) {
        self.effects.clear_run();
        self.native_effects.clear_hosts();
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
        let native_texture_base = textures.len();
        textures.extend(self.native_textures.iter().cloned());
        RetainedEffects {
            native_texture_count: self.native_textures.len(),
            native_texture_base: std::mem::replace(
                &mut self.native_texture_base,
                native_texture_base,
            ),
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
        self.native_texture_base = previous.native_texture_base;
        // Assets accepted during map publication remain resident after rollback.
        self.pass.extend_textures(
            self.native_textures[previous.native_texture_count..]
                .iter()
                .cloned(),
        );
        self.far_pass.extend_textures(
            self.native_textures[previous.native_texture_count..]
                .iter()
                .cloned(),
        );
        self.native_effects.clear_hosts();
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
        world.camera_cvars(|name| self.ui.cvar(name));
        if world.needs_spell_visual_definitions() {
            world.set_spell_visual_definitions(self.effects.spell_visual_definitions());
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
        let (mut far, mut near) = self.effects.frames(
            eye,
            target,
            &|min, max| world.ground_triangles(min, max),
            Some(world.source_scene()),
            light.as_ref(),
        );
        for assets in world.take_native_effect_assets() {
            let textures = self
                .native_effects
                .ingest_assets(&assets)
                .expect("validated native model effect assets");
            self.pass.extend_textures(textures.iter().cloned());
            self.far_pass.extend_textures(textures.iter().cloned());
            self.native_textures.extend(textures);
        }
        let forward = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let (dt, free_dt) = world.take_native_effect_deltas();
        self.native_effects
            .sync_frames(
                &world.native_emitter_frames(engine),
                dt,
                free_dt,
                world.source_scene(),
                light.as_ref(),
                eye,
                target,
                right,
                up,
                &|p| world.source_effect_ground(p),
            )
            .expect("prepared native model effect frame");
        let (native_far, native_near) = self.native_effects.take_frames();
        merge_native_frame(&mut far, native_far, self.native_texture_base);
        merge_native_frame(&mut near, native_near, self.native_texture_base);
        frame.batches.extend(near.batches);
        self.pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass.set_frame(far, vp.to_cols_array_2d());
        self.pass.set_frame(frame, vp.to_cols_array_2d());
        self.ui.prepare_render(engine);
    }

    pub(crate) fn frame_parts(&mut self) -> (&mut WowEffectPass, &mut WowEffectPass, &mut WowUi) {
        (&mut self.far_pass, &mut self.pass, &mut self.ui)
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"pin":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3","effects":self.effects.stats(),"native_model_effects":self.native_effects.stats(),"combat_text":self.combat_text.stats(),"gpu":self.pass.stats(),"far_gpu":self.far_pass.stats(),"ui":self.ui.stats(),"attachments":self.attachments.stats(),"pose_timing":"after Myth animation, before frame composition","composition":"source sky -> far effects -> liquids -> near effects -> weather/drift/glare -> FFX -> UI"})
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
            &menilla_world::runtime::camera::CameraPose {
                eye,
                target,
                fov_y_degrees: menilla_world::runtime::camera::FOV_Y_DEGREES,
                rotation: Quat::IDENTITY,
                pivot: target,
                clipped: false,
            },
            ctx.content_rect(),
            &hud,
        );
    }
}

/// Keep authored layers stable while merging owners from both source runtimes.
/// Unkeyed Game chains retain their terminal position within the near lane.
fn merge_native_frame(frame: &mut FxFrame, mut native: FxFrame, texture_base: usize) {
    for batch in &mut native.batches {
        batch.texture += texture_base;
        if let Some(texture) = batch
            .lighting
            .as_mut()
            .and_then(|light| light.texture1.as_mut())
        {
            *texture += texture_base;
        }
    }
    frame.batches.extend(native.batches);
    frame
        .batches
        .sort_by(|a, b| match (a.owner_sort_key, b.owner_sort_key) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
}
