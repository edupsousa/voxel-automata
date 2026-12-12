//! Grid dimensions, boundary modes and the flat `Grid<T>` buffer.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridDimensions {
    pub width: usize,
    pub height: usize,
    pub depth: usize,
}

impl GridDimensions {
    #[inline(always)]
    pub fn linear_index(&self, x: usize, y: usize, z: usize) -> usize {
        z * (self.width * self.height) + y * self.width + x
    }

    #[inline(always)]
    pub fn total_cells(&self) -> usize {
        self.width * self.height * self.depth
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoundaryMode<T> {
    Toroidal,
    Bounded { border_state: T },
}

// TODO(phase 1): Grid<T> flat buffer with get/set and constructors.
