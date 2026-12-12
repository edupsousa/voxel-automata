//! Double-buffer controller and Rayon execution engine.
//!
//! The read buffer is an `Arc<Vec<u8>>` so script engines and renderers can hold a
//! cheap `'static` handle to generation `t` while generation `t + 1` is being written.

use crate::grid::{BoundaryMode, GridDimensions, GridError};
use crate::neighborhood::count_moore_nonzero;
use rayon::prelude::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct StepStats {
    pub duration: Duration,
    pub active_cells: usize,
}

#[derive(Debug)]
pub struct Simulation {
    dims: GridDimensions,
    boundary: BoundaryMode<u8>,
    current: Arc<Vec<u8>>,
    next: Vec<u8>,
    generation: u64,
}

impl Simulation {
    /// Creates an all-dead simulation.
    pub fn new(dims: GridDimensions, boundary: BoundaryMode<u8>) -> Result<Self, GridError> {
        let n = dims
            .checked_total_cells()
            .ok_or(GridError::InvalidDimensions(
                dims.width,
                dims.height,
                dims.depth,
            ))?;
        Ok(Self {
            dims,
            boundary,
            current: Arc::new(vec![0; n]),
            next: vec![0; n],
            generation: 0,
        })
    }

    pub fn from_cells(
        dims: GridDimensions,
        boundary: BoundaryMode<u8>,
        cells: Vec<u8>,
    ) -> Result<Self, GridError> {
        let mut sim = Self::new(dims, boundary)?;
        sim.replace_cells(cells)?;
        Ok(sim)
    }

    pub fn dims(&self) -> GridDimensions {
        self.dims
    }

    pub fn boundary(&self) -> BoundaryMode<u8> {
        self.boundary
    }

    pub fn set_boundary(&mut self, boundary: BoundaryMode<u8>) {
        self.boundary = boundary;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn set_generation(&mut self, generation: u64) {
        self.generation = generation;
    }

    /// Read-only cells of the current generation.
    pub fn current(&self) -> &[u8] {
        &self.current
    }

    /// Cheap shared handle to the current generation's cells.
    pub fn shared_current(&self) -> Arc<Vec<u8>> {
        Arc::clone(&self.current)
    }

    /// Mutable cells (copy-on-write if a shared handle is still alive).
    pub fn cells_mut(&mut self) -> &mut [u8] {
        Arc::make_mut(&mut self.current).as_mut_slice()
    }

    pub fn replace_cells(&mut self, cells: Vec<u8>) -> Result<(), GridError> {
        let expected = self.dims.total_cells();
        if cells.len() != expected {
            return Err(GridError::LengthMismatch {
                expected,
                actual: cells.len(),
            });
        }
        self.current = Arc::new(cells);
        Ok(())
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<u8> {
        self.dims
            .contains(x, y, z)
            .then(|| self.current.get(self.dims.linear_index(x, y, z)).copied())
            .flatten()
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, value: u8) -> bool {
        if !self.dims.contains(x, y, z) {
            return false;
        }
        let i = self.dims.linear_index(x, y, z);
        match self.cells_mut().get_mut(i) {
            Some(c) => {
                *c = value;
                true
            }
            None => false,
        }
    }

    pub fn count_active(&self) -> usize {
        self.current.par_iter().filter(|&&c| c != 0).count()
    }

    /// Advances one generation. `rule(x, y, z, state)` returns the next state.
    ///
    /// Rows (`x`-runs) are the unit of parallelism, so planar grids parallelize too.
    /// Output depends only on the read buffer, so it is independent of thread count.
    /// With `skip_quiescent`, dead cells whose 26 neighbors are all dead get `0` without
    /// calling `rule` (only valid if the rule maps that context to `0`).
    /// On `Err` the simulation is left untouched.
    pub fn step_parallel<E, F>(&mut self, skip_quiescent: bool, rule: F) -> Result<StepStats, E>
    where
        E: Send,
        F: Fn(usize, usize, usize, u8) -> Result<u8, E> + Sync,
    {
        let start = Instant::now();
        let (dims, mode) = (self.dims, self.boundary);
        let (w, h) = (dims.width, dims.height);
        let cur: &[u8] = &self.current;

        self.next
            .par_chunks_exact_mut(w)
            .zip(cur.par_chunks_exact(w))
            .enumerate()
            .with_min_len((4096 / w).max(1))
            .try_for_each(|(row, (out, src))| {
                let (z, y) = (row / h, row % h);
                for (x, (slot, &state)) in out.iter_mut().zip(src).enumerate() {
                    *slot = if skip_quiescent
                        && state == 0
                        && count_moore_nonzero(cur, dims, mode, x, y, z) == 0
                    {
                        0
                    } else {
                        rule(x, y, z, state)?
                    };
                }
                Ok(())
            })?;

        let n = self.next.len();
        let new_current = Arc::new(std::mem::take(&mut self.next));
        let old = std::mem::replace(&mut self.current, new_current);
        // Recycle the old buffer; if a shared handle is still alive, allocate instead.
        self.next = Arc::try_unwrap(old).unwrap_or_else(|_| vec![0; n]);
        self.generation += 1;
        let active_cells = self.count_active();
        Ok(StepStats {
            duration: start.elapsed(),
            active_cells,
        })
    }
}
