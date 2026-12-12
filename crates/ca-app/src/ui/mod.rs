//! egui docks: transport/controls, rule editor, slice sliders, color mapper.
//!
//! The UI is a pure function of [`UiModel`]: drawing mutates the model's settings and
//! returns [`Action`]s for the app to carry out (talking to the worker, GPU, or disk).

pub mod colors;
pub mod controls;
pub mod editor;
pub mod slices;

use crate::render::camera::ViewPreset;
use crate::render::palette::ColorMappingStrategy;
use crate::render::voxel::ClipBounds;
use ca_core::GridDimensions;
use ca_core::seed::{SeedKind, Style};
use ca_script::engine::ScriptDiagnostic;
use egui::{Panel, Rect};

/// Live numbers shown in the HUD.
#[derive(Debug, Clone, Copy, Default)]
pub struct Metrics {
    pub generation: u64,
    pub active: usize,
    pub total: usize,
    pub step_ms: f64,
    pub fps: f64,
    pub playing: bool,
    pub instances: u32,
    pub ghosts: u32,
    pub uploads: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Play(bool),
    Step,
    ResetToInitial,
    /// `None` = uncapped.
    SetTps(Option<f64>),
    ApplyRule,
    LoadPreset(usize),
    Seed,
    Resize,
    SetBoundary,
    CameraPreset(ViewPreset),
    FrameCamera,
    SaveSnapshot,
    LoadSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedShape {
    Random,
    Box,
    Sphere,
    Point,
    Clear,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeedParams {
    pub shape: SeedShape,
    pub rng_seed: u64,
    pub density_percent: f32,
    pub box_size: [usize; 3],
    pub radius: f32,
    pub wireframe: bool,
    pub state: u8,
}

impl Default for SeedParams {
    fn default() -> Self {
        Self {
            shape: SeedShape::Random,
            rng_seed: 1,
            density_percent: 15.0,
            box_size: [8, 8, 8],
            radius: 8.0,
            wireframe: false,
            state: 1,
        }
    }
}

impl SeedParams {
    pub fn kind(&self) -> SeedKind {
        let style = if self.wireframe {
            Style::Wireframe
        } else {
            Style::Solid
        };
        match self.shape {
            SeedShape::Random => SeedKind::Random {
                seed: self.rng_seed,
                density_percent: f64::from(self.density_percent),
            },
            SeedShape::Box => SeedKind::Box {
                size: self.box_size,
                style,
            },
            SeedShape::Sphere => SeedKind::Sphere {
                radius: f64::from(self.radius),
                style,
            },
            SeedShape::Point => SeedKind::Point,
            SeedShape::Clear => SeedKind::Clear,
        }
    }
}

pub struct UiModel {
    // Transport
    pub tps: f32,
    pub uncapped: bool,
    // Grid
    pub dims: GridDimensions,
    pub dim_inputs: [usize; 3],
    pub toroidal: bool,
    pub border_state: u8,
    pub seed: SeedParams,
    // Slice isolation
    pub clip: ClipBounds,
    // View
    pub show_ghosts: bool,
    pub show_bounding_box: bool,
    // Colors
    pub colors: colors::ColorEditor,
    // Rule editor
    pub script: String,
    pub preset_index: usize,
    pub diagnostic: Option<ScriptDiagnostic>,
    pub rule_status: String,
    // Misc
    pub snapshot_message: String,
    pub runtime_error: Option<String>,
    /// Remaining area for the 3D scene, in egui points. Updated by [`UiModel::draw`].
    pub viewport: Rect,
    /// Set when anything affecting instance data (clip, colors, ghosts) changed.
    pub visuals_dirty: bool,
}

impl UiModel {
    pub fn new(dims: GridDimensions, palette: &ColorMappingStrategy, script: String) -> Self {
        Self {
            tps: 30.0,
            uncapped: false,
            dims,
            dim_inputs: [dims.width, dims.height, dims.depth],
            toroidal: true,
            border_state: 0,
            seed: SeedParams::default(),
            clip: ClipBounds::full(dims),
            show_ghosts: false,
            show_bounding_box: true,
            colors: colors::ColorEditor::from_strategy(palette),
            script,
            preset_index: 0,
            diagnostic: None,
            rule_status: String::new(),
            snapshot_message: String::new(),
            runtime_error: None,
            viewport: Rect::NOTHING,
            visuals_dirty: true,
        }
    }

    /// Adopts a new lattice size: resets the inputs and the clipping box.
    pub fn set_dims(&mut self, dims: GridDimensions) {
        self.dims = dims;
        self.dim_inputs = [dims.width, dims.height, dims.depth];
        self.clip = ClipBounds::full(dims);
        self.visuals_dirty = true;
    }

    pub fn boundary(&self) -> ca_core::BoundaryMode<u8> {
        if self.toroidal {
            ca_core::BoundaryMode::Toroidal
        } else {
            ca_core::BoundaryMode::Bounded {
                border_state: self.border_state,
            }
        }
    }

    /// Draws every dock and returns the actions the user triggered.
    pub fn draw(&mut self, ui: &mut egui::Ui, metrics: &Metrics) -> Vec<Action> {
        let mut actions = Vec::new();
        Panel::top("transport").show(ui, |ui| {
            controls::transport(ui, self, metrics, &mut actions)
        });
        Panel::left("left").default_size(270.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                controls::grid_config(ui, self, &mut actions);
                ui.separator();
                slices::draw(ui, self);
                ui.separator();
                controls::view_options(ui, self, &mut actions);
            });
        });
        Panel::right("right").default_size(250.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                controls::active_state(ui, metrics);
                ui.separator();
                colors::draw(ui, self);
                ui.separator();
                controls::snapshots(ui, self, &mut actions);
            });
        });
        Panel::bottom("editor")
            .resizable(true)
            .default_size(230.0)
            .show(ui, |ui| editor::draw(ui, self, metrics, &mut actions));
        self.viewport = ui.available_rect_before_wrap();
        actions
    }
}
