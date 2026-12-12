//! X/Y/Z sub-volume isolation sliders.

use super::UiModel;
use egui::{Slider, Ui};

pub fn draw(ui: &mut Ui, m: &mut UiModel) {
    ui.heading("Slice Isolation");
    let extent = [m.dims.width, m.dims.height, m.dims.depth];
    let mut changed = false;
    for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
        let top = extent[axis].saturating_sub(1);
        ui.label(name);
        let (lo, hi) = (&mut m.clip.min[axis], &mut m.clip.max[axis]);
        let lo_changed = ui.add(Slider::new(lo, 0..=top).text("min")).changed();
        let hi_changed = ui.add(Slider::new(hi, 0..=top).text("max")).changed();
        // Keep min <= max by pushing the other handle along.
        if lo_changed && *lo > *hi {
            *hi = *lo;
        }
        if hi_changed && *hi < *lo {
            *lo = *hi;
        }
        changed |= lo_changed || hi_changed;
    }
    if ui.button("Show all").clicked() {
        m.clip = crate::render::voxel::ClipBounds::full(m.dims);
        changed = true;
    }
    if changed {
        m.visuals_dirty = true;
    }
}
