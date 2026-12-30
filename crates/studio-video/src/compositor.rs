//! The compositor: scenes (layers with transforms, crops, opacity and keys) and the transitions
//! between them, drawn on the GPU with one shader.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use studio_core::scene::{Layer, Scene};
use studio_core::transition::{Direction, TransitionFrame};
use wgpu::util::DeviceExt;

use crate::frame::Frame;
use crate::gpu::Gpu;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A picture living on the GPU: a camera frame, a render target, a stinger frame.
pub struct GpuImage {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

/// Chroma key settings for a layer (green screen). Studio-core's `Layer` carries the luma key;
/// the chroma key is supplied beside the scene so the project format stays unchanged.
///
/// The key works on chroma (Cb, Cr), not RGB distance, so brightness changes across the screen
/// do not matter. `erode` shrinks and `feather` softens the matte (both inward, in source
/// pixels, up to 6); `garbage` removes everything outside a box and `holdout` keeps everything
/// inside a box whole (both `[x0, y0, x1, y1]` in picture fractions).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromaKey {
    /// The colour to remove, as encoded RGB 0..=255.
    pub color: [u8; 3],
    /// Chroma distance (0..~0.6) that is fully removed.
    pub similarity: f32,
    /// Width of the soft edge above `similarity`.
    pub smoothness: f32,
    /// How much of the screen colour's spill to remove from what is kept, 0..=1.
    pub despill: f32,
    pub erode: u8,
    pub feather: u8,
    pub garbage: [f32; 4],
    pub holdout: [f32; 4],
    /// How much of the background's light is wrapped onto the subject's edge, 0..=1 (0 is off).
    pub light_wrap: f32,
    /// How far in from the edge the wrap reaches, in pixels (1 to 6).
    pub wrap_radius: u8,
}

impl ChromaKey {
    pub const GREEN: ChromaKey = ChromaKey {
        color: [0, 255, 0],
        similarity: 0.15,
        smoothness: 0.08,
        despill: 0.0,
        erode: 0,
        feather: 0,
        garbage: [0.0, 0.0, 1.0, 1.0],
        holdout: [-1.0, -1.0, -1.0, -1.0],
        light_wrap: 0.0,
        wrap_radius: 3,
    };
    pub const BLUE: ChromaKey = ChromaKey {
        color: [0, 0, 255],
        ..ChromaKey::GREEN
    };
}

/// The screen colour from a patch of a picture (the colour picker): the average of the pixels in
/// the box `[x, y, w, h]`.
pub fn pick_key_color(f: &Frame, x: u32, y: u32, w: u32, h: u32) -> [u8; 3] {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for yy in y..(y + h).min(f.height) {
        for xx in x..(x + w).min(f.width) {
            let p = f.pixel(xx, yy);
            for k in 0..3 {
                sum[k] += u64::from(p[k]);
            }
            n += 1;
        }
    }
    let n = n.max(1);
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}

/// Extra per-layer effects beside a scene, keyed by layer index.
#[derive(Clone, Debug, Default)]
pub struct SceneFx {
    /// Keys that apply to that layer index of any scene.
    pub chroma: HashMap<usize, ChromaKey>,
    /// Keys for one layer of one scene (by scene id and layer index); these win.
    pub by_scene: HashMap<(String, usize), ChromaKey>,
    /// Tile styling for one layer of one scene (rounded corners, border, shadow, name label).
    pub tiles: HashMap<(String, usize), TileFx>,
    /// Sources always shown whole inside their rectangle (screens, windows, cards): see [`fit`].
    pub whole: std::collections::HashSet<String>,
    /// How each source's picture is turned, mirrored and cropped before it is laid out.
    pub fixes: HashMap<String, studio_core::scene::Orientation>,
}

/// How a picture goes into a rectangle without being stretched. `crop` is what the layer asks
/// for (left, top, right, bottom as fractions of the picture), `src` the picture's size and `dst`
/// the rectangle's size in pixels. Returns the crop to sample and the size to draw, centred on
/// the rectangle. By default the picture covers the rectangle and the overflow is trimmed
/// equally from both sides; with `whole` all of it is shown and the rectangle is not filled.
pub fn fit(crop: [f32; 4], src: (u32, u32), dst: [f32; 2], whole: bool) -> ([f32; 4], [f32; 2]) {
    fit_anchored(crop, src, dst, whole, FACE_ANCHOR_Y)
}

