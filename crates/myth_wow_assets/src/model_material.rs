//! Pinned benilla model-material selection, without Bevy handles or schedules.
//!
//! Ported from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240:
//! `benilla-world/src/model_render.rs::{model_material,stage1_params,ShadeSel}`,
//! `benilla-assets/src/materials.rs::{WowModelKey,WowModelExt::specialize}`,
//! `benilla-assets/src/m2.rs::M2ModelLoader::load`, and `wow_model.wgsl`.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
//!
//! This module selects source state; it does not manufacture scene lighting,
//! interior probes, material clocks, placement fade or a gamma framebuffer.
//! Those remain explicit inputs owned by their corresponding backend adapters.

use benilla_formats::{FogPolicy, ModelBlend, RenderSubmesh, TextureStage, WmoBatchClass};

use crate::material_contract::VANILLA_ALPHA_KEY_REF;

pub const NO_DEPTH_WRITE: u16 = 1;
pub const NO_DEPTH_TEST: u16 = 1 << 1;
pub const ADDITIVE: u16 = 1 << 2;
pub const OPAQUE_INTENT: u16 = 1 << 3;
pub const MODULATE: u16 = 1 << 7;
pub const MODULATE_2X: u16 = 1 << 8;
pub const TWIN_CUTOUT: u16 = 1 << 10;
pub const ENVIRONMENT_UV: u16 = 1 << 12;
pub const SKY_DEPTH: u16 = 1 << 13;

/// Source shader selector, not a physically based material roughness or light.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShadeSelector {
    #[default]
    Lit,
    Matte,
    Shaded,
    Rig,
}

impl ShadeSelector {
    pub const fn value(self) -> f32 {
        match self {
            Self::Lit => 1.0,
            Self::Matte => 0.6,
            Self::Shaded => 0.2,
            Self::Rig => 2.0,
        }
    }
}

/// Placement-owned inputs to `model_material`. Debug source overrides
/// WOW_NO_ALPHATEST/WOW_WMO_BIAS are intentionally not implicit global state.
#[derive(Debug, Clone, Copy, Default)]
pub struct MaterialContext {
    pub fade_variant: bool,
    pub shade: ShadeSelector,
    pub batch_order: u16,
    pub sky_depth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaLane {
    Opaque,
    Mask,
    Blend,
}

/// Colour factors exactly as source specialization, independent of alpha lane.
/// All non-alpha custom blends preserve destination alpha (ZERO, ONE).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelBlendState {
    Replace,
    Alpha,
    Add,
    Mod,
    Mod2x,
}

impl ModelBlendState {
    pub fn gpu_state(self) -> Option<wgpu::BlendState> {
        use wgpu::{BlendComponent, BlendFactor as F, BlendOperation as O, BlendState};
        let (src_factor, dst_factor) = match self {
            Self::Replace => return None,
            Self::Alpha => return Some(BlendState::ALPHA_BLENDING),
            Self::Add => (F::One, F::One),
            Self::Mod => (F::Dst, F::Zero),
            Self::Mod2x => (F::Dst, F::Src),
        };
        Some(BlendState {
            color: BlendComponent {
                src_factor,
                dst_factor,
                operation: O::Add,
            },
            alpha: BlendComponent {
                src_factor: F::Zero,
                dst_factor: F::One,
                operation: O::Add,
            },
        })
    }
}

/// The seven vec4 rows have the source `WowModelExt`/`ModelParams` order.
/// The backend can upload them directly, without interpreting their fields again.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct ModelUniforms {
    pub clutter_fade: [f32; 4],
    pub model_flags: [f32; 4],
    pub sun_scale: [f32; 4],
    pub tint: [f32; 4],
    pub sidn: [f32; 4],
    pub anim_slots: [f32; 4],
    pub stage1: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelMaterialContract {
    pub alpha_lane: AlphaLane,
    pub blend: ModelBlendState,
    pub depth_write: bool,
    pub depth_test: bool,
    pub two_sided: bool,
    /// Sort-only bias in source yards; never apply this as a raster depth bias.
    pub transparent_sort_bias: f32,
    /// Tests the unfaded stage chain, also for a blended AlphaKey twin.
    pub alpha_reference: Option<f32>,
    pub uniforms: ModelUniforms,
}

