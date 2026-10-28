//! Myth backend for benilla's effect lane.
//!
//! The blending contract is ported from benilla 7a403d0506fc4958f9aedb1f358d8032e3720240,
//! `benilla-world/src/particles/{buffer,render}.rs` and `shaders/wow_effect.wgsl`.
//! Copyright (c) 2026 Sam. SPDX-License-Identifier: MIT OR Apache-2.0.
//!
//! Authored texture/vertex colours are gamma bytes. They are blended into an 8-bit gamma
//! target, as in the original client, then decoded once for Myth's sRGB presentation view.
//! Scene depth is copied into a private depth attachment, preserving the scene's reverse Z
//! and allowing opaque effect pieces to occlude their own subsequent transparent pieces.

use std::{collections::HashMap, ops::Range};

use bytemuck::{Pod, Zeroable};
use myth::renderer::graph::core::{
    ExecuteContext, GraphBlackboard, PassNode, PrepareContext, RenderGraph, TextureDesc,
    TextureNodeId,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FxVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FxTexture {
    pub width: u32,
    pub height: u32,
    /// Original decoded BLP bytes, without sRGB decoding or brightness-to-alpha conversion.
    pub rgba: Vec<u8>,
    /// Optional authored/generated mip levels after the base image. Existing
    /// spell atlases keep their current base-only path; ground masks use mips.
    pub mipmaps: Vec<Vec<u8>>,
}

impl FxTexture {
    fn valid_mips(&self) -> bool {
        let mut width = self.width;
        let mut height = self.height;
        if width == 0 || height == 0 || self.rgba.len() != width as usize * height as usize * 4 {
            return false;
        }
        for mip in &self.mipmaps {
            if width == 1 && height == 1 {
                return false;
            }
            width = (width / 2).max(1);
            height = (height / 2).max(1);
            if mip.len() != width as usize * height as usize * 4 {
                return false;
            }
        }
        true
    }
}

/// Always advances by one complete image, even when that image is larger
/// than the byte budget. Mips belong to the same publication transaction.
#[cfg(any(target_arch = "wasm32", test))]
fn texture_upload_end(
    textures: &[FxTexture],
    submitted: usize,
    byte_budget: usize,
    count_budget: usize,
) -> usize {
    let mut end = submitted.min(textures.len());
    let mut bytes = 0usize;
    for texture in textures.iter().skip(end) {
        let size = texture
            .mipmaps
            .iter()
            .fold(texture.rgba.len(), |sum, mip| sum.saturating_add(mip.len()));
        if end > submitted
            && (end - submitted >= count_budget.max(1) || bytes.saturating_add(size) > byte_budget)
        {
            break;
        }
        bytes = bytes.saturating_add(size);
        end += 1;
    }
    end
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FxBlend {
    Opaque,
    AlphaKey,
    #[default]
    Alpha,
    Add,
    NoAlphaAdd,
    Multiply,
    Mod2x,
}

#[derive(Clone, Debug)]
pub struct FxBatch {
    pub texture: usize,
    pub blend: FxBlend,
    pub vertices: Vec<FxVertex>,
    pub indices: Vec<u32>,
    pub depth_write: bool,
    pub depth_test: bool,
    pub two_sided: bool,
    pub wrap_u: bool,
    pub wrap_v: bool,
    /// The source-qualified ground-decal bias. Positive moves closer under reverse Z;
    /// benilla's `sky_order::Rung::DECAL_RASTER` is 32768, ordinary effects use zero.
    pub depth_bias: i32,
}

impl Default for FxBatch {
    fn default() -> Self {
        Self {
            texture: 0,
            blend: FxBlend::Alpha,
            vertices: Vec::new(),
            indices: Vec::new(),
            depth_write: false,
            depth_test: true,
            two_sided: true,
            wrap_u: false,
            wrap_v: false,
            depth_bias: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FxFrame {
    /// Already in the runtime's back-to-front / authored layer order.
    pub batches: Vec<FxBatch>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PipelineKey {
    blend: FxBlend,
    depth_write: bool,
    depth_test: bool,
    two_sided: bool,
    depth_bias: i32,
}

struct Draw {
    texture: usize,
    sampler: usize,
    key: PipelineKey,
    indices: Range<u32>,
}

struct GpuTexture {
    texture: wgpu::Texture,
    bind_groups: [wgpu::BindGroup; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    view_projection: [[f32; 4]; 4],
    viewport: [f32; 4],
}

struct GpuState {
    texture_layout: wgpu::BindGroupLayout,
    view_layout: wgpu::BindGroupLayout,
    view_buffer: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    samplers: [wgpu::Sampler; 4],
    textures: Vec<GpuTexture>,
    shader: wgpu::ShaderModule,
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: u64,
    index_buffer: wgpu::Buffer,
    index_capacity: u64,
    background_pipeline: Option<wgpu::RenderPipeline>,
    background_layout: Option<wgpu::BindGroupLayout>,
    background_kind: Option<u8>,
    background_group: Option<wgpu::BindGroup>,
    output_pipeline: Option<wgpu::RenderPipeline>,
    output_layout: wgpu::BindGroupLayout,
    output_format: Option<wgpu::TextureFormat>,
    output_group: Option<wgpu::BindGroup>,
}

pub struct WowEffectPass {
    textures: Vec<FxTexture>,
    gpu: Option<GpuState>,
    vertices: Vec<FxVertex>,
    indices: Vec<u32>,
    draws: Vec<Draw>,
    view_projection: [[f32; 4]; 4],
    uploaded_textures: usize,
    frames_submitted: u64,
    rejected_batches: u64,
}

impl WowEffectPass {
    pub(crate) fn textures_ready(&self) -> bool {
        self.uploaded_textures == self.textures.len()
    }

    pub fn new(textures: Vec<FxTexture>) -> Self {
        Self {
            textures,
            gpu: None,
            vertices: Vec::new(),
            indices: Vec::new(),
            draws: Vec::new(),
            view_projection: myth::prelude::Mat4::IDENTITY.to_cols_array_2d(),
            uploaded_textures: 0,
            frames_submitted: 0,
            rejected_batches: 0,
        }
    }

    pub fn set_frame(&mut self, frame: FxFrame, view_projection: [[f32; 4]; 4]) {
        self.vertices.clear();
        self.indices.clear();
        self.draws.clear();
        self.view_projection = view_projection;
        for batch in frame.batches {
            if batch.indices.is_empty() || batch.vertices.is_empty() {
                continue;
            }
            if batch.texture >= self.textures.len()
                || !batch.indices.len().is_multiple_of(3)
                || batch
                    .indices
                    .iter()
                    .any(|&i| i as usize >= batch.vertices.len())
                || batch.vertices.iter().any(|v| {
                    v.position
                        .iter()
                        .chain(&v.uv)
                        .chain(&v.color)
                        .any(|v| !v.is_finite())
                })
            {
                self.rejected_batches += 1;
                continue;
            }
            let base = self.vertices.len() as u32;
            let first = self.indices.len() as u32;
            self.vertices.extend(batch.vertices);
            self.indices
                .extend(batch.indices.into_iter().map(|i| i + base));
            self.draws.push(Draw {
                texture: batch.texture,
                sampler: usize::from(batch.wrap_u) | (usize::from(batch.wrap_v) << 1),
                key: PipelineKey {
                    blend: batch.blend,
                    depth_write: batch.depth_write,
                    depth_test: batch.depth_test,
                    two_sided: batch.two_sided,
                    depth_bias: batch.depth_bias,
                },
                indices: first..self.indices.len() as u32,
            });
        }
    }

    /// Add after post-processing and before HUD composition. The optional second result is
    /// a sampleable **gamma-byte** image for the following UI pass; it must not be sRGB encoded
    /// a second time. `scene_color` keeps the engine's ordinary linear sampling contract.
    pub fn wire<'a>(
        &'a mut self,
        graph: &mut RenderGraph<'a>,
        blackboard: GraphBlackboard,
    ) -> (GraphBlackboard, Option<TextureNodeId>) {
        let Some(source) = blackboard.scene_color else {
            return (blackboard, None);
        };
        // Loading keeps gameplay in Menu, so no spell draws exist yet. The
        // pass must still publish its texture batches before the ready gate
        // can start the run; waiting for the first spell would deadlock it.
        if self.draws.is_empty() && self.textures_ready() {
            return (blackboard, None);
        }
        let out_desc = graph.texture_desc(blackboard.surface_out);
        let depth = blackboard.scene_depth;
        let depth_kind = depth.map_or(0, |id| {
            if graph.texture_desc(id).format.is_depth_stencil_format() {
                1
            } else {
                2
            }
        });
        let (target, gamma) = graph.add_pass("WoW spell effects", |builder| {
            builder.read_texture(source);
            if let Some(depth) = depth {
                builder.read_texture(depth);
            }
            let gamma = builder.create_texture(
                "WoW effect gamma surface",
                TextureDesc::new_2d(
                    out_desc.size.width,
                    out_desc.size.height,
                    wgpu::TextureFormat::Rgba8Unorm,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                ),
            );
            let scratch_depth = builder.create_texture(
                "WoW effect private reverse depth",
                TextureDesc::new_2d(
                    out_desc.size.width,
                    out_desc.size.height,
                    wgpu::TextureFormat::Depth32Float,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
            );
            let target = builder.mutate_texture(blackboard.surface_out, "WoW effect presentation");
            (
                EffectNode {
                    pass: self,
                    source,
                    depth,
                    depth_kind,
                    gamma,
                    scratch_depth,
                    target,
                    width: out_desc.size.width,
                    height: out_desc.size.height,
                    output_format: out_desc.format,
                },
                (target, gamma),
            )
        });
        (
            GraphBlackboard {
                surface_out: target,
                ..blackboard
            },
            Some(gamma),
        )
    }

    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({
            "backend":"Myth custom WoW effect pass",
            "blend_space":"8-bit gamma; decode once to sRGB presentation",
            "draws":self.draws.len(), "vertices":self.vertices.len(),
            "triangles":self.indices.len()/3, "textures":self.textures.len(),
            "textures_uploaded":self.uploaded_textures,
            "mipmapped_textures":self.textures.iter().filter(|t| !t.mipmaps.is_empty()).count(),
            "texture_mip_levels":self.textures.iter().map(|t|1+t.mipmaps.len()).sum::<usize>(),
            "frames_submitted":self.frames_submitted,
            "rejected_batches":self.rejected_batches,
            "depth":"private reverse-Z copied from current scene depth",
        })
    }
}

struct EffectNode<'a> {
    pass: &'a mut WowEffectPass,
    source: TextureNodeId,
    depth: Option<TextureNodeId>,
    depth_kind: u8,
    gamma: TextureNodeId,
    scratch_depth: TextureNodeId,
    target: TextureNodeId,
    width: u32,
    height: u32,
    output_format: wgpu::TextureFormat,
}

impl<'a> PassNode<'a> for EffectNode<'a> {
    fn prepare(&mut self, ctx: &mut PrepareContext<'a>) {
        if self.pass.gpu.is_none() {
            self.pass.gpu = Some(GpuState::new(ctx.device));
        }
        let gpu = self.pass.gpu.as_mut().expect("effect GPU initialized");
        gpu.upload_textures(ctx, &self.pass.textures, self.pass.uploaded_textures);
        gpu.upload_frame(ctx, &self.pass.vertices, &self.pass.indices);
        let uniforms = ViewUniform {
            view_projection: self.pass.view_projection,
            viewport: [self.width as f32, self.height as f32, 0.0, 0.0],
        };
        ctx.queue_writes
            .write_unmanaged_buffer(&gpu.view_buffer, 0, bytemuck::bytes_of(&uniforms));
        for draw in &self.pass.draws {
            if let std::collections::hash_map::Entry::Vacant(entry) = gpu.pipelines.entry(draw.key)
            {
                entry.insert(effect_pipeline(
                    ctx.device,
                    &gpu.view_layout,
                    &gpu.texture_layout,
                    &gpu.shader,
                    draw.key,
                ));
            }
        }
        if gpu.background_kind != Some(self.depth_kind) {
            let (layout, pipeline) =
                background_pipeline(ctx.device, self.depth_kind, &gpu.view_layout);
            gpu.background_layout = Some(layout);
            gpu.background_pipeline = Some(pipeline);
            gpu.background_kind = Some(self.depth_kind);
        }
        let depth_view = ctx
            .views
            .get_texture_view(self.depth.unwrap_or(self.source));
        gpu.background_group = Some(ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WoW effect scene inputs"),
            layout: gpu.background_layout.as_ref().expect("background layout"),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        ctx.views.get_texture_view(self.source),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        }));
        if gpu.output_format != Some(self.output_format) {
            gpu.output_pipeline = Some(output_pipeline(
                ctx.device,
                &gpu.output_layout,
                self.output_format,
            ));
            gpu.output_format = Some(self.output_format);
        }
        gpu.output_group = Some(ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WoW effect gamma output"),
            layout: &gpu.output_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    ctx.views.get_texture_view(self.gamma),
                ),
            }],
        }));
    }

    fn execute(&self, ctx: &ExecuteContext, encoder: &mut wgpu::CommandEncoder) {
        let gpu = self.pass.gpu.as_ref().expect("prepared effect GPU");
        // This one graph node records a gamma render and its decode. Gamma must be stored even
        // if the graph's last logical use is this node, because the second hardware pass reads it.
        let gamma_color = wgpu::RenderPassColorAttachment {
            view: ctx.get_texture_view(self.gamma),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("WoW gamma byte blend"),
                color_attachments: &[Some(gamma_color)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: ctx.get_texture_view(self.scratch_depth),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(
                gpu.background_pipeline
                    .as_ref()
                    .expect("background pipeline"),
            );
            pass.set_bind_group(0, &gpu.view_group, &[]);
            pass.set_bind_group(
                1,
                gpu.background_group.as_ref().expect("background group"),
                &[],
            );
            pass.draw(0..3, 0..1);
            pass.set_vertex_buffer(0, gpu.vertex_buffer.slice(..));
            pass.set_index_buffer(gpu.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for draw in &self.pass.draws {
                // Browser uploads are spread across frames. Never sample an
                // uninitialized texture while the loading screen is active.
                if draw.texture >= gpu.textures.len() {
                    continue;
                }
                pass.set_pipeline(&gpu.pipelines[&draw.key]);
                pass.set_bind_group(0, &gpu.view_group, &[]);
                pass.set_bind_group(
                    1,
                    &gpu.textures[draw.texture].bind_groups[draw.sampler],
                    &[],
                );
                pass.draw_indexed(draw.indices.clone(), 0, 0..1);
            }
        }
        {
            let target = wgpu::RenderPassColorAttachment {
                view: ctx.get_texture_view(self.target),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("WoW gamma decode to presentation"),
                color_attachments: &[Some(target)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(gpu.output_pipeline.as_ref().expect("output pipeline"));
            pass.set_bind_group(0, gpu.output_group.as_ref().expect("output group"), &[]);
            pass.draw(0..3, 0..1);
        }
    }

    fn after_submit(&mut self) {
        self.pass.uploaded_textures = self.pass.gpu.as_ref().map_or(0, |gpu| gpu.textures.len());
        self.pass.frames_submitted += 1;
    }
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl GpuState {
    fn new(device: &wgpu::Device) -> Self {
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("WoW effect camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("WoW effect camera"),
            size: size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WoW effect camera group"),
            layout: &view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buffer.as_entire_binding(),
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("WoW original effect texture layout"),
            entries: &[
                texture_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("WoW gamma presentation layout"),
            entries: &[texture_entry(
                0,
                wgpu::TextureSampleType::Float { filterable: false },
            )],
        });
        let samplers = std::array::from_fn(|index| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("WoW effect atlas sampler"),
                address_mode_u: if index & 1 != 0 {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                },
                address_mode_v: if index & 2 != 0 {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                },
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("WoW authored effect shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/wow_effect.wgsl").into()),
        });
        Self {
            texture_layout,
            view_layout,
            view_buffer,
            view_group,
            samplers,
            textures: Vec::new(),
            shader,
            pipelines: HashMap::new(),
            vertex_buffer: buffer(device, 4, wgpu::BufferUsages::VERTEX),
            vertex_capacity: 4,
            index_buffer: buffer(device, 4, wgpu::BufferUsages::INDEX),
            index_capacity: 4,
            background_pipeline: None,
            background_layout: None,
            background_kind: None,
            background_group: None,
            output_pipeline: None,
            output_layout,
            output_format: None,
            output_group: None,
        }
    }

    fn upload_textures(&mut self, ctx: &PrepareContext, textures: &[FxTexture], submitted: usize) {
        #[cfg(target_arch = "wasm32")]
        let end = texture_upload_end(textures, submitted, 4 * 1024 * 1024, 8);
        #[cfg(not(target_arch = "wasm32"))]
        let end = textures.len();
        for (index, source) in textures.iter().enumerate().take(end).skip(submitted) {
            assert!(
                source.valid_mips(),
                "invalid raw effect texture or mip chain"
            );
            if index >= self.textures.len() {
                let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("WoW raw gamma effect atlas"),
                    size: wgpu::Extent3d {
                        width: source.width,
                        height: source.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1 + source.mipmaps.len() as u32,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                let bind_groups = std::array::from_fn(|sampler| {
                    ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("WoW effect atlas group"),
                        layout: &self.texture_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.samplers[sampler]),
                            },
                        ],
                    })
                });
                self.textures.push(GpuTexture {
                    texture,
                    bind_groups,
                });
            }
            for (level, rgba) in std::iter::once(&source.rgba)
                .chain(&source.mipmaps)
                .enumerate()
            {
                let width = (source.width >> level).max(1);
                let height = (source.height >> level).max(1);
                let mut destination = self.textures[index].texture.as_image_copy();
                destination.mip_level = level as u32;
                ctx.queue_writes.write_texture(
                    destination,
                    rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    fn upload_frame(&mut self, ctx: &PrepareContext, vertices: &[FxVertex], indices: &[u32]) {
        let vb = bytemuck::cast_slice(vertices);
        let ib = bytemuck::cast_slice(indices);
        if vb.len() as u64 > self.vertex_capacity {
            self.vertex_capacity = (vb.len() as u64).next_power_of_two();
            self.vertex_buffer =
                buffer(ctx.device, self.vertex_capacity, wgpu::BufferUsages::VERTEX);
        }
        if ib.len() as u64 > self.index_capacity {
            self.index_capacity = (ib.len() as u64).next_power_of_two();
            self.index_buffer = buffer(ctx.device, self.index_capacity, wgpu::BufferUsages::INDEX);
        }
        ctx.queue_writes
            .write_unmanaged_buffer(&self.vertex_buffer, 0, vb);
        ctx.queue_writes
            .write_unmanaged_buffer(&self.index_buffer, 0, ib);
    }
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("WoW effect dynamic geometry"),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn blend_state(mode: FxBlend) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
    let (src_factor, dst_factor) = match mode {
        FxBlend::Opaque | FxBlend::AlphaKey => return None,
        FxBlend::Alpha => (F::SrcAlpha, F::OneMinusSrcAlpha),
        FxBlend::Add => (F::SrcAlpha, F::One),
        FxBlend::NoAlphaAdd => (F::One, F::One),
        // Shader premultiplies MOD's source RGB by alpha; fading tends to identity.
        FxBlend::Multiply => (F::Dst, F::OneMinusSrcAlpha),
        FxBlend::Mod2x => (F::Dst, F::Src),
    };
    Some(wgpu::BlendState {
        color: C {
            src_factor,
            dst_factor,
            operation: O::Add,
        },
        alpha: C {
            src_factor: F::Zero,
            dst_factor: F::One,
            operation: O::Add,
        },
    })
}

fn effect_pipeline(
    device: &wgpu::Device,
    view_layout: &wgpu::BindGroupLayout,
    texture_layout: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    key: PipelineKey,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("WoW effect pipeline layout"),
        bind_group_layouts: &[Some(view_layout), Some(texture_layout)],
        immediate_size: 0,
    });
    let fragment = match key.blend {
        FxBlend::AlphaKey => "fs_alpha_key",
        FxBlend::Opaque => "fs_opaque",
        FxBlend::Multiply => "fs_multiply",
        FxBlend::Mod2x => "fs_mod2x",
        _ => "fs_effect",
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("WoW original effect blend"), layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader, entry_point: Some("vs_effect"), compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: size_of::<FxVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4],
            }],
        },
        primitive: wgpu::PrimitiveState { cull_mode: if key.two_sided { None } else { Some(wgpu::Face::Back) }, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: Some(key.depth_write),
            depth_compare: Some(if key.depth_test { wgpu::CompareFunction::GreaterEqual } else { wgpu::CompareFunction::Always }),
            stencil: Default::default(), bias: wgpu::DepthBiasState { constant: key.depth_bias, slope_scale: 0.0, clamp: 0.0 },
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader, entry_point: Some(fragment), compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: blend_state(key.blend), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None, cache: None,
    })
}

