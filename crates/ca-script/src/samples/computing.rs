//! Samples about computation, statistical physics and games: elementary CA, Langton's ant,
//! a Turing machine, a sandpile, the Ising model, a lattice gas, a spatial prisoner's dilemma
//! and a sorting network.

use super::{Sample, Spec, config, dims, gradient, mix};
use ca_core::settings::PaletteSettings;
use ca_core::{BoundaryMode, GridDimensions};

// ---- Elementary CA (Rule 110) ----

const ELEMENTARY: &str = r#"// Elementary cellular automaton as a spacetime diagram. 0 off, 1 on.
// Each new row is made from the one before it, and the picture scrolls down, so the top row
// is "now" and going down is going back in time.
//
// Expect: Rule 110 (Turing-complete) from a random start. Triangles of "ether" appear, with
// gliders that travel through it and collide.
//
// Tweak: RULE is the Wolfram code 0..255. Try 30 (chaos), 90 (Sierpinski triangles), 54, 60,
// 150, 184 (traffic). Bit k of RULE is the new state of a cell whose (left, self, right)
// states read as the number k.
const RULE = 110;

fn on(ctx, dx) {
    if ctx.neighbor(dx, 0, 0) == 1 { 1 } else { 0 }
}

fn step(ctx) {
    let above = ctx.neighbor(0, 1, 0);
    // Below the top row, a cell takes what the row above it held. (The grid edge reads 2.)
    if above != 2 { return above; }
    let k = on(ctx, -1) * 4 + ctx.state() * 2 + on(ctx, 1);
    (RULE >> k) & 1
}
"#;

fn elementary_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for x in 0..d.width {
        cells[d.linear_index(x, d.height - 1, 0)] = u8::from(mix(0x110 ^ x as u64) & 1 == 1);
    }
    cells
}

// ---- Langton's ant ----

const ANT: &str = r#"// Langton's ant. Cells: 0 white, 1 black. The ant sits on a cell, and the state holds both:
// 2 + color + 2 * heading, with heading 0 up, 1 right, 2 down, 3 left.
//
// Rule: on white turn right, on black turn left; flip the color; step forward.
//
// Expect: about 500 steps of tidy symmetric shapes, then roughly 10,000 steps of chaos, and
// then the ant builds a "highway": a diagonal road that repeats every 104 steps and never ends.
// Raise the speed to get there faster.
//
// Tweak: change the turns in turned() (1 = right, 3 = left, 0 = straight, 2 = back).
// A cell can hold only one ant, so this model is meant for a single ant.
fn hx(h) { if h == 1 { 1 } else if h == 3 { -1 } else { 0 } }
fn hy(h) { if h == 0 { 1 } else if h == 2 { -1 } else { 0 } }

// The heading the ant leaves with, given the state of the cell it stands on.
fn turned(s) {
    let color = (s - 2) & 1;
    let h = (s - 2) >> 1;
    if color == 0 { (h + 1) % 4 } else { (h + 3) % 4 }
}

fn step(ctx) {
    let s = ctx.state();
    if s >= 2 { return 1 - ((s - 2) & 1); }   // the ant leaves, and the cell flips
    // Does an ant step onto this cell? Look at the four cells it could come from.
    for h in 0..4 {
        let t = ctx.neighbor(-hx(h), -hy(h), 0);
        if t >= 2 && turned(t) == h { return 2 + s + 2 * h; }
    }
    s
}
"#;

fn ant_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    cells[d.linear_index(d.width / 2, d.height / 2, 0)] = 2;
    cells
}

// ---- Turing machine ----

const TURING: &str = r#"// A Turing machine. The tape is this row of cells, with the head drawn as a colored cell.
// Cell state = 1 + symbol + 2 * h, where h = 0 means "no head here" and otherwise h = machine
// state + 1. So 1 is a blank, 2 is a one, 3 and 4 are the head in machine state A over a blank
// or a one, 5 and 6 are B, 7 and 8 are C, 9 and 10 are D, and 11 and 12 are the halted head.
//
// Expect: the 4-state "busy beaver": starting on a blank tape it runs for exactly 107 steps,
// leaves 13 ones on the tape and halts (the red head).
//
// Tweak: table() is the program. Each line is [symbol to write, move (+1 right, -1 left),
// next machine state] for a machine state (0 = A, 1 = B, ...) and the symbol under the head.
// HALT is the state that stops. With this 3-state table the machine halts after 13 steps with
// 6 ones: [[1,1,1],[1,1,HALT]] for A, [[1,-1,1],[0,1,2]] for B, [[1,-1,2],[1,-1,0]] for C
// (change HALT to 3 first). Add states by adding cases, up to a handful of colors.
const HALT = 4;