/// The source M2 loader only publishes a named, generated-coordinate stage 1.
/// Non-env stages require a second vertex UV stream, unsupported upstream too.
/// The WMO loader always publishes one stage, regardless of a synthetic input.
pub fn accepted_stage1(mesh: &RenderSubmesh) -> Option<&TextureStage> {
    if mesh.wmo_batch.is_some() {
        return None;
    }
    mesh.stage1
        .as_ref()
        .filter(|s| s.env_map && s.texture.is_some())
}

impl ModelMaterialContract {
    pub fn from_mesh(mesh: &RenderSubmesh, context: MaterialContext) -> Self {
        let is_wmo = mesh.wmo_batch.is_some();
        let cutout = mesh.blend == ModelBlend::AlphaTest;
        let alpha_lane = if mesh.additive || context.fade_variant {
            AlphaLane::Blend
        } else {
            match mesh.blend {
                ModelBlend::Opaque => AlphaLane::Opaque,
                ModelBlend::AlphaTest => AlphaLane::Mask,
                ModelBlend::Blend | ModelBlend::Mod | ModelBlend::Mod2x => AlphaLane::Blend,
            }
        };
        // Source specialization applies multiply AFTER the additive override.
        let blend = match mesh.blend {
            ModelBlend::Mod => ModelBlendState::Mod,
            ModelBlend::Mod2x => ModelBlendState::Mod2x,
            _ if mesh.additive => ModelBlendState::Add,
            _ if alpha_lane == AlphaLane::Blend => ModelBlendState::Alpha,
            _ => ModelBlendState::Replace,
        };
        let markers = u16::from(mesh.no_depth_write)
            | (u16::from(mesh.no_depth_test) << 1)
            | (u16::from(mesh.additive) << 2)
            | (u16::from(
                matches!(mesh.blend, ModelBlend::Opaque | ModelBlend::AlphaTest)
                    && !context.fade_variant
                    && !mesh.additive,
            ) << 3)
            | ((mesh.fog_policy as u16) << 4)
            | (u16::from(mesh.blend == ModelBlend::Mod) << 7)
            | (u16::from(mesh.blend == ModelBlend::Mod2x) << 8)
            | (u16::from(context.fade_variant && cutout) * TWIN_CUTOUT)
            | (u16::from(mesh.env_map) * ENVIRONMENT_UV)
            | (u16::from(context.sky_depth) * SKY_DEPTH);
        let uv = mesh.uv_anim.as_ref().map_or([0.0; 2], |a| a.sample(0.0));
        let tint = mesh.rgb_anim.as_ref().map_or([1.0; 3], |a| a.sample(0.0));
        let class_lane = match (is_wmo && mesh.interior, mesh.wmo_batch) {
            (true, Some(WmoBatchClass::Int)) => 1.0,
            (true, Some(WmoBatchClass::Trans)) => 2.0,
            _ => 0.0,
        };
        let sidn = mesh.sidn.unwrap_or([0; 3]);
        let stage1 = accepted_stage1(mesh);
        let source_combine = (!is_wmo).then_some(mesh.combine);
        let fullbright =
            mesh.emissive || (!is_wmo && matches!(mesh.blend, ModelBlend::Mod | ModelBlend::Mod2x));
        Self {
            alpha_lane,
            blend,
            depth_write: if context.fade_variant && !context.sky_depth {
                true
            } else {
                !mesh.no_depth_write
            },
            depth_test: !mesh.no_depth_test,
            two_sided: mesh.two_sided,
            transparent_sort_bias: if alpha_lane != AlphaLane::Blend {
                0.0
            } else if context.sky_depth {
                // sky_order::WMO_SKYBOX_BIAS - FAR_KEY_PULL + batch rung.
                -6.0e4 - 0.99 + (f32::from(context.batch_order) * 0.015625).min(0.9)
            } else {
                (f32::from(context.batch_order) * 1e-3).min(0.9)
            },
            // Additive alone changes the base AlphaMode to Blend. Only the
            // explicit source twin marker reintroduces a cutout in that case.
            alpha_reference: (alpha_lane == AlphaLane::Mask || context.fade_variant && cutout)
                .then_some(VANILLA_ALPHA_KEY_REF),
            uniforms: ModelUniforms {
                clutter_fade: [0.0, 0.0, f32::from(markers), 0.0],
                model_flags: [
                    flag(is_wmo),
                    flag(context.fade_variant),
                    flag(mesh.interior),
                    flag(fullbright),
                ],
                sun_scale: [
                    context.shade.value(),
                    if is_wmo {
                        f32::from(context.batch_order)
                    } else {
                        0.0
                    },
                    uv[0],
                    uv[1],
                ],
                tint: [tint[0], tint[1], tint[2], class_lane],
                sidn: [
                    f32::from(sidn[0]) / 255.0,
                    f32::from(sidn[1]) / 255.0,
                    f32::from(sidn[2]) / 255.0,
                    flag(mesh.window),
                ],
                anim_slots: [0.0; 4],
                stage1: [
                    flag(stage1.is_some()),
                    stage1.map_or(0.0, |s| f32::from(s.combine)),
                    source_combine.map_or(0.0, |p| f32::from(p) + 1.0),
                    0.0,
                ],
            },
        }
    }

