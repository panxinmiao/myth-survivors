//! Composition boundary: rules -> benilla presentation -> Myth, with no rule writes.
use crate::{
    app::runtime_metrics::{self, Section},
    assets::wow_assets::WowPackage,
    presentation::benilla_effects::BenillaEffects,
    presentation::wow_attachments::AttachmentLibrary,
    presentation::wow_ui::WowUi,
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
    pending_blood: Vec<menilla_world::effects::blood::BloodRequest>,
    camera_looking: bool,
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
        effects.load_region_doodads(
            &package.source,
            &package.manifest,
            package.surface_ground.clone(),
        )?;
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
        let mut combat_text = crate::presentation::combat_text::CombatText::default();
        combat_text.set_spell_catalog(package.source.spell_visuals()?);
        combat_text.set_source_ui(ui.script());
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
            combat_text,
            pending: Vec::new(),
            pending_blood: Vec::new(),
            camera_looking: false,
        })
    }

    pub fn clear_run(&mut self) {
        self.effects.clear_run();
        self.native_effects.clear_hosts();
        self.combat_text.clear_run();
        self.pending.clear();
        self.pending_blood.clear();
        self.ui.select_target(None);
    }
    pub(crate) fn textures_ready(&self) -> bool {
        self.pass.textures_ready() && self.far_pass.textures_ready()
    }
    pub(crate) fn replace_effects(&mut self, mut effects: BenillaEffects) -> RetainedEffects {
        self.pending.clear();
        self.pending_blood.clear();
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
        self.pending_blood.clear();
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
    pub(crate) fn set_camera_looking(&mut self, looking: bool) {
        self.camera_looking = looking;
    }

    pub(crate) fn source_audio_space<'a>(
        &'a self,
        engine: &'a Engine,
        world: &'a WowWorld,
    ) -> super::source_audio_space::WorldSoundSpace<'a> {
        super::source_audio_space::WorldSoundSpace {
            world,
            engine,
            attachments: &self.attachments,
        }
    }

    pub(crate) fn take_missile_events(
        &mut self,
    ) -> Vec<menilla_world::effects::missile::SoundEvent> {
        self.effects.take_missile_events()
    }

    pub(crate) fn take_gameobject_sounds(
        &mut self,
    ) -> (Vec<menilla_world::sound::SourceSoundEvent>, Vec<String>) {
        self.effects.take_gameobject_sounds()
    }

    pub(crate) fn prepare_actor_animations(&mut self, world: &mut WowWorld) {
        world.set_source_environment_config(self.ui.source_environment_config());
        world.camera_cvars(|name| self.ui.cvar(name));
        let level = self
            .ui
            .cvar("spellEffectLevel")
            .map_or(2, |value| benilla_ui::script::s_str_to_int(&value));
        self.effects.set_spell_effect_level(level);
        self.native_effects.set_density(
            menilla_world::effects::dynamic_object::spell_effect_scale(level.clamp(0, 2)),
        );
        if world.needs_spell_visual_definitions() {
            world.set_spell_visual_definitions(self.effects.spell_visual_definitions());
        }
    }
    pub(crate) fn present_source_blood(
        &mut self,
        requests: &[menilla_world::effects::blood::BloodRequest],
    ) {
        self.pending_blood.extend_from_slice(requests);
    }

    pub fn queue(&mut self, state: &Snapshot, events: &[Event], dt: f32, size: (u32, u32)) {
        self.pending.push((state.clone(), events.to_vec(), dt));
        self.ui.update(state, dt, size);
    }

    /// Native calls this during render, after Myth advanced its animation and world matrices.
    /// Headless calls it after each manual Engine::update, through the same API.
    pub fn after_animation(&mut self, engine: &mut Engine, world: &mut WowWorld) {
        let world_timing = runtime_metrics::section(Section::SourceWorldPublish);
        world.after_animation(engine);
        drop(world_timing);
        let fx_timing = runtime_metrics::section(Section::SourceFxBuild);
        self.effects
            .set_parent_frames(world.source_effect_parents(engine));
        let (base_eye, body_yaw, now, suspended) = world.source_camera_shake_frame();
        self.effects.set_presentation_time(now);
        self.effects
            .consume_model_shakes(&world.drain_source_model_shakes(engine), base_eye);
        let (eye, target, _) = world.view_frame(engine);
        self.effects.set_view(eye, target);
        self.effects
            .set_missile_release_frame(world.hero_missile_release_frame(engine));
        self.combat_text.set_source_ui(self.ui.script());
        for (snapshot, events, dt) in self.pending.drain(..) {
            self.ui.observe_events(&events);
            self.combat_text.sync(&snapshot, &events, dt, &|actor| {
                world.combat_text_anchor(engine, &self.attachments, actor)
            });
            self.effects.sync(
                &snapshot,
                &events,
                dt,
                &|p| world.ground(p),
                &|actor, tag| world.attachment_frame(engine, &self.attachments, actor, tag),
                Some(world.source_scene()),
            );
        }
        for request in self.pending_blood.drain(..) {
            self.effects.play_blood(request);
        }
        let offset = self
            .effects
            .camera_shake_offset(base_eye, body_yaw, suspended);
        world.apply_source_camera_shake(engine, offset);
        let (eye, target, vp) = world.view_frame(engine);
        self.effects.set_view(eye, target);
        self.ui.set_facing(world.hero_facing());
        let mut frame = world.telegraph_frame(self.telegraph_texture_base);
        let selection = world.selection_frame(self.selection_texture_base);
        let light = world.effect_frame();
        let (mut far, mut near) = self.effects.frames(
            eye,
            target,
            &|min, max| world.ground_triangles(min, max),
            Some(world.source_scene()),
            light.as_ref(),
        );
        let (surface_now, surface_dt) = world.source_surface_clock();
        let config = self.ui.source_environment_config();
        let (prepared, textures, surfaces) = self.effects.surface_resources();
        let (prints, foam) = world.source_surface_frames(
            engine,
            surface_now,
            surface_dt,
            config.water_ripples,
            prepared,
            textures,
            surfaces,
        );
        merge_native_frame(&mut far, prints, 0);
        merge_native_frame(&mut near, foam, 0);
        merge_native_frame(&mut far, selection, 0);
        if let Some(texture) = self.effects.source_blob_texture() {
            merge_native_frame(&mut far, world.source_blob_frame(engine, texture), 0);
        }
        let trail_units = world.source_kit_owners().into_iter().filter_map(|owner| {
            Some(menilla_world::effects::weapon_trail::UnitFrame {
                owner,
                animation_start_serial: world.source_animation_start_serial(owner)?,
                props: world.source_equipped_props(engine, owner),
                visible: world.source_body_visible(engine, owner),
                ambient: world.source_body_ambient(owner).unwrap_or([0.; 3]),
            })
        });
        let trails =
            self.effects
                .weapon_trail_frame((now * 1000.) as u32, trail_units, eye, target);
        merge_native_frame(&mut near, trails, 0);
        drop(fx_timing);
        let native_timing = runtime_metrics::section(Section::NativeModelFx);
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
        drop(native_timing);
        merge_native_frame(&mut far, native_far, self.native_texture_base);
        merge_native_frame(&mut near, native_near, self.native_texture_base);
        frame.batches.extend(near.batches);
        self.pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass
            .set_source_light(light.as_ref().map(|l| &l.header), eye, target);
        self.far_pass.set_frame(far, vp.to_cols_array_2d());
        self.pass.set_frame(frame, vp.to_cols_array_2d());
        let ui_timing = runtime_metrics::section(Section::SourceUiPrepare);
        self.ui.prepare_combat_text(&mut self.combat_text, &vp);
        self.ui
            .prepare_nameplates(engine, world, &self.attachments, &vp, self.camera_looking);
        self.ui.prepare_render(engine);
        drop(ui_timing);
    }

    pub(crate) fn frame_parts(&mut self) -> (&mut WowEffectPass, &mut WowEffectPass, &mut WowUi) {
        (&mut self.far_pass, &mut self.pass, &mut self.ui)
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"pin":"03b99f4942a3f0f83497a9dfdc705d7a3c07a8d3","effects":self.effects.stats(),"native_model_effects":self.native_effects.stats(),"combat_text":self.combat_text.stats(),"gpu":self.pass.stats(),"far_gpu":self.far_pass.stats(),"ui":self.ui.stats(),"attachments":self.attachments.stats(),"pose_timing":"after Myth animation, before frame composition","composition":"source sky -> far effects -> liquids -> near effects -> weather/drift/glare -> FFX -> UI"})
    }
}

/// Keep authored layers stable while merging owners from both source runtimes.
/// Unkeyed Game chains retain their terminal position within the near lane.
fn merge_native_frame(frame: &mut FxFrame, mut native: FxFrame, texture_base: usize) {
    // The source frame already has ascending owner keys followed by unkeyed
    // chains, and every nonempty merge below preserves that stable order.
    // An empty lane cannot change it, so avoid sorting the existing stream again.
    if native.batches.is_empty() {
        return;
    }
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