/// Where a cover crop that has to trim the top and bottom (a portrait camera in a landscape
/// box) takes its trim: 0.5 splits it evenly, smaller trims more from the bottom. Faces sit in
/// the upper part of a picture, so the default keeps the headroom and loses the torso.
pub const FACE_ANCHOR_Y: f32 = 0.25;

/// [`fit`] with the share of a vertical trim taken from the top given (0 to 1).
pub fn fit_anchored(
    crop: [f32; 4],
    src: (u32, u32),
    dst: [f32; 2],
    whole: bool,
    anchor_y: f32,
) -> ([f32; 4], [f32; 2]) {
    let [l, t, r, b] = crop;
    let (w, h) = (1.0 - l - r, 1.0 - t - b);
    let (pw, ph) = (w * src.0 as f32, h * src.1 as f32);
    if pw <= 0.0 || ph <= 0.0 || dst[0] <= 0.0 || dst[1] <= 0.0 {
        return (crop, dst);
    }
    // How much wider the picture is than the rectangle.
    let wider = (pw / ph) / (dst[0] / dst[1]);
    if (wider - 1.0).abs() < 0.005 {
        (crop, dst)
    } else if whole && wider > 1.0 {
        (crop, [dst[0], dst[1] / wider])
    } else if whole {
        (crop, [dst[0] * wider, dst[1]])
    } else if wider > 1.0 {
        let cut = w * (1.0 - 1.0 / wider) / 2.0;
        ([l + cut, t, r + cut, b], dst)
    } else {
        let total = h * (1.0 - wider);
        let a = anchor_y.clamp(0.0, 1.0);
        ([l, t + total * a, r, b + total * (1.0 - a)], dst)
    }
}

/// The crop of a picture already trimmed by `inner`, trimmed again by `outer` (both left, top,
/// right, bottom as fractions of what each sees), as one crop of the original.
pub(crate) fn merge_crop(inner: studio_core::scene::Crop, outer: [f32; 4]) -> [f32; 4] {
    let (w, h) = (
        1.0 - inner.left - inner.right,
        1.0 - inner.top - inner.bottom,
    );
    [
        inner.left + outer[0] * w,
        inner.top + outer[1] * h,
        inner.right + outer[2] * w,
        inner.bottom + outer[3] * h,
    ]
}

/// Put a source turned by any angle into its tile. The picture (after the source's own crop) is
/// turned about the tile's centre and scaled evenly, never stretched: to cover the tile when it
/// can, or to show all of it when `whole`. A layer's own crop is not used for a turned source.
fn place_turned(
    place: &mut Place,
    o: &studio_core::scene::Orientation,
    src: (u32, u32),
    whole: bool,
) {
    let (l, t, r, b) = (o.crop.left, o.crop.top, o.crop.right, o.crop.bottom);
    let (pw, ph) = ((1.0 - l - r) * src.0 as f32, (1.0 - t - b) * src.1 as f32);
    let [dw, dh] = place.size;
    if pw <= 0.0 || ph <= 0.0 || dw <= 0.0 || dh <= 0.0 {
        place.crop = [l, t, r, b];
        return;
    }
    let (s, c) = o.turn_deg.to_radians().sin_cos();
    let scale = if whole {
        (dw / (pw * c.abs() + ph * s.abs())).min(dh / (pw * s.abs() + ph * c.abs()))
    } else {
        ((dw * c.abs() + dh * s.abs()) / pw).max((dw * s.abs() + dh * c.abs()) / ph)
    };
    place.crop = [l, t, r, b];
    place.mirror ^= o.mirror;
    place.turn = [c, s, pw * scale, ph * scale];
}

/// How a tile is dressed, in canvas pixels and colours.
#[derive(Clone, Debug, PartialEq)]
pub struct TileFx {
    pub radius_px: f32,
    pub border_px: f32,
    pub border_rgba: [u8; 4],
    pub shadow: bool,
    /// The name plate for the tile (drawn inside its bottom left corner).
    pub label: Option<Frame>,
}

