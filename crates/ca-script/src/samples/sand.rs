//! Sand with gravity: a pile that builds up under a hopper and avalanches down its slopes.

use super::{Sample, Spec, config, dims};
use ca_core::settings::PaletteSettings;
use ca_core::{BoundaryMode, GridDimensions};

const SANDPILE_GRAVITY: &str = r#"// Sand pile with gravity. 0 air, 1 sand at rest, 2 ground, 3 hopper, 4 sand that just fell, 5 sand that just
// slid (that is an avalanche).
// Y is up. The hopper (the gray cells at the top) lets sand drop onto the floor, and a wind
// that swells, drops and turns blows the falling grains around. The sand piles up into a cone,
// and now and then an avalanche runs down its sides.
//
// Sand is conserved and uses the pull pattern (like the flood sample): every grain picks one
// move for this step from a random number that every cell can compute for it. A grain leaves
// only if it wins its target against the other grains aiming at the same cell, and the target
// pulls it in by running the same check, so no grain is lost or duplicated.
//
// The rules of a grain, in order:
//  - Falling (free cell below): it drops, or with the wind it drifts down and downwind.
//  - Sliding (orange, it slid last step): it keeps going down and across, to a free cell
//    diagonally below (8 directions), until it comes to rest. This is the "flowing" angle:
//    a slope of 45 degrees.
//  - Resting on a pile (also a grain that has just landed): it sticks, even on a slope
//    steeper than 45 degrees, up to about 63 degrees (two free cells below on one side).
//    Past that it may slump (P_SLUMP), and a resting grain next to a sliding one may be knocked
//    loose (P_KNOCK), so one slump spreads over the steep side: an avalanche.
//
// Expect: the pile grows steeper than a 45 degree cone while the sand sticks, then a whole
// side lets go in an avalanche (orange) that runs down to the flowing angle and stops, over
// and over. The stream sways with the wind, so the cone is a little lopsided. When the pile
// touches the hopper it stops growing.
//
// Tweak: P_SLUMP is the chance per step that a resting grain on a steep slope lets go (low:
// a taller, steeper pile and bigger, rarer avalanches). P_KNOCK is how easily a sliding grain
// knocks its neighbors loose (0: no chain reactions, 1: the whole side goes at once). P_FLOW
// is how likely a sliding grain is to keep going. P_SOURCE is how much sand the hopper lets through.
// WIND is the strongest wind (0 is still air, 1 blows every grain every step), DIR is where
// the wind blows to in radians (0 is +x, 1.57 is +z), WIND_EVERY the time scale of the gusts.
const P_SLUMP = 0.01;
const P_KNOCK = 0.9;
const P_FLOW = 0.95;
const P_SOURCE = 0.8;
const WIND = 0.3;
const DIR = 0.6;

fn init(g) {
    g.set("wind_x", 0.0);
    g.set("wind_z", 0.0);
}

// The gusts: a steady breeze with swells and lulls, and a direction that wanders.
fn tick(g) {
    let t = g.generation().to_float();
    let gust = 0.55 + 0.3 * sin(t * 0.017) + 0.15 * sin(t * 0.047 + 1.0);
    let turn = DIR + 1.2 * sin(t * 0.006);
    g.set("wind_x", WIND * gust * cos(turn));
    g.set("wind_z", WIND * gust * sin(turn));
}

// The 8 directions down and across are the cells e = 0..9 of the 3 x 3 block around the grain,
// except the middle one (e = 4): across (e % 3 - 1, e / 3 - 1). Move k = 1 + e; move 0 is down.

fn grain(v) { v == 1 || v == 4 || v == 5 }

// A grain at this offset slides to a free cell diagonally below, trying the 8 directions from
// `start` (0..9). With `steep` it needs two free cells below on that side.
fn slide(ctx, ox, oy, oz, start, steep) {
    for j in 0..9 {
        let e = (start + j) % 9;
        if e != 4 {
            let x = ox + e % 3 - 1;
            let z = oz + e / 3 - 1;
            if ctx.neighbor(x, oy, z) == 0 && ctx.neighbor(x, oy - 1, z) == 0
                && (!steep || ctx.neighbor(x, oy - 2, z) == 0) { return 1 + e; }
        }
    }
    -1
}

// Is a grain sliding right above this offset, or beside it (at its level or one higher, where
// a grain tumbling down the slope above would be)?
fn knocked(ctx, ox, oy, oz) {
    for e in 0..9 {
        let x = ox + e % 3 - 1;
        let z = oz + e / 3 - 1;
        if ctx.neighbor(x, oy, z) == 5 || ctx.neighbor(x, oy + 1, z) == 5 { return true; }
    }
    false
}

// The move the grain at this offset chose, or -1 if it stays.
fn pick(ctx, ox, oy, oz) {
    let r = ctx.random_at(ox, oy, oz);
    if ctx.neighbor(ox, oy - 1, oz) == 0 {
        // Falling: the wind may push it sideways as it drops.
        let wx = ctx.global("wind_x");
        let wz = ctx.global("wind_z");
        let sx = if r < wx.abs() { if wx > 0.0 { 1 } else { -1 } } else { 0 };
        let sz = if r < wz.abs() { if wz > 0.0 { 1 } else { -1 } } else { 0 };
        if sx != 0 || sz != 0 {
            if ctx.neighbor(ox + sx, oy, oz + sz) == 0 && ctx.neighbor(ox + sx, oy - 1, oz + sz) == 0 {
                return 2 + sx + 3 * (sz + 1);
            }
        }
        return 0;
    }
    if ctx.neighbor(ox, oy, oz) == 5 {
        // Sliding: keep going while there is room.
        if r < P_FLOW { return slide(ctx, ox, oy, oz, ((r / P_FLOW) * 9.0).to_int(), false); }
        return -1;
    }
    // At rest: it holds, unless the slope is steep, or a sliding grain knocks it loose.
    if r < P_SLUMP {
        let k = slide(ctx, ox, oy, oz, ((r / P_SLUMP) * 9.0).to_int(), true);
        if k >= 0 { return k; }
    }
    if r >= 1.0 - P_KNOCK && knocked(ctx, ox, oy, oz) {
        return slide(ctx, ox, oy, oz, (((r - 1.0 + P_KNOCK) / P_KNOCK) * 9.0).to_int(), false);
    }
    -1
}

