//! Instanced unit-cube geometry, CPU-side instance building, and pipeline state.

use super::palette::ColorMappingStrategy;
use ca_core::GridDimensions;
use rayon::prelude::*;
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

/// Alpha applied to toroidal ghost cells.
pub const GHOST_ALPHA: f32 = 0.15;

fn instance_at([x, y, z]: [isize; 3], dims: GridDimensions, color: [f32; 4]) -> VoxelInstance {
    let half = [
        dims.width as f32 * 0.5,
        dims.height as f32 * 0.5,
        dims.depth as f32 * 0.5,
    ];
    VoxelInstance {
        position: [
            x as f32 + 0.5 - half[0],
            y as f32 + 0.5 - half[1],
            z as f32 + 0.5 - half[2],
        ],
        color,
        scale: 1.0,
    }
}

fn color_table(palette: &ColorMappingStrategy) -> Vec<[f32; 4]> {
    // Per-state cache: palette lookups are the hot part of the build loops.
    (0..=u8::MAX).map(|s| palette.color_for(s)).collect()
}

/// Builds one instance per visible (non-zero state, non-transparent color) cell inside `clip`. The lattice is centered on the
/// origin; each cell is a unit cube. Z-slices are built in parallel, in order.
pub fn build_instances(
    cells: &[u8],
    dims: GridDimensions,
    palette: &ColorMappingStrategy,
    clip: &ClipBounds,
) -> Vec<VoxelInstance> {
    let hi = [
        clip.max[0].min(dims.width.saturating_sub(1)),
        clip.max[1].min(dims.height.saturating_sub(1)),
        clip.max[2].min(dims.depth.saturating_sub(1)),
    ];
    let colors = color_table(palette);
    let slices: Vec<Vec<VoxelInstance>> = (clip.min[2]..=hi[2])
        .into_par_iter()
        .map(|z| {
            let mut out = Vec::new();
            for y in clip.min[1]..=hi[1] {
                let row = dims.linear_index(0, y, z);
                for x in clip.min[0]..=hi[0] {
                    let Some(&state) = cells.get(row + x) else {
                        continue;
                    };
                    let c = colors[usize::from(state)];
                    if state != 0 && c[3] > 0.0 {
                        out.push(instance_at([x as isize, y as isize, z as isize], dims, c));
                    }
                }
            }
            out
        })
        .collect();
    slices.concat()
}

