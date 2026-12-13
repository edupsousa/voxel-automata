//! Fire samples.

use super::{Sample, Spec, config, dims, gradient};
use ca_core::settings::PaletteSettings;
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

const FIRE_3D: &str = r#"// A bonfire in 3D. The state is heat: 1..MAX (0 is cold air, not drawn). 254 is the ground and
// 255 is fuel that never burns out and always counts as MAX hot. Y is up.
//
// Heat moves two ways. It rises: a cell takes the heat of one cell just below it (picked at
// random from the 3 x 3 cells under it) and cools a little. And the wind carries it: a cell
// may instead take its heat from the cell next to it on the windward side, so the heat
// travels downwind to the lee side. The wind is weak near the ground and grows with height
// (a cell blows sideways with chance WIND * sqrt(height / SHEAR)), so the base of the flame
// stays upright and the tip is bent over and torn off downwind.
//
// Expect: a flickering flame above the round fuel pad, white at the base, then yellow, orange
// and red as it rises, see-through at the tips. The wind swells and drops in gusts and turns
// slowly, so the flame leans, straightens and swings around.
//
// Tweak: MAX is the number of heat levels (taller flame). COOL is the largest cooling per step
// (1 tall and calm, 4 low and ragged). WIND is the top wind strength, from 0 (still air) to 1
// (the flame is laid almost flat). DIR is where the wind blows to, in radians (0 is +x,
// 1.57 is +z). SHEAR is how many layers up the wind reaches full strength. FILL is the
// chance that a cell takes its heat from the side nearer the middle: 0 gives a thin flame that
// erodes to a point, 0.1 or more fills it into a fat plume. CX and CZ are the middle of the
// grid, and the fuel pad is part of the initial state.
const MAX = 30;
const COOL = 2;
const WIND = 0.6;
const DIR = 0.6;
const SHEAR = 30.0;
const FILL = 0.03;
const CX = 24;
const CZ = 24;
const GROUND = 254;
const FUEL = 255;

fn init(g) {
    g.set("wind_x", 0.0);
    g.set("wind_z", 0.0);
}

// The gusts: a steady breeze with swells and lulls, and a direction that wanders.
fn tick(g) {
    let t = g.generation().to_float();
    let gust = 0.55 + 0.3 * sin(t * 0.021) + 0.15 * sin(t * 0.053 + 1.0);
    let turn = DIR + 0.8 * sin(t * 0.007);
    g.set("wind_x", WIND * gust * cos(turn));
    g.set("wind_z", WIND * gust * sin(turn));
}

fn step(ctx) {
    let s = ctx.state();
    if s >= GROUND { return s; }
    // Cold air with nothing hot or burning next to it stays cold (the ground does not count).
    // This comes first on purpose: the engine skips empty regions only if the empty case never
    // reaches ctx.x(), ctx.global() or a random call, and most of the grid is empty air.
    if s == 0 && ctx.count_moore_nonzero() == ctx.count_moore(GROUND) { return 0; }

    // The wind felt here: none at the fuel, full strength SHEAR layers up.
    let k = (ctx.y() - 2).to_float() / SHEAR;
    let scale = if k > 1.0 { 1.0 } else { k.sqrt() };
    let wx = ctx.global("wind_x") * scale;
    let wz = ctx.global("wind_z") * scale;
    let ax = wx.abs();
    let az = wz.abs();
    let strongest = if ax > az { ax } else { az };

    // Where this cell takes its heat from, as an offset (ox, oy, oz).
    let ox = 0;
    let oy = -1;
    let oz = 0;
    if ctx.chance(strongest) {
        // Blown sideways: the upwind neighbor in the same layer.
        oy = 0;
        if ctx.chance(ax / strongest) { ox = if wx > 0.0 { -1 } else { 1 }; }
        if ctx.chance(az / strongest) { oz = if wz > 0.0 { -1 } else { 1 }; }
    } else if ctx.chance(FILL) {
        // Rising, from the side nearer the middle.
        let x = ctx.x();
        let z = ctx.z();
        ox = if x < CX { 1 } else if x > CX { -1 } else { 0 };
        oz = if z < CZ { 1 } else if z > CZ { -1 } else { 0 };
    } else {
        // Rising, from a random cell of the 3 x 3 below.
        ox = ctx.random_int(3) - 1;
        oz = ctx.random_int(3) - 1;
    }

    let from = ctx.neighbor(ox, oy, oz);
    let heat = if from == FUEL { MAX } else if from == GROUND { 0 } else { from };
    let h = heat - ctx.random_int(COOL + 1);
    if h < 0 { 0 } else { h }
}
"#;