// Which move wins the empty cell at this offset, or -1 if no grain gets it.
fn winner(ctx, tx, ty, tz) {
    for k in 0..10 {
        if k != 5 {
            // The grain this move comes from sits above the target (and across, for k > 0).
            let ox = tx - if k == 0 { 0 } else { (k - 1) % 3 - 1 };
            let oz = tz - if k == 0 { 0 } else { (k - 1) / 3 - 1 };
            if grain(ctx.neighbor(ox, ty + 1, oz)) && pick(ctx, ox, ty + 1, oz) == k { return k; }
        }
    }
    -1
}

fn step(ctx) {
    let s = ctx.state();
    if s == 2 || s == 3 { return s; }
    if s == 0 {
        // Air with only ground around it stays air. Checked first so empty space is skipped.
        if ctx.count_moore_nonzero() == ctx.count_moore(2) { return 0; }
        // The hopper lets a grain into the cell just below it.
        if ctx.neighbor(0, 1, 0) == 3 && ctx.random_at(0, 0, 0) < P_SOURCE { return 4; }
        let k = winner(ctx, 0, 0, 0);
        if k <= 0 { return if k == 0 { 4 } else { 0 }; }
        // A grain that slid in from a resting spot is part of an avalanche (5). One that drifted
        // down on the wind, or slid on after falling, is just falling (4).
        let from_x = 1 - (k - 1) % 3;
        let from_z = 1 - (k - 1) / 3;
        return if ctx.neighbor(from_x, 0, from_z) != 0 { 5 } else { 4 };
    }
    let k = pick(ctx, 0, 0, 0);
    if k < 0 { return 1; }
    // The target of move k is (across, -1, across): ask it whether this grain won.
    let mx = if k == 0 { 0 } else { (k - 1) % 3 - 1 };
    let mz = if k == 0 { 0 } else { (k - 1) / 3 - 1 };
    if winner(ctx, mx, -1, mz) == k { 0 } else { 1 }
}
"#;

fn gravity_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for z in 0..d.depth {
        for x in 0..d.width {
            cells[d.linear_index(x, 0, z)] = 2;
        }
    }
    let (cx, cz) = (d.width / 2, d.depth / 2);
    for z in cz - 1..=cz + 1 {
        for x in cx - 1..=cx + 1 {
            cells[d.linear_index(x, d.height - 4, z)] = 3;
        }
    }
    cells
}

pub(super) fn all() -> Vec<Sample> {
    let mut out = Vec::new();

    let d = dims(61, 40, 61);
    out.push(Sample {
        file_name: "sandpile_gravity.caconf",
        title: "Sand pile with gravity",
        description: "Sand pours from a hopper, blown around by a gusting wind, and builds a cone. The sand sticks until the slope gets steep, then a whole side slumps in an avalanche (orange).",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 2 },
            script: SANDPILE_GRAVITY.to_string(),
            cells: gravity_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.85, 0.7, 0.4, 1.0]),
                (2, [0.25, 0.22, 0.2, 1.0]),
                (3, [0.55, 0.57, 0.6, 1.0]),
                (4, [1.0, 0.92, 0.55, 1.0]),
                (5, [1.0, 0.4, 0.1, 1.0]),
            ]),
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
    fn sand_is_conserved_and_forms_a_cone() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == "sandpile_gravity.caconf")
            .unwrap();
        let c = &s.config;
        let d = c.dims;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(d, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let sand = |sim: &Simulation| {
            sim.current()
                .iter()
                .filter(|&&v| v == 1 || v == 4 || v == 5)
                .count()
        };
        let mut last = 0;
        for g in 0..500 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            let now = sand(&sim);
            // At most the nine cells under the hopper can add a grain; nothing is ever lost.
            assert!(now >= last && now - last <= 9, "gen {g}: {last} -> {now}");
            last = now;
        }
        assert!(last > 500, "only {last} grains after 500 steps");
        let height = |x: usize, z: usize| -> usize {
            (1..d.height)
                .take_while(|&y| sim.current()[d.linear_index(x, y, z)] != 0)
                .count()
        };
        // The wind moves the pile off the hopper's axis, but it is still one heap, not a layer.
        let tallest = (0..d.depth)
            .flat_map(|z| (0..d.width).map(move |x| (x, z)))
            .map(|(x, z)| height(x, z))
            .max()
            .unwrap();
        let corners = height(2, 2) + height(d.width - 3, d.depth - 3);
        assert!(
            tallest > 8 && corners <= 2,
            "tallest {tallest}, corners {corners}"
        );
        // No cliffs: neighboring columns differ by at most a few cells.
        let mut steepest = 0;
        for z in 0..d.depth - 1 {
            for x in 0..d.width - 1 {
                steepest = steepest
                    .max(height(x, z).abs_diff(height(x + 1, z)))
                    .max(height(x, z).abs_diff(height(x, z + 1)));
            }
        }
        assert!(steepest <= 8, "steepest step {steepest}");
    }
}
