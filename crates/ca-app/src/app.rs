//! Top-level state coordinating the simulation worker, UI, input and renderer.

use crate::render::camera::{Camera, ViewPreset};
use crate::render::context::GpuContext;
use crate::render::gui::Gui;
use crate::render::palette::ColorMappingStrategy;
use crate::render::voxel::{ClipBounds, build_ghost_instances, build_instances};
use crate::render::{Renderer, Viewport};
use crate::sim_worker::{Command, Frame, SimWorker};
use crate::ui::{Action, Metrics, UiModel};
use anyhow::{Context, Result};
use ca_core::config::WorkbenchConfig;
use ca_core::snapshot::{CameraSettings, Cells, PaletteSettings, Snapshot, VisualizationSettings};
use ca_core::{BoundaryMode, GridDimensions};
use ca_script::engine::RuleSlot;
use ca_script::presets;
use glam::Vec3;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const ORBIT_RADIANS_PER_PX: f32 = 0.005;
const PIXELS_PER_SCROLL_NOTCH: f32 = 40.0;
const SCREENSHOT_FRAMES: u64 = 120;
const DEFAULT_SIZE: usize = 40;
const DEFAULT_SNAPSHOT_NAME: &str = "simulation_checkpoint.casnap";

#[derive(Debug, Default, Clone)]
pub struct Options {
    pub max_frames: Option<u64>,
    pub start_playing: bool,
    pub show_ghosts: bool,
    /// Snapshot to load at startup (scriptable alternative to the file dialog).
    pub load: Option<PathBuf>,
    /// Snapshot to write when `max_frames` is reached.
    pub save: Option<PathBuf>,
    /// Configuration to load at startup.
    pub config: Option<PathBuf>,
    /// Configuration to write when `max_frames` is reached.
    pub save_config: Option<PathBuf>,
    /// PNG to write from the last frame (`--frames`, default 120).
    pub screenshot: Option<PathBuf>,
    /// Directory receiving `frame_NNNN.png` captures (see `--record`).
    pub record: Option<PathBuf>,
    /// Capture every Nth rendered frame when recording.
    pub record_every: u64,
    /// Camera yaw added after each captured frame, in degrees.
    pub orbit_deg: f32,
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

#[derive(Default)]
struct Pointer {
    left: bool,
    pan: bool,
    /// Cursor position in physical pixels.
    pos: Option<PhysicalPosition<f64>>,
}

/// Result of a background file dialog + file I/O job.
enum SnapEvent {
    Saved(PathBuf),
    Loaded(Box<Snapshot>, PathBuf),
    ConfigLoaded(Box<WorkbenchConfig>, PathBuf),
    Cancelled,
    Failed(String),
}

struct State {
    window: Arc<Window>,
    gpu: GpuContext,
    renderer: Renderer,
    gui: Gui,
    camera: Camera,
    worker: SimWorker,
    rule: RuleSlot,
    model: UiModel,
    frame: Option<Frame>,
    last_version: u64,
    known_dims: GridDimensions,
    /// Set when a snapshot supplied the camera, so resizing does not re-frame over it.
    keep_camera_on_resize: bool,
    /// Slice bounds from a loaded configuration, applied once its lattice size takes effect.
    pending_clip: Option<ClipBounds>,
    last_step_ms: f64,
    pointer: Pointer,
    snap_tx: Sender<SnapEvent>,
    snap_rx: Receiver<SnapEvent>,
    frames: u64,
    recorded: u32,
    fps_frames: u32,
    fps_since: Instant,
    fps: f64,
}

/// Shows a save dialog, then serializes and writes the file, all off the render thread.
fn spawn_save(
    tx: Sender<SnapEvent>,
    filter_name: &'static str,
    ext: &'static str,
    default_name: &'static str,
    make_bytes: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
) {
    std::thread::spawn(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(filter_name, &[ext])
            .set_file_name(default_name)
            .save_file()
        else {
            let _ = tx.send(SnapEvent::Cancelled);
            return;
        };
        let result = make_bytes().and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string()));
        let _ = tx.send(match result {
            Ok(()) => SnapEvent::Saved(path),
            Err(e) => SnapEvent::Failed(format!("save failed: {e}")),
        });
    });
}

