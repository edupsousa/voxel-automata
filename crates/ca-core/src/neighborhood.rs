//! Coordinate resolution and 26-Moore / 6-Von Neumann neighborhood gatherers.

use crate::grid::BoundaryMode;

#[inline(always)]
pub fn resolve_coord(coord: isize, max: usize, mode: BoundaryMode<u8>) -> Option<usize> {
    if coord >= 0 && (coord as usize) < max {
        Some(coord as usize)
    } else {
        match mode {
            BoundaryMode::Toroidal => Some(coord.rem_euclid(max as isize) as usize),
            BoundaryMode::Bounded { .. } => None,
        }
    }
}

// TODO(phase 1): count_moore, count_moore_nonzero, count_von_neumann.
