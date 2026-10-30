//! WoW material semantics at the Myth publication boundary.
//!
//! AlphaKey is ported from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240:
//! assets/materials.rs and shaders/wow_model.wgsl. See ../UPSTREAM.json.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
//!
//! This is the static, unfaded, single-stage coverage contract, not a replacement
//! for the source lighting, stage chain or animated fade-twin implementation.
use benilla_formats::{ModelBlend, RenderSubmesh};
use std::borrow::Cow;

/// Source Blend_AlphaKey hard cutoff. Equality survives the test.
pub(crate) const VANILLA_ALPHA_KEY_REF: f32 = 224.0 / 255.0;

pub(crate) fn alpha_test(mesh: &RenderSubmesh) -> f32 {
    if mesh.blend == ModelBlend::AlphaTest {
        VANILLA_ALPHA_KEY_REF
    } else {
        0.0
    }
}

/// WMO MOCV.a describes lighting, not coverage. The source fragment shader
/// re-samples texel alpha after Bevy has multiplied the vertex colour into it.
/// Myth's shared main/depth/shadow coverage can express the same static result
/// by leaving vertex alpha neutral in the GPU copy. Preserve the decoded MOCV
/// (including RGB) for subsequent source lighting migration.
pub(crate) fn vertex_colors_for_publication(mesh: &RenderSubmesh) -> Cow<'_, [[f32; 4]]> {
    if mesh.blend == ModelBlend::AlphaTest
        && mesh.wmo_batch.is_some()
        && mesh.vertex_colors.iter().any(|color| color[3] != 1.0)
    {
        Cow::Owned(
            mesh.vertex_colors
                .iter()
                .map(|color| [color[0], color[1], color[2], 1.0])
                .collect(),
        )
    } else {
        Cow::Borrowed(&mesh.vertex_colors)
    }
}
