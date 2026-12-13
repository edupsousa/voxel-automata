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
pub use ca_core::seed::{SeedParams, SeedShape};
use ca_script::engine::ScriptDiagnostic;
use egui::{Panel, Rect};

/// Live numbers shown in the HUD.
#[derive(Debug, Clone, Default)]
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
    pub globals: std::sync::Arc<Vec<(String, String)>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Play(bool),
    Step,
    ResetToInitial,
    /// `None` = uncapped.
    SetTps(Option<f64>),
    ApplyRule,
    Seed,
    Resize,
    SetBoundary,
    CameraPreset(ViewPreset),
    FrameCamera,
    SaveConfig,
    LoadConfig,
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
    /// True while the editor text equals the source of the running rule.
    pub rule_applied: bool,
    pub diagnostic: Option<ScriptDiagnostic>,
    pub rule_status: String,
    // Misc
    pub file_message: String,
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
            rule_applied: true,
            diagnostic: None,
            rule_status: String::new(),
            file_message: String::new(),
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
                controls::files(ui, self, &mut actions);
                ui.separator();
                controls::active_state(ui, metrics);
                ui.separator();
                colors::draw(ui, self);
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
