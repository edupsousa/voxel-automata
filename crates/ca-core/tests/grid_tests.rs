//! Verification Gate 1: toroidal wrapping, bounded clamping, snapshot fidelity.
use ca_core::{BoundaryMode, GridDimensions, neighborhood::resolve_coord};

#[test]
fn linear_index_layout() {
    let d = GridDimensions {
        width: 4,
        height: 3,
        depth: 2,
    };
    assert_eq!(d.linear_index(1, 2, 1), 12 + 8 + 1);
    assert_eq!(d.total_cells(), 24);
}

#[test]
fn toroidal_wraps_both_ways() {
    let m = BoundaryMode::Toroidal;
    assert_eq!(resolve_coord(10, 10, m), Some(0));
    assert_eq!(resolve_coord(-1, 10, m), Some(9));
    assert_eq!(resolve_coord(1, 1, m), Some(0));
}

#[test]
fn bounded_rejects_out_of_range() {
    let m = BoundaryMode::Bounded { border_state: 0 };
    assert_eq!(resolve_coord(-1, 10, m), None);
    assert_eq!(resolve_coord(10, 10, m), None);
    assert_eq!(resolve_coord(9, 10, m), Some(9));
}
