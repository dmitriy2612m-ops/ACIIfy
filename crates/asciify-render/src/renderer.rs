use std::num::NonZeroIsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use asciify_core::{AsciiFrame, AsciiStyle, ConvertError};
use bytemuck::{Pod, Zeroable};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

use crate::atlas::GridLayout;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct CellInstance {
    origin: [f32; 2],
    glyph: u32,
    _pad: u32,
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    resolution: [f32; 2],
    cell_size: [f32; 2],
    atlas_slot: [f32; 2],
    atlas_size: [f32; 2],
    background: [f32; 4],
    atlas_columns: [f32; 4],
    dynamics: [[f32; 4]; 5],
}

pub struct AsciiRenderer {
    // `_surface` must be dropped before the HWND; the worker owns the host
    // window for the whole lifetime of this renderer.
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    staged_instances: Vec<CellInstance>,
    linear_lut: [f32; 256],
    layout: GridLayout,
    recreate_required: Arc<AtomicBool>,
    lost_reason: Arc<Mutex<Option<String>>>,
}

/// Result of asking wgpu to present one frame. `Retry` means no new frame was
/// accepted by the swapchain; the worker must not count it as presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentOutcome {
    Presented,
    Retry,
}

fn srgb_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (value, entry) in lut.iter_mut().enumerate() {
        let channel = value as f32 / 255.0;
        *entry = if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        };
    }
    lut
}