impl SceneFx {
    pub fn chroma_for(&self, scene: &str, layer: usize) -> Option<&ChromaKey> {
        self.by_scene
            .get(&(scene.to_string(), layer))
            .or_else(|| self.chroma.get(&layer))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Draw {
    canvas: [f32; 2],
    center: [f32; 2],
    size: [f32; 2],
    rot: [f32; 2],
    crop: [f32; 4],
    color: [f32; 4],
    key: [f32; 4],
    wipe: [f32; 4],
    opacity: f32,
    mirror: f32,
    kind: u32,
    keymode: u32,
    key2: [f32; 4],
    garbage: [f32; 4],
    holdout: [f32; 4],
    texel: [f32; 4],
    key3: [f32; 4],
    style: [f32; 4],
    border_col: [f32; 4],
    turn: [f32; 4],
}

/// Where and how a texture is placed on the canvas, in canvas pixels.
#[derive(Clone, Copy)]
struct Place {
    center: [f32; 2],
    size: [f32; 2],
    rotation_deg: f32,
    crop: [f32; 4],
    mirror: bool,
    /// cos, sin and the turned picture's size in pixels; zero width when it is not turned.
    turn: [f32; 4],
    opacity: f32,
    /// radius px, border px, shadow blur px, _ (tile style)
    style: [f32; 4],
    border: [f32; 4],
    shadow: bool,
}

enum Keying {
    None,
    Luma([f32; 3]),
    Chroma(ChromaKey),
}

/// A picture on its way back from the GPU (see [`Compositor::begin_read`]).
pub struct PendingRead {
    buffer: wgpu::Buffer,
    size: u64,
    row: u32,
    width: u32,
    height: u32,
    pts: u64,
}

/// A buffer the processor fills and the GPU copies a picture out of; `ready` once the GPU is done with it and it can be filled again.
struct UploadBuffer {
    size: u64,
    buffer: wgpu::Buffer,
    ready: Arc<std::sync::atomic::AtomicBool>,
}

/// Pictures from this many bytes go through a kept buffer; `write_texture` makes a new one for each, which for a small picture is
/// nothing and for a 33 MB one was most of the time.
const UPLOAD_KEPT_FROM: usize = 1 << 20;
/// Upload buffers kept: the held and the newest picture of four cameras.
const UPLOADS_KEPT: usize = 8;

/// Read-back buffers kept: the program, the operator's view and the preview.
const READBACKS_KEPT: usize = 3;

pub struct Compositor {
    gpu: Arc<Gpu>,
    pub width: u32,
    pub height: u32,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: GpuImage,
    /// The buffers pictures are read back into, kept between pictures: making a 33 MB buffer at 4K for every picture (and the
    /// system faulting its pages in) cost more than the copy it was for. One for each picture of a turn (the program at the canvas,
    /// the operator's view and the preview at the screen's size), so reading one never throws another's away.
    readback: std::sync::Mutex<Vec<(u64, wgpu::Buffer)>>,
    /// The buffers big pictures go to the GPU through, kept between pictures for the same reason.
    uploads: std::sync::Mutex<Vec<UploadBuffer>>,
}

fn dir_code(d: Direction) -> f32 {
    match d {
        Direction::Left => 1.0,
        Direction::Right => 2.0,
        Direction::Up => 3.0,
        Direction::Down => 4.0,
    }
}

impl Compositor {
    pub fn new(gpu: Arc<Gpu>, width: u32, height: u32) -> Compositor {
        let dev = &gpu.device;
        let shader = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("studio-compositor"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pl = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("studio-compositor"),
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
                    format: FORMAT,
                    blend: Some(over),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = dev.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let white = make_texture(&gpu, 1, 1);
        write_image(&gpu, &white, &Frame::solid(1, 1, [255; 4], 0));
        Compositor {
            gpu,
            width,
            height,
            pipeline,
            layout,
            sampler,
            white,
            readback: std::sync::Mutex::new(Vec::new()),
            uploads: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn make_texture(&self, w: u32, h: u32) -> GpuImage {
        make_texture(&self.gpu, w, h)
    }

    /// Replace the contents of an image of the same size (the per-frame path for live sources).
    pub fn write(&self, img: &GpuImage, f: &Frame) {
        if f.rgba.len() < UPLOAD_KEPT_FROM {
            return write_image(&self.gpu, img, f);
        }
        self.write_through_kept_buffer(img, f);
    }

    fn write_through_kept_buffer(&self, img: &GpuImage, f: &Frame) {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        assert_eq!((img.width, img.height), (f.width, f.height));
        let line = f.width as usize * 4;
        let row = line.div_ceil(256) * 256;
        let size = row as u64 * u64::from(f.height);
        let kept = {
            let mut k = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
            k.iter()
                .position(|b| b.size == size && b.ready.load(SeqCst))
                .map(|i| k.remove(i).buffer)
        };
        let buffer = kept.unwrap_or_else(|| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("studio-upload"),
                size,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::MAP_WRITE,
                mapped_at_creation: true,
            })
        });
        {
            let mut to = buffer
                .slice(..)
                .get_mapped_range_mut()
                .expect("map the upload buffer");
            if row == line {
                to.copy_from_slice(&f.rgba);
            } else {
                for (y, px) in f.rgba.chunks_exact(line).enumerate() {
                    to.slice(y * row..y * row + line).copy_from_slice(px);
                }
            }
        }
        buffer.unmap();
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row as u32),
                    rows_per_image: Some(f.height),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: &img.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: f.width,
                height: f.height,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit(Some(enc.finish()));
        // Ready again when the GPU has copied it (heard at the turn's one wait).
        let ready = Arc::new(AtomicBool::new(false));
        let r2 = ready.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Write, move |r| r2.store(r.is_ok(), SeqCst));
        let mut k = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        if k.len() >= UPLOADS_KEPT {
            k.remove(0);
        }
        k.push(UploadBuffer {
            size,
            buffer,
            ready,
        });
    }
}