fn sym(s) { (s - 1) & 1 }
fn head(s) { (s - 1) >> 1 }
fn cell(sym, h) { 1 + sym + 2 * h }

fn table(q, s) {
    switch q * 2 + s {
        0 => [1, 1, 1],
        1 => [1, -1, 1],
        2 => [1, -1, 0],
        3 => [0, -1, 2],
        4 => [1, 1, HALT],
        5 => [1, -1, 3],
        6 => [1, 1, 3],
        _ => [0, 1, 0],
    }
}

fn step(ctx) {
    let s = ctx.state();
    let h = head(s);
    if h == HALT + 1 { return s; }
    if h > 0 {
        // The head is here: write the new symbol, and the head moves off.
        return cell(table(h - 1, sym(s))[0], 0);
    }
    // A head may step onto this cell from the left (moving right) or from the right.
    let l = ctx.neighbor(-1, 0, 0);
    if l >= 1 && head(l) >= 1 && head(l) <= HALT {
        let t = table(head(l) - 1, sym(l));
        if t[1] == 1 { return cell(sym(s), t[2] + 1); }
    }
    let r = ctx.neighbor(1, 0, 0);
    if r >= 1 && head(r) >= 1 && head(r) <= HALT {
        let t = table(head(r) - 1, sym(r));
        if t[1] == -1 { return cell(sym(s), t[2] + 1); }
    }
    s
}
"#;

fn turing_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![1u8; d.total_cells()];
    cells[d.linear_index(TURING_START, 0, 0)] = 3;
    cells
}

const TURING_START: usize = 12;

// ---- Abelian sandpile ----

const SANDPILE: &str = r#"// Abelian sandpile. A cell holds 0..3 grains. With 4 or more it topples: it gives one grain
// to each of its four neighbors. Grains that fall off the edge are lost.
//
// Expect: a diamond with a fractal, perfectly symmetric pattern of colors. The center keeps
// getting one grain per step, which sets off avalanches of every size, from a single cell to
// waves that sweep across the pile (white cells are toppling). Slowly the pile grows.
//
// Tweak: SOURCE is how many grains the center cell gets per step (try 0 to watch a pile
// settle, or 3). CX and CY are where grains are dropped (the middle of the grid).
// To pile up a lot at once, make the source bigger: each cell can only topple 4 per step.
const SOURCE = 1;
const CX = 60;
const CY = 60;

fn step(ctx) {
    let n = ctx.state();
    if n >= 4 { n -= 4; }
    if ctx.neighbor(-1, 0, 0) >= 4 { n += 1; }
    if ctx.neighbor(1, 0, 0) >= 4 { n += 1; }
    if ctx.neighbor(0, -1, 0) >= 4 { n += 1; }
    if ctx.neighbor(0, 1, 0) >= 4 { n += 1; }
    if ctx.x() == CX && ctx.y() == CY { n += SOURCE; }
    n
}
"#;

/// A pile of `grains` dropped on the center and left to settle (grains fall off the edge).
fn sandpile_cells(d: GridDimensions, grains: u32) -> Vec<u8> {
    let (w, h) = (d.width, d.height);
    let mut cnt = vec![0u32; w * h];
    cnt[(h / 2) * w + w / 2] = grains;
    let mut stack = vec![(h / 2) * w + w / 2];
    while let Some(i) = stack.pop() {
        let t = cnt[i] / 4;
        if t == 0 {
            continue;
        }
        cnt[i] -= 4 * t;
        let (x, y) = (i % w, i / w);
        let mut give = |nx: usize, ny: usize| {
            let j = ny * w + nx;
            cnt[j] += t;
            if cnt[j] >= 4 {
                stack.push(j);
            }
        };
        if x > 0 {
            give(x - 1, y);
        }
        if x + 1 < w {
            give(x + 1, y);
        }
        if y > 0 {
            give(x, y - 1);
        }
        if y + 1 < h {
            give(x, y + 1);
        }
    }
    let mut cells = vec![0u8; w * h];
    for (c, &n) in cells.iter_mut().zip(&cnt) {
        *c = n as u8;
    }
    cells
}

