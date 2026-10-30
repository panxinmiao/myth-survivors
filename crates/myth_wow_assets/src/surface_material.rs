//! Myth binding for the pinned benilla fullbright model surface program.
//!
//! Lighting/probe classification is deliberately not invented here. The
//! publisher uses this lane for source fullbright M2 batches only; lit models
//! remain diagnosed until their scene-light inputs are migrated.
use glam::Vec4;
use myth::resources::{myth_material, uniforms::Mat3Uniform};

/// Fullbright M2 surfaces use the source program. The client installs the
/// per-instance material-clock adapter after each model instantiation; callers
/// rendering a frozen asset can retain the authored initial values.
/// WMO/interior and lit M2 scene-light routes are diagnosed separately.
pub fn uses_source_surface(mesh: &benilla_formats::RenderSubmesh) -> bool {
    let contract =
        crate::model_material::ModelMaterialContract::from_mesh(mesh, Default::default());
    mesh.wmo_batch.is_none() && contract.fullbright()
}

pub const SURFACE_SHADER: &str = concat!(
    include_str!("shaders/model_surface_source.wgsl"),
    include_str!("shaders/model_surface_backend.wgsl")
);

#[myth_material(
    shader = "wow/model_surface",
    shader_template_src = SURFACE_SHADER,
    depth_shader_template_src = SURFACE_SHADER,
    crate_path = "myth::resources"
)]
pub struct WowSurfaceMaterial {
    #[uniform(default = "Vec4::ONE")]
    pub color: Vec4,
    #[uniform(default = "Vec4::ONE")]
    pub tint: Vec4,
    /// Source marker bits, stage1 enabled, stage1 preset, stage0 preset+1.
    #[uniform]
    pub modes: Vec4,
    #[uniform]
    pub uv_offset: Vec4,
    /// Source affine row: [cos-1, sin, scale.x-1, scale.y-1].
    #[uniform]
    pub uv_affine: Vec4,
    /// Instance body tint RGB and fade alpha, independent of coverage alpha.
    #[uniform(default = "Vec4::ONE")]
    pub instance: Vec4,
    #[uniform]
    pub highlight: Vec4,
    #[uniform]
    pub alpha_test: f32,
    #[texture]
    pub map: TextureSlot,
    #[texture]
    pub stage1_map: TextureSlot,
}

impl WowSurfaceMaterial {
    pub fn from_contract(contract: &crate::model_material::ModelMaterialContract) -> Self {
        let material = Self::default();
        let source = &contract.uniforms;
        material.set_modes(Vec4::new(
            source.clutter_fade[2],
            source.stage1[0],
            source.stage1[1],
            source.stage1[2],
        ));
        material.set_tint(Vec4::from_array(source.tint));
        material.set_uv_offset(Vec4::new(source.sun_scale[2], source.sun_scale[3], 0., 0.));
        material.set_alpha_test(contract.alpha_reference.unwrap_or(0.));
        *material.settings_mut() = myth::resources::material::MaterialSettings {
            alpha_mode: match contract.alpha_lane {
                crate::model_material::AlphaLane::Opaque => myth::resources::AlphaMode::Opaque,
                crate::model_material::AlphaLane::Mask => myth::resources::AlphaMode::Mask,
                crate::model_material::AlphaLane::Blend => myth::resources::AlphaMode::Blend,
            },
            blend_state: contract.blend.gpu_state(),
            alpha_to_coverage: false,
            depth_write: contract.depth_write,
            depth_test: contract.depth_test,
            side: if contract.two_sided {
                myth::resources::Side::Double
            } else {
                myth::resources::Side::Front
            },
            ..Default::default()
        };
        material
    }
}
