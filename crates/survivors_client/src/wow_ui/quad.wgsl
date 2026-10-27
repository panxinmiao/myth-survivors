// benilla UI quad semantics on Myth; authored values stay in gamma byte space.
// SPDX-License-Identifier: MIT OR Apache-2.0
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
struct In { @location(0) position:vec2<f32>, @location(1) uv:vec2<f32>,
    @location(2) color:vec4<f32>, @location(3) local:vec2<f32>, @location(4) flags:vec2<f32> };
struct Out { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32>,
    @location(1) color:vec4<f32>, @location(2) local:vec2<f32>, @location(3) flags:vec2<f32> };
@vertex fn vs_quad(i:In)->Out {var o:Out;o.position=vec4<f32>(i.position,0.0,1.0);o.uv=i.uv;o.color=i.color;o.local=i.local;o.flags=i.flags;return o;}
fn sample_quad(i:Out)->vec4<f32> {
    if i.flags.x>0.5 && dot(i.local*2.0-1.0,i.local*2.0-1.0)>1.0 {discard;}
    var c=textureSample(image,image_sampler,i.uv);
    if i.flags.y>1.5 {c=vec4<f32>(map_linear_to_srgb(c.rgb),c.a);}
    else if i.flags.y>0.5 {c=vec4<f32>(vec3<f32>(dot(c.rgb,vec3<f32>(0.299,0.587,0.114))),c.a);}
    return c*i.color;
}
@fragment fn fs_quad(i:Out)->@location(0) vec4<f32> {let c=sample_quad(i);if c.a<1.0/255.0 {discard;} return c;}
@fragment fn fs_key(i:Out)->@location(0) vec4<f32> {let c=sample_quad(i);if c.a<224.0/255.0 {discard;} return vec4<f32>(c.rgb,1.0);}
fn map_srgb_to_linear(c:vec3<f32>)->vec3<f32> {return select(pow((c+0.055)/1.055,vec3<f32>(2.4)),c/12.92,c<=vec3<f32>(0.04045));}
fn map_linear_to_srgb(c:vec3<f32>)->vec3<f32> {return select(1.055*pow(max(c,vec3<f32>(0.0)),vec3<f32>(1.0/2.4))-0.055,c*12.92,c<=vec3<f32>(0.0031308));}
@fragment fn fs_minimap_tile(i:Out)->@location(0) vec4<f32> {
    let c=textureSample(image,image_sampler,i.uv);
    if c.a<bitcast<f32>(0x3f60e0e2u) {discard;}
    return vec4<f32>(map_srgb_to_linear(c.rgb),1.0);
}
