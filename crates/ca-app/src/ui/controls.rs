//! Transport bar, grid configuration, seeding, view options, stats and snapshots.

use super::{Action, Metrics, SeedShape, UiModel};
use crate::render::camera::ViewPreset;
use egui::{DragValue, Slider, Ui};

const MAX_AXIS: usize = 512;
const MAX_CELLS_WARN: usize = 64_000_000;

pub fn transport(ui: &mut Ui, m: &mut UiModel, metrics: &Metrics, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if metrics.playing {
            if ui.button("Pause").clicked() {
                out.push(Action::Play(false));
            }
        } else if ui.button("Play").clicked() {
            out.push(Action::Play(true));
        }
        if ui.button("+1 Step").clicked() {
            out.push(Action::Step);
        }
        if ui
            .button("Reset")
            .on_hover_text("Back to the initial state (t = 0)")
            .clicked()
        {
            out.push(Action::ResetToInitial);
        }
        ui.separator();
        ui.label("Speed:");
        let mut changed = ui
            .add_enabled(
                !m.uncapped,
                Slider::new(&mut m.tps, 1.0..=240.0)
                    .logarithmic(true)
                    .suffix(" TPS"),
            )
            .changed();
        changed |= ui.checkbox(&mut m.uncapped, "Max").changed();
        if changed {
            out.push(Action::SetTps((!m.uncapped).then_some(f64::from(m.tps))));
        }
        ui.separator();
        ui.label(format!("Gen: {}", metrics.generation));
        ui.label(format!("Active: {}", metrics.active));
        ui.label(format!("Step: {:.2} ms", metrics.step_ms));
        ui.label(format!("{:.0} FPS", metrics.fps));
    });
}

pub fn grid_config(ui: &mut Ui, m: &mut UiModel, out: &mut Vec<Action>) {
    ui.heading("Grid");
    ui.horizontal(|ui| {
        ui.label("Size");
        for v in &mut m.dim_inputs {
            ui.add(DragValue::new(v).range(1..=MAX_AXIS));
        }
    });
    let cells = m.dim_inputs.iter().product::<usize>();
    if cells > MAX_CELLS_WARN {
        ui.colored_label(
            egui::Color32::YELLOW,
            format!("{cells} cells needs a lot of memory"),
        );
    }
    if ui.button("Apply size (clears grid)").clicked() {
        out.push(Action::Resize);
    }
    ui.horizontal(|ui| {
        let a = ui.radio_value(&mut m.toroidal, true, "Toroidal").changed();
        let b = ui.radio_value(&mut m.toroidal, false, "Bounded").changed();
        if a || b {
            out.push(Action::SetBoundary);
        }
    });
    if !m.toroidal {
        ui.horizontal(|ui| {
            ui.label("Border state");
            if ui
                .add(DragValue::new(&mut m.border_state).range(0..=255))
                .changed()
            {
                out.push(Action::SetBoundary);
            }
        });
    }

    ui.separator();
    ui.heading("Seed");
    let s = &mut m.seed;
    egui::ComboBox::from_id_salt("seed-shape")
        .selected_text(format!("{:?}", s.shape))
        .show_ui(ui, |ui| {
            for shape in [
                SeedShape::Random,
                SeedShape::Box,
                SeedShape::Sphere,
                SeedShape::Point,
                SeedShape::Clear,
            ] {
                ui.selectable_value(&mut s.shape, shape, format!("{shape:?}"));
            }
        });
    match s.shape {
        SeedShape::Random => {
            ui.horizontal(|ui| {
                ui.label("RNG seed");
                ui.add(DragValue::new(&mut s.rng_seed));
            });
            ui.add(
                Slider::new(&mut s.density_percent, 0.0..=100.0)
                    .suffix(" %")
                    .text("density"),
            );
        }
        SeedShape::Box => {
            ui.horizontal(|ui| {
                ui.label("Size");
                for v in &mut s.box_size {
                    ui.add(DragValue::new(v).range(1..=MAX_AXIS));
                }
            });
        }
        SeedShape::Sphere => {
            ui.add(Slider::new(&mut s.radius, 1.0..=128.0).text("radius"));
        }
        SeedShape::Point | SeedShape::Clear => {}
    }
    if matches!(s.shape, SeedShape::Box | SeedShape::Sphere) {
        ui.checkbox(&mut s.wireframe, "Wireframe / shell");
    }
    if !matches!(s.shape, SeedShape::Clear) {
        ui.horizontal(|ui| {
            ui.label("Cell state");
            ui.add(DragValue::new(&mut s.state).range(1..=255));
        });
    }
    let label = if s.shape == SeedShape::Clear {
        "Clear grid"
    } else {
        "Seed grid"
    };
    if ui.button(label).clicked() {
        out.push(Action::Seed);
    }
}

pub fn view_options(ui: &mut Ui, m: &mut UiModel, out: &mut Vec<Action>) {
    ui.heading("View");
    if ui
        .checkbox(&mut m.show_ghosts, "Show ghost layers")
        .changed()
    {
        m.visuals_dirty = true;
    }
    ui.checkbox(&mut m.show_bounding_box, "Show bounding box");
    ui.horizontal_wrapped(|ui| {
        for (label, p) in [
            ("Iso", ViewPreset::Isometric),
            ("Front XY", ViewPreset::Front),
            ("Top XZ", ViewPreset::Top),
            ("Side ZY", ViewPreset::Side),
        ] {
            if ui.button(label).clicked() {
                out.push(Action::CameraPreset(p));
            }
        }
        if ui.button("Frame").clicked() {
            out.push(Action::FrameCamera);
        }
    });
    ui.small("Drag: orbit. Right-drag: pan. Wheel: zoom.");
}

pub fn active_state(ui: &mut Ui, metrics: &Metrics) {
    ui.heading("Active State");
    ui.label(format!("Total: {}", metrics.active));
    let dense = if metrics.total == 0 {
        0.0
    } else {
        metrics.active as f64 * 100.0 / metrics.total as f64
    };
    ui.label(format!("Dense: {dense:.2}%"));
    ui.small(format!(
        "{} instances, {} ghosts, {} GPU uploads",
        metrics.instances, metrics.ghosts, metrics.uploads
    ));
}

pub fn files(ui: &mut Ui, m: &mut UiModel, out: &mut Vec<Action>) {
    ui.heading("Configuration");
    ui.small("Rule, grid, seed, speed, colors, camera, view and the initial state.");
    ui.horizontal(|ui| {
        if ui.button("Save .caconf").clicked() {
            out.push(Action::SaveConfig);
        }
        if ui.button("Load .caconf").clicked() {
            out.push(Action::LoadConfig);
        }
    });
    ui.add_space(6.0);
    ui.heading("Snapshots");
    ui.small("The current generation only.");
    ui.horizontal(|ui| {
        if ui.button("Save .casnap").clicked() {
            out.push(Action::SaveSnapshot);
        }
        if ui.button("Load .casnap").clicked() {
            out.push(Action::LoadSnapshot);
        }
    });
    if !m.file_message.is_empty() {
        ui.small(&m.file_message);
    }
}
