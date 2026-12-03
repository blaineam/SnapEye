//! The per-source colour stage: applies a [`studio_color::Grade`] (matrix, CDL, 3D LUT) to a camera
//! picture on the GPU, in linear light, before the picture is keyed or composited.
//!
//! The same stage runs in the live program and in the edit-list re-render (both draw through
//! [`crate::program::Program`]), so the recorded show matches what was on air. The CPU reference is
//! `Grade::apply_rgb8`; golden tests compare the two with a small tolerance.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use studio_color::Grade;
use wgpu::util::DeviceExt;

use crate::compositor::GpuImage;
use crate::gpu::Gpu;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    m: [[f32; 4]; 3],
    slope: [f32; 4],
    offset: [f32; 4],
    power_sat: [f32; 4],
    lut: [f32; 4],
}

/// A grade uploaded to the GPU, ready to apply to any number of frames.
pub struct PreparedGrade {
    uniforms: wgpu::Buffer,
    lut: wgpu::Buffer,
}

pub struct ColorStage {
    gpu: Arc<Gpu>,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl ColorStage {
    pub fn new(gpu: Arc<Gpu>) -> ColorStage {
        let dev = &gpu.device;
        let shader = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("studio-colour-stage"),
            source: wgpu::ShaderSource::Wgsl(include_str!("color.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let pl = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("studio-colour-stage"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        ColorStage {
            gpu,
            pipeline,
            layout,
        }
    }

    /// Upload a grade (matrix, CDL, LUT) so it can be applied to frames.
    pub fn prepare(&self, g: &Grade) -> PreparedGrade {
        let m = g.matrix.0;
        let row = |r: usize| [m[r][0], m[r][1], m[r][2], 0.0];
        let u = Uniforms {
            m: [row(0), row(1), row(2)],
            slope: [g.cdl.slope[0], g.cdl.slope[1], g.cdl.slope[2], 0.0],
            offset: [g.cdl.offset[0], g.cdl.offset[1], g.cdl.offset[2], 0.0],
            power_sat: [
                g.cdl.power[0],
                g.cdl.power[1],
                g.cdl.power[2],
                g.cdl.saturation,
            ],
            lut: [g.lut.as_ref().map_or(0.0, |l| l.size as f32), 0.0, 0.0, 0.0],
        };
        let uniforms = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let data: Vec<[f32; 4]> = match &g.lut {
            Some(l) => l.data.iter().map(|v| [v[0], v[1], v[2], 0.0]).collect(),
            None => vec![[0.0; 4]],
        };
        let lut = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&data),
                usage: wgpu::BufferUsages::STORAGE,
            });
        PreparedGrade { uniforms, lut }
    }

    /// Draw `src` through the grade into `dst` (same size).
    pub fn apply(&self, src: &GpuImage, grade: &PreparedGrade, dst: &GpuImage) {
        assert_eq!((src.width, src.height), (dst.width, dst.height));
        let dev = &self.gpu.device;
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: grade.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: grade.lut.as_entire_binding(),
                },
            ],
        });
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.gpu.queue.submit(Some(enc.finish()));
    }
}
