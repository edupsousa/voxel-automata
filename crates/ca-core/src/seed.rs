//! Deterministic procedural seeding.
//!
//! Seeds always *replace* the whole lattice. Random fills hash `(seed, cell index)`, so the
//! result never depends on iteration order or thread count.

use crate::grid::GridDimensions;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    /// Every cell of the shape.
    Solid,
    /// Box: only its 12 edges. Sphere: a one-cell-thick shell.
    Wireframe,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SeedKind {
    /// All cells dead.
    Clear,
    /// Each cell is alive with probability `density_percent` (clamped to `0..=100`).
    Random { seed: u64, density_percent: f64 },
    /// Axis-aligned box of the given full extents (clamped to the lattice), centered.
    Box { size: [usize; 3], style: Style },
    /// Sphere of the given radius in cells, centered.
    Sphere { radius: f64, style: Style },
    /// A single cell at `(W/2, H/2, D/2)` (integer division).
    Point,
}

/// Which generator the seeding UI has selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeedShape {
    Random,
    Box,
    Sphere,
    Point,
    Clear,
}

/// Every seeding option the workbench exposes; persisted in configuration files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedParams {
    pub shape: SeedShape,
    pub rng_seed: u64,
    pub density_percent: f32,
    pub box_size: [usize; 3],
    pub radius: f32,
    pub wireframe: bool,
    /// State written into live cells.
    pub state: u8,
}

impl Default for SeedParams {
    fn default() -> Self {
        Self {
            shape: SeedShape::Random,
            rng_seed: 1,
            density_percent: 15.0,
            box_size: [8, 8, 8],
            radius: 8.0,
            wireframe: false,
            state: 1,
        }
    }
}

impl SeedParams {
    pub fn kind(&self) -> SeedKind {
        let style = if self.wireframe {
            Style::Wireframe
        } else {
            Style::Solid
        };
        match self.shape {
            SeedShape::Random => SeedKind::Random {
                seed: self.rng_seed,
                density_percent: f64::from(self.density_percent),
            },
            SeedShape::Box => SeedKind::Box {
                size: self.box_size,
                style,
            },
            SeedShape::Sphere => SeedKind::Sphere {
                radius: f64::from(self.radius),
                style,
            },
            SeedShape::Point => SeedKind::Point,
            SeedShape::Clear => SeedKind::Clear,
        }
    }
}

