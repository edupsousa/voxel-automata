//! Pure simulation logic: grid buffers, boundary geometry, snapshot I/O.
//! Must never depend on wgpu, winit or egui.

pub mod config;
pub mod grid;
pub mod neighborhood;
pub mod seed;
pub mod settings;
pub mod sim;
pub mod snapshot;

pub use grid::{BoundaryMode, GridDimensions};
