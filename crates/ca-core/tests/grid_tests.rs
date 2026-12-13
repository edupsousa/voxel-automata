#![allow(clippy::unwrap_used)]
//! Verification Gate 1: toroidal wrapping, bounded clamping, configuration fidelity.
use ca_core::config::{ConfigError, WorkbenchConfig};
use ca_core::grid::{Grid, GridError};
use ca_core::neighborhood::{
    cell_at, count_moore, count_moore_nonzero, count_von_neumann, resolve_coord,
};
use ca_core::seed::SeedParams;
use ca_core::settings::PaletteSettings;
use ca_core::{BoundaryMode, GridDimensions};
use proptest::prelude::*;

fn dims(w: usize, h: usize, d: usize) -> GridDimensions {
    GridDimensions {
        width: w,
        height: h,
        depth: d,
    }
}

/// Grid where every cell holds a unique-ish id derived from its index.
fn id_grid(d: GridDimensions) -> Vec<u8> {
    (0..d.total_cells()).map(|i| (i % 251) as u8 + 1).collect()
}

fn all_dirs() -> Vec<(isize, isize, isize)> {
    let mut v = vec![];
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if (dx, dy, dz) != (0, 0, 0) {
                    v.push((dx, dy, dz));
                }
            }
        }
    }
    assert_eq!(v.len(), 26);
    v
}

#[test]
fn linear_index_layout() {
    let d = dims(4, 3, 2);
    assert_eq!(d.linear_index(1, 2, 1), 12 + 8 + 1);
    assert_eq!(d.total_cells(), 24);
}

#[test]
fn resolve_coord_basics() {
    let t = BoundaryMode::Toroidal;
    assert_eq!(resolve_coord(10, 10, t), Some(0));
    assert_eq!(resolve_coord(-1, 10, t), Some(9));
    assert_eq!(resolve_coord(-11, 10, t), Some(9));
    assert_eq!(resolve_coord(1, 1, t), Some(0));
    let b = BoundaryMode::Bounded { border_state: 0 };
    assert_eq!(resolve_coord(-1, 10, b), None);
    assert_eq!(resolve_coord(10, 10, b), None);
    assert_eq!(resolve_coord(9, 10, b), Some(9));
}

fn check_toroidal_all_directions(d: GridDimensions) {
    let cells = id_grid(d);
    let mode = BoundaryMode::Toroidal;
    for z in 0..d.depth {
        for y in 0..d.height {
            for x in 0..d.width {
                for (dx, dy, dz) in all_dirs() {
                    let ex = (x as isize + dx).rem_euclid(d.width as isize) as usize;
                    let ey = (y as isize + dy).rem_euclid(d.height as isize) as usize;
                    let ez = (z as isize + dz).rem_euclid(d.depth as isize) as usize;
                    let got = cell_at(
                        &cells,
                        d,
                        mode,
                        x as isize + dx,
                        y as isize + dy,
                        z as isize + dz,
                    );
                    assert_eq!(
                        got,
                        cells[d.linear_index(ex, ey, ez)],
                        "({x},{y},{z})+({dx},{dy},{dz})"
                    );
                }
            }
        }
    }
}

#[test]
fn toroidal_wraps_3d_all_26_directions() {
    check_toroidal_all_directions(dims(10, 10, 10));
}

#[test]
fn toroidal_wraps_2d_all_26_directions() {
    check_toroidal_all_directions(dims(10, 10, 1));
}

#[test]
fn toroidal_2d_z_neighbors_are_self() {
    let d = dims(10, 10, 1);
    let cells = id_grid(d);
    let t = BoundaryMode::Toroidal;
    assert_eq!(
        cell_at(&cells, d, t, 3, 4, 1),
        cells[d.linear_index(3, 4, 0)]
    );
    assert_eq!(
        cell_at(&cells, d, t, 3, 4, -1),
        cells[d.linear_index(3, 4, 0)]
    );
    assert_eq!(
        cell_at(&cells, d, t, 10, 0, 0),
        cells[d.linear_index(0, 0, 0)]
    );
    assert_eq!(
        cell_at(&cells, d, t, -1, 0, 0),
        cells[d.linear_index(9, 0, 0)]
    );
}

#[test]
fn bounded_out_of_range_returns_border_state() {
    let d = dims(10, 10, 10);
    let cells = id_grid(d);
    let mode = BoundaryMode::Bounded { border_state: 7 };
    for (x, y, z) in [
        (-1, 0, 0),
        (10, 5, 5),
        (0, -1, 0),
        (5, 10, 5),
        (0, 0, -1),
        (5, 5, 10),
        (-1, -1, -1),
    ] {
        assert_eq!(cell_at(&cells, d, mode, x, y, z), 7);
    }
    assert_eq!(
        cell_at(&cells, d, mode, 9, 9, 9),
        cells[d.linear_index(9, 9, 9)]
    );
}

