//! Color-mapper dock: discrete palette and multi-stop gradient editors.

use super::UiModel;
use crate::render::palette::{ColorMappingStrategy, Rgba};
use egui::{DragValue, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Discrete,
    Gradient,
}

/// Editable copy of both palette kinds, so switching modes does not lose work.
#[derive(Debug, Clone)]
pub struct ColorEditor {
    pub mode: Mode,
    pub min_state: u8,
    pub max_state: u8,
    pub stops: Vec<(f32, Rgba)>,
    pub entries: Vec<(u8, Rgba)>,
}

impl ColorEditor {
    pub fn from_strategy(s: &ColorMappingStrategy) -> Self {
        let mut e = Self {
            mode: Mode::Gradient,
            min_state: 1,
            max_state: 255,
            stops: vec![(0.0, [0.1, 0.4, 1.0, 1.0]), (1.0, [1.0, 0.3, 0.1, 1.0])],
            entries: vec![(1, [1.0, 1.0, 1.0, 1.0])],
        };
        e.load(s);
        e
    }

    pub fn load(&mut self, s: &ColorMappingStrategy) {
        match s {
            ColorMappingStrategy::Gradient {
                min_state,
                max_state,
                stops,
            } => {
                self.mode = Mode::Gradient;
                (self.min_state, self.max_state, self.stops) =
                    (*min_state, *max_state, stops.clone());
            }
            ColorMappingStrategy::Discrete(map) => {
                self.mode = Mode::Discrete;
                self.entries = map.iter().map(|(&k, &c)| (k, c)).collect();
                self.entries.sort_by_key(|e| e.0);
            }
        }
    }

    pub fn strategy(&self) -> ColorMappingStrategy {
        match self.mode {
            Mode::Gradient => {
                ColorMappingStrategy::gradient(self.min_state, self.max_state, self.stops.clone())
            }
            Mode::Discrete => {
                ColorMappingStrategy::Discrete(self.entries.iter().copied().collect())
            }
        }
    }
}

pub fn draw(ui: &mut Ui, m: &mut UiModel) {
    ui.heading("Color Mapper");
    let c = &mut m.colors;
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui
            .radio_value(&mut c.mode, Mode::Gradient, "Gradient")
            .changed();
        changed |= ui
            .radio_value(&mut c.mode, Mode::Discrete, "Discrete")
            .changed();
    });
    match c.mode {
        Mode::Gradient => {
            ui.horizontal(|ui| {
                ui.label("Min");
                changed |= ui
                    .add(DragValue::new(&mut c.min_state).range(0..=255))
                    .changed();
                ui.label("Max");
                changed |= ui
                    .add(DragValue::new(&mut c.max_state).range(0..=255))
                    .changed();
            });
            let mut remove = None;
            let n = c.stops.len();
            for (i, (pos, color)) in c.stops.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(DragValue::new(pos).range(0.0..=1.0).speed(0.01))
                        .changed();
                    changed |= ui.color_edit_button_rgba_unmultiplied(color).changed();
                    if n > 1 && ui.small_button("x").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                c.stops.remove(i);
                changed = true;
            }
            if ui.small_button("+ stop").clicked() {
                c.stops.push((1.0, [1.0, 1.0, 1.0, 1.0]));
                changed = true;
            }
            // Keep stops ordered by position after edits.
            c.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Mode::Discrete => {
            let mut remove = None;
            for (i, (state, color)) in c.entries.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let mut visible = color[3] > 0.0;
                    if ui
                        .checkbox(&mut visible, "")
                        .on_hover_text("Visible")
                        .changed()
                    {
                        color[3] = if visible { 1.0 } else { 0.0 };
                        changed = true;
                    }
                    changed |= ui.add(DragValue::new(state).range(1..=255)).changed();
                    changed |= ui.color_edit_button_rgba_unmultiplied(color).changed();
                    if ui.small_button("x").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                c.entries.remove(i);
                changed = true;
            }
            if ui.small_button("+ state").clicked() {
                let next = c
                    .entries
                    .iter()
                    .map(|e| e.0)
                    .max()
                    .map_or(1, |s| s.saturating_add(1));
                c.entries.push((next, [0.8, 0.8, 0.8, 1.0]));
                changed = true;
            }
            ui.small("Unlisted states render light gray. Untick a state (or set its alpha to 0) to hide it.");
        }
    }
    if changed {
        m.visuals_dirty = true;
    }
}
