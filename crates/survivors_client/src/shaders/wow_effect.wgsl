// WoW effect blend semantics adapted from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240.
// Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
struct View {
    view_projection: mat4x4<f32>,
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var effect_texture: texture_2d<f32>;
@group(1) @binding(1) var effect_sampler: sampler;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct Fragment {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};
@vertex fn vs_effect(v: Vertex) -> Fragment {
    var out: Fragment;
    out.position = view.view_projection * vec4<f32>(v.position, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}
fn authored(in: Fragment) -> vec4<f32> {
    return textureSample(effect_texture, effect_sampler, in.uv) * in.color;
}
@fragment fn fs_effect(in: Fragment) -> @location(0) vec4<f32> {
    return authored(in);
}
@fragment fn fs_opaque(in: Fragment) -> @location(0) vec4<f32> {
    return vec4<f32>(authored(in).rgb, 1.0);
}
@fragment fn fs_alpha_key(in: Fragment) -> @location(0) vec4<f32> {
    let c = authored(in);
    if c.a < 224.0 / 255.0 { discard; }
    return vec4<f32>(c.rgb, 1.0);
}
@fragment fn fs_multiply(in: Fragment) -> @location(0) vec4<f32> {
    let c = authored(in);
    return vec4<f32>(c.rgb * c.a, c.a);
}
@fragment fn fs_mod2x(in: Fragment) -> @location(0) vec4<f32> {
    return vec4<f32>(authored(in).rgb, 1.0);
}
