//! Bounding-box line list.

use ca_core::GridDimensions;
use std::mem::size_of;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

/// Edge colors per axis: X red, Y green, Z blue.
pub const AXIS_COLORS: [[f32; 4]; 3] = [
    [0.95, 0.3, 0.3, 1.0],
    [0.35, 0.9, 0.35, 1.0],
    [0.4, 0.55, 1.0, 1.0],
];

/// 12 edges (24 vertices) of the lattice box, centered on the origin.
pub fn bbox_lines(dims: GridDimensions) -> Vec<LineVertex> {
    let h = [
        dims.width as f32 * 0.5,
        dims.height as f32 * 0.5,
        dims.depth as f32 * 0.5,
    ];
    let corner = |i: usize| {
        [
            if i & 1 == 0 { -h[0] } else { h[0] },
            if i & 2 == 0 { -h[1] } else { h[1] },
            if i & 4 == 0 { -h[2] } else { h[2] },
        ]
    };
    let mut out = Vec::with_capacity(24);
    for a in 0..8usize {
        for (axis, bit) in [1usize, 2, 4].into_iter().enumerate() {
            let b = a | bit;
            if b != a {
                let color = AXIS_COLORS[axis];
                out.push(LineVertex {
                    position: corner(a),
                    color,
                });
                out.push(LineVertex {
                    position: corner(b),
                    color,
                });
            }
        }
    }
    out
}

pub const LINE_VERTEX_STRIDE: u64 = size_of::<LineVertex>() as u64;

pub struct WireframePipeline {
    pipeline: wgpu::RenderPipeline,
    buffer: Option<wgpu::Buffer>,
    count: u32,
}

impl WireframePipeline {
    pub fn new(
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wireframe shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/wireframe.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wireframe layout"),
            bind_group_layouts: &[Some(camera_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wireframe pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: LINE_VERTEX_STRIDE,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            buffer: None,
            count: 0,
        }
    }

    /// Rebuilds the box; only needed when the lattice dimensions change.
    pub fn set_dims(&mut self, device: &wgpu::Device, dims: GridDimensions) {
        let lines = bbox_lines(dims);
        self.count = lines.len() as u32;
        self.buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bbox lines"),
                contents: bytemuck::cast_slice(&lines),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(buf) = &self.buffer {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..self.count, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_has_twelve_axis_aligned_edges_of_correct_length() {
        let dims = GridDimensions {
            width: 4,
            height: 6,
            depth: 8,
        };
        let v = bbox_lines(dims);
        assert_eq!(v.len(), 24);
        let mut lengths = [0usize; 3];
        for e in v.as_chunks::<2>().0 {
            let d: Vec<f32> = (0..3)
                .map(|i| (e[1].position[i] - e[0].position[i]).abs())
                .collect();
            assert_eq!(
                d.iter().filter(|&&x| x > 0.0).count(),
                1,
                "edge must follow one axis"
            );
            let axis = d.iter().position(|&x| x > 0.0).unwrap_or(0);
            lengths[axis] += 1;
            assert_eq!(e[0].color, AXIS_COLORS[axis]);
            assert_eq!(d[axis], [4.0, 6.0, 8.0][axis]);
        }
        assert_eq!(lengths, [4, 4, 4]);
    }
}
