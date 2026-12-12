//! Top-level state coordinating the simulation, input and renderer.

use crate::render::Renderer;
use crate::render::camera::{Camera, ViewPreset};
use crate::render::context::GpuContext;
use crate::render::palette::ColorMappingStrategy;
use crate::render::voxel::{ClipBounds, build_instances};
use anyhow::{Context, Result};
use ca_core::sim::Simulation;
use ca_core::{BoundaryMode, GridDimensions};
use ca_script::engine::{RuleSlot, step_simulation};
use ca_script::presets;
use glam::Vec3;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const ORBIT_RADIANS_PER_PX: f32 = 0.005;
const PIXELS_PER_SCROLL_NOTCH: f32 = 40.0;
const AUTO_STEP_INTERVAL: Duration = Duration::from_millis(100);
const TITLE_REFRESH: Duration = Duration::from_millis(500);
const DEMO_SIZE: usize = 32;

#[derive(Debug, Default, Clone)]
pub struct Options {
    pub max_frames: Option<u64>,
    pub start_playing: bool,
}

pub struct App {
    opts: Options,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            state: None,
            error: None,
        }
    }

    pub fn take_error(&mut self) -> Option<anyhow::Error> {
        self.error.take()
    }
}

/// Alternating 3D checkerboard. Live cells carry state `1 + y`, so a gradient palette
/// shows a vertical color sweep.
fn checkerboard(dims: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; dims.total_cells()];
    for z in 0..dims.depth {
        for y in 0..dims.height {
            for x in 0..dims.width {
                if (x + y + z) % 2 == 0 {
                    cells[dims.linear_index(x, y, z)] = u8::try_from(1 + y).unwrap_or(u8::MAX);
                }
            }
        }
    }
    cells
}

#[derive(Default)]
struct Pointer {
    left: bool,
    pan: bool,
    last: Option<PhysicalPosition<f64>>,
}

struct State {
    window: Arc<Window>,
    gpu: GpuContext,
    renderer: Renderer,
    camera: Camera,
    sim: Simulation,
    rule: RuleSlot,
    palette: ColorMappingStrategy,
    clip: ClipBounds,
    /// Set whenever instance data must be rebuilt and re-uploaded.
    instances_dirty: bool,
    playing: bool,
    last_step: Instant,
    pointer: Pointer,
    frames: u64,
    fps_frames: u32,
    fps_since: Instant,
    last_step_ms: f64,
}

impl State {
    fn new(window: Arc<Window>, opts: &Options) -> Result<Self> {
        let gpu = GpuContext::new(Arc::clone(&window))?;
        eprintln!(
            "GPU: {} ({:?}), surface {:?}",
            gpu.adapter_info.name, gpu.adapter_info.backend, gpu.config.format
        );
        let mut renderer = Renderer::new(&gpu);

        let dims = GridDimensions {
            width: DEMO_SIZE,
            height: DEMO_SIZE,
            depth: DEMO_SIZE,
        };
        let sim = Simulation::from_cells(dims, BoundaryMode::Toroidal, checkerboard(dims))
            .context("allocating demo grid")?;
        let mut rule = RuleSlot::new();
        rule.apply(presets::LIFE_3D_5766.source)
            .map_err(|e| anyhow::anyhow!("preset rule failed to compile: {e}"))?;

        let mut camera = Camera::default();
        camera.set_aspect(gpu.config.width, gpu.config.height);
        camera.frame(Vec3::new(
            dims.width as f32,
            dims.height as f32,
            dims.depth as f32,
        ));
        renderer.set_dims(&gpu, dims);

        let palette = ColorMappingStrategy::gradient(
            1,
            DEMO_SIZE as u8,
            vec![
                (0.0, [0.15, 0.35, 1.0, 1.0]),
                (0.5, [0.2, 0.9, 0.45, 1.0]),
                (1.0, [1.0, 0.8, 0.1, 1.0]),
            ],
        );
        Ok(Self {
            window,
            gpu,
            renderer,
            camera,
            clip: ClipBounds::full(dims),
            sim,
            rule,
            palette,
            instances_dirty: true,
            playing: opts.start_playing,
            last_step: Instant::now(),
            pointer: Pointer::default(),
            frames: 0,
            fps_frames: 0,
            fps_since: Instant::now(),
            last_step_ms: 0.0,
        })
    }

    fn reset_demo(&mut self) {
        let dims = self.sim.dims();
        if self.sim.replace_cells(checkerboard(dims)).is_ok() {
            self.sim.set_generation(0);
            self.instances_dirty = true;
        }
    }

