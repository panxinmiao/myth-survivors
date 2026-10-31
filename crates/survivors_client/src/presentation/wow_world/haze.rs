//! Outdoor visibility adapter in the source scene's authored-gamma domain.
//! The source terrain continues beyond the original battlefield. This is a
//! bounded draw-distance treatment. Duskwood uses the sampled source fog color
//! and start fraction within that limit; Elwynn retains its accepted appearance.
use myth::prelude::*;
use myth::renderer::graph::core::{
    GraphBlackboard, RenderGraph, RenderPassBuilder, RenderTargetOps, TemplateFullscreenPass,
    TextureDesc,
};
use myth::renderer::{
    HDR_TEXTURE_FORMAT, core::gpu::CommonSampler, pipeline::ShaderCompilationOptions,
};

pub const START: f32 = 160.;
pub const OPAQUE: f32 = 300.;
// Match the horizon background before their shared presentation decode.

const SHADER: &str = r#"
struct VertexOut { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
@group(0) @binding(0) var color_map: texture_2d<f32>;
@group(0) @binding(1) var color_sampler: sampler;
@group(0) @binding(2) var depth_map: texture_depth_2d;
@vertex fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    let positions = array<vec2<f32>, 3>(vec2<f32>(-1., -3.), vec2<f32>(-1., 1.), vec2<f32>(3., 1.));
    let uvs = array<vec2<f32>, 3>(vec2<f32>(0., 2.), vec2<f32>(0., 0.), vec2<f32>(2., 0.));
    var out: VertexOut; out.position = vec4<f32>(positions[index], 0., 1.); out.uv = uvs[index]; return out;
}
@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let color = textureSample(color_map, color_sampler, in.uv);
    let size = textureDimensions(depth_map);
    let pixel = clamp(vec2<i32>(in.uv * vec2<f32>(size)), vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
    let depth = textureLoad(depth_map, pixel, 0);
    let atmosphere = vec3<f32>({{ FOG_R }}, {{ FOG_G }}, {{ FOG_B }});
    // A constant atmospheric background removes any geometric edge silhouette
    // at the fully opaque distance. The visible forest remains fully geometric.
    if depth <= 0.0000001 { return vec4<f32>(atmosphere, color.a); }
    let aspect = f32(size.x) / f32(size.y);
    let screen = (in.uv * 2. - 1.) * vec2<f32>(aspect, 1.) * 0.52056705;
    // Current gameplay camera: near .05, FOV 55deg, infinite reverse-Z.
    // Use radial range (not view Z) so ultrawide corners cannot expose the edge.
    let range = (0.05 / depth) * length(vec3<f32>(screen, 1.));
    let haze = smoothstep({{ FOG_START }}, {{ FOG_END }}, range);
    return vec4<f32>(mix(color.rgb, atmosphere, haze), color.a);
}
"#;

pub(super) fn create(
    engine: &mut Engine,
    lighting: super::lighting::RegionLighting,
) -> TemplateFullscreenPass {
    let mut options = ShaderCompilationOptions::default();
    let fog = menilla_world::presentation::linear_to_source_gamma(lighting.fog);
    for (name, value) in [
        ("FOG_R", fog.x),
        ("FOG_G", fog.y),
        ("FOG_B", fog.z),
        ("FOG_START", lighting.fog_start),
        ("FOG_END", lighting.fog_end),
    ] {
        options.add_define(name, &format!("{value:.9}"));
    }
    RenderPassBuilder::fullscreen("WoW outdoor distance haze")
        .inline_shader_template("survivors/region_haze", SHADER)
        .shader_options(options)
        .bind_texture_2d(0, 0, wgpu::ShaderStages::FRAGMENT, true)
        .bind_sampler(
            0,
            1,
            wgpu::ShaderStages::FRAGMENT,
            wgpu::SamplerBindingType::Filtering,
        )
        .bind_depth_texture_2d(0, 2, wgpu::ShaderStages::FRAGMENT)
        .color_target(wgpu::ColorTargetState {
            format: HDR_TEXTURE_FORMAT,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })
        .build(&mut engine.renderer)
}

pub fn wire<'a>(
    pass: &'a TemplateFullscreenPass,
    graph: &mut RenderGraph<'a>,
    bb: GraphBlackboard,
) -> GraphBlackboard {
    let (Some(color), Some(depth)) = (bb.scene_color, bb.scene_depth) else {
        return bb;
    };
    let source = graph.texture_desc(color);
    let desc = TextureDesc::new_2d(
        source.size.width,
        source.size.height,
        HDR_TEXTURE_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let output = graph.add_pass("WoW outdoor haze", |builder| {
        builder.read_texture(color);
        builder.read_texture(depth);
        let output = builder.create_texture("WoW haze HDR", desc);
        let node = pass.build_node(
            builder,
            "WoW distance visibility",
            output,
            RenderTargetOps::DontCare,
            Some("WoW haze bindings"),
            |bindings| {
                bindings.bind_texture(0, 0, color);
                bindings.bind_common_sampler(0, 1, CommonSampler::LinearClamp);
                bindings.bind_texture(0, 2, depth);
            },
        );
        (node, output)
    });
    GraphBlackboard {
        scene_color: Some(output),
        ..bb
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn outer_terrain_covers_every_gameplay_camera_before_opaque_haze() {
        const { assert!(130. + crate::presentation::camera::MAX_DISTANCE + super::OPAQUE < 512.) };
        assert_eq!(crate::presentation::camera::FOV_Y_DEGREES, 55.);
    }
}