impl AsciiRenderer {
    pub fn new(hwnd: HWND, width: u32, height: u32, style: &AsciiStyle) -> Result<Self> {
        let layout = GridLayout::build(width, height, style)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let hinstance = unsafe { GetModuleHandleW(None) }.context("GetModuleHandleW failed")?;
        let mut window_handle = wgpu::rwh::Win32WindowHandle::new(
            NonZeroIsize::new(hwnd.0 as isize).context("null HWND")?,
        );
        window_handle.hinstance = NonZeroIsize::new(hinstance.0 as isize);
        let surface: wgpu::Surface<'static> = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(
                    wgpu::rwh::WindowsDisplayHandle::new(),
                )),
                raw_window_handle: wgpu::rwh::RawWindowHandle::Win32(window_handle),
            })
        }
        .context("wgpu could not create a surface for the desktop host window")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .context("no compatible DX12 adapter")?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("asciify renderer"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .context("wgpu request_device failed")?;
        let recreate_required = Arc::new(AtomicBool::new(false));
        let lost_reason: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        {
            let flag = Arc::clone(&recreate_required);
            let slot = Arc::clone(&lost_reason);
            device.set_device_lost_callback(move |reason, message| {
                flag.store(true, Ordering::Release);
                if let Ok(mut slot) = slot.lock()
                    && slot.is_none()
                {
                    *slot = Some(format!("{reason:?}: {message}"));
                }
            });
        }
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .context("surface has no default configuration")?;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("asciify glyph shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ascii.wgsl").into()),
        });
        let linear_lut = srgb_lut();
        let background_linear = [
            linear_lut[style.background[0] as usize],
            linear_lut[style.background[1] as usize],
            linear_lut[style.background[2] as usize],
            1.0,
        ];
        let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("asciify glyph atlas"),
            size: wgpu::Extent3d {
                width: layout.atlas_width,
                height: layout.atlas_height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &atlas_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &layout.atlas_pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(layout.atlas_width),
                rows_per_image: Some(layout.atlas_height),
            },
            wgpu::Extent3d {
                width: layout.atlas_width,
                height: layout.atlas_height,
                depth_or_array_layers: 1,
            },
        );
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("asciify atlas sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("asciify bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("asciify pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("asciify glyph pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<CellInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 16,
                            shader_location: 2,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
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
        let globals_value = Globals {
            resolution: [width as f32, height as f32],
            cell_size: [layout.cell_width, layout.cell_height],
            atlas_slot: layout.atlas_slot,
            atlas_size: [layout.atlas_width as f32, layout.atlas_height as f32],
            background: background_linear,
            atlas_columns: [layout.atlas_columns as f32, 0.0, 0.0, 0.0],
            dynamics: [[0.; 4]; 5],
        };
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("asciify globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&globals, 0, bytemuck::bytes_of(&globals_value));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("asciify bind group"),
            layout: &bind_group_layout,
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
        let max_instances = layout.columns as usize * layout.rows as usize;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("asciify cell instances"),
            size: (max_instances * std::mem::size_of::<CellInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_group,
            globals,
            instances,
            staged_instances: Vec::with_capacity(max_instances),
            linear_lut,
            layout,
            recreate_required,
            lost_reason,
        })
    }

    pub fn layout(&self) -> &GridLayout {
        &self.layout
    }

    /// True after wgpu reported device loss or a lost surface. The caller must
    /// drop this renderer and rebuild all GPU resources before drawing again.
    pub fn needs_recreate(&self) -> bool {
        self.recreate_required.load(Ordering::Acquire)
    }

    pub fn lost_reason(&self) -> Option<String> {
        self.lost_reason.lock().ok().and_then(|slot| slot.clone())
    }

    /// Diagnostic hook for the worker's `--simulate-gpu-loss-after` test flag.
    /// It marks this renderer as lost and asks wgpu to destroy its device,
    /// exercising the same rebuild path as a real device-loss notification.
    /// Normal playback never calls this method.
    #[doc(hidden)]
    pub fn destroy_device_for_test(&self) {
        self.recreate_required.store(true, Ordering::Release);
        if let Ok(mut slot) = self.lost_reason.lock() {
            *slot = Some("simulated device destroy (diagnostic)".into());
        }
        self.device.destroy();
    }

    fn prepare_instances(&mut self, frame: &AsciiFrame) -> Result<()> {
        if frame.cols != self.layout.columns || frame.rows != self.layout.rows {
            return Err(ConvertError::GridMismatch {
                cols: frame.cols,
                rows: frame.rows,
                expected_cols: self.layout.columns,
                expected_rows: self.layout.rows,
            }
            .into());
        }
        if frame.cells.len() != frame.cols as usize * frame.rows as usize {
            bail!("ASCII frame cell count does not match its grid");
        }
        self.staged_instances.clear();
        for row in 0..frame.rows {
            for col in 0..frame.cols {
                let cell = &frame.cells[(row * frame.cols + col) as usize];
                if cell.glyph >= self.layout.glyph_count {
                    bail!(
                        "glyph index {} out of range for glyph set {:?}",
                        cell.glyph,
                        self.layout.glyph_set
                    );
                }
                self.staged_instances.push(CellInstance {
                    origin: [
                        col as f32 * self.layout.cell_width,
                        row as f32 * self.layout.cell_height,
                    ],
                    glyph: cell.glyph,
                    _pad: 0,
                    color: [
                        self.linear_lut[cell.color[0] as usize],
                        self.linear_lut[cell.color[1] as usize],
                        self.linear_lut[cell.color[2] as usize],
                        1.0,
                    ],
                });
            }
        }
        Ok(())
    }

    fn encode_draw(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("asciify render pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.staged_instances.len() as u32);
    }

    pub fn render(&mut self, frame: &AsciiFrame) -> Result<PresentOutcome> {
        if self.needs_recreate() {
            return Ok(PresentOutcome::Retry);
        }
        self.prepare_instances(frame)?;
        self.queue.write_buffer(
            &self.instances,
            0,
            bytemuck::cast_slice(&self.staged_instances),
        );
        self.redraw()
    }

    /// Change the interactive overlay without modifying cached glyph instances.
    pub fn set_dynamics(&self, values: &[[f32; 4]; 5]) {
        self.queue.write_buffer(
            &self.globals,
            std::mem::offset_of!(Globals, dynamics) as u64,
            bytemuck::bytes_of(values),
        );
    }

    /// Present the uploaded cells without advancing the source timeline.
    pub fn redraw(&mut self) -> Result<PresentOutcome> {
        if self.needs_recreate() || self.staged_instances.is_empty() {
            return Ok(PresentOutcome::Retry);
        }
        let surface_frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(PresentOutcome::Retry);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.recreate_required.store(true, Ordering::Release);
                if let Ok(mut slot) = self.lost_reason.lock()
                    && slot.is_none()
                {
                    *slot = Some("swapchain surface was lost".into());
                }
                return Ok(PresentOutcome::Retry);
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(PresentOutcome::Retry);
            }
            other => bail!("unexpected surface status: {other:?}"),
        };
        let view = surface_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("asciify encoder"),
            });
        self.encode_draw(&mut encoder, &view);
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(surface_frame);
        Ok(PresentOutcome::Presented)
    }

    /// Render the frame to an offscreen texture and write a binary PPM (P6).
    /// Used for visual verification and regression snapshots outside the UI.
    pub fn save_snapshot(&mut self, frame: &AsciiFrame, path: &Path) -> Result<()> {
        self.prepare_instances(frame)?;
        self.queue.write_buffer(
            &self.instances,
            0,
            bytemuck::cast_slice(&self.staged_instances),
        );
        let width = self.config.width;
        let height = self.config.height;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("asciify snapshot texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("asciify snapshot readback"),
            size: bytes_per_row as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("asciify snapshot encoder"),
            });
        self.encode_draw(&mut encoder, &view);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| anyhow!("GPU poll for snapshot failed: {error}"))?;
        receiver
            .recv()
            .context("snapshot readback callback was dropped")?
            .map_err(|_| anyhow!("snapshot buffer mapping failed"))?;
        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| anyhow!("snapshot mapped range failed: {error}"))?;
        let mut ppm = Vec::with_capacity((width * height * 3 + 32) as usize);
        ppm.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
        let swap_rb = self.config.format == wgpu::TextureFormat::Bgra8UnormSrgb
            || self.config.format == wgpu::TextureFormat::Bgra8Unorm;
        for y in 0..height as usize {
            let row = &mapped
                [y * bytes_per_row as usize..y * bytes_per_row as usize + width as usize * 4];
            for pixel in row.as_chunks::<4>().0 {
                if swap_rb {
                    ppm.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                } else {
                    ppm.extend_from_slice(&[pixel[0], pixel[1], pixel[2]]);
                }
            }
        }
        drop(mapped);
        readback.unmap();
        std::fs::write(path, ppm)
            .with_context(|| format!("could not write snapshot {}", path.display()))?;
        Ok(())
    }
}

#[test]
fn interactive_wgsl_matches_uniform_layout() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let module = wgsl::parse_str(include_str!("ascii.wgsl")).unwrap();
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap();
    let (_, globals) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("Globals"))
        .unwrap();
    let wgpu::naga::TypeInner::Struct { span, .. } = globals.inner else {
        panic!("expected Globals struct")
    };
    assert_eq!(span as usize, std::mem::size_of::<Globals>());
}