fn make_texture(gpu: &Gpu, w: u32, h: u32) -> GpuImage {
    {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        GpuImage {
            texture,
            view,
            width: w.max(1),
            height: h.max(1),
        }
    }
}

fn write_image(gpu: &Gpu, img: &GpuImage, f: &Frame) {
    assert_eq!((img.width, img.height), (f.width, f.height));
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &img.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &f.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(f.width * 4),
            rows_per_image: Some(f.height),
        },
        wgpu::Extent3d {
            width: f.width,
            height: f.height,
            depth_or_array_layers: 1,
        },
    );
}

impl Compositor {
    /// A render target of any size (the colour stage's output, scratch pictures).
    pub fn new_image(&self, w: u32, h: u32) -> GpuImage {
        self.make_texture(w, h)
    }

    /// A render target the size of the canvas.
    pub fn target(&self) -> GpuImage {
        self.make_texture(self.width, self.height)
    }

    /// Copy a picture to the GPU.
    pub fn upload(&self, f: &Frame) -> GpuImage {
        let img = self.make_texture(f.width, f.height);
        self.write(&img, f);
        img
    }

    /// Read a picture back to the CPU (stamped `pts`).
    pub fn read(&self, img: &GpuImage, pts: u64) -> Frame {
        let r = self.begin_read(img, pts);
        self.wait();
        self.end_read(r)
    }

