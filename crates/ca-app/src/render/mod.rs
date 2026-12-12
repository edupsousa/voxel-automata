//! WGPU rendering: context, camera, palette, voxel and wireframe pipelines.

pub mod camera;
pub mod context;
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

pub struct Renderer {
    camera_buf: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    voxels: VoxelPipeline,
    wireframe: WireframePipeline,
    depth_view: wgpu::TextureView,
    show_bounding_box: bool,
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
        }
    }

    pub fn resize(&mut self, gpu: &GpuContext) {
        self.depth_view = create_depth_view(&gpu.device, gpu.config.width, gpu.config.height);
    }

    pub fn set_dims(&mut self, gpu: &GpuContext, dims: GridDimensions) {
        self.wireframe.set_dims(&gpu.device, dims);
    }

    /// Uploads instance data. Must only be called when the lattice or visuals changed.
    pub fn upload_instances(&mut self, gpu: &GpuContext, instances: &[VoxelInstance]) {
        self.voxels.upload(&gpu.device, &gpu.queue, instances);
    }

    pub fn upload_count(&self) -> u64 {
        self.voxels.upload_count()
    }

    pub fn instance_count(&self) -> u32 {
        self.voxels.instance_count()
    }

    pub fn show_bounding_box(&self) -> bool {
        self.show_bounding_box
    }

    pub fn set_show_bounding_box(&mut self, show: bool) {
        self.show_bounding_box = show;
    }

    /// Draws one frame. Returns `false` if the frame was skipped (e.g. window occluded).
    pub fn render(&mut self, gpu: &mut GpuContext, camera: &Camera) -> bool {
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
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            self.voxels.draw(&mut pass);
            if self.show_bounding_box {
                self.wireframe.draw(&mut pass);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        if reconfigure {
            gpu.surface.configure(&gpu.device, &gpu.config);
        }
        true
    }
}