fn fire_3d_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    let (cx, cz) = (24.0f32, 24.0f32);
    for z in 0..d.depth {
        for x in 0..d.width {
            cells[d.linear_index(x, 0, z)] = 254;
            let r = ((x as f32 - cx).powi(2) + (z as f32 - cz).powi(2)).sqrt();
            if r <= 6.0 {
                cells[d.linear_index(x, 1, z)] = 255;
                cells[d.linear_index(x, 2, z)] = 255;
            }
        }
    }
    cells
}

/// One color per heat level 1..=`max`, blended between `stops` (position 0..1 over the levels).
fn heat_colors(max: u16, stops: &[(f32, [f32; 4])]) -> Vec<(u16, [f32; 4])> {
    (1..=max)
        .map(|h| {
            let t = f32::from(h - 1) / f32::from(max - 1);
            let i = stops
                .windows(2)
                .position(|w| t <= w[1].0)
                .unwrap_or(stops.len() - 2);
            let (a, b) = (stops[i], stops[i + 1]);
            let u = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
            let mut c = [0.0; 4];
            for k in 0..4 {
                c[k] = a.1[k] + (b.1[k] - a.1[k]) * u;
            }
            (h, c)
        })
        .collect()
}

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

    let d = dims(48, 64, 48);
    out.push(Sample {
        file_name: "fire_3d.caconf",
        title: "Bonfire (3D)",
        description: "A pad of endless fuel feeds a flame that cools from white to red as it rises. The wind grows with height and carries the heat downwind, so the tip bends and tears off in gusts.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: FIRE_3D.to_string(),
            cells: fire_3d_cells(d),
            palette: PaletteSettings::Discrete({
                let mut p = heat_colors(
                    30,
                    &[
                        (0.0, [0.5, 0.05, 0.0, 0.12]),
                        (0.3, [0.9, 0.15, 0.02, 0.35]),
                        (0.55, [1.0, 0.5, 0.05, 0.6]),
                        (0.8, [1.0, 0.9, 0.3, 0.85]),
                        (1.0, [1.0, 1.0, 0.9, 1.0]),
                    ],
                );
                p.push((254, [0.18, 0.16, 0.14, 1.0]));
                p.push((255, [0.45, 0.2, 0.05, 1.0]));
                p
            }),
            tps: 30.0,
            front: false,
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

    #[test]
    fn fire_3d_cools_and_goes_out_with_height() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == "fire_3d.caconf")
            .unwrap();
        let c = &s.config;
        let d = c.dims;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(d, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        for _ in 0..80 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        let layer = |y: usize| -> (usize, f64) {
            let mut n = 0;
            let mut heat = 0.0;
            for z in 0..d.depth {
                for x in 0..d.width {
                    let v = sim.current()[d.linear_index(x, y, z)];
                    if v > 0 {
                        n += 1;
                        heat += f64::from(v);
                    }
                }
            }
            (n, if n > 0 { heat / n as f64 } else { 0.0 })
        };
        assert!(layer(4).0 > 50 && layer(4).1 > 20.0);
        assert!(layer(20).1 < layer(4).1, "cooler higher up");
        assert!(layer(d.height - 1).0 == 0, "the flame goes out");
    }

    #[test]
    fn fire_3d_leans_more_with_height() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == "fire_3d.caconf")
            .unwrap();
        let c = &s.config;
        let d = c.dims;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(d, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        // Heat-weighted center of a band of layers, as its distance from the fuel's axis.
        let drift = |sim: &Simulation, ys: std::ops::Range<usize>| -> f64 {
            let (mut w, mut sx, mut sz) = (0.0, 0.0, 0.0);
            for y in ys {
                for z in 0..d.depth {
                    for x in 0..d.width {
                        let v = f64::from(sim.current()[d.linear_index(x, y, z)]);
                        w += v;
                        sx += v * x as f64;
                        sz += v * z as f64;
                    }
                }
            }
            ((sx / w - 24.0).powi(2) + (sz / w - 24.0).powi(2)).sqrt()
        };
        let (mut low, mut high, mut n) = (0.0, 0.0, 0.0);
        for g in 0..160 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            if g >= 40 && g % 5 == 0 {
                low += drift(&sim, 4..9);
                high += drift(&sim, 16..22);
                n += 1.0;
            }
        }
        let (low, high) = (low / n, high / n);
        assert!(high > low + 1.5, "low {low}, high {high}");
    }
}
