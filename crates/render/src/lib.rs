//! A deliberately simple renderer: rounded rectangles with borders, and text
//! from a glyph atlas, drawn with wgpu in one instanced draw call per frame.
//!
//! The renderer is not the experiment. It exists so that every engine mode
//! shares the same drawing cost.

mod text;

use std::rc::Rc;
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};
use text::{ATLAS_SIZE, Atlas};
pub use text::{LINE_HEIGHT, TextLayout, TextStyle, TextSystem};

/// Colours are sRGB with straight alpha, and are blended as they are, without
/// conversion to linear light. Iced does the same in its default configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    pub const BLACK: Color = Color::rgb8(0, 0, 0);
    pub const WHITE: Color = Color::rgb8(255, 255, 255);

    pub const fn rgb8(r: u8, g: u8, b: u8) -> Color {
        Color {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    fn array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// An axis-aligned rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect { x, y, width, height }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// The overlap of two rectangles; empty (zero-sized) if they do not meet.
    pub fn intersect(&self, other: &Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Rect {
            x,
            y,
            width: (right - x).max(0.0),
            height: (bottom - y).max(0.0),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: Color,
}

/// A soft shadow under a rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// How far the shadow is shifted from the rectangle.
    pub x: f32,
    pub y: f32,
    /// How far the shadow fades beyond its edge.
    pub blur: f32,
    pub color: Color,
}

/// A rectangle to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub rect: Rect,
    pub fill: Color,
    pub border: Option<Border>,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left. A radius
    /// of half the size or more gives a circle or a pill.
    pub radii: [f32; 4],
    /// Turned about its centre by this many turns, clockwise.
    pub rotation: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Instance {
    rect: [f32; 4],
    clip: [f32; 4],
    color: [f32; 4],
    border_color: [f32; 4],
    uv: [f32; 4],
    /// Border width, rotation in radians, kind (0 quad, 1 glyph, 2 shadow), blur.
    params: [f32; 4],
}

enum Command {
    Quad(Instance),
    Text {
        layout: Rc<TextLayout>,
        x: f32,
        y: f32,
        color: Color,
        clip: Rect,
    },
}

/// The draw commands of one frame, in back-to-front order.
pub struct Scene {
    commands: Vec<Command>,
    clips: Vec<Rect>,
    bounds: Rect,
}

impl Scene {
    /// An empty scene for a target of the given size.
    pub fn new(width: f32, height: f32) -> Scene {
        Scene {
            commands: Vec::new(),
            clips: Vec::new(),
            bounds: Rect::new(0.0, 0.0, width, height),
        }
    }

    /// The rectangle drawing is currently limited to.
    pub fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(self.bounds)
    }

    /// Limits drawing to `rect` within the current clip, until [`Scene::pop_clip`].
    pub fn push_clip(&mut self, rect: Rect) {
        self.clips.push(self.clip().intersect(&rect));
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    /// Whether anything drawn in `rect` could be visible.
    pub fn is_visible(&self, rect: &Rect) -> bool {
        !self.clip().intersect(rect).is_empty()
    }

    /// A rectangle with the same radius at every corner.
    pub fn quad(&mut self, rect: Rect, fill: Color, border: Option<Border>, radius: f32) {
        self.draw(Quad {
            rect,
            fill,
            border,
            radii: [radius; 4],
            rotation: 0.0,
        });
    }

    pub fn draw(&mut self, quad: Quad) {
        let clip = self.clip();
        let border = quad.border.unwrap_or(Border {
            width: 0.0,
            color: Color::TRANSPARENT,
        });
        self.commands.push(Command::Quad(Instance {
            rect: [quad.rect.x, quad.rect.y, quad.rect.width, quad.rect.height],
            clip: [clip.x, clip.y, clip.right(), clip.bottom()],
            color: quad.fill.array(),
            border_color: border.color.array(),
            uv: quad.radii,
            params: [border.width, quad.rotation * std::f32::consts::TAU, 0.0, 0.0],
        }));
    }

    /// The shadow of a rectangle with the given corner radii. Draw it before
    /// the rectangle.
    pub fn shadow(&mut self, rect: Rect, radii: [f32; 4], shadow: Shadow) {
        let clip = self.clip();
        self.commands.push(Command::Quad(Instance {
            rect: [rect.x + shadow.x, rect.y + shadow.y, rect.width, rect.height],
            clip: [clip.x, clip.y, clip.right(), clip.bottom()],
            color: shadow.color.array(),
            border_color: [0.0; 4],
            uv: radii,
            params: [0.0, 0.0, 2.0, shadow.blur],
        }));
    }

    /// Draws shaped text with its top-left corner at (`x`, `y`).
    pub fn text(&mut self, layout: &Rc<TextLayout>, x: f32, y: f32, color: Color) {
        let clip = self.clip();
        self.commands.push(Command::Text {
            layout: layout.clone(),
            x,
            y,
            color,
            clip,
        });
    }

    /// Number of draw commands.
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// A GPU device and its queue.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: wgpu::Adapter,
    /// Adapter name and backend, for describing the machine.
    pub description: String,
}

impl Gpu {
    /// Opens the default high-performance adapter, optionally one that can
    /// present to `surface`. Panics if there is none.
    pub fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Gpu {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
        }))
        .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("no GPU device");
        let info = adapter.get_info();
        Gpu {
            device,
            queue,
            description: format!("{} ({:?})", info.name, info.backend),
            adapter,
        }
    }

    /// A GPU with no window, for off-screen rendering.
    pub fn headless() -> Gpu {
        Gpu::new(&wgpu::Instance::new(&wgpu::InstanceDescriptor::default()), None)
    }

    /// Blocks until the GPU has finished every submission.
    ///
    /// This spins instead of using wgpu's blocking wait, because on Metal that
    /// wait sleeps in 1 ms steps and so hides the real completion time.
    pub fn wait(&self, submission: wgpu::SubmissionIndex) {
        let start = Instant::now();
        loop {
            match self.device.poll(wgpu::PollType::Poll) {
                Ok(status) if !status.is_queue_empty() => {}
                _ => return,
            }
            if start.elapsed() > Duration::from_secs(1) {
                // Something is stuck; stop burning a core and let wgpu wait.
                let _ = self.device.poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                });
                return;
            }
            std::hint::spin_loop();
        }
    }
}