// ---- Ising model ----

const ISING: &str = r#"// The 2D Ising model of a magnet: every cell is a spin, 1 (blue) or 2 (gold). Neighbors prefer
// to agree. Heat makes them flip anyway. Cells flip with the Metropolis rule, on a
// checkerboard (half the cells each step) so that no two neighbors flip together.
//
// Expect: at T = 2.25, near the critical point (about 2.27), blobs of every size form and
// dissolve: a slow, fractal-looking mix, and one color slowly takes over.
//
// Tweak: T is the temperature (in units of the coupling).
// Above about 2.5 the picture stays a fine noise (hot, no order). Below about 2.0 big
// domains form fast and freeze into stripes or one color (cold, ordered).
const T = 2.25;

fn agree(ctx, s, dx, dy) {
    if ctx.neighbor(dx, dy, 0) == s { 1 } else { 0 }
}

fn step(ctx) {
    let s = ctx.state();
    if (ctx.x() + ctx.y() + ctx.generation()) % 2 != 0 { return s; }
    let a = agree(ctx, s, 1, 0) + agree(ctx, s, -1, 0) + agree(ctx, s, 0, 1) + agree(ctx, s, 0, -1);
    // Flipping costs 4a - 8 (it breaks a bonds that agree and makes 4 - a new ones).
    let cost = 4 * a - 8;
    if cost <= 0 || ctx.random() < (0.0 - cost.to_float() / T).exp() { 3 - s } else { s }
}
"#;

fn ising_cells(d: GridDimensions) -> Vec<u8> {
    (0..d.total_cells())
        .map(|i| 1 + (mix(0x1517 ^ i as u64) & 1) as u8)
        .collect()
}

// ---- Lattice gas (HPP) ----

const LATTICE_GAS: &str = r#"// HPP lattice gas. A cell is a bit mask of the particles in it, one per direction:
// 1 east, 2 west, 4 north, 8 south. 16 is a wall. Every step particles collide, then each
// moves one cell. A head-on pair (east + west, or north + south) turns 90 degrees; every
// other group passes straight through. Walls bounce particles straight back.
// Colors show how many particles share a cell: blue 1, cyan 2, yellow 3, red 4.
//
// Expect: a dense gas fills the left room; the right room is empty. Through the gap the gas
// leaks out and spreads, the front looking square-ish (a quirk of this simple lattice), until
// both rooms hold about the same density. The number of particles never changes.
//
// Tweak: change the gas density or the wall layout in the initial state (Seed controls or a
// new sample). To see sound-like ripples, drop the walls and release a dense blob.
fn collide(s) {
    if s == 3 { 12 } else if s == 12 { 3 } else { s }
}

// The bit `bit` moving to this cell from the neighbor at (dx, dy). If that neighbor is a wall,
// the particle this cell sent into it (in direction `opp`) comes back instead.
fn arrive(ctx, me, dx, dy, bit, opp) {
    let n = ctx.neighbor(dx, dy, 0);
    if n == 16 {
        if (me & opp) != 0 { bit } else { 0 }
    } else {
        collide(n) & bit
    }
}

fn step(ctx) {
    let s = ctx.state();
    if s == 16 { return 16; }
    let me = collide(s);
    arrive(ctx, me, -1, 0, 1, 2) | arrive(ctx, me, 1, 0, 2, 1)
        | arrive(ctx, me, 0, -1, 4, 8) | arrive(ctx, me, 0, 1, 8, 4)
}
"#;

fn gas_cells(d: GridDimensions) -> Vec<u8> {
    let (w, h) = (d.width, d.height);
    let mut cells = vec![0u8; d.total_cells()];
    for y in 0..h {
        for x in 0..w {
            let wall = x == 0
                || y == 0
                || x == w - 1
                || y == h - 1
                || (x == w / 2 && !(h / 2 - 5..h / 2 + 5).contains(&y));
            cells[d.linear_index(x, y, 0)] = if wall {
                16
            } else if x < w / 2 {
                let i = (y * w + x) as u64;
                (0..4).fold(0u8, |m, b| {
                    m | (u8::from(mix(0x6A5 ^ i.wrapping_mul(4).wrapping_add(b)) % 100 < 40) << b)
                })
            } else {
                0
            };
        }
    }
    cells
}