fn fullscreen_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    depth: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("WoW gamma fullscreen conversion"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: depth.then_some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_fullscreen"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn background_pipeline(
    device: &wgpu::Device,
    depth_kind: u8,
    view_layout: &wgpu::BindGroupLayout,
) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("WoW scene copy layout"),
        entries: &[
            texture_entry(0, wgpu::TextureSampleType::Float { filterable: false }),
            texture_entry(
                1,
                if depth_kind == 1 {
                    wgpu::TextureSampleType::Depth
                } else {
                    wgpu::TextureSampleType::Float { filterable: false }
                },
            ),
        ],
    });
    let depth_type = if depth_kind == 1 {
        "texture_depth_2d"
    } else {
        "texture_2d<f32>"
    };
    let depth_sample = match depth_kind {
        1 => "textureLoad(scene_depth, depth_pixel, 0)",
        2 => "textureLoad(scene_depth, depth_pixel, 0).r",
        _ => "0.0",
    };
    let text = format!(
        "{}\n{}\n{}",
        include_str!("shaders/wow_gamma.wgsl"),
        format_args!(
            "struct View {{ view_projection: mat4x4<f32>, viewport: vec4<f32> }};\n@group(0) @binding(0) var<uniform> view: View;\n@group(1) @binding(0) var scene_color: texture_2d<f32>;\n@group(1) @binding(1) var scene_depth: {depth_type};"
        ),
        format_args!(
            "struct CopyOut {{ @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 }};\n@fragment fn fs_fullscreen(in: FullscreenOut) -> CopyOut {{\n let uv = in.position.xy / view.viewport.xy;\n let color_pixel = clamp(vec2<i32>(uv * vec2<f32>(textureDimensions(scene_color))), vec2<i32>(0), vec2<i32>(textureDimensions(scene_color)) - 1);\n let depth_pixel = clamp(vec2<i32>(uv * vec2<f32>(textureDimensions(scene_depth))), vec2<i32>(0), vec2<i32>(textureDimensions(scene_depth)) - 1);\n var out: CopyOut; out.color = vec4<f32>(linear_to_srgb(textureLoad(scene_color, color_pixel, 0).rgb), 1.0); out.depth = {depth_sample}; return out; }}"
        ),
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("WoW gamma scene and depth copy"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("WoW scene copy pipeline layout"),
        bind_group_layouts: &[Some(view_layout), Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = fullscreen_pipeline(
        device,
        &shader,
        &pipeline_layout,
        wgpu::TextureFormat::Rgba8Unorm,
        true,
    );
    (layout, pipeline)
}

fn output_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let rgb = if format.is_srgb() {
        "srgb_to_linear(c.rgb)"
    } else {
        "c.rgb"
    };
    let text = format!(
        "{}\n@group(0) @binding(0) var gamma_color: texture_2d<f32>;\n@fragment fn fs_fullscreen(in: FullscreenOut) -> @location(0) vec4<f32> {{ let c = textureLoad(gamma_color, vec2<i32>(in.position.xy), 0); return vec4<f32>({rgb}, 1.0); }}",
        include_str!("shaders/wow_gamma.wgsl")
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("WoW final gamma decode"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("WoW final gamma pipeline layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    fullscreen_pipeline(device, &shader, &pipeline_layout, format, false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn browser_texture_batches_include_mips_and_never_starve_a_large_image() {
        let small = super::FxTexture {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
            mipmaps: vec![vec![255; 4]],
        };
        let large = super::FxTexture {
            width: 4,
            height: 4,
            rgba: vec![255; 64],
            mipmaps: vec![],
        };
        let textures = vec![small.clone(), small.clone(), large, small];
        assert_eq!(super::texture_upload_end(&textures, 0, 39, 8), 1);
        assert_eq!(super::texture_upload_end(&textures, 0, 40, 8), 2);
        assert_eq!(super::texture_upload_end(&textures, 0, 1024, 1), 1);
        assert_eq!(super::texture_upload_end(&textures, 2, 40, 8), 3);
        assert_eq!(super::texture_upload_end(&textures, 3, 40, 8), 4);
        assert_eq!(super::texture_upload_end(&textures, 4, 40, 8), 4);
    }

    use super::*;

    #[test]
    fn authored_add_does_not_attenuate_the_background() {
        let add = blend_state(FxBlend::Add).unwrap();
        assert_eq!(add.color.src_factor, wgpu::BlendFactor::SrcAlpha);
        assert_eq!(add.color.dst_factor, wgpu::BlendFactor::One);
        assert_ne!(add, blend_state(FxBlend::Alpha).unwrap());
        assert!(blend_state(FxBlend::AlphaKey).is_none());
    }

    #[test]
    fn ground_mask_mips_validate_rectangular_tail_and_reject_overlong_chains() {
        let mut texture = FxTexture {
            width: 8,
            height: 256,
            rgba: vec![255; 8 * 256 * 4],
            mipmaps: Vec::new(),
        };
        let (mut width, mut height) = (8usize, 256usize);
        while width > 1 || height > 1 {
            width = (width / 2).max(1);
            height = (height / 2).max(1);
            texture.mipmaps.push(vec![255; width * height * 4]);
        }
        assert!(texture.valid_mips());
        assert_eq!(texture.mipmaps.last().unwrap().len(), 4);
        texture.mipmaps.push(vec![255; 4]);
        assert!(!texture.valid_mips(), "cannot upload levels past 1x1");
        texture.mipmaps.pop();
        texture.mipmaps[0].pop();
        assert!(
            !texture.valid_mips(),
            "incorrect dimensions must not reach wgpu"
        );
    }

    #[test]
    fn corrupt_effect_geometry_is_rejected_before_gpu_submission() {
        let mut pass = WowEffectPass::new(vec![FxTexture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            mipmaps: Vec::new(),
        }]);
        pass.set_frame(
            FxFrame {
                batches: vec![FxBatch {
                    vertices: vec![FxVertex::default(); 3],
                    indices: vec![0, 1, 3],
                    ..Default::default()
                }],
            },
            myth::prelude::Mat4::IDENTITY.to_cols_array_2d(),
        );
        assert!(pass.draws.is_empty());
        assert_eq!(pass.rejected_batches, 1);
    }

    /// A loading Menu has no spell draws. Texture publication must progress
    /// anyway, or the ready gate can never enter Playing and create them.
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn gpu_empty_loading_frame_publishes_textures_before_first_spell() {
        use myth::prelude::*;
        use myth::renderer::graph::core::HookStage;
        let mut pass = WowEffectPass::new(vec![FxTexture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            mipmaps: Vec::new(),
        }]);
        assert!(!pass.textures_ready());
        assert!(pass.draws.is_empty());
        let mut engine = Engine::new(RendererInitConfig::default(), RendererSettings::default());
        pollster::block_on(engine.init_headless(32, 32, None)).expect("headless GPU");
        let scene = engine.scene_manager.create_active();
        scene.background.set_mode(BackgroundMode::color(0., 0., 0.));
        let camera = scene.add_camera(Camera::new_perspective(50., 1., 0.1));
        scene.active_camera = Some(camera);
        engine.update(0.);
        engine
            .compose_frame()
            .expect("test scene camera")
            .add_custom_pass(HookStage::AfterPostProcess, |graph, bb| {
                pass.wire(graph, bb).0
            })
            .render();
        assert!(pass.textures_ready());
        assert_eq!(pass.frames_submitted, 1);
        // Once uploads are done, an empty pass can skip work again.
        engine
            .compose_frame()
            .expect("test scene camera")
            .add_custom_pass(HookStage::AfterPostProcess, |graph, bb| {
                pass.wire(graph, bb).0
            })
            .render();
        assert_eq!(pass.frames_submitted, 1);
    }

    /// Uses the live graph node, including RDG uploads and after_submit,
    /// rather than a test-only queue.write_texture loop. Huge UV derivatives force the
    /// final 1x1 mip: a base-only radial control stays transparent at its clamped corner.
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn gpu_original_mask_mips_upload_and_minify_through_live_effect_pass() {
        use myth::prelude::*;
        use myth::renderer::graph::core::HookStage;

        let masks = crate::presentation::wow_world::WowWorld::telegraph_textures();
        assert_eq!(masks.len(), 8);
        let legacy_color = [32, 96, 144, 255];
        let mut textures = vec![FxTexture {
            width: 1,
            height: 1,
            rgba: legacy_color.to_vec(),
            mipmaps: Vec::new(),
        }];
        let mut expected = vec![[legacy_color[0], legacy_color[1], legacy_color[2]]];
        for mask in &masks {
            let tail = mask
                .mipmaps
                .last()
                .expect("original mask has a full mip chain");
            assert_eq!(tail.len(), 4);
            expected.push([tail[3]; 3]);
        }
        // Same image and sampler, with mips removed. This distinguishes actual
        // minification from merely allocating the declared number of levels.
        let mut base_only = masks[1].clone();
        base_only.mipmaps.clear();
        assert_eq!(base_only.rgba[3], 0);
        textures.extend(masks);
        textures.push(base_only);
        expected.push([0; 3]);
        let mip_counts: Vec<_> = textures
            .iter()
            .map(|t| 1 + t.mipmaps.len() as u32)
            .collect();
        let count = textures.len();
        let width = count as u32 * 16;
        let height = 32;
        let batches = (0..count)
            .map(|i| {
                let x0 = -1. + 2. * i as f32 / count as f32;
                let x1 = -1. + 2. * (i + 1) as f32 / count as f32;
                FxBatch {
                    texture: i,
                    vertices: [
                        ([x0, -1., 0.5], [0., 0.]),
                        ([x1, -1., 0.5], [4096., 0.]),
                        ([x1, 1., 0.5], [4096., 4096.]),
                        ([x0, 1., 0.5], [0., 4096.]),
                    ]
                    .into_iter()
                    .map(|(position, uv)| FxVertex {
                        position,
                        uv,
                        color: [1.; 4],
                    })
                    .collect(),
                    indices: vec![0, 1, 2, 0, 2, 3],
                    depth_test: false,
                    ..Default::default()
                }
            })
            .collect();
        let mut pass = WowEffectPass::new(textures);
        pass.set_frame(FxFrame { batches }, Mat4::IDENTITY.to_cols_array_2d());
        let mut engine = Engine::new(
            RendererInitConfig::default(),
            RendererSettings {
                path: RenderPath::HighFidelity,
                ..Default::default()
            },
        );
        pollster::block_on(engine.init_headless(width, height, None)).expect("headless GPU");
        let scene = engine.scene_manager.create_active();
        scene.background.set_mode(BackgroundMode::color(0., 0., 0.));
        let camera = scene.add_camera(Camera::new_perspective(
            50.,
            width as f32 / height as f32,
            0.1,
        ));
        scene.active_camera = Some(camera);
        engine.update(0.);

        // The second frame reuses submitted textures, exercising the same
        // uploaded_textures boundary as a native frame after first load.
        for frame in 0..2 {
            engine
                .compose_frame()
                .expect("test scene camera")
                .add_custom_pass(HookStage::AfterPostProcess, |graph, bb| {
                    pass.wire(graph, bb).0
                })
                .render();
            assert_eq!(pass.uploaded_textures, count);
            assert_eq!(pass.frames_submitted, frame + 1);
            let gpu = pass.gpu.as_ref().expect("production EffectNode prepared");
            for (texture, levels) in gpu.textures.iter().zip(&mip_counts) {
                assert_eq!(texture.texture.mip_level_count(), *levels);
            }
            let pixels = engine.readback_pixels().expect("effect surface readback");
            for (i, wanted) in expected.iter().enumerate() {
                let offset = ((height as usize / 2) * width as usize + i * 16 + 8) * 4;
                let actual = &pixels[offset..offset + 3];
                assert!(
                    actual.iter().zip(wanted).all(|(&a, &b)| a.abs_diff(b) <= 2),
                    "frame {frame}, atlas {i}: actual {actual:?}, expected {wanted:?}"
                );
            }
        }
    }

    /// Exercises the actual shaders and fixed-function GPU blend equations over non-black
    /// scenery; a black background alone cannot distinguish Add from ordinary Alpha.
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn gpu_gamma_blends_and_reverse_depth_match_authored_semantics() {
        use wgpu::util::DeviceExt;
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("native GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("GPU device");
        let gpu = GpuState::new(&device);
        let width = 160;
        let height = 8;
        let make_texture = |label, format, w, h, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = make_texture(
            "test gamma source",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            1,
            1,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let atlas = make_texture(
            "test authored atlas",
            wgpu::TextureFormat::Rgba8Unorm,
            1,
            1,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        for (texture, bytes) in [(&color, [64, 96, 128, 255]), (&atlas, [128, 64, 255, 128])] {
            queue.write_texture(
                texture.as_image_copy(),
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
        }
        let source_depth = make_texture(
            "test scene reverse Z",
            wgpu::TextureFormat::Depth32Float,
            1,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = make_texture(
            "test effects reverse Z",
            wgpu::TextureFormat::Depth32Float,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let target = make_texture(
            "test gamma output",
            wgpu::TextureFormat::Rgba8Unorm,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let decoded = make_texture(
            "test sRGB presentation",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let color_view = color.create_view(&Default::default());
        let atlas_view = atlas.create_view(&Default::default());
        let source_depth_view = source_depth.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let target_view = target.create_view(&Default::default());
        let decoded_view = decoded.create_view(&Default::default());
        let decode_pipeline = output_pipeline(
            &device,
            &gpu.output_layout,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let decode_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test gamma decode binding"),
            layout: &gpu.output_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&target_view),
            }],
        });
        let (background_layout, background) = background_pipeline(&device, 1, &gpu.view_layout);
        let background_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test background bindings"),
            layout: &background_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&source_depth_view),
                },
            ],
        });
        let atlas_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test atlas bindings"),
            layout: &gpu.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&gpu.samplers[0]),
                },
            ],
        });
        queue.write_buffer(
            &gpu.view_buffer,
            0,
            bytemuck::bytes_of(&ViewUniform {
                view_projection: myth::prelude::Mat4::IDENTITY.to_cols_array_2d(),
                viewport: [width as f32, height as f32, 0., 0.],
            }),
        );
        let modes = [
            FxBlend::Opaque,
            FxBlend::AlphaKey,
            FxBlend::Alpha,
            FxBlend::Add,
            FxBlend::NoAlphaAdd,
            FxBlend::Multiply,
            FxBlend::Mod2x,
            FxBlend::Add,
            FxBlend::Opaque,
            FxBlend::Add,
        ];
        let mut vertices = Vec::new();
        let mut indices = Vec::<u32>::new();
        let mut pipelines = Vec::new();
        for (i, mode) in modes.into_iter().enumerate() {
            let x0 = -1. + i as f32 * 2. / 10.;
            let x1 = -1. + (i + 1) as f32 * 2. / 10.;
            let z = if i == 7 {
                0.25
            } else if i == 9 {
                0.4999
            } else {
                0.75
            };
            let first = vertices.len() as u32;
            for position in [[x0, -1., z], [x1, -1., z], [x1, 1., z], [x0, 1., z]] {
                vertices.push(FxVertex {
                    position,
                    uv: [0.5; 2],
                    color: [1.; 4],
                });
            }
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
            pipelines.push(effect_pipeline(
                &device,
                &gpu.view_layout,
                &gpu.texture_layout,
                &gpu.shader,
                PipelineKey {
                    blend: mode,
                    depth_write: i == 8,
                    depth_test: true,
                    two_sided: true,
                    depth_bias: if i == 9 { 32768 } else { 0 },
                },
            ));
        }
        // Tile 8: an opaque front face must reject a subsequent ADD face behind it.
        let first = vertices.len() as u32;
        for position in [
            [0.6, -1., 0.6],
            [0.8, -1., 0.6],
            [0.8, 1., 0.6],
            [0.6, 1., 0.6],
        ] {
            vertices.push(FxVertex {
                position,
                uv: [0.5; 2],
                color: [1.; 4],
            });
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("test vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("test indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let row = (width * 4).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test readback"),
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test initialize source depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &source_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.5),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test authored effect blend"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&background);
            pass.set_bind_group(0, &gpu.view_group, &[]);
            pass.set_bind_group(1, &background_group, &[]);
            pass.draw(0..3, 0..1);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_bind_group(1, &atlas_group, &[]);
            for (i, pipeline) in pipelines.iter().enumerate() {
                pass.set_pipeline(pipeline);
                pass.draw_indexed((i as u32 * 6)..(i as u32 * 6 + 6), 0, 0..1);
            }
            pass.set_pipeline(&pipelines[3]);
            pass.draw_indexed(60..66, 0, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test decode once to sRGB"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &decoded_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&decode_pipeline);
            pass.set_bind_group(0, &decode_group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            decoded.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = readback.slice(..).get_mapped_range();
        let expected = [
            [128, 64, 255],
            [64, 96, 128],
            [96, 80, 192],
            [128, 128, 255],
            [192, 160, 255],
            [48, 60, 128],
            [64, 48, 255],
            [64, 96, 128],
            [128, 64, 255],
            [128, 128, 255],
        ];
        for (i, wanted) in expected.into_iter().enumerate() {
            let offset = (row * 4) as usize + (i * 16 + 8) * 4;
            let actual = &bytes[offset..offset + 3];
            for (&actual_channel, wanted_channel) in actual.iter().zip(wanted) {
                assert!(
                    (i32::from(actual_channel) - wanted_channel).abs() <= 2,
                    "tile {i}, actual {actual:?}, expected {wanted:?}"
                );
            }
        }
    }
}
