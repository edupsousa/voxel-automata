//! WGPU rendering: context, camera, palette, voxel and wireframe pipelines.

pub mod camera;
pub mod context;
pub mod gui;
pub mod palette;
pub mod voxel;
pub mod wireframe;

use ca_core::GridDimensions;
use camera::Camera;
use context::GpuContext;
use voxel::{VoxelInstance, VoxelPipeline};
use wireframe::WireframePipeline;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.05,
    g: 0.055,
    b: 0.07,
    a: 1.0,
};

/// Scene viewport in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Viewport {
    /// Fits the viewport inside a `width` x `height` surface (never empty).
    fn clamped(self, width: f32, height: f32) -> Self {
        let x = self.x.clamp(0.0, (width - 1.0).max(0.0));
        let y = self.y.clamp(0.0, (height - 1.0).max(0.0));
        Self {
            x,
            y,
            w: self.w.clamp(1.0, (width - x).max(1.0)),
            h: self.h.clamp(1.0, (height - y).max(1.0)),
        }
    }
}

/// What an overlay (UI) pass needs to draw over the finished scene.
pub struct Overlay<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub target: &'a wgpu::TextureView,
    pub size_px: [u32; 2],
    /// Command buffers that must be submitted before the encoder's.
    pub extra_buffers: &'a mut Vec<wgpu::CommandBuffer>,
}

pub struct Renderer {
    camera_buf: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    voxels: VoxelPipeline,
    wireframe: WireframePipeline,
    depth_view: wgpu::TextureView,
    show_bounding_box: bool,
    show_ghosts: bool,
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

impl Renderer {
    pub fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera uniform"),
            size: std::mem::size_of::<camera::CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });
        let format = gpu.config.format;
        Self {
            camera_buf,
            camera_bind_group,
            voxels: VoxelPipeline::new(device, &layout, format, DEPTH_FORMAT),
            wireframe: WireframePipeline::new(device, &layout, format, DEPTH_FORMAT),
            depth_view: create_depth_view(device, gpu.config.width, gpu.config.height),
            show_bounding_box: true,
            show_ghosts: false,
        }
    }

    pub fn resize(&mut self, gpu: &GpuContext) {
        self.depth_view = create_depth_view(&gpu.device, gpu.config.width, gpu.config.height);
    }

    pub fn set_dims(&mut self, gpu: &GpuContext, dims: GridDimensions) {
        self.wireframe.set_dims(&gpu.device, dims);
    }

    /// Uploads instance data. Must only be called when the lattice or visuals changed.
    pub fn upload_instances(
        &mut self,
        gpu: &GpuContext,
        instances: &[VoxelInstance],
        ghosts: &[VoxelInstance],
    ) {
        self.voxels
            .upload(&gpu.device, &gpu.queue, instances, ghosts);
    }

    pub fn upload_count(&self) -> u64 {
        self.voxels.upload_count()
    }

    pub fn instance_count(&self) -> u32 {
        self.voxels.instance_count()
    }

    pub fn ghost_count(&self) -> u32 {
        self.voxels.ghost_count()
    }

    pub fn set_show_ghosts(&mut self, show: bool) {
        self.show_ghosts = show;
    }

    pub fn set_show_bounding_box(&mut self, show: bool) {
        self.show_bounding_box = show;
    }

    /// Draws one frame: the 3D scene inside `viewport` (physical pixels), then `overlay`
    /// (the UI) over the whole surface. Returns `false` if the frame was skipped.
    pub fn render(
        &mut self,
        gpu: &mut GpuContext,
        camera: &Camera,
        viewport: Viewport,
        overlay: &mut dyn FnMut(&mut Overlay<'_>),
    ) -> bool {
        use wgpu::CurrentSurfaceTexture as Cst;
        let (frame, reconfigure) = match gpu.surface.get_current_texture() {
            Cst::Success(f) => (f, false),
            Cst::Suboptimal(f) => (f, true),
            Cst::Outdated | Cst::Lost => {
                gpu.surface.configure(&gpu.device, &gpu.config);
                return false;
            }
            Cst::Timeout | Cst::Occluded | Cst::Validation => return false,
        };
        gpu.queue
            .write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&camera.uniform()));

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (sw, sh) = (gpu.config.width as f32, gpu.config.height as f32);
            let vp = viewport.clamped(sw, sh);
            pass.set_viewport(vp.x, vp.y, vp.w, vp.h, 0.0, 1.0);
            pass.set_scissor_rect(
                vp.x as u32,
                vp.y as u32,
                (vp.w as u32).max(1),
                (vp.h as u32).max(1),
            );
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            self.voxels.draw(&mut pass);
            if self.show_ghosts {
                self.voxels.draw_ghosts(&mut pass);
            }
            if self.show_bounding_box {
                self.wireframe.draw(&mut pass);
            }
        }
        let mut extra = Vec::new();
        overlay(&mut Overlay {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            target: &view,
            size_px: [gpu.config.width, gpu.config.height],
            extra_buffers: &mut extra,
        });
        gpu.queue
            .submit(extra.into_iter().chain([encoder.finish()]));
        gpu.queue.present(frame);
        if reconfigure {
            gpu.surface.configure(&gpu.device, &gpu.config);
        }
        true
    }
}
