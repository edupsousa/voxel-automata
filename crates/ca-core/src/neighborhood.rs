//! Coordinate resolution and 26-Moore / 6-Von Neumann neighborhood gatherers.
//!
//! All functions read from a flat `&[u8]` laid out per [`GridDimensions::linear_index`].
//! Out-of-range lookups wrap (toroidal) or yield the constant `border_state` (bounded).
//! Callers must pass `cells.len() == dims.total_cells()` and an in-range `(x, y, z)`.

use crate::grid::{BoundaryMode, GridDimensions};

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

/// State at a possibly out-of-range coordinate, honoring the boundary mode.
#[inline]
pub fn cell_at(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: isize,
    y: isize,
    z: isize,
) -> u8 {
    match (
        resolve_coord(x, dims.width, mode),
        resolve_coord(y, dims.height, mode),
        resolve_coord(z, dims.depth, mode),
    ) {
        (Some(x), Some(y), Some(z)) => cells.get(dims.linear_index(x, y, z)).copied().unwrap_or(0),
        _ => match mode {
            BoundaryMode::Bounded { border_state } => border_state,
            BoundaryMode::Toroidal => 0, // unreachable: toroidal always resolves
        },
    }
}

const MOORE: [(isize, isize, isize); 26] = {
    let mut out = [(0, 0, 0); 26];
    let mut i = 0;
    let mut dz = -1;
    while dz <= 1 {
        let mut dy = -1;
        while dy <= 1 {
            let mut dx = -1;
            while dx <= 1 {
                if dx != 0 || dy != 0 || dz != 0 {
                    out[i] = (dx, dy, dz);
                    i += 1;
                }
                dx += 1;
            }
            dy += 1;
        }
        dz += 1;
    }
    out
};

const MOORE_2D: [(isize, isize, isize); 8] = [
    (-1, -1, 0),
    (0, -1, 0),
    (1, -1, 0),
    (-1, 0, 0),
    (1, 0, 0),
    (-1, 1, 0),
    (0, 1, 0),
    (1, 1, 0),
];

const VON_NEUMANN: [(isize, isize, isize); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];

/// Calls `f` with each neighbor state in `offsets`; takes an interior fast path.
#[inline(always)]
fn for_each_neighbor(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    (x, y, z): (usize, usize, usize),
    offsets: &[(isize, isize, isize)],
    mut f: impl FnMut(u8),
) {
    let interior = x >= 1
        && y >= 1
        && z >= 1
        && x + 1 < dims.width
        && y + 1 < dims.height
        && z + 1 < dims.depth;
    if interior {
        let center = dims.linear_index(x, y, z) as isize;
        let (sy, sz) = (dims.width as isize, (dims.width * dims.height) as isize);
        for &(dx, dy, dz) in offsets {
            if let Some(&v) = cells.get((center + dx + dy * sy + dz * sz) as usize) {
                f(v);
            }
        }
    } else {
        let (x, y, z) = (x as isize, y as isize, z as isize);
        for &(dx, dy, dz) in offsets {
            f(cell_at(cells, dims, mode, x + dx, y + dy, z + dz));
        }
    }
}

/// Number of the 26 Moore neighbors equal to `target_state`.
pub fn count_moore(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: usize,
    y: usize,
    z: usize,
    target_state: u8,
) -> u8 {
    let mut n = 0;
    for_each_neighbor(cells, dims, mode, (x, y, z), &MOORE, |v| {
        n += (v == target_state) as u8
    });
    n
}

/// Number of the 26 Moore neighbors with non-zero state.
pub fn count_moore_nonzero(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: usize,
    y: usize,
    z: usize,
) -> u8 {
    let mut n = 0;
    for_each_neighbor(cells, dims, mode, (x, y, z), &MOORE, |v| {
        n += (v != 0) as u8
    });
    n
}

/// Number of the 6 orthogonal neighbors equal to `target_state`.
pub fn count_von_neumann(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: usize,
    y: usize,
    z: usize,
    target_state: u8,
) -> u8 {
    let mut n = 0;
    for_each_neighbor(cells, dims, mode, (x, y, z), &VON_NEUMANN, |v| {
        n += (v == target_state) as u8
    });
    n
}

/// Number of the 8 in-plane (`dz = 0`) Moore neighbors equal to `target_state`.
///
/// Use this for planar (`D = 1`) rules: on a toroidal `D = 1` grid the 26-neighborhood
/// wraps `z` onto the same layer and counts each in-plane neighbor three times.
pub fn count_moore_2d(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: usize,
    y: usize,
    z: usize,
    target_state: u8,
) -> u8 {
    let mut n = 0;
    for_each_neighbor(cells, dims, mode, (x, y, z), &MOORE_2D, |v| {
        n += (v == target_state) as u8
    });
    n
}

/// Number of the 8 in-plane Moore neighbors with non-zero state.
pub fn count_moore_2d_nonzero(
    cells: &[u8],
    dims: GridDimensions,
    mode: BoundaryMode<u8>,
    x: usize,
    y: usize,
    z: usize,
) -> u8 {
    let mut n = 0;
    for_each_neighbor(cells, dims, mode, (x, y, z), &MOORE_2D, |v| {
        n += (v != 0) as u8
    });
    n
}