/// Shows an open dialog, then reads and parses the file, all off the render thread.
fn spawn_load(
    tx: Sender<SnapEvent>,
    filter_name: &'static str,
    ext: &'static str,
    parse: impl FnOnce(&[u8], PathBuf) -> Result<SnapEvent, String> + Send + 'static,
) {
    std::thread::spawn(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(filter_name, &[ext])
            .pick_file()
        else {
            let _ = tx.send(SnapEvent::Cancelled);
            return;
        };
        let result = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| parse(&b, path));
        let _ = tx.send(result.unwrap_or_else(|e| SnapEvent::Failed(format!("load failed: {e}"))));
    });
}

fn extent(d: GridDimensions) -> Vec3 {
    Vec3::new(d.width as f32, d.height as f32, d.depth as f32)
}

impl State {
    fn new(window: Arc<Window>, opts: &Options) -> Result<Self> {
        let gpu = GpuContext::new(Arc::clone(&window))?;
        eprintln!(
            "GPU: {} ({:?}), surface {:?}",
            gpu.adapter_info.name, gpu.adapter_info.backend, gpu.config.format
        );
        let renderer = Renderer::new(&gpu);
        let gui = Gui::new(&window, &gpu);

        let dims = GridDimensions {
            width: DEFAULT_SIZE,
            height: DEFAULT_SIZE,
            depth: DEFAULT_SIZE,
        };
        let worker = SimWorker::spawn(dims, BoundaryMode::Toroidal).map_err(anyhow::Error::msg)?;
        let palette = ColorMappingStrategy::default();
        let mut model = UiModel::new(dims, &palette, presets::LIFE_3D_5766.source.to_string());
        model.seed.density_percent = 15.0;
        model.preset_index = presets::ALL
            .iter()
            .position(|p| p.name == presets::LIFE_3D_5766.name)
            .unwrap_or(0);
        model.show_ghosts = opts.show_ghosts;
        model.seed.shape = crate::ui::SeedShape::Random;

        let (snap_tx, snap_rx) = channel();
        let mut s = Self {
            window,
            gpu,
            renderer,
            gui,
            camera: Camera::default(),
            worker,
            rule: RuleSlot::new(),
            model,
            frame: None,
            last_version: 0,
            known_dims: dims,
            keep_camera_on_resize: false,
            pending_clip: None,
            last_step_ms: 0.0,
            pointer: Pointer::default(),
            snap_tx,
            snap_rx,
            frames: 0,
            recorded: 0,
            fps_frames: 0,
            fps_since: Instant::now(),
            fps: 0.0,
        };
        s.camera.frame(extent(dims));
        s.renderer.set_dims(&s.gpu, dims);
        s.apply_rule();
        s.worker.send(Command::SetTps(Some(f64::from(s.model.tps))));
        s.worker.send(Command::Seed {
            kind: s.model.seed.kind(),
            state: s.model.seed.state,
        });
        if let Some(path) = &opts.load {
            let snap = std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|b| Snapshot::from_bytes(&b).map_err(|e| e.to_string()))
                .map_err(|e| anyhow::anyhow!("loading {}: {e}", path.display()))?;
            s.apply_snapshot(snap)
                .map_err(|e| anyhow::anyhow!("applying snapshot: {e}"))?;
        }
        if let Some(path) = &opts.config {
            let cfg = std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|b| WorkbenchConfig::from_bytes(&b).map_err(|e| e.to_string()))
                .map_err(|e| anyhow::anyhow!("loading {}: {e}", path.display()))?;
            s.set_config_title(path);
            s.apply_config(cfg)
                .map_err(|e| anyhow::anyhow!("applying configuration: {e}"))?;
        }
        if opts.start_playing {
            s.worker.send(Command::Play(true));
        }
        Ok(s)
    }

    // ---- Rule handling ----

    /// Compiles the editor text. On failure the previous rule keeps running.
    fn apply_rule(&mut self) {
        match self.rule.apply(&self.model.script) {
            Ok(()) => {
                self.model.diagnostic = None;
                self.model.runtime_error = None;
                self.model.rule_status = "OK".into();
                if let Some(rule) = self.rule.active() {
                    self.worker.send(Command::SetRule(rule));
                }
            }
            Err(d) => self.model.diagnostic = Some(d),
        }
    }

    // ---- Snapshots ----

    fn current_snapshot(&self) -> Option<Snapshot> {
        let frame = self.frame.as_ref()?;
        let boundary = match self.model.boundary() {
            BoundaryMode::Toroidal => BoundaryMode::Toroidal,
            BoundaryMode::Bounded { border_state } => BoundaryMode::Bounded {
                border_state: u16::from(border_state),
            },
        };
        Some(Snapshot {
            dims: frame.dims,
            boundary,
            cells: Cells::U8(frame.cells.as_ref().clone()),
            rule_script: self.rule.active().map(|r| r.source().to_string()),
            visualization: VisualizationSettings {
                palette: PaletteSettings::from(&self.model.colors.strategy()),
                camera: Some(self.camera_settings()),
            },
        })
    }

    fn save_snapshot(&mut self) {
        let Some(snap) = self.current_snapshot() else {
            self.model.file_message = "nothing to save yet".into();
            return;
        };
        spawn_save(
            self.snap_tx.clone(),
            "CA snapshot",
            "casnap",
            DEFAULT_SNAPSHOT_NAME,
            move || snap.to_bytes().map_err(|e| e.to_string()),
        );
    }

    fn load_snapshot(&mut self) {
        spawn_load(
            self.snap_tx.clone(),
            "CA snapshot",
            "casnap",
            |bytes, path| {
                Snapshot::from_bytes(bytes)
                    .map(|s| SnapEvent::Loaded(Box::new(s), path))
                    .map_err(|e| e.to_string())
            },
        );
    }

    /// Shows the current configuration file's name in the window title.
    fn set_config_title(&self, path: &std::path::Path) {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.window.set_title(&format!("{name} - CA Workbench"));
    }

    fn handle_snap_event(&mut self, ev: SnapEvent) {
        match ev {
            SnapEvent::Cancelled => {}
            SnapEvent::Saved(p) => {
                self.model.file_message = format!("saved {}", p.display());
                if p.extension().is_some_and(|e| e == "caconf") {
                    self.set_config_title(&p);
                }
            }
            SnapEvent::Failed(e) => self.model.file_message = e,
            SnapEvent::ConfigLoaded(cfg, path) => match self.apply_config(*cfg) {
                Ok(()) => {
                    self.model.file_message = format!("loaded {}", path.display());
                    self.set_config_title(&path);
                }
                Err(e) => self.model.file_message = format!("load failed: {e}"),
            },
            SnapEvent::Loaded(snap, path) => match self.apply_snapshot(*snap) {
                Ok(()) => self.model.file_message = format!("loaded {}", path.display()),
                Err(e) => self.model.file_message = format!("load failed: {e}"),
            },
        }
    }

    fn apply_snapshot(&mut self, snap: Snapshot) -> Result<(), String> {
        let Cells::U8(cells) = snap.cells else {
            return Err("16-bit cell snapshots are not supported by this build".into());
        };
        let boundary = match snap.boundary {
            BoundaryMode::Toroidal => BoundaryMode::Toroidal,
            BoundaryMode::Bounded { border_state } => BoundaryMode::Bounded {
                border_state: u8::try_from(border_state)
                    .map_err(|_| format!("border state {border_state} does not fit in 8 bits"))?,
            },
        };
        self.model.toroidal = matches!(boundary, BoundaryMode::Toroidal);
        if let BoundaryMode::Bounded { border_state } = boundary {
            self.model.border_state = border_state;
        }
        self.model
            .colors
            .load(&ColorMappingStrategy::from(&snap.visualization.palette));
        self.model.visuals_dirty = true;
        if let Some(c) = snap.visualization.camera {
            self.camera.target = Vec3::from(c.target);
            self.camera.yaw = c.yaw;
            self.camera.pitch = c.pitch;
            self.camera.distance = c.distance;
            self.keep_camera_on_resize = true;
        }
        if let Some(src) = snap.rule_script {
            self.model.script = src;
            self.apply_rule();
        }
        self.worker.send(Command::Load {
            dims: snap.dims,
            boundary,
            cells,
        });
        Ok(())
    }

    // ---- Configurations ----

    fn current_config(&self) -> Option<WorkbenchConfig> {
        let frame = self.frame.as_ref()?;
        let m = &self.model;
        Some(WorkbenchConfig {
            dims: frame.dims,
            boundary: m.boundary(),
            rule_script: m.script.clone(),
            seed: m.seed.clone(),
            tps: m.tps,
            uncapped: m.uncapped,
            palette: PaletteSettings::from(&m.colors.strategy()),
            camera: Some(self.camera_settings()),
            clip_min: m.clip.min.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            clip_max: m.clip.max.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            show_ghosts: m.show_ghosts,
            show_bounding_box: m.show_bounding_box,
            initial_cells: frame.initial.as_ref().clone(),
        })
    }

    fn camera_settings(&self) -> CameraSettings {
        CameraSettings {
            target: self.camera.target.to_array(),
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            distance: self.camera.distance,
        }
    }

    /// Restores a whole setup. The simulation returns to the configuration's initial state,
    /// paused at generation 0.
    fn apply_config(&mut self, c: WorkbenchConfig) -> Result<(), String> {
        let d = c.dims;
        if d.checked_total_cells() != Some(c.initial_cells.len()) {
            return Err("initial state does not match the lattice size".into());
        }
        let m = &mut self.model;
        m.tps = if c.tps.is_finite() {
            c.tps.clamp(1.0, 240.0)
        } else {
            30.0
        };
        m.uncapped = c.uncapped;
        m.seed = c.seed;
        match c.boundary {
            BoundaryMode::Toroidal => m.toroidal = true,
            BoundaryMode::Bounded { border_state } => {
                m.toroidal = false;
                m.border_state = border_state;
            }
        }
        m.colors.load(&ColorMappingStrategy::from(&c.palette));
        m.show_ghosts = c.show_ghosts;
        m.show_bounding_box = c.show_bounding_box;
        m.visuals_dirty = true;
        if let Some(cam) = c.camera {
            self.camera.target = Vec3::from(cam.target);
            self.camera.yaw = cam.yaw;
            self.camera.pitch = cam.pitch;
            self.camera.distance = cam.distance;
            self.keep_camera_on_resize = true;
        }

        // Slice bounds, clamped to the lattice they will apply to.
        let top = [d.width, d.height, d.depth].map(|n| n.saturating_sub(1));
        let mut clip = ClipBounds {
            min: [0; 3],
            max: top,
        };
        for a in 0..3 {
            clip.max[a] = (c.clip_max[a] as usize).min(top[a]);
            clip.min[a] = (c.clip_min[a] as usize).min(clip.max[a]);
        }
        if d == self.known_dims {
            self.model.clip = clip;
        } else {
            self.pending_clip = Some(clip);
        }

        self.worker.send(Command::SetTps(
            (!self.model.uncapped).then_some(f64::from(self.model.tps)),
        ));
        self.model.script = c.rule_script;
        self.apply_rule();
        self.worker.send(Command::Load {
            dims: d,
            boundary: self.model.boundary(),
            cells: c.initial_cells,
        });
        Ok(())
    }

    fn save_config(&mut self) {
        let Some(cfg) = self.current_config() else {
            self.model.file_message = "nothing to save yet".into();
            return;
        };
        spawn_save(
            self.snap_tx.clone(),
            "Workbench configuration",
            "caconf",
            "workbench.caconf",
            move || cfg.to_bytes().map_err(|e| e.to_string()),
        );
    }

    fn load_config(&mut self) {
        spawn_load(
            self.snap_tx.clone(),
            "Workbench configuration",
            "caconf",
            |bytes, path| {
                WorkbenchConfig::from_bytes(bytes)
                    .map(|c| SnapEvent::ConfigLoaded(Box::new(c), path))
                    .map_err(|e| e.to_string())
            },
        );
    }

    // ---- Actions from the UI ----

    fn perform(&mut self, action: Action) {
        match action {
            Action::Play(p) => self.worker.send(Command::Play(p)),
            Action::Step => self.worker.send(Command::Step),
            Action::ResetToInitial => self.worker.send(Command::ResetToInitial),
            Action::SetTps(t) => self.worker.send(Command::SetTps(t)),
            Action::ApplyRule => self.apply_rule(),
            Action::LoadPreset(i) => {
                if let Some(p) = presets::ALL.get(i) {
                    self.model.script = p.source.to_string();
                    self.apply_rule();
                }
            }
            Action::Seed => {
                let (kind, state) = (self.model.seed.kind(), self.model.seed.state);
                self.worker.send(Command::Seed { kind, state });
            }
            Action::Resize => {
                let [w, h, d] = self.model.dim_inputs;
                self.keep_camera_on_resize = false;
                self.worker.send(Command::Resize(GridDimensions {
                    width: w,
                    height: h,
                    depth: d,
                }));
            }
            Action::SetBoundary => self
                .worker
                .send(Command::SetBoundary(self.model.boundary())),
            Action::CameraPreset(p) => self.camera.apply_preset(p),
            Action::FrameCamera => self.camera.frame(extent(self.model.dims)),
            Action::SaveConfig => self.save_config(),
            Action::LoadConfig => self.load_config(),
            Action::SaveSnapshot => self.save_snapshot(),
            Action::LoadSnapshot => self.load_snapshot(),
        }
    }

    // ---- Input ----

    fn viewport_points(&self) -> egui::Rect {
        self.model.viewport
    }

    fn cursor_in_viewport(&self) -> bool {
        let ppp = f64::from(self.gui_ppp());
        self.pointer.pos.is_some_and(|p| {
            self.viewport_points()
                .contains(egui::pos2((p.x / ppp) as f32, (p.y / ppp) as f32))
        })
    }

    fn gui_ppp(&self) -> f32 {
        self.gui.pixels_per_point()
    }

    fn handle_key(&mut self, code: KeyCode) {
        if self.gui.wants_keyboard() {
            return;
        }
        match code {
            KeyCode::Digit1 => self.camera.apply_preset(ViewPreset::Isometric),
            KeyCode::Digit2 => self.camera.apply_preset(ViewPreset::Front),
            KeyCode::Digit3 => self.camera.apply_preset(ViewPreset::Top),
            KeyCode::Digit4 => self.camera.apply_preset(ViewPreset::Side),
            KeyCode::KeyF => self.perform(Action::FrameCamera),
            KeyCode::KeyN => self.perform(Action::Step),
            KeyCode::KeyR => self.perform(Action::ResetToInitial),
            KeyCode::Space => {
                let playing = self.worker.is_playing();
                self.perform(Action::Play(!playing));
            }
            _ => {}
        }
    }

    fn handle_cursor(&mut self, pos: PhysicalPosition<f64>) {
        if let Some(last) = self.pointer.pos {
            let (dx, dy) = ((pos.x - last.x) as f32, (pos.y - last.y) as f32);
            if self.pointer.left {
                self.camera.orbit(dx, dy, ORBIT_RADIANS_PER_PX);
            } else if self.pointer.pan {
                self.camera.pan(dx, dy, self.gpu.config.height as f32);
            }
        }
        self.pointer.pos = Some(pos);
    }

    // ---- Frame ----

    fn pull_worker_state(&mut self) {
        if let Some(frame) = self.worker.poll_frame() {
            if frame.step_ms > 0.0 {
                self.last_step_ms = frame.step_ms;
            }
            if frame.dims != self.known_dims {
                self.known_dims = frame.dims;
                self.model.set_dims(frame.dims);
                self.renderer.set_dims(&self.gpu, frame.dims);
                if !self.keep_camera_on_resize {
                    self.camera.frame(extent(frame.dims));
                }
                self.keep_camera_on_resize = false;
                if let Some(clip) = self.pending_clip.take() {
                    self.model.clip = clip;
                }
            }
            self.frame = Some(frame);
        }
        if let Some(err) = self.worker.take_errors().pop() {
            self.model.runtime_error = Some(err);
        }
        while let Ok(ev) = self.snap_rx.try_recv() {
            self.handle_snap_event(ev);
        }
    }

    fn metrics(&self) -> Metrics {
        let (generation, active, total) = self.frame.as_ref().map_or((0, 0, 0), |f| {
            (f.generation, f.active, f.dims.total_cells())
        });
        Metrics {
            generation,
            active,
            total,
            step_ms: self.last_step_ms,
            fps: self.fps,
            playing: self.worker.is_playing(),
            instances: self.renderer.instance_count(),
            ghosts: self.renderer.ghost_count(),
            uploads: self.renderer.upload_count(),
        }
    }

    fn redraw(&mut self) {
        self.pull_worker_state();

        let metrics = self.metrics();
        let mut actions = Vec::new();
        let mut model = std::mem::replace(
            &mut self.model,
            UiModel::new(
                self.known_dims,
                &ColorMappingStrategy::default(),
                String::new(),
            ),
        );
        let gui_frame = self
            .gui
            .run(&self.window, |ui| actions = model.draw(ui, &metrics));
        self.model = model;
        for a in actions {
            self.perform(a);
        }
        self.renderer
            .set_show_bounding_box(self.model.show_bounding_box);
        let ghosts_on = self.model.show_ghosts && self.model.toroidal;
        self.renderer.set_show_ghosts(ghosts_on);

        // GPU instance buffers are rebuilt only when the lattice or visuals changed.
        let version = self.frame.as_ref().map_or(0, |f| f.version);
        if version != self.last_version || self.model.visuals_dirty {
            if let Some(f) = &self.frame {
                let palette = self.model.colors.strategy();
                let inst = build_instances(&f.cells, f.dims, &palette, &self.model.clip);
                let ghosts = if ghosts_on {
                    build_ghost_instances(&f.cells, f.dims, &palette, &self.model.clip)
                } else {
                    Vec::new()
                };
                self.renderer.upload_instances(&self.gpu, &inst, &ghosts);
            }
            self.last_version = version;
            self.model.visuals_dirty = false;
        }

        let ppp = gui_frame.pixels_per_point;
        let r = self.model.viewport;
        let viewport = Viewport {
            x: r.min.x * ppp,
            y: r.min.y * ppp,
            w: r.width() * ppp,
            h: r.height() * ppp,
        };
        self.camera
            .set_aspect(viewport.w.max(1.0) as u32, viewport.h.max(1.0) as u32);

        let gui = &mut self.gui;
        let drawn = self
            .renderer
            .render(&mut self.gpu, &self.camera, viewport, &mut |o| {
                gui.paint(o, &gui_frame)
            });
        if drawn {
            self.frames += 1;
            self.fps_frames += 1;
        }
        let elapsed = self.fps_since.elapsed();
        if elapsed.as_secs_f64() >= 0.5 {
            self.fps = f64::from(self.fps_frames) / elapsed.as_secs_f64();
            self.fps_frames = 0;
            self.fps_since = Instant::now();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("CA Workbench")
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            // Captures use a fixed window size so output is reproducible.
            .with_maximized(self.opts.record.is_none() && self.opts.screenshot.is_none());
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
        let consumed = s.gui.on_event(&s.window, &event);
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                s.gpu.resize(size.width, size.height);
                s.renderer.resize(&s.gpu);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && let PhysicalKey::Code(code) = event.physical_key
                {
                    s.handle_key(code);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                // Drags start only over the 3D viewport; releases always end them.
                let allowed = !down || (!consumed && s.cursor_in_viewport());
                if allowed {
                    match button {
                        MouseButton::Left => s.pointer.left = down,
                        MouseButton::Right | MouseButton::Middle => s.pointer.pan = down,
                        _ => {}
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => s.handle_cursor(position),
            WindowEvent::CursorLeft { .. } => s.pointer.pos = None,
            WindowEvent::MouseWheel { delta, .. } => {
                if !consumed && s.cursor_in_viewport() {
                    let notches = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32 / PIXELS_PER_SCROLL_NOTCH,
                    };
                    s.camera.zoom(notches);
                }
            }
            WindowEvent::RedrawRequested => {
                if self.opts.screenshot.is_some()
                    && s.frames + 1 >= self.opts.max_frames.unwrap_or(SCREENSHOT_FRAMES)
                {
                    s.renderer.request_capture();
                }
                let every = self.opts.record_every.max(1);
                if self.opts.record.is_some() && (s.frames + 1) % every == 0 {
                    s.renderer.request_capture();
                }
                s.redraw();
                if let Some(dir) = &self.opts.record
                    && let Some(cap) = s.renderer.take_capture()
                {
                    let path = dir.join(format!("frame_{:04}.png", s.recorded));
                    s.recorded += 1;
                    if let Err(e) = write_png(&path, &cap) {
                        self.error = Some(e);
                        event_loop.exit();
                        return;
                    }
                    let dx = self.opts.orbit_deg.to_radians() / ORBIT_RADIANS_PER_PX;
                    s.camera.orbit(dx, 0.0, ORBIT_RADIANS_PER_PX);
                }
                if let Some(path) = &self.opts.screenshot
                    && let Some(cap) = s.renderer.take_capture()
                {
                    if let Err(e) = write_png(path, &cap) {
                        self.error = Some(e);
                    }
                    event_loop.exit();
                    return;
                }
                if let Some(max) = self.opts.max_frames
                    && s.frames >= max
                {
                    let m = s.metrics();
                    println!(
                        "frames={} generation={} active={} instances={} uploads={}",
                        s.frames, m.generation, m.active, m.instances, m.uploads
                    );
                    if let Some(path) = &self.opts.save {
                        let saved = s
                            .current_snapshot()
                            .ok_or_else(|| "no frame to save".to_string())
                            .and_then(|snap| snap.to_bytes().map_err(|e| e.to_string()))
                            .and_then(|b| std::fs::write(path, b).map_err(|e| e.to_string()));
                        if let Err(e) = saved {
                            self.error = Some(anyhow::anyhow!("saving {}: {e}", path.display()));
                        }
                    }
                    if let Some(path) = &self.opts.save_config {
                        let saved = s
                            .current_config()
                            .ok_or_else(|| "no frame to save".to_string())
                            .and_then(|c| c.to_bytes().map_err(|e| e.to_string()))
                            .and_then(|b| std::fs::write(path, b).map_err(|e| e.to_string()));
                        if let Err(e) = saved {
                            self.error = Some(anyhow::anyhow!("saving {}: {e}", path.display()));
                        }
                    }
                    event_loop.exit();
                    return;
                }
                s.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn write_png(path: &std::path::Path, cap: &crate::render::Capture) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, cap.width, cap.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&cap.rgba)?;
    Ok(())
}