    /// Ask the GPU to copy a picture out once it is drawn, without waiting for it: the picture may be drawn over straight after
    /// (the copy is in the queue before). Several can be asked for, then waited for once ([`Compositor::wait`]) and taken with
    /// [`Compositor::end_read`].
    pub fn begin_read(&self, img: &GpuImage, pts: u64) -> PendingRead {
        let (w, h) = (img.width, img.height);
        let row = (w * 4).div_ceil(256) * 256;
        let size = u64::from(row) * u64::from(h);
        let kept = {
            let mut k = self.readback.lock().unwrap_or_else(|e| e.into_inner());
            k.iter()
                .position(|(s, _)| *s == size)
                .map(|i| k.swap_remove(i).1)
        };
        let buffer = kept.unwrap_or_else(|| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("studio-readback"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &img.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit(Some(enc.finish()));
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map the readback buffer"));
        PendingRead {
            buffer,
            size,
            row,
            width: w,
            height: h,
            pts,
        }
    }

    /// Wait until the GPU has finished everything asked of it.
    pub fn wait(&self) {
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the GPU finished");
    }

    /// Take a picture asked for with [`Compositor::begin_read`], after [`Compositor::wait`].
    pub fn end_read(&self, r: PendingRead) -> Frame {
        let line = r.width as usize * 4;
        let mut rgba = Vec::with_capacity(line * r.height as usize);
        {
            let data = r
                .buffer
                .slice(..)
                .get_mapped_range()
                .expect("map the readback range");
            for y in 0..r.height as usize {
                let s = y * r.row as usize;
                rgba.extend_from_slice(&data[s..s + line]);
            }
        }
        r.buffer.unmap();
        let mut kept = self.readback.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= READBACKS_KEPT {
            kept.remove(0);
        }
        kept.push((r.size, r.buffer));
        Frame::new(r.width, r.height, rgba, r.pts)
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        image: Option<&GpuImage>,
        p: Place,
        keying: Keying,
        wipe: [f32; 4],
        solid: [f32; 4],
    ) {
        self.draw_bg(pass, image, p, keying, wipe, solid, None);
    }

    /// As `draw`, with the picture behind this layer (a copy of what is already drawn) for the
    /// light wrap.
    #[allow(clippy::too_many_arguments)]
    fn draw_bg(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        image: Option<&GpuImage>,
        p: Place,
        keying: Keying,
        wipe: [f32; 4],
        solid: [f32; 4],
        bg: Option<&GpuImage>,
    ) {
        let rad = p.rotation_deg.to_radians();
        let chroma = match &keying {
            Keying::Chroma(k) => Some(*k),
            _ => None,
        };
        let (keymode, key, color) = match keying {
            Keying::None => (0, [0.0; 4], solid),
            Keying::Luma(k) => (1, [k[0], k[1], k[2], 0.0], solid),
            Keying::Chroma(k) => (
                2,
                [k.similarity, k.smoothness, 0.0, 0.0],
                [
                    k.color[0] as f32 / 255.0,
                    k.color[1] as f32 / 255.0,
                    k.color[2] as f32 / 255.0,
                    1.0,
                ],
            ),
        };
        let d = Draw {
            canvas: [self.width as f32, self.height as f32],
            center: p.center,
            size: [p.size[0].max(0.001), p.size[1].max(0.001)],
            rot: [rad.cos(), rad.sin()],
            crop: p.crop,
            color,
            key,
            wipe,
            opacity: p.opacity,
            mirror: if p.mirror { 1.0 } else { 0.0 },
            kind: if p.shadow {
                2
            } else if image.is_some() {
                0
            } else {
                1
            },
            keymode,
            style: p.style,
            border_col: p.border,
            turn: p.turn,
            key2: chroma.map_or([0.0; 4], |k| {
                [
                    k.despill,
                    f32::from(k.erode.min(6)),
                    f32::from(k.feather.min(6)),
                    0.0,
                ]
            }),
            garbage: chroma.map_or([0.0, 0.0, 1.0, 1.0], |k| k.garbage),
            holdout: chroma.map_or([-1.0; 4], |k| k.holdout),
            key3: chroma.map_or([0.0; 4], |k| {
                if bg.is_some() {
                    [k.light_wrap, f32::from(k.wrap_radius.clamp(1, 6)), 0.0, 0.0]
                } else {
                    [0.0; 4]
                }
            }),
            texel: [
                1.0 / image.map_or(1, |i| i.width) as f32,
                1.0 / image.map_or(1, |i| i.height) as f32,
                0.0,
                0.0,
            ],
        };
        let dev = &self.gpu.device;
        let ubuf = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&d),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let img = image.unwrap_or(&self.white);
        let bg = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&img.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&bg.unwrap_or(&self.white).view),
                },
            ],
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    fn begin<'e>(enc: &'e mut wgpu::CommandEncoder, target: &'e GpuImage) -> wgpu::RenderPass<'e> {
        Self::begin_with(enc, target, false)
    }

    fn begin_with<'e>(
        enc: &'e mut wgpu::CommandEncoder,
        target: &'e GpuImage,
        keep: bool,
    ) -> wgpu::RenderPass<'e> {
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if keep {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    fn layer_place(&self, l: &Layer) -> Place {
        let (cw, ch) = (self.width as f32, self.height as f32);
        let r = l.transform.rect;
        let c = l.transform.crop;
        Place {
            center: [(r.x + r.w / 2.0) * cw, (r.y + r.h / 2.0) * ch],
            size: [r.w * cw, r.h * ch],
            rotation_deg: l.transform.rotation_deg,
            crop: [c.left, c.top, c.right, c.bottom],
            mirror: l.transform.mirror,
            turn: [0.0; 4],
            opacity: l.opacity,
            style: [0.0; 4],
            border: [0.0; 4],
            shadow: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn scene_draws<'i>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scene: &Scene,
        range: std::ops::Range<usize>,
        images: &dyn Fn(&str) -> Option<&'i GpuImage>,
        fx: &SceneFx,
        bg: Option<&GpuImage>,
        missing: &mut Vec<String>,
    ) {
        for (i, l) in scene.layers.iter().enumerate() {
            if !range.contains(&i) || !l.visible {
                continue;
            }
            let Some(img) = images(&l.source) else {
                if !missing.contains(&l.source) {
                    missing.push(l.source.clone());
                }
                continue;
            };
            let keying = if let Some(k) = l.luma_key {
                Keying::Luma([k.threshold, k.softness, if k.invert { 1.0 } else { 0.0 }])
            } else if let Some(k) = fx.chroma_for(&scene.id, i) {
                Keying::Chroma(*k)
            } else {
                Keying::None
            };
            let mut place = self.layer_place(l);
            let whole = fx.whole.contains(&l.source);
            match fx.fixes.get(&l.source) {
                Some(o) if o.turn_deg.rem_euclid(360.0) > 0.01 => {
                    place_turned(&mut place, o, (img.width, img.height), whole);
                }
                other => {
                    if let Some(o) = other {
                        place.mirror ^= o.mirror;
                        place.crop = merge_crop(o.crop, place.crop);
                    }
                    // A small tile keeps the upper part (faces); a whole-canvas picture is trimmed evenly.
                    let small = place.size[0] < self.width as f32 * 0.99
                        || place.size[1] < self.height as f32 * 0.99;
                    (place.crop, place.size) = fit_anchored(
                        place.crop,
                        (img.width, img.height),
                        place.size,
                        whole,
                        if small { FACE_ANCHOR_Y } else { 0.5 },
                    );
                }
            }
            if let Some(t) = fx.tiles.get(&(scene.id.clone(), i)) {
                if t.shadow {
                    let blur = (self.height as f32 * 0.03).max(4.0);
                    let mut sh = place;
                    sh.size = [place.size[0] + 2.0 * blur, place.size[1] + 2.0 * blur];
                    sh.center = [place.center[0], place.center[1] + blur * 0.4];
                    sh.style = [t.radius_px, 0.0, blur, 0.0];
                    sh.shadow = true;
                    sh.opacity = l.opacity;
                    self.draw(pass, None, sh, Keying::None, [0.0; 4], [0.0; 4]);
                }
                place.style = [t.radius_px, t.border_px, 0.0, 0.0];
                place.border = t.border_rgba.map(|c| f32::from(c) / 255.0);
            }
            self.draw_bg(pass, Some(img), place, keying, [0.0; 4], [0.0; 4], bg);
            if let Some(label) = fx
                .tiles
                .get(&(scene.id.clone(), i))
                .and_then(|t| t.label.as_ref())
            {
                let lw = label.width as f32;
                let lh = label.height as f32;
                let pad = (self.height as f32 * 0.012).max(2.0);
                let (left, bottom) = (
                    place.center[0] - place.size[0] / 2.0 + pad,
                    place.center[1] + place.size[1] / 2.0 - pad,
                );
                let tex = self.upload(label);
                let lp = Place {
                    center: [left + lw / 2.0, bottom - lh / 2.0],
                    size: [lw, lh],
                    rotation_deg: 0.0,
                    turn: [0.0; 4],
                    crop: [0.0; 4],
                    mirror: false,
                    opacity: l.opacity,
                    style: [0.0; 4],
                    border: [0.0; 4],
                    shadow: false,
                };
                self.draw(pass, Some(&tex), lp, Keying::None, [0.0; 4], [0.0; 4]);
            }
        }
    }

    /// Draw a scene on black into `target`. Returns the ids of sources that had no picture.
    pub fn render_scene<'i>(
        &self,
        scene: &Scene,
        images: &dyn Fn(&str) -> Option<&'i GpuImage>,
        fx: &SceneFx,
        target: &GpuImage,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        // A layer with a light wrap needs the picture drawn so far, so the scene is drawn in
        // segments: everything below it, a copy of that, then the layer with the copy bound.
        let wraps = |i: usize, l: &Layer| {
            l.visible
                && l.luma_key.is_none()
                && fx
                    .chroma_for(&scene.id, i)
                    .is_some_and(|k| k.light_wrap > 0.0)
        };
        let (mut from, mut keep) = (0usize, false);
        loop {
            let next = scene
                .layers
                .iter()
                .enumerate()
                .skip(from)
                .find(|(i, l)| wraps(*i, l))
                .map(|(i, _)| i);
            let end = next.unwrap_or(scene.layers.len());
            {
                let mut pass = Self::begin_with(&mut enc, target, keep);
                self.scene_draws(&mut pass, scene, from..end, images, fx, None, &mut missing);
            }
            let Some(i) = next else { break };
            let behind = self.make_texture(target.width, target.height);
            enc.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &target.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &behind.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: target.width,
                    height: target.height,
                    depth_or_array_layers: 1,
                },
            );
            {
                let mut pass = Self::begin_with(&mut enc, target, true);
                self.scene_draws(
                    &mut pass,
                    scene,
                    i..i + 1,
                    images,
                    fx,
                    Some(&behind),
                    &mut missing,
                );
            }
            from = i + 1;
            keep = true;
        }
        self.gpu.queue.submit(Some(enc.finish()));
        missing
    }

    /// Fill `target` with black.
    pub fn clear(&self, target: &GpuImage) {
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        drop(Self::begin(&mut enc, target));
        self.gpu.queue.submit(Some(enc.finish()));
    }

    fn full_place(&self, dx: f32, dy: f32, alpha: f32) -> Place {
        let (cw, ch) = (self.width as f32, self.height as f32);
        Place {
            center: [cw / 2.0 + dx * cw, ch / 2.0 + dy * ch],
            size: [cw, ch],
            rotation_deg: 0.0,
            turn: [0.0; 4],
            crop: [0.0; 4],
            mirror: false,
            opacity: alpha,
            style: [0.0; 4],
            border: [0.0; 4],
            shadow: false,
        }
    }

    /// Put two finished scenes through a transition frame into `target`.
    ///
    /// `outgoing` and `incoming` are already-rendered scene pictures the size of the canvas;
    /// `stinger` is the current frame of the stinger video (straight alpha) when the transition
    /// has one. A finished transition (or a cut) shows just the incoming picture.
    pub fn render_transition(
        &self,
        outgoing: &GpuImage,
        incoming: &GpuImage,
        tf: &TransitionFrame,
        stinger: Option<&GpuImage>,
        target: &GpuImage,
    ) {
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = Self::begin(&mut enc, target);
            if tf.outgoing.alpha > 0.0 {
                self.draw(
                    &mut pass,
                    Some(outgoing),
                    self.full_place(tf.outgoing.dx, tf.outgoing.dy, tf.outgoing.alpha),
                    Keying::None,
                    [0.0; 4],
                    [0.0; 4],
                );
            }
            if tf.incoming.alpha > 0.0 {
                let wipe = tf.wipe.map_or([0.0; 4], |w| {
                    [dir_code(w.direction), w.edge, w.softness, 0.0]
                });
                self.draw(
                    &mut pass,
                    Some(incoming),
                    self.full_place(tf.incoming.dx, tf.incoming.dy, tf.incoming.alpha),
                    Keying::None,
                    wipe,
                    [0.0; 4],
                );
            }
            if let Some(dip) = tf.dip {
                let c = dip.color;
                self.draw(
                    &mut pass,
                    None,
                    self.full_place(0.0, 0.0, dip.alpha),
                    Keying::None,
                    [0.0; 4],
                    [
                        c[0] as f32 / 255.0,
                        c[1] as f32 / 255.0,
                        c[2] as f32 / 255.0,
                        1.0,
                    ],
                );
            }
            if let (Some(_), Some(s)) = (tf.stinger, stinger) {
                self.draw(
                    &mut pass,
                    Some(s),
                    self.full_place(0.0, 0.0, 1.0),
                    Keying::None,
                    [0.0; 4],
                    [0.0; 4],
                );
            }
        }
        self.gpu.queue.submit(Some(enc.finish()));
    }

    /// Draw `image` over `target` in canvas fractions (titles, lower thirds, overlays).
    pub fn overlay(
        &self,
        target: &GpuImage,
        image: &GpuImage,
        rect: studio_core::scene::Rect,
        alpha: f32,
        dx: f32,
        dy: f32,
    ) {
        let (cw, ch) = (self.width as f32, self.height as f32);
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.draw(
                &mut pass,
                Some(image),
                Place {
                    center: [
                        (rect.x + rect.w / 2.0 + dx) * cw,
                        (rect.y + rect.h / 2.0 + dy) * ch,
                    ],
                    size: [rect.w * cw, rect.h * ch],
                    rotation_deg: 0.0,
                    turn: [0.0; 4],
                    crop: [0.0; 4],
                    mirror: false,
                    opacity: alpha,
                    style: [0.0; 4],
                    border: [0.0; 4],
                    shadow: false,
                },
                Keying::None,
                [0.0; 4],
                [0.0; 4],
            );
        }
        self.gpu.queue.submit(Some(enc.finish()));
    }
}