// ---- Spatial prisoner's dilemma ----

const DILEMMA: &str = r#"// Spatial prisoner's dilemma (Nowak and May). Every cell is a player: a cooperator or a
// defector. Each round it plays all 8 neighbors and itself. Two cooperators get 1 each. A
// defector against a cooperator gets B (the temptation); everything else pays 0. Then each
// cell copies the strategy of the best scorer in its 3x3 neighborhood (itself if it ties).
// Colors: 1 blue = cooperator, 2 red = defector, 3 green = defector who just became a
// cooperator, 4 yellow = cooperator who just became a defector.
//
// Expect: one defector in a field of cooperators. The picture grows into a symmetric,
// kaleidoscope-like pattern. Green and yellow cells keep flickering at the edge: defectors and
// cooperators never settle. From a random start, about 32% of the cells end up cooperating.
//
// Tweak: B is the temptation in twentieths: 37 means 1.85. Below 36 (1.8) cooperators win
// everywhere; between 36 and 40 you get the kaleidoscope; above 40 defectors take over.
const B = 37;

fn step(ctx) {
    // Read the 5x5 block once: c[(dy+2)*5 + dx+2] is 1 for a cooperator (states 1 and 3 are odd).
    let c = [];
    for dy in -2..3 {
        for dx in -2..3 { c.push(ctx.neighbor(dx, dy, 0) & 1); }
    }
    // Cooperators in each 3-wide slice of the block, then in each 3x3 block (nc[py*3+px] is for
    // the player at offset (px-1, py-1), counting that player itself).
    let row = [];
    for r in 0..5 {
        for i in 0..3 { row.push(c[r * 5 + i] + c[r * 5 + i + 1] + c[r * 5 + i + 2]); }
    }
    // Look at this cell first, then its 8 neighbors; a neighbor must score strictly more to win.
    let best = c[12];
    let best_score = (row[4] + row[7] + row[10]) * if best == 1 { 20 } else { B };
    for k in 0..9 {
        if k != 4 {
            let strategy = c[(k / 3 + 1) * 5 + k % 3 + 1];
            let score = (row[k] + row[k + 3] + row[k + 6]) * if strategy == 1 { 20 } else { B };
            if score > best_score {
                best = strategy;
                best_score = score;
            }
        }
    }
    if c[12] == 1 { if best == 1 { 1 } else { 4 } } else if best == 1 { 3 } else { 2 }
}
"#;

fn dilemma_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![1u8; d.total_cells()];
    cells[d.linear_index(d.width / 2, d.height / 2, 0)] = 2;
    cells
}

// ---- Sorting ----

const SORTING: &str = r#"// Odd-even transposition sort. Every row is its own list of numbers (the state, 1..255,
// shown as a color). In each step the cells pair up with a neighbor, and the pair swaps if it
// is out of order. The pairs shift by one on every other step.
//
// Expect: noise turns into a smooth gradient, dark on the left to bright on the right. A row
// of N values is sorted after at most N steps, and every row is sorted at the same time.
// After that nothing changes (press Reset to shuffle again).
//
// Tweak: swap the < and > to sort the other way. Change the palette to see small differences.
fn step(ctx) {
    let s = ctx.state();
    if (ctx.x() + ctx.generation()) % 2 == 0 {
        let r = ctx.neighbor(1, 0, 0);          // 0 is the edge: no partner
        if r != 0 && r < s { r } else { s }
    } else {
        let l = ctx.neighbor(-1, 0, 0);
        if l != 0 && l > s { l } else { s }
    }
}
"#;

fn sorting_cells(d: GridDimensions) -> Vec<u8> {
    (0..d.total_cells())
        .map(|i| 1 + (mix(0x5027 ^ i as u64) % 255) as u8)
        .collect()
}

// ---- the samples ----

