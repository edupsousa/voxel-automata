//! Instanced unit-cube geometry, CPU-side instance building, and pipeline state.

use super::palette::ColorMappingStrategy;
use ca_core::GridDimensions;
use std::mem::size_of;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VoxelInstance {
    pub position: [f32; 3],
    pub color: [f32; 4],
    pub scale: f32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct CubeVertex {
    position: [f32; 3],
    normal: [f32; 3],
}

/// Inclusive visible sub-volume per axis (`[x, y, z]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipBounds {
    pub min: [usize; 3],
    pub max: [usize; 3],
}

impl ClipBounds {
    pub fn full(dims: GridDimensions) -> Self {
        Self {
            min: [0; 3],
            max: [
                dims.width.saturating_sub(1),
                dims.height.saturating_sub(1),
                dims.depth.saturating_sub(1),
            ],
        }
    }
}

/// Builds one instance per non-zero cell inside `clip`. The lattice is centered on the
/// origin; each cell is a unit cube.
pub fn build_instances(
    cells: &[u8],
    dims: GridDimensions,
    palette: &ColorMappingStrategy,
    clip: &ClipBounds,
) -> Vec<VoxelInstance> {
    let mut out = Vec::new();
    let half = [
        dims.width as f32 * 0.5,
        dims.height as f32 * 0.5,
        dims.depth as f32 * 0.5,
    ];
    let hi = [
        clip.max[0].min(dims.width.saturating_sub(1)),
        clip.max[1].min(dims.height.saturating_sub(1)),
        clip.max[2].min(dims.depth.saturating_sub(1)),
    ];
    // Per-state color cache: palette lookups are the hot part of this loop.
    let colors: Vec<_> = (0..=u8::MAX).map(|s| palette.color_for(s)).collect();
    for z in clip.min[2]..=hi[2] {
        for y in clip.min[1]..=hi[1] {
            let row = dims.linear_index(0, y, z);
            for x in clip.min[0]..=hi[0] {
                let Some(&state) = cells.get(row + x) else {
                    continue;
                };
                if state == 0 {
                    continue;
                }
                out.push(VoxelInstance {
                    position: [
                        x as f32 + 0.5 - half[0],
                        y as f32 + 0.5 - half[1],
                        z as f32 + 0.5 - half[2],
                    ],
                    color: colors[usize::from(state)],
                    scale: 1.0,
                });
            }
        }
    }
    out
}

/// 24 vertices (4 per face, flat normals) and 36 counter-clockwise indices.
fn cube_mesh() -> (Vec<CubeVertex>, Vec<u16>) {
    // (normal, u, v) with u x v = normal, so corners wind counter-clockwise from outside.
    const FACES: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    let mut verts = Vec::with_capacity(24);
    let mut idx = Vec::with_capacity(36);
    for (n, u, v) in FACES {
        let base = verts.len() as u16;
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            verts.push(CubeVertex {
                position: std::array::from_fn(|i| 0.5 * (n[i] + su * u[i] + sv * v[i])),
                normal: n,
            });
        }
        idx.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }
    (verts, idx)
}

pub struct VoxelPipeline {
    pipeline: wgpu::RenderPipeline,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    capacity: usize,
    count: u32,
    uploads: u64,
}

const INSTANCE_STRIDE: u64 = size_of::<VoxelInstance>() as u64;
const MIN_CAPACITY: usize = 1024;