/// Toroidal ghost layer: a one-cell shell around the lattice showing the wrapped cell on
/// the opposite side, at [`GHOST_ALPHA`]. Cells whose source lies outside `clip` are hidden.
pub fn build_ghost_instances(
    cells: &[u8],
    dims: GridDimensions,
    palette: &ColorMappingStrategy,
    clip: &ClipBounds,
) -> Vec<VoxelInstance> {
    let (w, h, d) = (
        dims.width as isize,
        dims.height as isize,
        dims.depth as isize,
    );
    let colors = color_table(palette);
    let in_clip = |p: [usize; 3]| (0..3).all(|a| p[a] >= clip.min[a] && p[a] <= clip.max[a]);
    let mut out = Vec::new();
    let mut visit = |gx: isize, gy: isize, gz: isize| {
        let src = [
            gx.rem_euclid(w) as usize,
            gy.rem_euclid(h) as usize,
            gz.rem_euclid(d) as usize,
        ];
        let Some(&state) = cells.get(dims.linear_index(src[0], src[1], src[2])) else {
            return;
        };
        let mut c = colors[usize::from(state)];
        if state != 0 && c[3] > 0.0 && in_clip(src) {
            c[3] *= GHOST_ALPHA;
            out.push(instance_at([gx, gy, gz], dims, c));
        }
    };
    for gz in -1..=d {
        let z_edge = gz == -1 || gz == d;
        for gy in -1..=h {
            let y_edge = gy == -1 || gy == h;
            if z_edge || y_edge {
                (-1..=w).for_each(|gx| visit(gx, gy, gz));
            } else {
                visit(-1, gy, gz);
                visit(w, gy, gz);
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

/// Growable GPU instance buffer.
struct InstanceBuffer {
    buf: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

const INSTANCE_STRIDE: u64 = size_of::<VoxelInstance>() as u64;
const MIN_CAPACITY: usize = 1024;

impl InstanceBuffer {
    fn new(device: &wgpu::Device, label: &'static str) -> Self {
        Self {
            buf: Self::alloc(device, label, MIN_CAPACITY),
            capacity: MIN_CAPACITY,
            count: 0,
        }
    }

    fn alloc(device: &wgpu::Device, label: &'static str, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity as u64 * INSTANCE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Grows geometrically (capped by the device limit) instead of being sized for the
    /// worst case `W*H*D`, which would exceed buffer limits on large lattices.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &'static str,
        instances: &[VoxelInstance],
    ) {
        let max_instances = (device.limits().max_buffer_size / INSTANCE_STRIDE) as usize;
        let n = instances.len().min(max_instances);
        if n > self.capacity {
            self.capacity = n.next_power_of_two().min(max_instances).max(n);
            self.buf = Self::alloc(device, label, self.capacity);
        }
        if n > 0 {
            queue.write_buffer(&self.buf, 0, bytemuck::cast_slice(&instances[..n]));
        }
        self.count = n as u32;
    }
}

pub struct VoxelPipeline {
    opaque: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    main: InstanceBuffer,
    /// Voxels with alpha below 1, drawn after the opaque ones and sorted far to near.
    translucent: InstanceBuffer,
    translucent_cpu: Vec<VoxelInstance>,
    /// Eye position the translucent buffer is sorted for; `None` when it needs a re-sort.
    sorted_for: Option<[f32; 3]>,
    ghosts: InstanceBuffer,
    uploads: u64,
}

/// Colors at or above this alpha count as opaque.
const OPAQUE_ALPHA: f32 = 0.999;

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
        let make = |label: &'static str, depth_write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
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
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };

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
            opaque: make("voxel pipeline", true),
            // Translucent ghosts test depth but must not occlude what is behind them.
            ghost: make("ghost pipeline", false),
            vertex_buf,
            index_buf,
            main: InstanceBuffer::new(device, "voxel instances"),
            translucent: InstanceBuffer::new(device, "translucent instances"),
            translucent_cpu: Vec::new(),
            sorted_for: None,
            ghosts: InstanceBuffer::new(device, "ghost instances"),
            uploads: 0,
        }
    }

    /// Replaces all instance data. Call only when the lattice or visuals changed.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[VoxelInstance],
        ghosts: &[VoxelInstance],
    ) {
        let (solid, glass): (Vec<VoxelInstance>, Vec<VoxelInstance>) =
            instances.iter().partition(|i| i.color[3] >= OPAQUE_ALPHA);
        self.main.upload(device, queue, "voxel instances", &solid);
        self.translucent_cpu = glass;
        self.sorted_for = None;
        self.ghosts.upload(device, queue, "ghost instances", ghosts);
        self.uploads += 1;
    }

    /// Orders the translucent voxels far to near for `eye`, so blending composes correctly
    /// from any side. Cheap when nothing moved.
    pub fn sort_translucent(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, eye: [f32; 3]) {
        if self.translucent_cpu.is_empty() {
            self.translucent.count = 0;
            return;
        }
        if self.sorted_for == Some(eye) {
            return;
        }
        let dist = |i: &VoxelInstance| {
            (0..3)
                .map(|a| (i.position[a] - eye[a]).powi(2))
                .sum::<f32>()
        };
        self.translucent_cpu
            .par_sort_unstable_by(|a, b| dist(b).total_cmp(&dist(a)));
        self.translucent.upload(
            device,
            queue,
            "translucent instances",
            &self.translucent_cpu,
        );
        self.sorted_for = Some(eye);
    }

    pub fn upload_count(&self) -> u64 {
        self.uploads
    }

    pub fn instance_count(&self) -> u32 {
        self.main.count + self.translucent.count
    }

    pub fn ghost_count(&self) -> u32 {
        self.ghosts.count
    }

    fn draw_set(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        set: &InstanceBuffer,
    ) {
        if set.count == 0 {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.set_vertex_buffer(1, set.buf.slice(..));
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..36, 0, 0..set.count);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_set(pass, &self.opaque, &self.main);
    }

    /// Draws the translucent voxels; call after [`Self::draw`] and [`Self::sort_translucent`].
    pub fn draw_translucent(&self, pass: &mut wgpu::RenderPass<'_>) {
        // Like the ghosts: depth-tested against the solid scene but never occluding.
        self.draw_set(pass, &self.ghost, &self.translucent);
    }

    pub fn draw_ghosts(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_set(pass, &self.ghost, &self.ghosts);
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
        let p = ColorMappingStrategy::gradient(1, 3, vec![(0.0, [0.5; 4]), (1.0, [1.0; 4])]);
        let inst = build_instances(&[1, 3], d, &p, &ClipBounds::full(d));
        assert_eq!(inst[0].color, [0.5; 4]);
        assert_eq!(inst[1].color, [1.0; 4]);
    }

    #[test]
    fn hidden_states_produce_no_instances() {
        let d = dims(4, 1, 1);
        let p = ColorMappingStrategy::Discrete(
            [(1, [1.0, 0.0, 0.0, 0.0]), (2, [0.0, 1.0, 0.0, 1.0])]
                .into_iter()
                .collect(),
        );
        let cells = [1, 2, 1, 2];
        let inst = build_instances(&cells, d, &p, &ClipBounds::full(d));
        assert_eq!(inst.len(), 2);
        assert!(inst.iter().all(|i| i.color == [0.0, 1.0, 0.0, 1.0]));
        let g = build_ghost_instances(&cells, d, &p, &ClipBounds::full(d));
        assert!(
            g.iter().all(|i| i.color[0] == 0.0),
            "ghosts must skip hidden states too"
        );
    }

    #[test]
    fn ghosts_mirror_opposite_faces_at_reduced_alpha() {
        let d = dims(4, 4, 4);
        let mut cells = vec![0u8; 64];
        cells[d.linear_index(3, 1, 1)] = 1; // +X face cell
        let p = ColorMappingStrategy::default();
        let g = build_ghost_instances(&cells, d, &p, &ClipBounds::full(d));
        // Appears once, at x = -1 (just outside the low X face).
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].position, [-2.5, -0.5, -0.5]);
        assert!((g[0].color[3] - GHOST_ALPHA).abs() < 1e-6);
    }

    #[test]
    fn interior_cells_have_no_ghosts_and_corners_have_seven() {
        let d = dims(5, 5, 5);
        let p = ColorMappingStrategy::default();
        let mut cells = vec![0u8; 125];
        cells[d.linear_index(2, 2, 2)] = 1;
        assert!(build_ghost_instances(&cells, d, &p, &ClipBounds::full(d)).is_empty());
        cells[d.linear_index(2, 2, 2)] = 0;
        cells[d.linear_index(0, 0, 0)] = 1;
        // A corner cell is visible from 7 of the 8 octants around the lattice.
        assert_eq!(
            build_ghost_instances(&cells, d, &p, &ClipBounds::full(d)).len(),
            7
        );
    }

    #[test]
    fn ghost_shell_count_on_full_lattice() {
        let d = dims(3, 4, 5);
        let cells = vec![1u8; d.total_cells()];
        let shell = (3 + 2) * (4 + 2) * (5 + 2) - d.total_cells();
        let g = build_ghost_instances(
            &cells,
            d,
            &ColorMappingStrategy::default(),
            &ClipBounds::full(d),
        );
        assert_eq!(g.len(), shell);
    }

    #[test]
    fn ghosts_respect_clipping() {
        let d = dims(4, 4, 4);
        let mut cells = vec![0u8; 64];
        cells[d.linear_index(3, 1, 1)] = 1;
        let clip = ClipBounds {
            min: [0, 0, 0],
            max: [2, 3, 3],
        };
        let g = build_ghost_instances(&cells, d, &ColorMappingStrategy::default(), &clip);
        assert!(g.is_empty(), "source cell is clipped away, so is its ghost");
    }

    #[test]
    fn parallel_build_preserves_order() {
        let d = dims(6, 5, 4);
        let cells: Vec<u8> = (0..d.total_cells()).map(|i| (i % 3) as u8).collect();
        let inst = build_instances(
            &cells,
            d,
            &ColorMappingStrategy::default(),
            &ClipBounds::full(d),
        );
        let expected: Vec<[f32; 3]> = (0..d.depth)
            .flat_map(|z| (0..d.height).flat_map(move |y| (0..d.width).map(move |x| (x, y, z))))
            .filter(|&(x, y, z)| cells[d.linear_index(x, y, z)] != 0)
            .map(|(x, y, z)| {
                [
                    x as f32 - 3.0 + 0.5,
                    y as f32 - 2.5 + 0.5,
                    z as f32 - 2.0 + 0.5,
                ]
            })
            .collect();
        assert_eq!(
            inst.iter().map(|i| i.position).collect::<Vec<_>>(),
            expected
        );
    }
}
