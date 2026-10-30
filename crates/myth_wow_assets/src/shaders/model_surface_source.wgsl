// Direct source functions from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240 wow_model.wgsl.
// Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
fn wow_env_uv(p_view: vec3<f32>, n_view: vec3<f32>) -> vec2<f32> {
    let refl = normalize(p_view - 2.0 * dot(p_view, n_view) * n_view);
    return refl.xy * 0.5 + vec2<f32>(0.5, 0.5);
}

// Stage 1's colour combine on `prev`, the stage-0 result, by gx preset as the default device,
// Direct3D, maps it (`0x80a25c` = 4, 4, 13, 7, 5, 12 as `D3DTOP`, args TEXTURE and CURRENT, which
// the device never changes): 0 and 1 modulate, 2 BLENDTEXTUREALPHA interpolates by the texel's
// alpha, 3 adds, 4 modulates ×2, 5 BLENDDIFFUSEALPHA interpolates by `diffuse_a`, the vertex
// colour's alpha. Each stage's result saturates.
fn stage1_rgb(preset: u32, prev: vec3<f32>, tex: vec4<f32>, diffuse_a: f32) -> vec3<f32> {
    var c = prev * tex.rgb;
    if (preset == 2u) {
        c = mix(prev, tex.rgb, tex.a);
    } else if (preset == 3u) {
        c = prev + tex.rgb;
    } else if (preset == 4u) {
        c = 2.0 * prev * tex.rgb;
    } else if (preset == 5u) {
        c = mix(prev, tex.rgb, diffuse_a);
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// A stage's alpha on `prev`, the previous stage's (the diffuse alpha, for stage 0), by gx preset
// (`0x80a274`, args TEXTURE and CURRENT): 1 modulates, 3 adds, 4 modulates ×2, the rest
// (SELECTARG2) pass the previous.
fn stage_alpha(preset: u32, prev: f32, tex: f32) -> f32 {
    var a = prev;
    if (preset == 1u) {
        a = prev * tex;
    } else if (preset == 3u) {
        a = prev + tex;
    } else if (preset == 4u) {
        a = 2.0 * prev * tex;
    }
    return clamp(a, 0.0, 1.0);
}

// Zero-safe normalize. M2s author `(0,0,0)` normals (`Creature\QuirajProphet`) and the reference
// lights them: `Model2.bls` normalizes with `RSQ`/`MUL`, where `0 × INF` is 0, leaving the SH DC
// term. `normalize(0)` is NaN, which clamps to 0 and blacks the batch. Wrapping `normalize`
// rather than `v · inverseSqrt(l2)` keeps every nonzero normal's bits.
fn wow_normalize(v: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(vec3<f32>(0.0), normalize(v), l2 > 1e-12);
}

// The fullbright M2 branch of fragment(), with Bevy texture/buffer reads
// replaced by arguments. Coverage is evaluated BEFORE instance/material fade.
// No lighting or fog approximation is introduced into this function.
fn wow_fullbright_surface(tex0: vec4<f32>, tex1: vec4<f32>, vertex_color: vec4<f32>,
    anim_tint: vec3<f32>, instance: vec4<f32>, highlight: vec3<f32>, modes: vec4<f32>, alpha_ref: f32) -> vec4<f32> {
    let bits = u32(modes.x);
    let stage1_on = modes.y > 0.5;
    let preset = u32(modes.z);
    let base = tex0 * vertex_color;
    var coverage = base.a;
    if (stage1_on) { coverage = stage_alpha(preset, coverage, tex1.a); }
    if (coverage < alpha_ref) { discard; }
    let obj_fade = instance.a;
    var faded_alpha = coverage * obj_fade;
    if (modes.w > 0.5) {
        faded_alpha = stage_alpha(u32(modes.w) - 1u, obj_fade, base.a);
        if (stage1_on) { faded_alpha = stage_alpha(preset, faded_alpha, tex1.a); }
    }
    let unlit_c = vertex_color.rgb * anim_tint;
    // Preserve the source's guarded divide of the folded vertex colour.
    let unlit_tex = base.rgb / max(vertex_color.rgb, vec3<f32>(1.0 / 255.0));
    var rgb = unlit_tex * clamp(unlit_c * instance.rgb + highlight, vec3<f32>(0.0), vec3<f32>(1.0));
    let is_mod = (bits & 128u) != 0u;
    let is_mod2x = (bits & 256u) != 0u;
    if (is_mod || is_mod2x) { rgb = base.rgb; }
    if (stage1_on) { rgb = stage1_rgb(preset, rgb, tex1, obj_fade); }
    if ((bits & 4u) != 0u) { rgb = rgb * faded_alpha; }
    if (is_mod || is_mod2x) {
        let identity = select(vec3<f32>(1.0), vec3<f32>(0.5), is_mod2x);
        rgb = mix(identity, rgb, obj_fade);
    }
    return vec4<f32>(rgb, select(faded_alpha, 1.0, (bits & 8u) != 0u));
}

// Exact inverse-transpose used by the source rig vertex stage. Keeping this
// separate also covers nonuniform bone transforms in an isolated GPU fixture.
fn wow_skin_normals(frame: mat4x4<f32>, normal: vec3<f32>) -> vec3<f32> {
    let a = mat3x3<f32>(frame[0].xyz, frame[1].xyz, frame[2].xyz);
    let x = cross(a[1], a[2]);
    let y = cross(a[2], a[0]);
    let z = cross(a[0], a[1]);
    let det = dot(a[2], z);
    return wow_normalize(mat3x3<f32>(x / det, y / det, z / det) * normal);
}