    fn step_once(&mut self) {
        let Some(rule) = self.rule.active() else {
            return;
        };
        match step_simulation(&mut self.sim, &rule) {
            Ok(stats) => {
                self.last_step_ms = stats.duration.as_secs_f64() * 1e3;
                self.instances_dirty = true;
            }
            Err(e) => {
                eprintln!("simulation stopped: {e}");
                self.playing = false;
            }
        }
    }

    fn handle_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Digit1 => self.camera.apply_preset(ViewPreset::Isometric),
            KeyCode::Digit2 => self.camera.apply_preset(ViewPreset::Front),
            KeyCode::Digit3 => self.camera.apply_preset(ViewPreset::Top),
            KeyCode::Digit4 => self.camera.apply_preset(ViewPreset::Side),
            KeyCode::KeyF => {
                let d = self.sim.dims();
                self.camera
                    .frame(Vec3::new(d.width as f32, d.height as f32, d.depth as f32));
            }
            KeyCode::KeyB => {
                let show = !self.renderer.show_bounding_box();
                self.renderer.set_show_bounding_box(show);
            }
            KeyCode::Space => self.playing = !self.playing,
            KeyCode::KeyN => self.step_once(),
            KeyCode::KeyR => self.reset_demo(),
            _ => {}
        }
    }

    fn handle_cursor(&mut self, pos: PhysicalPosition<f64>) {
        if let Some(last) = self.pointer.last {
            let (dx, dy) = ((pos.x - last.x) as f32, (pos.y - last.y) as f32);
            if self.pointer.left {
                self.camera.orbit(dx, dy, ORBIT_RADIANS_PER_PX);
            } else if self.pointer.pan {
                self.camera.pan(dx, dy, self.gpu.config.height as f32);
            }
        }
        self.pointer.last = Some(pos);
    }

    fn redraw(&mut self) {
        if self.playing && self.last_step.elapsed() >= AUTO_STEP_INTERVAL {
            self.last_step = Instant::now();
            self.step_once();
        }
        // GPU instance buffers are rebuilt only when the lattice or visuals changed.
        if self.instances_dirty {
            let instances = build_instances(
                self.sim.current(),
                self.sim.dims(),
                &self.palette,
                &self.clip,
            );
            self.renderer.upload_instances(&self.gpu, &instances);
            self.instances_dirty = false;
        }
        if self.renderer.render(&mut self.gpu, &self.camera) {
            self.frames += 1;
            self.fps_frames += 1;
        }
        self.refresh_title();
    }

    fn refresh_title(&mut self) {
        let elapsed = self.fps_since.elapsed();
        if elapsed < TITLE_REFRESH {
            return;
        }
        let fps = f64::from(self.fps_frames) / elapsed.as_secs_f64();
        self.window.set_title(&format!(
            "CA Workbench | gen {} | instances {} | uploads {} | step {:.2} ms | {:.0} FPS{}",
            self.sim.generation(),
            self.renderer.instance_count(),
            self.renderer.upload_count(),
            self.last_step_ms,
            fps,
            if self.playing { "" } else { " | paused" },
        ));
        self.fps_frames = 0;
        self.fps_since = Instant::now();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("CA Workbench")
            .with_inner_size(LogicalSize::new(1280.0, 800.0));
        let result = event_loop
            .create_window(attrs)
            .context("creating window")
            .and_then(|w| State::new(Arc::new(w), &self.opts));
        match result {
            Ok(state) => {
                state.window.request_redraw();
                self.state = Some(state);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(s) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                s.gpu.resize(size.width, size.height);
                s.renderer.resize(&s.gpu);
                s.camera.set_aspect(size.width, size.height);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && !event.repeat {
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::Escape) => event_loop.exit(),
                        PhysicalKey::Code(code) => s.handle_key(code),
                        PhysicalKey::Unidentified(_) => {}
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => s.pointer.left = down,
                    MouseButton::Right | MouseButton::Middle => s.pointer.pan = down,
                    _ => {}
                }
            }
            WindowEvent::CursorMoved { position, .. } => s.handle_cursor(position),
            WindowEvent::CursorLeft { .. } => s.pointer.last = None,
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / PIXELS_PER_SCROLL_NOTCH,
                };
                s.camera.zoom(notches);
            }
            WindowEvent::RedrawRequested => {
                s.redraw();
                if let Some(max) = self.opts.max_frames
                    && s.frames >= max
                {
                    println!(
                        "frames={} generation={} instances={} uploads={}",
                        s.frames,
                        s.sim.generation(),
                        s.renderer.instance_count(),
                        s.renderer.upload_count()
                    );
                    event_loop.exit();
                    return;
                }
                s.window.request_redraw();
            }
            _ => {}
        }
    }
}