pub(super) fn all() -> Vec<Sample> {
    let mut out = Vec::new();

    let d = dims(160, 90, 1);
    out.push(Sample {
        file_name: "elementary_rule110.caconf",
        title: "Elementary CA: Rule 110",
        description: "A one-dimensional automaton drawn as a scrolling spacetime diagram: gliders in a triangular \"ether\". Change RULE for 30, 90 and more.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 2 },
            script: ELEMENTARY.to_string(),
            cells: elementary_cells(d),
            palette: PaletteSettings::Discrete(vec![(1, [0.5, 0.95, 0.8, 1.0])]),
            tps: 20.0,
            front: true,
        }),
    });

    let d = dims(100, 70, 1);
    out.push(Sample {
        file_name: "langtons_ant.caconf",
        title: "Langton's ant",
        description: "A single ant turns by the color it stands on. Order, then chaos, then after about 10,000 steps a highway. Speed it up!",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: ANT.to_string(),
            cells: ant_cells(d),
            palette: PaletteSettings::Discrete({
                let mut p = vec![(1, [0.8, 0.85, 0.95, 1.0])];
                p.extend((2..=9).map(|s| (s, [1.0, 0.25, 0.2, 1.0])));
                p
            }),
            tps: 120.0,
            front: true,
        }),
    });

    let d = dims(32, 1, 1);
    out.push(Sample {
        file_name: "turing_machine.caconf",
        title: "Turing machine: 4-state busy beaver",
        description: "A tape of cells and a colored head. The 4-state busy beaver writes 13 ones in 107 steps, then halts (red). Edit table() to write your own machine.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: TURING.to_string(),
            cells: turing_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.18, 0.2, 0.26, 1.0]),
                (2, [0.85, 0.95, 1.0, 1.0]),
                (3, [0.7, 0.4, 0.1, 1.0]),
                (4, [1.0, 0.65, 0.2, 1.0]),
                (5, [0.15, 0.55, 0.25, 1.0]),
                (6, [0.35, 0.95, 0.5, 1.0]),
                (7, [0.55, 0.15, 0.6, 1.0]),
                (8, [0.9, 0.4, 1.0, 1.0]),
                (9, [0.7, 0.65, 0.1, 1.0]),
                (10, [1.0, 0.95, 0.3, 1.0]),
                (11, [0.7, 0.1, 0.1, 1.0]),
                (12, [1.0, 0.25, 0.25, 1.0]),
            ]),
            tps: 6.0,
            front: true,
        }),
    });

    let d = dims(121, 121, 1);
    out.push(Sample {
        file_name: "sandpile.caconf",
        title: "Abelian sandpile",
        description: "Grains pile up and topple at 4. A pile grown from the center forms a symmetric fractal, and each new grain can set off an avalanche.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: SANDPILE.to_string(),
            cells: sandpile_cells(d, 20_000),
            palette: PaletteSettings::Discrete({
                let mut p = vec![
                    (1, [0.15, 0.3, 0.8, 1.0]),
                    (2, [0.2, 0.75, 0.7, 1.0]),
                    (3, [0.95, 0.8, 0.25, 1.0]),
                ];
                p.extend((4..12).map(|s| (s, [1.0, 1.0, 1.0, 1.0])));
                p
            }),
            tps: 30.0,
            front: true,
        }),
    });

    let d = dims(160, 160, 1);
    out.push(Sample {
        file_name: "ising_model.caconf",
        title: "Ising model (magnet)",
        description: "Spins that prefer to agree, shaken by heat. Near the critical temperature, domains of every size form and melt.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: ISING.to_string(),
            cells: ising_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.1, 0.2, 0.7, 1.0]),
                (2, [1.0, 0.8, 0.25, 1.0]),
            ]),
            tps: 30.0,
            front: true,
        }),
    });

    let d = dims(120, 72, 1);
    out.push(Sample {
        file_name: "lattice_gas.caconf",
        title: "Lattice gas (HPP)",
        description: "Particles move in four directions and collide on a grid. A dense gas leaks through a gap into an empty room and evens out.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 16 },
            script: LATTICE_GAS.to_string(),
            cells: gas_cells(d),
            palette: PaletteSettings::Discrete({
                let colors = [
                    [0.25, 0.45, 1.0, 1.0],
                    [0.2, 0.9, 0.9, 1.0],
                    [1.0, 0.9, 0.25, 1.0],
                    [1.0, 0.3, 0.2, 1.0],
                ];
                let mut p: Vec<(u16, [f32; 4])> = (1u16..16)
                    .map(|m| (m, colors[m.count_ones() as usize - 1]))
                    .collect();
                p.push((16, [0.5, 0.5, 0.55, 1.0]));
                p
            }),
            tps: 30.0,
            front: true,
        }),
    });

    let d = dims(129, 129, 1);
    out.push(Sample {
        file_name: "prisoners_dilemma.caconf",
        title: "Spatial prisoner's dilemma",
        description: "One defector among cooperators. Cells copy their best-scoring neighbor, and a symmetric kaleidoscope of strategies grows.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: DILEMMA.to_string(),
            cells: dilemma_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.2, 0.35, 0.95, 1.0]),
                (2, [0.95, 0.2, 0.2, 1.0]),
                (3, [0.25, 0.9, 0.3, 1.0]),
                (4, [1.0, 0.9, 0.2, 1.0]),
            ]),
            tps: 12.0,
            front: true,
        }),
    });

    let d = dims(128, 64, 1);
    out.push(Sample {
        file_name: "odd_even_sort.caconf",
        title: "Sorting network (odd-even sort)",
        description: "Every row is a shuffled list, sorted in parallel by neighbors swapping. Noise turns into a gradient in 128 steps.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: SORTING.to_string(),
            cells: sorting_cells(d),
            palette: gradient(
                1,
                255,
                &[
                    (0.0, [0.05, 0.05, 0.3, 1.0]),
                    (0.5, [0.8, 0.2, 0.5, 1.0]),
                    (1.0, [1.0, 0.95, 0.5, 1.0]),
                ],
            ),
            tps: 15.0,
            front: true,
        }),
    });

    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::engine::{RuleState, compile_rule, step_simulation};
    use ca_core::sim::Simulation;

    fn run(file: &str, steps: usize) -> (Simulation, GridDimensions) {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == file)
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        for _ in 0..steps {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        (sim, c.dims)
    }

    #[test]
    fn rule110_scrolls_and_applies_the_rule() {
        let d = dims(160, 90, 1);
        let start = elementary_cells(d);
        let (sim, _) = run("elementary_rule110.caconf", 1);
        let top = d.height - 1;
        let at = |cells: &[u8], x: i64, y: usize| -> u8 {
            if x < 0 || x >= d.width as i64 {
                0
            } else {
                cells[d.linear_index(x as usize, y, 0)]
            }
        };
        for x in 0..d.width as i64 {
            let k = at(&start, x - 1, top) * 4 + at(&start, x, top) * 2 + at(&start, x + 1, top);
            assert_eq!(at(sim.current(), x, top), (110 >> k) & 1, "x={x}");
            assert_eq!(at(sim.current(), x, top - 1), at(&start, x, top));
        }
    }

    #[test]
    fn ant_matches_a_reference_ant() {
        let steps = 700;
        let (sim, d) = run("langtons_ant.caconf", steps);
        let (w, h) = (d.width as i64, d.height as i64);
        let mut black = std::collections::HashSet::new();
        let (mut x, mut y, mut dir) = (w / 2, h / 2, 0usize);
        let (dx, dy) = ([0, 1, 0, -1], [1, 0, -1, 0]);
        for _ in 0..steps {
            if black.remove(&(x, y)) {
                dir = (dir + 3) % 4;
            } else {
                black.insert((x, y));
                dir = (dir + 1) % 4;
            }
            x = (x + dx[dir] + w) % w;
            y = (y + dy[dir] + h) % h;
        }
        for yy in 0..h {
            for xx in 0..w {
                let v = sim.current()[d.linear_index(xx as usize, yy as usize, 0)];
                let expect = if (xx, yy) == (x, y) {
                    2 + u8::from(black.contains(&(xx, yy))) + 2 * dir as u8
                } else {
                    u8::from(black.contains(&(xx, yy)))
                };
                assert_eq!(v, expect, "({xx},{yy})");
            }
        }
    }

    #[test]
    fn busy_beaver_halts_after_107_steps_with_13_ones() {
        let (sim, d) = run("turing_machine.caconf", 106);
        let halted = |sim: &Simulation| sim.current().iter().any(|&v| v >= 11);
        assert!(!halted(&sim), "should still be running at step 106");
        let (sim, _) = run("turing_machine.caconf", 107);
        assert!(halted(&sim), "should halt at step 107");
        let ones = sim
            .current()
            .iter()
            .filter(|&&v| v == 2 || v == 12 || v == 4 || v == 6 || v == 8 || v == 10)
            .count();
        assert_eq!(ones, 13);
        let (later, _) = run("turing_machine.caconf", 140);
        assert_eq!(later.current(), sim.current());
        let marks: Vec<usize> = (0..d.width).filter(|&x| sim.current()[x] != 1).collect();
        assert!(
            marks.first().unwrap() > &0 && marks.last().unwrap() + 1 < d.width,
            "tape too short: {marks:?}"
        );
    }

    #[test]
    fn sandpile_stays_symmetric_and_topples() {
        let (sim, d) = run("sandpile.caconf", 60);
        let at = |x: usize, y: usize| sim.current()[d.linear_index(x, y, 0)];
        for y in 0..d.height {
            for x in 0..d.width {
                assert_eq!(at(x, y), at(d.width - 1 - x, y), "mirror x ({x},{y})");
                assert_eq!(at(x, y), at(y, x), "transpose ({x},{y})");
            }
        }
        assert!(sim.current().iter().all(|&v| v < 12));
        assert!(sim.current().iter().filter(|&&v| v == 3).count() > 1000);
    }

    #[test]
    fn ising_domains_grow() {
        let like = |sim: &Simulation, d: GridDimensions| {
            (0..d.height)
                .flat_map(|y| (0..d.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    sim.current()[d.linear_index(x, y, 0)]
                        == sim.current()[d.linear_index((x + 1) % d.width, y, 0)]
                })
                .count() as f64
                / d.total_cells() as f64
        };
        let (a, d) = run("ising_model.caconf", 0);
        let (b, _) = run("ising_model.caconf", 150);
        assert!(
            like(&a, d) < 0.55 && like(&b, d) > 0.7,
            "{} -> {}",
            like(&a, d),
            like(&b, d)
        );
    }

    #[test]
    fn gas_conserves_particles_and_spreads() {
        let count = |sim: &Simulation, right: bool, d: GridDimensions| -> u32 {
            (0..d.height)
                .flat_map(|y| (0..d.width).map(move |x| (x, y)))
                .filter(|&(x, _)| (x > d.width / 2) == right)
                .map(|(x, y)| {
                    let v = sim.current()[d.linear_index(x, y, 0)];
                    if v == 16 {
                        0
                    } else {
                        u32::from(v).count_ones()
                    }
                })
                .sum()
        };
        let (a, d) = run("lattice_gas.caconf", 0);
        let (b, _) = run("lattice_gas.caconf", 150);
        let total = |s: &Simulation| count(s, false, d) + count(s, true, d);
        assert!(count(&a, true, d) == 0);
        assert_eq!(total(&a), total(&b));
        assert!(count(&b, true, d) > total(&b) / 20, "gas did not leak");
    }

    #[test]
    fn dilemma_stays_mirror_symmetric_and_grows() {
        let (sim, d) = run("prisoners_dilemma.caconf", 40);
        let at = |x: usize, y: usize| sim.current()[d.linear_index(x, y, 0)];
        let mut defectors = 0;
        for y in 0..d.height {
            for x in 0..d.width {
                assert_eq!(at(x, y), at(d.width - 1 - x, y), "({x},{y})");
                assert_eq!(at(x, y), at(y, x), "({x},{y})");
                defectors += usize::from(matches!(at(x, y), 2 | 4));
            }
        }
        assert!(defectors > 20, "defectors: {defectors}");
    }

    #[test]
    fn sorting_sorts_every_row() {
        let (a, d) = run("odd_even_sort.caconf", 0);
        let (b, _) = run("odd_even_sort.caconf", 128);
        for y in 0..d.height {
            let row = |s: &Simulation| -> Vec<u8> {
                (0..d.width)
                    .map(|x| s.current()[d.linear_index(x, y, 0)])
                    .collect()
            };
            let mut expect = row(&a);
            expect.sort_unstable();
            assert_eq!(row(&b), expect, "row {y}");
        }
    }
}
