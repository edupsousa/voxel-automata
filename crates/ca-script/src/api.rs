//! `CellContext` and the Rhai API bindings.
//!
//! Rhai needs `'static` registered types, so a script's `ctx` is a small `Copy` handle
//! (position + state) and the read-only grid lives in a [`GridView`] captured by the
//! registered functions. No per-cell allocation or reference counting happens.

use ca_core::grid::{BoundaryMode, GridDimensions};
use ca_core::neighborhood::{
    cell_at, count_moore, count_moore_2d, count_moore_2d_nonzero, count_moore_nonzero,
    count_von_neumann,
};
use rhai::Engine;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Per-cell handle passed to `fn step(ctx)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellContext {
    pub x: usize,
    pub y: usize,
    pub z: usize,
    pub current_state: u8,
}

/// Read-only view of generation `t`.
#[derive(Debug, Clone)]
pub struct GridView {
    dims: GridDimensions,
    boundary: BoundaryMode<u8>,
    cells: Arc<Vec<u8>>,
}

/// Signature shared by the `ca_core::neighborhood` counters that take a target state.
type CountFn = fn(&[u8], GridDimensions, BoundaryMode<u8>, usize, usize, usize, u8) -> u8;

fn to_isize(v: i64) -> isize {
    v.clamp(isize::MIN as i64, isize::MAX as i64) as isize
}

fn to_state(v: i64) -> Option<u8> {
    u8::try_from(v).ok()
}

impl GridView {
    pub fn new(dims: GridDimensions, boundary: BoundaryMode<u8>, cells: Arc<Vec<u8>>) -> Self {
        Self {
            dims,
            boundary,
            cells,
        }
    }

    pub fn neighbor(&self, c: &CellContext, dx: i64, dy: i64, dz: i64) -> i64 {
        let at = |base: usize, d: i64| (base as isize).saturating_add(to_isize(d));
        i64::from(cell_at(
            &self.cells,
            self.dims,
            self.boundary,
            at(c.x, dx),
            at(c.y, dy),
            at(c.z, dz),
        ))
    }

    fn count(&self, c: &CellContext, target: i64, f: CountFn) -> i64 {
        // A target outside 0..=255 can never match.
        to_state(target).map_or(0, |t| {
            i64::from(f(&self.cells, self.dims, self.boundary, c.x, c.y, c.z, t))
        })
    }
}

/// Registers `CellContext` and its methods on `engine`. If `position_flag` is set, it is
/// raised whenever a script reads `x()`, `y()` or `z()` (used by the quiescence probe).
pub fn register_api(
    engine: &mut Engine,
    view: Arc<GridView>,
    position_flag: Option<Arc<AtomicBool>>,
) {
    engine.register_type_with_name::<CellContext>("CellContext");
    engine.register_fn("state", |c: &mut CellContext| i64::from(c.current_state));

    macro_rules! coord {
        ($name:literal, $field:ident) => {{
            let flag = position_flag.clone();
            engine.register_fn($name, move |c: &mut CellContext| {
                if let Some(f) = &flag {
                    f.store(true, Ordering::Relaxed);
                }
                c.$field as i64
            });
        }};
    }
    coord!("x", x);
    coord!("y", y);
    coord!("z", z);

    let v = Arc::clone(&view);
    engine.register_fn(
        "neighbor",
        move |c: &mut CellContext, dx: i64, dy: i64, dz: i64| v.neighbor(c, dx, dy, dz),
    );
    let v = Arc::clone(&view);
    engine.register_fn("count_moore", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_moore)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_von_neumann", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_von_neumann)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_moore_2d", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_moore_2d)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_moore_nonzero", move |c: &mut CellContext| {
        i64::from(count_moore_nonzero(
            &v.cells, v.dims, v.boundary, c.x, c.y, c.z,
        ))
    });
    let v = view;
    engine.register_fn("count_moore_2d_nonzero", move |c: &mut CellContext| {
        i64::from(count_moore_2d_nonzero(
            &v.cells, v.dims, v.boundary, c.x, c.y, c.z,
        ))
    });
}