impl VoxelPipeline {
    pub fn new(
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/voxel.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("voxel layout"),
            bind_group_layouts: &[Some(camera_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("voxel pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<CubeVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![2 => Float32x3, 3 => Float32x4, 4 => Float32],
                    }),
                ],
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
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let (verts, idx) = cube_mesh();
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube vertices"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube indices"),
            contents: bytemuck::cast_slice(&idx),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            pipeline,
            vertex_buf,
            index_buf,
            instance_buf: Self::alloc(device, MIN_CAPACITY),
            capacity: MIN_CAPACITY,
            count: 0,
            uploads: 0,
        }
    }

    fn alloc(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel instances"),
            size: capacity as u64 * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Replaces the instance data. Call only when the lattice or visuals changed.
    /// The buffer grows geometrically (capped by the device limit) instead of being
    /// sized for the worst case `W*H*D`, which would exceed buffer limits on large lattices.
    /// Returns the number of instances actually stored (it may be truncated at the limit).
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[VoxelInstance],
    ) -> usize {
        let max_instances = (device.limits().max_buffer_size / INSTANCE_STRIDE) as usize;
        let n = instances.len().min(max_instances);
        if n > self.capacity {
            self.capacity = n.next_power_of_two().min(max_instances).max(n);
            self.instance_buf = Self::alloc(device, self.capacity);
        }
        if n > 0 {
            queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&instances[..n]));
        }
        self.count = n as u32;
        self.uploads += 1;
        n
    }

    pub fn upload_count(&self) -> u64 {
        self.uploads
    }

    pub fn instance_count(&self) -> u32 {
        self.count
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.set_vertex_buffer(1, self.instance_buf.slice(..));
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..36, 0, 0..self.count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dims(w: usize, h: usize, d: usize) -> GridDimensions {
        GridDimensions {
            width: w,
            height: h,
            depth: d,
        }
    }

    #[test]
    fn instance_is_tightly_packed() {
        assert_eq!(size_of::<VoxelInstance>(), 32);
    }

    #[test]
    fn cube_faces_wind_counter_clockwise_outward() {
        let (v, idx) = cube_mesh();
        assert_eq!((v.len(), idx.len()), (24, 36));
        for tri in idx.as_chunks::<3>().0 {
            let p: Vec<glam::Vec3> = tri
                .iter()
                .map(|&i| glam::Vec3::from(v[usize::from(i)].position))
                .collect();
            let n = glam::Vec3::from(v[usize::from(tri[0])].normal);
            let geo = (p[1] - p[0]).cross(p[2] - p[0]).normalize();
            assert!(
                (geo - n).length() < 1e-5,
                "winding disagrees with normal {n:?}"
            );
            assert!(p.iter().all(|q| q.abs().max_element() <= 0.5 + 1e-6));
            assert!(p[0].dot(n) > 0.0, "face must lie on the outside");
        }
    }

    #[test]
    fn only_live_cells_become_instances_and_are_centered() {
        let d = dims(4, 4, 4);
        let mut cells = vec![0u8; 64];
        cells[d.linear_index(0, 0, 0)] = 1;
        cells[d.linear_index(3, 3, 3)] = 2;
        let inst = build_instances(
            &cells,
            d,
            &ColorMappingStrategy::default(),
            &ClipBounds::full(d),
        );
        assert_eq!(inst.len(), 2);
        assert_eq!(inst[0].position, [-1.5, -1.5, -1.5]);
        assert_eq!(inst[1].position, [1.5, 1.5, 1.5]);
        assert!(inst.iter().all(|i| i.scale == 1.0));
    }

    #[test]
    fn clipping_limits_each_axis_inclusively() {
        let d = dims(5, 5, 5);
        let cells = vec![1u8; 125];
        let p = ColorMappingStrategy::default();
        let clip = ClipBounds {
            min: [1, 0, 2],
            max: [3, 0, 2],
        };
        assert_eq!(build_instances(&cells, d, &p, &clip).len(), 3);
        let empty = ClipBounds {
            min: [3, 0, 0],
            max: [1, 4, 4],
        };
        assert!(build_instances(&cells, d, &p, &empty).is_empty());
        let oversize = ClipBounds {
            min: [0; 3],
            max: [99; 3],
        };
        assert_eq!(build_instances(&cells, d, &p, &oversize).len(), 125);
    }

    #[test]
    fn colors_come_from_palette() {
        let d = dims(2, 1, 1);
        let p = ColorMappingStrategy::gradient(1, 3, vec![(0.0, [0.0; 4]), (1.0, [1.0; 4])]);
        let inst = build_instances(&[1, 3], d, &p, &ClipBounds::full(d));
        assert_eq!(inst[0].color, [0.0; 4]);
        assert_eq!(inst[1].color, [1.0; 4]);
    }
}