/// The pixel format of off-screen targets: sRGB bytes written without
/// conversion. A window should likewise pick a format that is not `*Srgb`.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A texture to render into when there is no window.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

impl OffscreenTarget {
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> OffscreenTarget {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("off-screen frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        OffscreenTarget {
            texture,
            view,
            width,
            height,
        }
    }

    /// Reads the target back as RGBA bytes, row by row from the top.
    pub fn read_pixels(&self, gpu: &Gpu) -> Vec<u8> {
        let row = self.width as usize * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read-back"),
            size: (padded * self.height as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.expect("read-back mapping failed"));
        let _ = gpu.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        });
        let mapped = buffer.slice(..).get_mapped_range();
        mapped.chunks(padded).flat_map(|line| &line[..row]).copied().collect()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    viewport: [f32; 2],
    atlas: [f32; 2],
}

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    /// Instances the buffer has room for.
    capacity: usize,
    atlas: Atlas,
    /// Reused between frames to avoid reallocating.
    staging: Vec<Instance>,
}

impl Renderer {
    /// A renderer for targets of the given pixel format.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Renderer {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let atlas = Atlas::new(device);
        let atlas_view = atlas.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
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
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4
        ];
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("quads and glyphs"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let capacity = 1024;
        Renderer {
            pipeline,
            bind_group,
            globals,
            instances: Self::instance_buffer(device, capacity),
            capacity,
            atlas,
            staging: Vec::new(),
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Draws `scene` into `target`, which must have the renderer's format, and submits the
    /// work. Glyphs drawn for the first time are rasterized here.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        text: &mut TextSystem,
        target: &wgpu::TextureView,
        clear: Color,
        scene: &Scene,
    ) -> wgpu::SubmissionIndex {
        self.staging.clear();
        for command in &scene.commands {
            match command {
                Command::Quad(instance) => self.staging.push(*instance),
                Command::Text {
                    layout,
                    x,
                    y,
                    color,
                    clip,
                } => {
                    let (x, y) = (x.round() as i32, y.round() as i32);
                    for glyph in &layout.glyphs {
                        let Some(placed) = self.atlas.glyph(&mut text.fonts, &gpu.queue, glyph.key) else {
                            continue;
                        };
                        self.staging.push(Instance {
                            rect: [
                                (x + glyph.x + placed.left) as f32,
                                (y + glyph.y - placed.top) as f32,
                                placed.width as f32,
                                placed.height as f32,
                            ],
                            clip: [clip.x, clip.y, clip.right(), clip.bottom()],
                            color: color.array(),
                            border_color: [0.0; 4],
                            uv: placed.uv,
                            params: [0.0, 0.0, 1.0, 0.0],
                        });
                    }
                }
            }
        }

        if self.staging.len() > self.capacity {
            self.capacity = self.staging.len().next_power_of_two();
            self.instances = Self::instance_buffer(&gpu.device, self.capacity);
        }
        gpu.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.staging));
        let globals = Globals {
            viewport: [scene.bounds.width, scene.bounds.height],
            atlas: [ATLAS_SIZE as f32; 2],
        };
        gpu.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear.r as f64,
                            g: clear.g as f64,
                            b: clear.b as f64,
                            a: clear.a as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if !self.staging.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.instances.slice(..));
                pass.draw(0..4, 0..self.staging.len() as u32);
            }
        }
        gpu.queue.submit([encoder.finish()])
    }
}
