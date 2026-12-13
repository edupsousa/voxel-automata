//! Fire samples.

use super::{Sample, Spec, config, dims, gradient};
use ca_core::{BoundaryMode, GridDimensions};

const FIRE_2D: &str = r#"// Classic 2D fire, like the flames in old games. The state is heat, 0 (cold, not drawn)
// to MAX (white hot). The bottom row is fuel that never burns out and always holds MAX.
// Every other cell takes the heat of a cell just below it (one step to the left, straight
// below or one step to the right, picked at random), minus a little cooling.
//
// Expect: tongues of flame that flicker upward. The color goes white, yellow, orange, red and
// dark red, and the flame goes out at about MAX / (average cooling) rows above the fuel.
//
// Tweak: MAX is the number of heat levels (taller flames, more colors). COOL is the largest
// cooling per row: 1 is a tall, calm flame, 4 or more is a low, ragged one. LEAN pushes the
// flames sideways: 0 is none, 1 or -1 lean to one side (the flames drift the other way).
const MAX = 40;
const COOL = 2;
const LEAN = 0;

fn step(ctx) {
    if ctx.y() == 0 { return MAX; }
    let from = ctx.random_int(3) - 1 + LEAN;
    let heat = ctx.neighbor(from, -1, 0) - ctx.random_int(COOL + 1);
    if heat < 0 { 0 } else { heat }
}
"#;

fn fire_2d_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for x in 0..d.width {
        cells[d.linear_index(x, 0, 0)] = 40;
    }
    cells
}

pub(super) fn all() -> Vec<Sample> {
    let mut out = Vec::new();

    let d = dims(120, 80, 1);
    out.push(Sample {
        file_name: "fire_2d.caconf",
        title: "Fire (2D)",
        description: "A row of endless fuel at the bottom feeds flames that flicker upward, cooling from white to yellow, orange and red until they go out.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: FIRE_2D.to_string(),
            cells: fire_2d_cells(d),
            palette: gradient(
                1,
                40,
                &[
                    (0.0, [0.25, 0.02, 0.0, 1.0]),
                    (0.3, [0.85, 0.12, 0.02, 1.0]),
                    (0.55, [1.0, 0.5, 0.05, 1.0]),
                    (0.8, [1.0, 0.9, 0.3, 1.0]),
                    (1.0, [1.0, 1.0, 0.9, 1.0]),
                ],
            ),
            tps: 30.0,
            front: true,
        }),
    });

    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::engine::{RuleState, compile_rule, step_simulation};
    use ca_core::sim::Simulation;

    #[test]
    fn fire_2d_burns_up_and_goes_out() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == "fire_2d.caconf")
            .unwrap();
        let c = &s.config;
        let d = c.dims;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(d, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        for _ in 0..120 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        let row_mean = |y: usize| -> f64 {
            (0..d.width)
                .map(|x| f64::from(sim.current()[d.linear_index(x, y, 0)]))
                .sum::<f64>()
                / d.width as f64
        };
        assert!((0..d.width).all(|x| sim.current()[d.linear_index(x, 0, 0)] == 40));
        assert!(row_mean(1) > 30.0, "{}", row_mean(1));
        assert!(row_mean(10) > row_mean(25) && row_mean(25) > row_mean(35));
        assert!(row_mean(d.height - 1) == 0.0, "the flames should go out");
    }
}
