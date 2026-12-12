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

    /// Overflow-checked cell count; `None` if any axis is zero or the product overflows.
    pub fn checked_total_cells(&self) -> Option<usize> {
        if self.width == 0 || self.height == 0 || self.depth == 0 {
            return None;
        }
        self.width.checked_mul(self.height)?.checked_mul(self.depth)
    }

    #[inline(always)]
    pub fn contains(&self, x: usize, y: usize, z: usize) -> bool {
        x < self.width && y < self.height && z < self.depth
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoundaryMode<T> {
    Toroidal,
    Bounded { border_state: T },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GridError {
    #[error("invalid grid dimensions {0}x{1}x{2} (axes must be >= 1 and fit in memory)")]
    InvalidDimensions(usize, usize, usize),
    #[error("buffer length {actual} does not match dimensions (expected {expected})")]
    LengthMismatch { expected: usize, actual: usize },
}

/// Flat, x-fastest 3D buffer. Index = `z*(W*H) + y*W + x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid<T> {
    dims: GridDimensions,
    cells: Vec<T>,
}

impl<T: Copy> Grid<T> {
    pub fn new(dims: GridDimensions, fill: T) -> Result<Self, GridError> {
        let n = Self::checked_len(dims)?;
        Ok(Self {
            dims,
            cells: vec![fill; n],
        })
    }

    pub fn from_vec(dims: GridDimensions, cells: Vec<T>) -> Result<Self, GridError> {
        let expected = Self::checked_len(dims)?;
        if cells.len() != expected {
            return Err(GridError::LengthMismatch {
                expected,
                actual: cells.len(),
            });
        }
        Ok(Self { dims, cells })
    }

    fn checked_len(d: GridDimensions) -> Result<usize, GridError> {
        d.checked_total_cells()
            .ok_or(GridError::InvalidDimensions(d.width, d.height, d.depth))
    }

    pub fn dims(&self) -> GridDimensions {
        self.dims
    }

    pub fn as_slice(&self) -> &[T] {
        &self.cells
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.cells
    }

    pub fn into_vec(self) -> Vec<T> {
        self.cells
    }

    /// In-bounds read; `None` if out of range.
    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<T> {
        self.dims
            .contains(x, y, z)
            .then(|| self.cells[self.dims.linear_index(x, y, z)])
    }

    /// In-bounds write; returns `false` (no-op) if out of range.
    pub fn set(&mut self, x: usize, y: usize, z: usize, value: T) -> bool {
        if !self.dims.contains(x, y, z) {
            return false;
        }
        let i = self.dims.linear_index(x, y, z);
        self.cells[i] = value;
        true
    }

    pub fn fill(&mut self, value: T) {
        self.cells.fill(value);
    }
}