#[test]
fn counts_match_bruteforce_everywhere() {
    for d in [dims(5, 4, 3), dims(6, 6, 1), dims(1, 1, 1), dims(2, 2, 2)] {
        let cells: Vec<u8> = (0..d.total_cells()).map(|i| ((i * 7) % 3) as u8).collect();
        for mode in [
            BoundaryMode::Toroidal,
            BoundaryMode::Bounded { border_state: 1 },
        ] {
            for z in 0..d.depth {
                for y in 0..d.height {
                    for x in 0..d.width {
                        let (xi, yi, zi) = (x as isize, y as isize, z as isize);
                        let mut m = [0u8; 3];
                        let mut nz = 0;
                        for (dx, dy, dz) in all_dirs() {
                            let v = cell_at(&cells, d, mode, xi + dx, yi + dy, zi + dz);
                            nz += (v != 0) as u8;
                            m[v as usize] += 1;
                        }
                        let mut vn = [0u8; 3];
                        for (dx, dy, dz) in [
                            (-1, 0, 0),
                            (1, 0, 0),
                            (0, -1, 0),
                            (0, 1, 0),
                            (0, 0, -1),
                            (0, 0, 1),
                        ] {
                            vn[cell_at(&cells, d, mode, xi + dx, yi + dy, zi + dz) as usize] += 1;
                        }
                        assert_eq!(count_moore_nonzero(&cells, d, mode, x, y, z), nz);
                        for s in 0..3u8 {
                            assert_eq!(count_moore(&cells, d, mode, x, y, z, s), m[s as usize]);
                            assert_eq!(
                                count_von_neumann(&cells, d, mode, x, y, z, s),
                                vn[s as usize]
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn grid_construction_and_access() {
    assert!(matches!(
        Grid::new(dims(0, 1, 1), 0u8),
        Err(GridError::InvalidDimensions(..))
    ));
    assert!(matches!(
        Grid::new(dims(usize::MAX, 2, 1), 0u8),
        Err(GridError::InvalidDimensions(..))
    ));
    assert!(matches!(
        Grid::from_vec(dims(2, 2, 2), vec![0u8; 7]),
        Err(GridError::LengthMismatch {
            expected: 8,
            actual: 7
        })
    ));
    let mut g = Grid::new(dims(3, 3, 3), 0u8).unwrap();
    assert!(g.set(1, 2, 0, 9));
    assert!(!g.set(3, 0, 0, 1));
    assert_eq!(g.get(1, 2, 0), Some(9));
    assert_eq!(g.get(0, 3, 0), None);
}

fn sample_config(cells: Vec<u8>, d: GridDimensions) -> WorkbenchConfig {
    WorkbenchConfig {
        dims: d,
        boundary: BoundaryMode::Bounded { border_state: 3 },
        rule_script: "fn step(ctx) { 0 }".into(),
        seed: SeedParams::default(),
        tps: 12.5,
        uncapped: false,
        palette: PaletteSettings::Discrete(vec![(1, [0.1, 0.2, 0.3, 1.0])]),
        camera: None,
        clip_min: [0; 3],
        clip_max: [d.width as u32 - 1, d.height as u32 - 1, d.depth as u32 - 1],
        show_ghosts: false,
        show_bounding_box: true,
        initial_cells: cells,
    }
}

proptest! {
    #[test]
    fn config_roundtrip(w in 1usize..12, h in 1usize..12, d in 1usize..6, seed in any::<u64>()) {
        let dm = dims(w, h, d);
        let mut s = seed;
        let cells: Vec<u8> = (0..dm.total_cells()).map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 56) as u8
        }).collect();
        let cfg = sample_config(cells, dm);
        let back = WorkbenchConfig::from_bytes(&cfg.to_bytes().unwrap()).unwrap();
        prop_assert_eq!(back, cfg);
    }
}

#[test]
fn config_rejects_bad_input() {
    let cfg = sample_config(vec![1; 8], dims(2, 2, 2));
    let bytes = cfg.to_bytes().unwrap();
    assert!(matches!(
        WorkbenchConfig::from_bytes(b"NOPE"),
        Err(ConfigError::Truncated)
    ));
    assert!(matches!(
        WorkbenchConfig::from_bytes(b"NOTCACONF!"),
        Err(ConfigError::BadMagic)
    ));
    let mut v = bytes.clone();
    v[6] = 99;
    assert!(matches!(
        WorkbenchConfig::from_bytes(&v),
        Err(ConfigError::UnsupportedVersion(99))
    ));
    assert!(WorkbenchConfig::from_bytes(&bytes[..bytes.len() / 2]).is_err());
    let mut bad = cfg;
    bad.initial_cells.pop();
    assert!(matches!(
        bad.to_bytes(),
        Err(ConfigError::CellCountMismatch { .. })
    ));
}