    pub fn markers(self) -> u16 {
        self.uniforms.clutter_fade[2] as u16
    }

    /// A lit additive batch is NOT eligible for an unlit-only backend.
    pub fn fullbright(self) -> bool {
        self.uniforms.model_flags[3] > 0.5
    }

    pub fn opaque_intent(self) -> bool {
        self.markers() & OPAQUE_INTENT != 0
    }

    /// Source alpha flow after texture sampling, excluding clutter's own ramp.
    /// WMO MOCV alpha remains available for lighting and never erases coverage.
    pub fn alpha(self, tex0: f32, vertex_alpha: f32, tex1: f32, object_fade: f32) -> FragmentAlpha {
        let stage0 = if self.uniforms.model_flags[0] > 0.5 {
            tex0
        } else {
            tex0 * vertex_alpha
        };
        let stage1 = self.uniforms.stage1[0] > 0.5;
        let preset1 = self.uniforms.stage1[1] as u8;
        let coverage = if stage1 {
            stage_alpha(preset1, stage0, tex1)
        } else {
            stage0
        };
        let mut blended = coverage * object_fade;
        if self.uniforms.stage1[2] > 0.5 {
            blended = stage_alpha(self.uniforms.stage1[2] as u8 - 1, object_fade, stage0);
            if stage1 {
                blended = stage_alpha(preset1, blended, tex1);
            }
        }
        FragmentAlpha {
            coverage,
            survives: self
                .alpha_reference
                .is_none_or(|reference| coverage >= reference),
            blended,
            output: if self.opaque_intent() { 1.0 } else { blended },
        }
    }

    /// Source final colour weighting, AFTER gamma-space lighting/stage 1/fog.
    /// Feed raw authored-gamma RGB; linear HDR blending is not equivalent.
    pub fn weight_output_rgb(
        self,
        mut rgb: [f32; 3],
        blended_alpha: f32,
        object_fade: f32,
    ) -> [f32; 3] {
        let flags = self.markers();
        if flags & ADDITIVE != 0 {
            rgb = rgb.map(|c| c * blended_alpha);
        }
        if flags & (MODULATE | MODULATE_2X) != 0 {
            let identity = if flags & MODULATE_2X != 0 { 0.5 } else { 1.0 };
            rgb = rgb.map(|c| identity * (1.0 - object_fade) + c * object_fade);
        }
        rgb
    }
}