/// SplitMix64 finalizer: a fast, well-mixed 64-bit hash.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform value in `[0, 1)` for `(seed, index)`.
fn unit(seed: u64, index: usize) -> f64 {
    let h = mix(seed ^ mix(index as u64));
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Builds a fresh cell buffer for `dims` holding `kind`, with live cells set to `state`.
/// Returns an empty buffer if `dims` is invalid.
pub fn generate(dims: GridDimensions, kind: SeedKind, state: u8) -> Vec<u8> {
    let Some(n) = dims.checked_total_cells() else {
        return Vec::new();
    };
    let mut cells = vec![0u8; n];
    let center = [dims.width / 2, dims.height / 2, dims.depth / 2];
    let extent = [dims.width, dims.height, dims.depth];
    match kind {
        SeedKind::Clear => {}
        SeedKind::Random {
            seed,
            density_percent,
        } => {
            let p = if density_percent.is_nan() {
                0.0
            } else {
                density_percent.clamp(0.0, 100.0) / 100.0
            };
            for (i, c) in cells.iter_mut().enumerate() {
                if unit(seed, i) < p {
                    *c = state;
                }
            }
        }
        SeedKind::Point => cells[dims.linear_index(center[0], center[1], center[2])] = state,
        SeedKind::Box { size, style } => {
            let mut lo = [0usize; 3];
            let mut hi = [0usize; 3];
            for a in 0..3 {
                let s = size[a].clamp(1, extent[a]);
                lo[a] = (center[a] - s / 2).min(extent[a] - s);
                hi[a] = lo[a] + s - 1;
            }
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        let on_edge = |v: usize, a: usize| v == lo[a] || v == hi[a];
                        let edges = [on_edge(x, 0), on_edge(y, 1), on_edge(z, 2)]
                            .into_iter()
                            .filter(|&e| e)
                            .count();
                        if style == Style::Solid || edges >= 2 {
                            cells[dims.linear_index(x, y, z)] = state;
                        }
                    }
                }
            }
        }
        SeedKind::Sphere { radius, style } => {
            let r = if radius.is_finite() {
                radius.max(0.0)
            } else {
                0.0
            };
            let inner = (r - 1.0).max(0.0);
            for z in 0..dims.depth {
                for y in 0..dims.height {
                    for x in 0..dims.width {
                        let d = |v: usize, c: usize| (v as f64 - c as f64).powi(2);
                        let d2 = d(x, center[0]) + d(y, center[1]) + d(z, center[2]);
                        let inside = d2 <= r * r;
                        let shell = inside && (r < 1.0 || d2 > inner * inner);
                        if (style == Style::Solid && inside) || (style == Style::Wireframe && shell)
                        {
                            cells[dims.linear_index(x, y, z)] = state;
                        }
                    }
                }
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dims(w: usize, h: usize, d: usize) -> GridDimensions {
        GridDimensions {
            width: w,
            height: h,
            depth: d,
        }
    }
    fn live(cells: &[u8]) -> usize {
        cells.iter().filter(|&&c| c != 0).count()
    }

    #[test]
    fn clear_and_point() {
        let d = dims(5, 7, 9);
        assert_eq!(live(&generate(d, SeedKind::Clear, 1)), 0);
        let p = generate(d, SeedKind::Point, 3);
        assert_eq!(live(&p), 1);
        assert_eq!(p[d.linear_index(2, 3, 4)], 3);
        // Planar lattice: z = 0.
        let flat = generate(dims(10, 10, 1), SeedKind::Point, 1);
        assert_eq!(flat[dims(10, 10, 1).linear_index(5, 5, 0)], 1);
    }

    #[test]
    fn random_is_deterministic_and_close_to_density() {
        let d = dims(40, 40, 40);
        let kind = SeedKind::Random {
            seed: 1234,
            density_percent: 15.0,
        };
        let a = generate(d, kind, 1);
        assert_eq!(a, generate(d, kind, 1));
        let other = generate(
            d,
            SeedKind::Random {
                seed: 1235,
                density_percent: 15.0,
            },
            1,
        );
        assert_ne!(a, other);
        let frac = live(&a) as f64 / a.len() as f64;
        assert!((frac - 0.15).abs() < 0.01, "density {frac}");
    }

    #[test]
    fn random_density_extremes_and_garbage() {
        let d = dims(8, 8, 8);
        let at = |p: f64| {
            live(&generate(
                d,
                SeedKind::Random {
                    seed: 1,
                    density_percent: p,
                },
                1,
            ))
        };
        assert_eq!(at(0.0), 0);
        assert_eq!(at(100.0), 512);
        assert_eq!(at(250.0), 512);
        assert_eq!(at(-5.0), 0);
        assert_eq!(at(f64::NAN), 0);
    }

    #[test]
    fn solid_and_wireframe_box_counts() {
        let d = dims(20, 20, 20);
        let solid = generate(
            d,
            SeedKind::Box {
                size: [6, 6, 6],
                style: Style::Solid,
            },
            1,
        );
        assert_eq!(live(&solid), 216);
        let wire = generate(
            d,
            SeedKind::Box {
                size: [6, 6, 6],
                style: Style::Wireframe,
            },
            1,
        );
        // 12 edges of 6 cells, corners shared: 12 * (6 - 2) + 8.
        assert_eq!(live(&wire), 56);
        // Oversized boxes clamp to the lattice and stay in bounds.
        let big = generate(
            d,
            SeedKind::Box {
                size: [99, 1, 0],
                style: Style::Solid,
            },
            1,
        );
        assert_eq!(live(&big), 20);
    }

    #[test]
    fn box_is_centered() {
        // Size 4 in a lattice of 10, center 5: spans cells 3..=6 on every axis.
        let d = dims(10, 10, 10);
        let b = generate(
            d,
            SeedKind::Box {
                size: [4, 4, 4],
                style: Style::Solid,
            },
            1,
        );
        for (c, expected) in [(2, 0), (3, 1), (6, 1), (7, 0)] {
            assert_eq!(b[d.linear_index(c, c, c)], expected, "cell {c}");
        }
    }

    #[test]
    fn sphere_solid_contains_shell_and_is_symmetric() {
        let d = dims(21, 21, 21);
        let solid = generate(
            d,
            SeedKind::Sphere {
                radius: 8.0,
                style: Style::Solid,
            },
            1,
        );
        let shell = generate(
            d,
            SeedKind::Sphere {
                radius: 8.0,
                style: Style::Wireframe,
            },
            1,
        );
        assert!(
            live(&solid) > 2000 && live(&solid) < 2400,
            "{}",
            live(&solid)
        );
        assert!(live(&shell) > 0 && live(&shell) < live(&solid));
        assert!(shell.iter().zip(&solid).all(|(s, v)| *s == 0 || *v != 0));
        assert_eq!(solid[d.linear_index(10, 10, 10)], 1);
        assert_eq!(shell[d.linear_index(10, 10, 10)], 0);
        for (a, b) in [(2usize, 18usize), (5, 15)] {
            assert_eq!(
                solid[d.linear_index(a, 10, 10)],
                solid[d.linear_index(b, 10, 10)]
            );
        }
        assert_eq!(
            live(&generate(
                d,
                SeedKind::Sphere {
                    radius: f64::NAN,
                    style: Style::Solid
                },
                1
            )),
            1
        );
    }

    #[test]
    fn invalid_dims_give_empty_buffer() {
        assert!(generate(dims(0, 3, 3), SeedKind::Point, 1).is_empty());
    }
}