fn flag(value: bool) -> f32 {
    f32::from(u8::from(value))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FragmentAlpha {
    pub coverage: f32,
    pub survives: bool,
    /// The chain's alpha before the opaque-intent override, also the Add RGB weight.
    pub blended: f32,
    pub output: f32,
}

/// `wow_model.wgsl::stage_alpha`: SELECTARG2 for presets 0, 2 and 5.
pub fn stage_alpha(preset: u8, prev: f32, tex: f32) -> f32 {
    match preset {
        1 => prev * tex,
        3 => prev + tex,
        4 => 2.0 * prev * tex,
        _ => prev,
    }
    .clamp(0.0, 1.0)
}

/// `wow_model.wgsl::stage1_rgb`; stage 1 combines AFTER lighting, BEFORE fog.
pub fn stage1_rgb(preset: u8, prev: [f32; 3], tex: [f32; 4], diffuse_alpha: f32) -> [f32; 3] {
    std::array::from_fn(|i| {
        match preset {
            2 => prev[i] * (1.0 - tex[3]) + tex[i] * tex[3],
            3 => prev[i] + tex[i],
            4 => 2.0 * prev[i] * tex[i],
            5 => prev[i] * (1.0 - diffuse_alpha) + tex[i] * diffuse_alpha,
            _ => prev[i] * tex[i],
        }
        .clamp(0.0, 1.0)
    })
}

/// Change only the fog-policy marker, as `model_render::replace_fog_policy`.
pub fn replace_fog_policy(markers: u16, policy: FogPolicy) -> u16 {
    (markers & !(7 << 4)) | ((policy as u16) << 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh() -> RenderSubmesh {
        wow_import::DecodedModel::static_mesh(
            "contract",
            vec![[0.0; 3]; 3],
            vec![[0.0, 1.0, 0.0]; 3],
            vec![[0.0; 2]; 3],
            vec![0, 1, 2],
            vec![255; 4],
            [1, 1],
        )
        .unwrap()
        .meshes
        .remove(0)
    }

    #[test]
    fn source_blend_states_preserve_destination_alpha() {
        for (blend, src, dst) in [
            (
                ModelBlendState::Add,
                wgpu::BlendFactor::One,
                wgpu::BlendFactor::One,
            ),
            (
                ModelBlendState::Mod,
                wgpu::BlendFactor::Dst,
                wgpu::BlendFactor::Zero,
            ),
            (
                ModelBlendState::Mod2x,
                wgpu::BlendFactor::Dst,
                wgpu::BlendFactor::Src,
            ),
        ] {
            let gpu = blend.gpu_state().unwrap();
            assert_eq!((gpu.color.src_factor, gpu.color.dst_factor), (src, dst));
            assert_eq!(
                (gpu.alpha.src_factor, gpu.alpha.dst_factor),
                (wgpu::BlendFactor::Zero, wgpu::BlendFactor::One)
            );
        }
    }

    #[test]
    fn additive_does_not_imply_fullbright_or_remove_source_depth_write() {
        let mut mesh = mesh();
        mesh.additive = true;
        mesh.blend = ModelBlend::Blend;
        let c = ModelMaterialContract::from_mesh(&mesh, MaterialContext::default());
        assert_eq!(c.blend, ModelBlendState::Add);
        assert!(!c.fullbright());
        assert!(c.depth_write);
        mesh.no_depth_write = true;
        let c = ModelMaterialContract::from_mesh(
            &mesh,
            MaterialContext {
                fade_variant: true,
                ..Default::default()
            },
        );
        assert!(
            c.depth_write,
            "the source fade-twin override occurs after no-write"
        );
    }

    #[test]
    fn alpha_key_twin_cuts_unfaded_texels_then_blends_by_source_preset() {
        let mut mesh = mesh();
        mesh.blend = ModelBlend::AlphaTest;
        mesh.combine = 1;
        let c = ModelMaterialContract::from_mesh(
            &mesh,
            MaterialContext {
                fade_variant: true,
                ..Default::default()
            },
        );
        assert_eq!(c.alpha_lane, AlphaLane::Blend);
        assert!(!c.alpha(223.0 / 255.0, 1.0, 1.0, 0.25).survives);
        let a = c.alpha(224.0 / 255.0, 1.0, 1.0, 0.25);
        assert!(a.survives);
        assert_eq!(a.output, 224.0 / 255.0 * 0.25);
        mesh.blend = ModelBlend::Opaque;
        mesh.combine = 0;
        let c = ModelMaterialContract::from_mesh(
            &mesh,
            MaterialContext {
                fade_variant: true,
                ..Default::default()
            },
        );
        assert_eq!(
            c.alpha(0.0, 1.0, 1.0, 0.25).output,
            0.25,
            "opaque preset 0 ignores garbage texel alpha"
        );
    }

    #[test]
    fn wmo_lighting_alpha_never_shapes_coverage_and_preserves_class_lane() {
        let mut mesh = mesh();
        mesh.blend = ModelBlend::AlphaTest;
        mesh.wmo_batch = Some(WmoBatchClass::Trans);
        mesh.interior = true;
        let c = ModelMaterialContract::from_mesh(&mesh, MaterialContext::default());
        let a = c.alpha(1.0, 0.0, 1.0, 1.0);
        assert!(a.survives);
        assert_eq!(a.output, 1.0);
        assert_eq!(c.uniforms.tint[3], 2.0);
        assert_eq!(c.uniforms.stage1[2], 0.0);
        assert!(
            !c.fullbright(),
            "interior is a light-law selection, never blanket unlit"
        );
    }

    #[test]
    fn stage_one_acceptance_matches_pinned_loader() {
        let mut mesh = mesh();
        mesh.stage1 = Some(TextureStage {
            texture: Some("reflection.blp".into()),
            wrap_x: false,
            wrap_y: false,
            env_map: false,
            combine: 1,
        });
        assert!(accepted_stage1(&mesh).is_none());
        mesh.stage1.as_mut().unwrap().env_map = true;
        let c = ModelMaterialContract::from_mesh(&mesh, MaterialContext::default());
        assert_eq!(c.uniforms.stage1, [1.0, 1.0, 1.0, 0.0]);
        mesh.wmo_batch = Some(WmoBatchClass::Ext);
        assert!(accepted_stage1(&mesh).is_none());
    }

    #[test]
    fn stage_ops_preserve_source_alpha_and_saturation_order() {
        let expected = [0.5, 0.125, 0.5, 0.75, 0.25, 0.5];
        for (preset, expected) in expected.into_iter().enumerate() {
            assert_eq!(stage_alpha(preset as u8, 0.5, 0.25), expected);
        }
        assert_eq!(
            stage1_rgb(1, [0.8, 0.6, 0.4], [0.5, 0.25, 1.0, 0.5], 1.0),
            [0.4, 0.15, 0.4]
        );
        assert_eq!(
            stage1_rgb(3, [0.8, 0.6, 0.4], [0.5, 0.25, 1.0, 0.5], 1.0),
            [1.0, 0.85, 1.0]
        );
    }

    #[test]
    fn modulate_identity_fade_and_fog_bits_do_not_become_alpha_blending() {
        let mut mesh = mesh();
        mesh.blend = ModelBlend::Mod2x;
        mesh.fog_policy = FogPolicy::Grey;
        mesh.env_map = true;
        let c = ModelMaterialContract::from_mesh(&mesh, MaterialContext::default());
        assert!(c.fullbright());
        assert_eq!(c.weight_output_rgb([0.0, 1.0, 0.5], 0.2, 0.0), [0.5; 3]);
        assert_eq!(
            c.weight_output_rgb([0.0, 1.0, 0.5], 0.2, 0.5),
            [0.25, 0.75, 0.5]
        );
        let changed = replace_fog_policy(c.markers(), FogPolicy::Off);
        assert_eq!(changed & !(7 << 4), c.markers() & !(7 << 4));
        assert_eq!((changed >> 4) & 7, 4);
    }
}
