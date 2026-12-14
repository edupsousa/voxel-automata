//! Ready-made workbench configurations of well-known cellular automata.
//!
//! `cargo run -p ca-script --example gen_samples -- samples` writes them as `.caconf` files.
//! Rules are written in the usual `S/B/states/neighborhood` notation; "Generations" rules
//! (more than 2 states) keep state 1 as the only "alive" state that neighbors count.

use ca_core::config::WorkbenchConfig;
use ca_core::seed::{SeedKind, SeedParams, SeedShape, generate};
use ca_core::settings::{CameraSettings, PaletteSettings};
use ca_core::{BoundaryMode, GridDimensions};

mod computing;
mod fire;
mod sand;
mod traffic;

pub struct Sample {
    pub file_name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub config: WorkbenchConfig,
}

type Rgba = [f32; 4];

fn dims(w: usize, h: usize, d: usize) -> GridDimensions {
    GridDimensions {
        width: w,
        height: h,
        depth: d,
    }
}

// ---- deterministic helpers ----

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Random live cells (`density` percent) inside a centered box of `size`; the rest is dead.
fn random_in_box(d: GridDimensions, size: [usize; 3], density: f64, seed: u64) -> Vec<u8> {
    let rnd = generate(
        d,
        SeedKind::Random {
            seed,
            density_percent: density,
        },
        1,
    );
    let mask = generate(
        d,
        SeedKind::Box {
            size,
            style: ca_core::seed::Style::Solid,
        },
        1,
    );
    rnd.iter().zip(&mask).map(|(&r, &m)| r & m).collect()
}

fn from_points(
    d: GridDimensions,
    origin: (usize, usize),
    pts: &[(usize, usize)],
    state: u8,
) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for &(x, y) in pts {
        let (x, y) = (origin.0 + x, origin.1 + y);
        if x < d.width && y < d.height {
            cells[d.linear_index(x, y, 0)] = state;
        }
    }
    cells
}

/// Camera framing the whole lattice, `front` for planar models, isometric otherwise.
fn camera(d: GridDimensions, front: bool) -> CameraSettings {
    let extent = (d.width.pow(2) + d.height.pow(2) + d.depth.pow(2)) as f32;
    let distance = extent.sqrt() * 0.5 / (45f32.to_radians() * 0.5).sin() * 1.1;
    let (yaw, pitch) = if front {
        (0.0, 0.0)
    } else {
        (std::f32::consts::FRAC_PI_4, (1.0f32 / 2.0f32.sqrt()).atan())
    };
    CameraSettings {
        target: [0.0; 3],
        yaw,
        pitch,
        distance,
    }
}

/// Looks straight down the Y axis (the app's Top preset), for models laid out on the XZ plane.
fn top_view(mut c: WorkbenchConfig) -> WorkbenchConfig {
    if let Some(cam) = c.camera.as_mut() {
        cam.yaw = 0.0;
        cam.pitch = std::f32::consts::FRAC_PI_2 - 0.001;
    }
    c
}

fn gradient(min: u16, max: u16, stops: &[(f32, Rgba)]) -> PaletteSettings {
    PaletteSettings::Gradient {
        min_state: min,
        max_state: max,
        stops: stops.to_vec(),
    }
}

struct Spec {
    dims: GridDimensions,
    boundary: BoundaryMode<u8>,
    script: String,
    cells: Vec<u8>,
    palette: PaletteSettings,
    tps: f32,
    front: bool,
}

fn config(s: Spec) -> WorkbenchConfig {
    let d = s.dims;
    WorkbenchConfig {
        dims: d,
        boundary: s.boundary,
        rule_script: s.script,
        seed: SeedParams {
            shape: SeedShape::Random,
            ..SeedParams::default()
        },
        tps: s.tps,
        uncapped: false,
        palette: s.palette,
        camera: Some(camera(d, s.front)),
        clip_min: [0; 3],
        clip_max: [d.width as u32 - 1, d.height as u32 - 1, d.depth as u32 - 1],
        show_ghosts: false,
        show_bounding_box: true,
        initial_cells: s.cells,
    }
}

// ---- rule scripts ----

fn list(v: &[u32]) -> String {
    v.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

fn range(a: u32, b: u32) -> Vec<u32> {
    (a..=b).collect()
}

/// Life-like (2 states) rule on a planar lattice.
fn life_like_2d(name: &str, notation: &str, survive: &[u32], birth: &[u32]) -> String {
    format!(
        "// {name} ({notation}) on a planar lattice (8 neighbors).\n\
         fn step(ctx) {{\n    let n = ctx.count_moore_2d_nonzero();\n    \
         if ctx.state() == 1 {{\n        if [{}].contains(n) {{ 1 }} else {{ 0 }}\n    }} else {{\n        \
         if [{}].contains(n) {{ 1 }} else {{ 0 }}\n    }}\n}}\n",
        list(survive),
        list(birth)
    )
}

/// 3D "Generations" rule: `S/B/states` with Moore (26) or von Neumann (6) neighbors.
fn generations_3d(name: &str, survive: &[u32], birth: &[u32], states: u32, moore: bool) -> String {
    let (count, hood) = if moore {
        ("ctx.count_moore(1)", "Moore, 26 neighbors")
    } else {
        ("ctx.count_von_neumann(1)", "von Neumann, 6 neighbors")
    };
    let notation = |v: &[u32]| list(v);
    let decay = if states > 2 {
        format!(
            "        if s == 1 {{\n            if [{s}].contains(n) {{ 1 }} else {{ 2 }}\n        }} else {{\n            \
             if s + 1 < {states} {{ s + 1 }} else {{ 0 }}\n        }}\n",
            s = notation(survive),
            states = states
        )
    } else {
        format!(
            "        if [{}].contains(n) {{ 1 }} else {{ 0 }}\n",
            notation(survive)
        )
    };
    format!(
        "// {name}: survive [{}], birth [{}], {states} states ({hood}).\n\
         // State 1 is alive; states 2..{} decay back to 0. Only state 1 counts as a neighbor.\n\
         fn step(ctx) {{\n    let s = ctx.state();\n    let n = {count};\n    if s == 0 {{\n        \
         if [{}].contains(n) {{ 1 }} else {{ 0 }}\n    }} else {{\n{decay}    }}\n}}\n",
        notation(survive),
        notation(birth),
        states - 1,
        notation(birth)
    )
}

const WIRE_WORLD: &str = "// Wireworld: 0 empty, 1 electron head, 2 electron tail, 3 conductor.\n\
fn step(ctx) {\n    let s = ctx.state();\n    if s == 1 { 2 }\n    else if s == 2 { 3 }\n    \
else if s == 3 {\n        let heads = ctx.count_moore_2d(1);\n        if heads == 1 || heads == 2 { 1 } else { 3 }\n    } else { 0 }\n}\n";

const BRIANS_BRAIN: &str = "// Brian's Brain: 0 off, 1 on, 2 dying. Off cells with exactly 2 'on' neighbors turn on.\n\
fn step(ctx) {\n    let s = ctx.state();\n    if s == 1 { 2 }\n    else if s == 2 { 0 }\n    \
else if ctx.count_moore_2d(1) == 2 { 1 } else { 0 }\n}\n";

fn cyclic(states: u32, threshold: u32) -> String {
    format!(
        "// Cyclic cellular automaton: {states} states 1..={states}. A cell advances to the next\n\
         // state when at least {threshold} neighbors already hold it, producing rotating spirals.\n\
         fn step(ctx) {{\n    let s = ctx.state();\n    let next = if s >= {states} {{ 1 }} else {{ s + 1 }};\n    \
         if ctx.count_moore_2d(next) >= {threshold} {{ next }} else {{ s }}\n}}\n"
    )
}

/// Drossel-Schwabl forest fire: trees grow with probability p, lightning strikes with f,
/// fire spreads to all neighbors and burns out in one step.
const FOREST_FIRE: &str = "// Drossel-Schwabl forest fire. 0 empty, 1 tree, 2 burning.\n\
// Trees grow with probability P, lightning ignites a tree with probability F,\n\
// and fire spreads to every neighboring tree. Keep F much smaller than P.\n\
const P = 0.01;\nconst F = 0.00005;\nfn step(ctx) {\n    let s = ctx.state();\n    if s == 2 { 0 }\n    \
else if s == 1 { if ctx.count_moore_2d(2) > 0 || ctx.chance(F) { 2 } else { 1 } }\n    \
else if ctx.chance(P) { 1 } else { 0 }\n}\n";

/// SIRS epidemic on a lattice: infection spreads from neighbors, recovery gives temporary
/// immunity that wanes, producing travelling waves.
const EPIDEMIC: &str = "// SIRS epidemic. 1 susceptible, 2 infected, 3 recovered (immune), 0 empty.\n\
// Each infected neighbor infects with probability BETA per step; infected recover with\n\
// probability GAMMA; immunity wanes with probability XI.\n\
const BETA = 0.18;\nconst GAMMA = 0.2;\nconst XI = 0.04;\nfn step(ctx) {\n    let s = ctx.state();\n    if s == 1 {\n        let n = ctx.count_moore_2d(2);\n        \
let i = 0;\n        while i < n { if ctx.chance(BETA) { return 2; } i += 1; }\n        1\n    }\n    \
else if s == 2 { if ctx.chance(GAMMA) { 3 } else { 2 } }\n    \
else if s == 3 { if ctx.chance(XI) { 1 } else { 3 } }\n    else { 0 }\n}\n";

/// Dobashi-style cloud formation (after Nagel & Raschke; Dobashi et al. 2000). Each cell
/// packs three flags into its state: humidity (1), activation (2), cloud (4). Only states
/// with the cloud flag are drawn; the others are hidden in the palette.
const CLOUDS: &str = "// Cloud formation. State bits: 1 humid, 2 active (condensing), 4 cloud.\n\
// Active cells spread activation to humid neighbors (biased along +x, the wind), condense into\n\
// cloud, and clouds randomly dissipate while humidity and activation randomly appear.\n\
fn active_at(ctx, dx, dy, dz) {\n    (ctx.neighbor(dx, dy, dz) & 2) != 0\n}\n\
fn step(ctx) {\n    let s = ctx.state();\n    let hum = (s & 1) != 0;\n    let act = (s & 2) != 0;\n    let cld = (s & 4) != 0;\n    \
let next_act = false;\n    if hum && !act {\n        \
if active_at(ctx, -1, 0, 0) || active_at(ctx, -2, 0, 0) || active_at(ctx, 1, 0, 0) { next_act = true; }\n        \
if active_at(ctx, 0, 1, 0) || active_at(ctx, 0, -1, 0) { next_act = true; }\n        \
if active_at(ctx, 0, 0, 1) || active_at(ctx, 0, 0, -1) { next_act = true; }\n    }\n    \
let next_hum = hum && !act;\n    let next_cld = cld || act;\n    \
if next_cld && ctx.chance(0.03) { next_cld = false; }\n    \
if ctx.chance(0.002) { next_hum = true; }\n    if ctx.chance(0.0002) { next_act = true; }\n    \
let out = 0;\n    if next_hum { out += 1; }\n    if next_act { out += 2; }\n    if next_cld { out += 4; }\n    out\n}\n";

/// 3D rain: storms come and go, wind shifts, drops fall, soak into ground whose moisture spreads,
/// and surplus water runs downhill.
const RAIN: &str = r#"// Rain. (Y is up.)
// 0 air, 1 cloud, 2 raindrop, 3..6 ground (3 dry ... 6 saturated), 7 water,
// 8 water being absorbed, 9..12 water about to slide (+x, -x, +z, -z).
//
// Weather lives in globals that `tick` updates once per generation: `rain` (the chance that air
// under a cloud spawns a drop) swells and fades in storms, and the wind (`wind_x`, `wind_z`,
// each -1, 0 or 1) shifts every so often. A drop falls one cell and drifts one cell downwind.
//
// A cell can only rewrite itself, so a slide takes two steps: the water cell announces its
// direction (9..12), then the air cell it points at becomes water and the announcer vanishes.
// Both sides check the same cells, so they always agree. Absorption works the same way:
// water becomes 8, then the ground below gains one moisture level and the 8 vanishes.
fn dx(d) { if d == 0 { 1 } else if d == 1 { -1 } else { 0 } }
fn dz(d) { if d == 2 { 1 } else if d == 3 { -1 } else { 0 } }
fn wet(s) { s == 7 || s >= 8 }
fn isg(s) { s >= 3 && s <= 6 }
fn gm(s) { if s >= 3 && s <= 6 { s - 3 } else { -1 } }

const STORM_PERIOD = 300; // generations from one calm spell to the next
const R_MIN = 0.0005;     // chance per step that air under a cloud spawns a drop, between storms
const R_MAX = 0.04;       // ... at the height of a storm
const WIND_EVERY = 150;   // generations between wind changes
const ABSORB = 0.3;    // chance per step that water soaks into totally dry ground
const D_DOWN = 0.04;   // chance per step that moisture seeps one cell down
const D_SIDE = 0.02;   // chance per step that moisture creeps sideways
const DRY = 0.004;     // chance per step that exposed ground loses a moisture level
const LEVEL = 0.5;     // chance per step that piled-up water spreads sideways

fn init(g) {
    g.set("rain", R_MIN);
    g.set("wind_x", 0);
    g.set("wind_z", 0);
}

fn tick(g) {
    let gen = g.generation();
    let s = sin(3.14159 * (gen % STORM_PERIOD).to_float() / STORM_PERIOD.to_float());
    g.set("rain", R_MIN + (R_MAX - R_MIN) * s * s * s * s);
    if gen % WIND_EVERY == 0 {
        let w = g.random_int(5);          // 0 calm, then +x, -x, +z, -z
        g.set("wind_x", if w == 1 { 1 } else if w == 2 { -1 } else { 0 });
        g.set("wind_z", if w == 3 { 1 } else if w == 4 { -1 } else { 0 });
    }
}

// Will a drop land in the air cell at offset (ox, oz)? A drop moves one cell downwind and down,
// or straight down when the wind-blown cell is taken. The cell and the drop work out the same
// answer from the same cells.
fn drop_at(ctx, ox, oz, wx, wz) {
    if (wx != 0 || wz != 0) && ctx.neighbor(ox - wx, 1, oz - wz) == 2 { return true; }
    if ctx.neighbor(ox, 1, oz) != 2 { return false; }
    (wx == 0 && wz == 0) || ctx.neighbor(ox + wx, 0, oz + wz) != 0
}

fn step(ctx) {
    let s = ctx.state();
    let above = ctx.neighbor(0, 1, 0);
    let below = ctx.neighbor(0, -1, 0);
    let wx = ctx.global("wind_x");
    let wz = ctx.global("wind_z");

    if s == 0 {
        // Water sliding in from the side (a drop landing here wins the tie).
        if drop_at(ctx, 0, 0, wx, wz) { return 2; }
        if ctx.neighbor(-1, 0, 0) == 9 || ctx.neighbor(1, 0, 0) == 10 { return 7; }
        if ctx.neighbor(0, 0, -1) == 11 || ctx.neighbor(0, 0, 1) == 12 { return 7; }
        if above == 1 && ctx.chance(ctx.global("rain")) { return 2; }
        return 0;
    }
    if s == 2 {
        if wx == 0 && wz == 0 { return if below == 0 { 0 } else { 7 }; }
        if ctx.neighbor(wx, -1, wz) == 0 { return 0; }          // drifts downwind
        if below != 0 { return 7; }                              // lands
        // Falls straight down, unless another drop is arriving there first.
        return if ctx.neighbor(-wx, 0, -wz) == 2 { 2 } else { 0 };
    }
    if isg(s) {
        let m = s - 3;
        if above == 8 { return s + 1; }
        // Moisture flows to drier neighbors: easily downward, slowly sideways, never upward.
        let hi = -1;
        let lo = 9;
        for d in 0..4 {
            let nb = ctx.neighbor(dx(d), 0, dz(d));
            let g = gm(nb);
            if g > hi { hi = g; }
            if g >= 0 && g < lo { lo = g; }
        }
        let n = m;
        if gm(above) > m && ctx.chance(D_DOWN) { n += 1; }
        else if hi >= m + 2 && ctx.chance(D_SIDE) { n += 1; }
        let gb = gm(below);
        if gb >= 0 && gb < m && ctx.chance(D_DOWN) { n -= 1; }
        else if lo <= m - 2 && ctx.chance(D_SIDE) { n -= 1; }
        if above == 0 && n > 0 && ctx.chance(DRY) { n -= 1; }
        return 3 + n;
    }
    if s == 8 { return 0; }
    if s >= 9 {
        // Leave if the target is still free, otherwise stay as water.
        let d = s - 9;
        if ctx.neighbor(dx(d), 0, dz(d)) != 0 { return 7; }
        return if drop_at(ctx, dx(d), dz(d), wx, wz) { 7 } else { 0 };
    }
    if s != 7 { return s; }

    // Water.
    if below == 0 { return 2; }
    // Thirstier ground (lower moisture) soaks faster; saturated ground takes nothing.
    if isg(below) && below < 6 {
        let thirst = (6 - below).to_float() / 3.0;
        if ctx.chance(ABSORB * thirst) { return 8; }
    }
    let start = ctx.random_int(4);
    // Downhill: the side cell is open and has nothing under it.
    for i in 0..4 {
        let d = (start + i) % 4;
        if ctx.neighbor(dx(d), 0, dz(d)) != 0 { continue; }
        if ctx.neighbor(dx(d), -1, dz(d)) == 0 { return 9 + d; }
    }
    // A thin film on the ground runs onto a lower thin film beside it.
    if isg(below) {
        for i in 0..4 {
            let d = (start + i) % 4;
            if ctx.neighbor(dx(d), 0, dz(d)) != 0 { continue; }
            if ctx.neighbor(dx(d), -1, dz(d)) != 7 { continue; }
            let low = ctx.neighbor(dx(d), -2, dz(d));
            if isg(low) { return 9 + d; }
        }
    }
    // Flooding: water three or more deep spreads over level ground.
    if wet(below) && wet(ctx.neighbor(0, -2, 0)) && ctx.chance(LEVEL) {
        for i in 0..4 {
            let d = (start + i) % 4;
            if ctx.neighbor(dx(d), 0, dz(d)) == 0 { return 9 + d; }
        }
    }
    7
}
"#;

fn forest_cells(d: GridDimensions) -> Vec<u8> {
    (0..d.total_cells())
        .map(|i| u8::from(mix(0xF0E5 ^ i as u64) % 100 < 45))
        .collect()
}

fn epidemic_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![1u8; d.total_cells()];
    for dy in 0..4 {
        for dx in 0..4 {
            cells[d.linear_index(d.width / 2 + dx, d.height / 2 + dy, 0)] = 2;
        }
    }
    cells
}

fn cloud_cells(d: GridDimensions) -> Vec<u8> {
    (0..d.total_cells())
        .map(|i| {
            let r = mix(0xC10D ^ i as u64) % 1000;
            if r < 2 {
                3
            } else if r < 300 {
                1
            } else {
                0
            }
        })
        .collect()
}

fn rain_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for z in 0..d.depth {
        for x in 0..d.width {
            // Uneven ground with a basin, plus a patchy cloud layer near the top.
            let (fx, fz) = (x as f32, z as f32);
            let h = 3.0 + 2.0 * (fx * 0.25).sin() * (fz * 0.2).cos();
            for y in 0..=(h as usize) {
                cells[d.linear_index(x, y, z)] = 3;
            }
            let cloud = (fx * 0.12).sin() + (fz * 0.1).cos() + 0.6 * (fx * 0.05 + fz * 0.07).sin();
            if cloud > 0.4 {
                cells[d.linear_index(x, d.height - 3, z)] = 1;
                cells[d.linear_index(x, d.height - 4, z)] = 1;
            }
        }
    }
    cells
}

/// Nagel-Schreckenberg highway with lane changes. Even generations change lanes, odd ones
/// drive forward; `random_at` lets a car and the cell it lands on agree on its dawdling.
const HIGHWAY: &str = r#"// Multi-lane Nagel-Schreckenberg traffic. Lanes run along x (wrapping), one per z row;
// y=0 is road, cars drive at y=1. 0 empty, 1..6 car going 0..5 cells per step, 13 road,
// 14 guard rail. Even generations change lanes, odd generations drive forward.
fn car(s) { s >= 1 && s <= 6 }

// Free cells ahead (up to 5) of whatever sits at lane offset oz.
fn gap_at(ctx, oz) { ctx.distance_to(0, 0, oz, 1, 0, 0, 5) - 1 }

// Speed after accelerating and braking for the gap: s is the car's state (speed + 1).
fn accel(s, gap) {
    let a = if s < 5 { s } else { 5 };
    if a > gap { gap } else { a }
}

// Does the car at lane offset oz want to move into lane oz + side?
fn wants(ctx, oz, side) {
    let s = ctx.neighbor(0, 0, oz);
    if !car(s) { return false; }
    let gap = gap_at(ctx, oz);
    if gap >= (if s < 5 { s } else { 5 }) { return false; }      // not held up
    if ctx.neighbor(0, 0, oz + side) != 0 { return false; }      // lane taken
    if gap_at(ctx, oz + side) <= gap { return false; }           // no better there
    let b = ctx.distance_to(0, 0, oz + side, -1, 0, 0, 5);
    if b <= 5 && ctx.neighbor(-b, 0, oz + side) >= b { return false; } // would cut someone off
    ctx.random_at(0, 0, oz) < LANE_CHANGE
}

const DAWDLE = 0.25;   // chance a moving car slows down for no reason
const LANE_CHANGE = 0.7; // chance a held-up car takes a free, better lane

fn step(ctx) {
    let s = ctx.state();
    if s >= 13 { return s; }
    if ctx.generation() % 2 == 0 {
        if s == 0 {
            // Lower-z neighbors that want in win; a car prefers +z when both sides suit it.
            if wants(ctx, -1, 1) { return ctx.neighbor(0, 0, -1); }
            if wants(ctx, 1, -1) && !wants(ctx, 1, 1) { return ctx.neighbor(0, 0, 1); }
            return 0;
        }
        if wants(ctx, 0, 1) { return 0; }
        if wants(ctx, 0, -1) && !wants(ctx, -2, 1) { return 0; }
        return s;
    }
    if s == 0 {
        // Is there a car behind that ends its move exactly here?
        let k = ctx.distance_to(-1, 0, 0, 5);
        if k > 5 { return 0; }
        let sb = ctx.neighbor(-k, 0, 0);
        if !car(sb) { return 0; }
        let gap = k + ctx.distance_to(1, 0, 0, 5) - 1;
        let a = accel(sb, gap);
        if a > 0 && ctx.random_at(-k, 0, 0) < DAWDLE { a -= 1; }
        return if a == k { 1 + a } else { 0 };
    }
    let a = accel(s, gap_at(ctx, 0));
    if a > 0 && ctx.random_at(0, 0, 0) < DAWDLE { a -= 1; }
    if a == 0 { 1 } else { 0 }
}
"#;

/// Biham-Middleton-Levine: red cars drive +x, blue cars +z, taking turns.
const BML: &str = r#"// Biham-Middleton-Levine traffic on a torus. 1 red car (+x), 2 blue car (+z).
// Red cars move on even generations and blue cars on odd ones. A car moves when the cell ahead
// is free; that cell pulls it in by looking one cell back, so both sides agree.
fn step(ctx) {
    let s = ctx.state();
    let red = ctx.generation() % 2 == 0;
    if red {
        if s == 0 { return if ctx.neighbor(-1, 0, 0) == 1 { 1 } else { 0 }; }
        if s == 1 { return if ctx.neighbor(1, 0, 0) == 0 { 0 } else { 1 }; }
    } else {
        if s == 0 { return if ctx.neighbor(0, 0, -1) == 2 { 2 } else { 0 }; }
        if s == 2 { return if ctx.neighbor(0, 0, 1) == 0 { 0 } else { 2 }; }
    }
    s
}
"#;

fn highway_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for z in 0..d.depth {
        let rail = z == 0 || z == d.depth - 1;
        for x in 0..d.width {
            cells[d.linear_index(x, 0, z)] = 13;
            if rail {
                cells[d.linear_index(x, 1, z)] = 14;
                continue;
            }
            let r = mix((z * d.width + x) as u64 ^ 0x7121) >> 11;
            if (r as f64 / (1u64 << 53) as f64) < 0.2 {
                cells[d.linear_index(x, 1, z)] = 1;
            }
        }
    }
    cells
}

fn bml_cells(d: GridDimensions, density: f64) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    for z in 0..d.depth {
        for x in 0..d.width {
            let r = (mix((z * d.width + x) as u64 ^ 0xB31) >> 11) as f64 / (1u64 << 53) as f64;
            if r < density {
                cells[d.linear_index(x, 0, z)] = if r < density / 2.0 { 1 } else { 2 };
            }
        }
    }
    cells
}

/// A snow globe whose "down" follows the viewer's screen-up (`g.view_up()`).
const SNOW_GLOBE: &str = r#"// Snow globe. 1 glass, 2 base, 3 snow, 4 ground, 5 trunk, 6 pine, 7 wall, 8 roof.
// "Down" is whatever points away from the top of your screen: tilt the camera and the snow
// follows, as if you had turned the globe in your hands.
//
// Flakes use the pull pattern. Each one picks a move for this step (fall, fall and drift, or just
// drift) from a random number every cell can compute for it. A flake leaves only when its target
// is free and it wins against the other flakes aiming at the same cell, and the target pulls it
// in by running the same check.

const P_FALL = 0.22;   // chance per step that a flake sinks one cell (a thick liquid: slow)
const P_DIAG = 0.1;    // ... sinks and drifts sideways (this is also how snow slides down a pile)
const P_DRIFT = 0.05;  // ... only drifts sideways, and only while it is in open water
const HOLD = 4;        // steps the sideways drift keeps its direction, so flakes meander
const SWITCH = 0.15;   // how much another axis must lead before "down" changes axis

fn set_vec(g, name, axis, sign) {
    g.set(name + "x", if axis == 0 { sign } else { 0 });
    g.set(name + "y", if axis == 1 { sign } else { 0 });
    g.set(name + "z", if axis == 2 { sign } else { 0 });
}

fn init(g) {
    set_vec(g, "g", 1, -1);   // down
    set_vec(g, "l", 0, 1);    // this step's sideways drift
}

fn tick(g) {
    let u = g.view_up();
    // Stay on the current axis unless another one clearly leads, so a camera resting between two
    // axes does not make the snow flicker back and forth.
    let cur = if g.get("gx") != 0 { 0 } else if g.get("gy") != 0 { 1 } else { 2 };
    let best = 0;
    if u[1].abs() > u[best].abs() { best = 1; }
    if u[2].abs() > u[best].abs() { best = 2; }
    let axis = if u[best].abs() > u[cur].abs() + SWITCH { best } else { cur };
    set_vec(g, "g", axis, if u[axis] > 0.0 { -1 } else { 1 });

    // Sideways drift: one of the four directions across gravity, the same for every flake. It
    // changes only every HOLD steps (or at once when gravity turns), so flakes meander slowly
    // instead of jittering.
    if g.generation() % HOLD == 0 || axis != cur {
        let pick = g.random_int(4);
        let across = if pick < 2 { (axis + 1) % 3 } else { (axis + 2) % 3 };
        set_vec(g, "l", across, if pick % 2 == 0 { 1 } else { -1 });
    }
}

// Move k of a flake: 0 straight down, 1 down and sideways, 2 sideways.
fn mvec(k, g, l) {
    if k == 0 { g } else if k == 1 { [g[0] + l[0], g[1] + l[1], g[2] + l[2]] } else { l }
}

// The move the flake at this offset chose, or -1 if it stays put. A flake resting on something
// never drifts sideways on its own, so settled snow stays settled.
fn move_at(ctx, ox, oy, oz, g) {
    let r = ctx.random_at(ox, oy, oz);
    if r < P_FALL { return 0; }
    if r < P_FALL + P_DIAG { return 1; }
    if r < P_FALL + P_DIAG + P_DRIFT && ctx.neighbor(ox + g[0], oy + g[1], oz + g[2]) == 0 { return 2; }
    -1
}

// Which move wins the cell at offset t, or -1 if no flake gets it (the cell must be empty).
fn winner(ctx, t, g, l) {
    for k in 0..3 {
        let m = mvec(k, g, l);
        let ox = t[0] - m[0];
        let oy = t[1] - m[1];
        let oz = t[2] - m[2];
        if ctx.neighbor(ox, oy, oz) == 3 && move_at(ctx, ox, oy, oz, g) == k { return k; }
    }
    -1
}

fn step(ctx) {
    let s = ctx.state();
    if s != 0 && s != 3 { return s; }
    // An empty cell with no flake next to it cannot pull one in. (A flake must always run: its
    // target may be pulling it even when nothing else is around.)
    if s == 0 && ctx.count_moore(3) == 0 { return 0; }
    let g = [ctx.global("gx"), ctx.global("gy"), ctx.global("gz")];
    let l = [ctx.global("lx"), ctx.global("ly"), ctx.global("lz")];
    if s == 0 {
        return if winner(ctx, [0, 0, 0], g, l) >= 0 { 3 } else { 0 };
    }
    let k = move_at(ctx, 0, 0, 0, g);
    if k < 0 { return 3; }
    let m = mvec(k, g, l);
    if ctx.neighbor(m[0], m[1], m[2]) != 0 { return 3; }
    if winner(ctx, m, g, l) == k { 0 } else { 3 }
}
"#;

fn globe_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    let (cx, cz) = (20.0f32, 20.0f32);
    let (cy, radius) = (28.0f32, 19.0f32);
    let dist = |x: usize, y: usize, z: usize| {
        ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2) + (z as f32 - cz).powi(2)).sqrt()
    };
    let ground = 14;
    for z in 0..d.depth {
        for y in 0..d.height {
            for x in 0..d.width {
                let i = d.linear_index(x, y, z);
                let r = dist(x, y, z);
                let flat = ((x as f32 - cx).powi(2) + (z as f32 - cz).powi(2)).sqrt();
                cells[i] = if (radius - 2.0..radius).contains(&r) {
                    1
                } else if y <= 8 && flat < 15.0 {
                    2
                } else if r < radius - 2.0 && y <= ground {
                    4
                } else {
                    0
                };
            }
        }
    }
    // A pine and a small house on the ground.
    for y in 1..=3 {
        cells[d.linear_index(20, ground + y, 14)] = 5;
    }
    for (layer, half) in [4i32, 3, 2, 1, 0].into_iter().enumerate() {
        for dz in -half..=half {
            for dx in -half..=half {
                let (x, z) = ((20 + dx) as usize, (14 + dz) as usize);
                cells[d.linear_index(x, ground + 3 + layer, z)] = 6;
            }
        }
    }
    for y in 1..=4 {
        for z in 21..=25 {
            for x in 24..=28 {
                cells[d.linear_index(x, ground + y, z)] = 7;
            }
        }
    }
    for z in 20..=26 {
        for x in 23..=29 {
            cells[d.linear_index(x, ground + 5, z)] = 8;
        }
    }
    // Snow, thrown in as if the globe had just been shaken.
    for z in 0..d.depth {
        for y in 0..d.height {
            for x in 0..d.width {
                let i = d.linear_index(x, y, z);
                if cells[i] != 0 || dist(x, y, z) >= radius - 3.0 {
                    continue;
                }
                let r = (mix(i as u64 ^ 0x5A0E) >> 11) as f64 / (1u64 << 53) as f64;
                if r < 0.07 {
                    cells[i] = 3;
                }
            }
        }
    }
    cells
}

/// 3D flood over terrain: 0 air, 1 water, 2 rock, 3 spring. Water is conserved: it falls, slides
/// down slopes and levels out sideways, using the pull pattern so no drop is lost or duplicated.
const FLOOD: &str = r#"// Flooding. 0 air, 1 water, 2 rock, 3 spring (an endless source). Y is up.
//
// Water is conserved and uses the pull pattern: each drop picks one move for this step from a
// random number every cell can compute for it. A drop leaves only if it wins its target against
// the other drops aiming at the same cell, and the target pulls it in by running the same check.

const REACH = 3;        // how far a drop looks along the surface for a lower place to flow to
const P_SPRING = 0.5;   // chance per step that a spring pushes water into a free cell next to it

fn dx(d) { if d == 0 { 1 } else if d == 1 { -1 } else { 0 } }
fn dz(d) { if d == 2 { 1 } else if d == 3 { -1 } else { 0 } }

// Move k: 0 straight down, 1..4 down and across, 5..8 across (direction (k - 1) % 4).
fn mvec(k) {
    if k == 0 { return [0, -1, 0]; }
    let d = (k - 1) % 4;
    [dx(d), if k < 5 { -1 } else { 0 }, dz(d)]
}

// The move the drop at this offset chose, or -1 if it stays. It falls when it can, then slides
// down a step, then flows across the surface only if there is a lower place within REACH.
// Flat water has none of these, so a pool at rest stays at rest.
fn pick(ctx, ox, oy, oz) {
    if ctx.neighbor(ox, oy - 1, oz) == 0 { return 0; }
    let start = (ctx.random_at(ox, oy, oz) * 4.0).to_int();
    for j in 0..4 {
        let d = (start + j) % 4;
        if ctx.neighbor(ox + dx(d), oy, oz + dz(d)) == 0
            && ctx.neighbor(ox + dx(d), oy - 1, oz + dz(d)) == 0 { return 1 + d; }
    }
    for j in 0..4 {
        let d = (start + j) % 4;
        let ax = dx(d);
        let az = dz(d);
        if ctx.neighbor(ox + ax, oy, oz + az) != 0 || ctx.neighbor(ox + ax, oy - 1, oz + az) == 0 { continue; }
        for k in 2..=REACH {
            if ctx.neighbor(ox + ax * k, oy, oz + az * k) != 0 { break; }
            if ctx.neighbor(ox + ax * k, oy - 1, oz + az * k) == 0 { return 5 + d; }
        }
    }
    -1
}

// Which move wins the empty cell at this offset, or -1 if no drop gets it.
fn winner(ctx, tx, ty, tz) {
    for k in 0..9 {
        let m = mvec(k);
        let ox = tx - m[0];
        let oy = ty - m[1];
        let oz = tz - m[2];
        if ctx.neighbor(ox, oy, oz) == 1 && pick(ctx, ox, oy, oz) == k { return k; }
    }
    -1
}

fn next_to_spring(ctx) {
    ctx.neighbor(0, 1, 0) == 3 || ctx.neighbor(1, 0, 0) == 3 || ctx.neighbor(-1, 0, 0) == 3
        || ctx.neighbor(0, 0, 1) == 3 || ctx.neighbor(0, 0, -1) == 3
}

fn step(ctx) {
    let s = ctx.state();
    if s >= 2 { return s; }
    if s == 0 {
        if next_to_spring(ctx) && ctx.random_at(0, 0, 0) < P_SPRING { return 1; }
        if ctx.count_moore(1) == 0 { return 0; }
        return if winner(ctx, 0, 0, 0) >= 0 { 1 } else { 0 };
    }
    let k = pick(ctx, 0, 0, 0);
    if k < 0 { return 1; }
    let m = mvec(k);
    if winner(ctx, m[0], m[1], m[2]) == k { 0 } else { 1 }
}
"#;

/// Rolling rock terrain (height from layered sines) with a spring on the high side.
fn flood_cells(d: GridDimensions) -> Vec<u8> {
    let mut cells = vec![0u8; d.total_cells()];
    let mut tops = vec![0usize; d.width * d.depth];
    for z in 0..d.depth {
        for x in 0..d.width {
            let (fx, fz) = (x as f32, z as f32);
            let h = 14.0
                + 7.0 * (fx * 0.21).sin() * (fz * 0.17).cos()
                + 4.0 * (fx * 0.07 + fz * 0.09).sin();
            let top = (h.max(2.0) as usize).min(d.height - 2);
            tops[z * d.width + x] = top;
            for y in 0..=top {
                cells[d.linear_index(x, y, z)] = 2;
            }
        }
    }
    // The spring: a small block resting on the terrain at the high side.
    for z in 30..33 {
        for x in 3..6 {
            cells[d.linear_index(x, tops[z * d.width + x] + 1, z)] = 3;
        }
    }
    cells
}

// ---- samples ----

const GOSPER_GUN: &[(usize, usize)] = &[
    (0, 4),
    (0, 5),
    (1, 4),
    (1, 5),
    (10, 4),
    (10, 5),
    (10, 6),
    (11, 3),
    (11, 7),
    (12, 2),
    (12, 8),
    (13, 2),
    (13, 8),
    (14, 5),
    (15, 3),
    (15, 7),
    (16, 4),
    (16, 5),
    (16, 6),
    (17, 5),
    (20, 2),
    (20, 3),
    (20, 4),
    (21, 2),
    (21, 3),
    (21, 4),
    (22, 1),
    (22, 5),
    (24, 0),
    (24, 1),
    (24, 5),
    (24, 6),
    (34, 2),
    (34, 3),
    (35, 2),
    (35, 3),
];

const R_PENTOMINO: &[(usize, usize)] = &[(1, 0), (2, 0), (0, 1), (1, 1), (1, 2)];

fn wireworld_cells(d: GridDimensions) -> Vec<u8> {
    // A rectangular loop of wire with two electrons circulating, plus a branch with a diode-like
    // spur so the signal splits and recombines.
    let mut cells = vec![0u8; d.total_cells()];
    let mut put = |x: usize, y: usize, s: u8| cells[d.linear_index(x, y, 0)] = s;
    let (x0, y0, x1, y1) = (8, 8, 40, 24);
    for x in x0..=x1 {
        put(x, y0, 3);
        put(x, y1, 3);
    }
    for y in y0..=y1 {
        put(x0, y, 3);
        put(x1, y, 3);
    }
    for x in 20..=28 {
        put(x, 16, 3); // a chord across the loop
    }
    for y in (y0..=y1).filter(|&y| y == 16) {
        put(20, y, 3);
        put(28, y, 3);
    }
    for y in y0..=16 {
        put(20, y, 3);
    }
    for y in 16..=y1 {
        put(28, y, 3);
    }
    // Two electrons (head followed by tail) travelling along the top wire.
    put(12, y0, 2);
    put(13, y0, 1);
    put(32, y0, 2);
    put(33, y0, 1);
    cells
}

pub fn all() -> Vec<Sample> {
    let warm = [(0.0, [1.0, 0.9, 0.2, 1.0]), (1.0, [0.8, 0.1, 0.1, 1.0])];
    let ice = [(0.0, [0.55, 0.9, 1.0, 1.0]), (1.0, [0.1, 0.2, 0.8, 1.0])];
    let mut out = Vec::new();

    // ---- 2D ----
    let d = dims(120, 70, 1);
    out.push(Sample {
        file_name: "life_gosper_glider_gun.caconf",
        title: "Life: Gosper glider gun",
        description: "Conway's Life (B3/S23). The first known gun: emits a glider every 30 generations. Bounded edges.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: life_like_2d("Conway's Life", "B3/S23", &[2, 3], &[3]),
            cells: from_points(d, (5, 5), GOSPER_GUN, 1),
            palette: gradient(1, 1, &[(0.0, [0.2, 1.0, 0.4, 1.0]), (1.0, [0.2, 1.0, 0.4, 1.0])]),
            tps: 30.0,
            front: true,
        }),
    });

    let d = dims(200, 200, 1);
    out.push(Sample {
        file_name: "life_r_pentomino.caconf",
        title: "Life: R-pentomino",
        description: "Five cells that take 1103 generations to stabilise, spawning gliders on the way. Toroidal.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("Conway's Life", "B3/S23", &[2, 3], &[3]),
            cells: from_points(d, (99, 99), R_PENTOMINO, 1),
            palette: gradient(1, 1, &[(0.0, [1.0, 0.8, 0.2, 1.0]), (1.0, [1.0, 0.8, 0.2, 1.0])]),
            tps: 60.0,
            front: true,
        }),
    });

    let d = dims(128, 128, 1);
    let soup = |density: f64, seed: u64| {
        generate(
            d,
            SeedKind::Random {
                seed,
                density_percent: density,
            },
            1,
        )
    };
    out.push(Sample {
        file_name: "life_soup.caconf",
        title: "Life: random soup",
        description: "Conway's Life from a 30% random soup: watch still lifes, blinkers and gliders emerge.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("Conway's Life", "B3/S23", &[2, 3], &[3]),
            cells: soup(30.0, 7),
            palette: gradient(1, 1, &[(0.0, [0.9, 0.95, 1.0, 1.0]), (1.0, [0.9, 0.95, 1.0, 1.0])]),
            tps: 20.0,
            front: true,
        }),
    });
    out.push(Sample {
        file_name: "highlife_soup.caconf",
        title: "HighLife (B36/S23)",
        description: "Life plus birth on 6 neighbors. Famous for its small self-replicating pattern.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("HighLife", "B36/S23", &[2, 3], &[3, 6]),
            cells: soup(25.0, 11),
            palette: gradient(1, 1, &[(0.0, [1.0, 0.6, 0.3, 1.0]), (1.0, [1.0, 0.6, 0.3, 1.0])]),
            tps: 20.0,
            front: true,
        }),
    });
    out.push(Sample {
        file_name: "day_and_night.caconf",
        title: "Day & Night (B3678/S34678)",
        description: "Symmetric under swapping live and dead cells; grows blobby oceans with islands.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("Day & Night", "B3678/S34678", &[3, 4, 6, 7, 8], &[3, 6, 7, 8]),
            cells: soup(50.0, 3),
            palette: gradient(1, 1, &[(0.0, [0.95, 0.9, 0.4, 1.0]), (1.0, [0.95, 0.9, 0.4, 1.0])]),
            tps: 20.0,
            front: true,
        }),
    });

    let d = dims(160, 160, 1);
    out.push(Sample {
        file_name: "seeds_bloom.caconf",
        title: "Seeds (B2/S)",
        description: "Every live cell dies each generation, but births are explosive: a tiny cluster blooms outward.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("Seeds", "B2/S", &[], &[2]),
            cells: random_in_box(d, [10, 10, 1], 55.0, 5),
            palette: gradient(1, 1, &[(0.0, [1.0, 0.4, 0.8, 1.0]), (1.0, [1.0, 0.4, 0.8, 1.0])]),
            tps: 15.0,
            front: true,
        }),
    });
    let d = dims(128, 128, 1);
    out.push(Sample {
        file_name: "maze_growth.caconf",
        title: "Maze (B3/S12345)",
        description: "A small random cluster grows into a labyrinth of corridors.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: life_like_2d("Maze", "B3/S12345", &[1, 2, 3, 4, 5], &[3]),
            cells: random_in_box(d, [14, 14, 1], 55.0, 21),
            palette: gradient(
                1,
                1,
                &[(0.0, [0.5, 0.9, 0.6, 1.0]), (1.0, [0.5, 0.9, 0.6, 1.0])],
            ),
            tps: 20.0,
            front: true,
        }),
    });
    out.push(Sample {
        file_name: "brians_brain.caconf",
        title: "Brian's Brain",
        description: "Three states (off, on, dying). Fires rippling gliders everywhere; never settles.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: BRIANS_BRAIN.to_string(),
            cells: soup(18.0, 13),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.3, 0.8, 1.0, 1.0]),
                (2, [0.15, 0.2, 0.6, 1.0]),
            ]),
            tps: 20.0,
            front: true,
        }),
    });

    let d = dims(48, 32, 1);
    out.push(Sample {
        file_name: "wireworld_loop.caconf",
        title: "Wireworld: circulating electrons",
        description: "Four-state circuit simulator. Electrons (head then tail) chase around a loop with a chord that splits the signal.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Bounded { border_state: 0 },
            script: WIRE_WORLD.to_string(),
            cells: wireworld_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.4, 0.8, 1.0, 1.0]),
                (2, [1.0, 0.35, 0.2, 1.0]),
                (3, [0.95, 0.8, 0.2, 1.0]),
            ]),
            tps: 12.0,
            front: true,
        }),
    });

    let d = dims(160, 160, 1);
    let n_states = 5u32;
    let mut cyc = vec![0u8; d.total_cells()];
    for (i, c) in cyc.iter_mut().enumerate() {
        *c = 1 + (mix(0xC1C1 ^ i as u64) % u64::from(n_states)) as u8;
    }
    out.push(Sample {
        file_name: "cyclic_spirals.caconf",
        title: "Cyclic CA: spirals",
        description: "5 states in a rock-paper-scissors cycle. Random noise self-organises into rotating spiral waves.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: cyclic(n_states, 3),
            cells: cyc,
            palette: gradient(
                1,
                n_states as u16,
                &[
                    (0.0, [1.0, 0.2, 0.2, 1.0]),
                    (0.2, [1.0, 0.9, 0.2, 1.0]),
                    (0.4, [0.2, 1.0, 0.3, 1.0]),
                    (0.6, [0.2, 0.9, 1.0, 1.0]),
                    (0.8, [0.5, 0.3, 1.0, 1.0]),
                    (1.0, [1.0, 0.2, 0.7, 1.0]),
                ],
            ),
            tps: 30.0,
            front: true,
        }),
    });

    let d = dims(200, 200, 1);
    out.push(Sample {
        file_name: "forest_fire.caconf",
        title: "Forest fire (Drossel-Schwabl)",
        description: "Stochastic forest fire: trees grow at random, lightning strikes rarely, fire sweeps through dense stands. Self-organises to a critical state with fires of all sizes.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: FOREST_FIRE.to_string(),
            cells: forest_cells(d),
            palette: PaletteSettings::Discrete(vec![(1, [0.1, 0.6, 0.15, 1.0]), (2, [1.0, 0.45, 0.05, 1.0])]),
            tps: 20.0,
            front: true,
        }),
    });
    let d = dims(180, 180, 1);
    out.push(Sample {
        file_name: "epidemic_sirs.caconf",
        title: "Epidemic (SIRS waves)",
        description: "Infection spreads from a small outbreak as a ring, leaving immune cells behind; immunity fades and the disease returns in waves.",
        config: config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: EPIDEMIC.to_string(),
            cells: epidemic_cells(d),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.25, 0.45, 0.8, 1.0]),
                (2, [0.95, 0.15, 0.15, 1.0]),
                (3, [0.4, 0.8, 0.45, 1.0]),
            ]),
            tps: 20.0,
            front: true,
        }),
    });

    // ---- 3D ----
    let d3 = dims(48, 48, 48);
    out.push(Sample {
        file_name: "life3d_5766.caconf",
        title: "3D Life 5766",
        description: "Bays' 3D Life: survive on 5-7 neighbors, birth on 6. A dense random core collapses within a few generations into a small set of stable structures.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: crate::presets::LIFE_3D_5766.source.to_string(),
            cells: random_in_box(d3, [30, 30, 30], 55.0, 2),
            palette: gradient(1, 1, &warm),
            tps: 12.0,
            front: false,
        }),
    });
    out.push(Sample {
        file_name: "life3d_4555.caconf",
        title: "3D Life 4555",
        description: "Bays' other 3D Life: survive on 4-5 neighbors, birth on 5. Settles quickly into stable remnants.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: crate::presets::LIFE_3D_4555.source.to_string(),
            cells: random_in_box(d3, [30, 30, 30], 55.0, 4),
            palette: gradient(1, 1, &ice),
            tps: 12.0,
            front: false,
        }),
    });
    let d3 = dims(64, 64, 64);
    out.push(Sample {
        file_name: "crystal_growth.caconf",
        title: "3D Crystal growth (S0-6/B1,3/2, von Neumann)",
        description: "A single seed cell grows into a branching, symmetric crystal.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: generations_3d("Crystal growth", &range(0, 6), &[1, 3], 2, false),
            cells: generate(d3, SeedKind::Point, 1),
            palette: gradient(1, 1, &ice),
            tps: 15.0,
            front: false,
        }),
    });
    out.push(Sample {
        file_name: "clouds.caconf",
        title: "3D Clouds (S13-26/B13-14,17-19/2)",
        description: "A noisy cube smooths into rounded 3D blobs that settle into a stable shape.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: generations_3d("Clouds", &range(13, 26), &[13, 14, 17, 18, 19], 2, true),
            cells: random_in_box(d3, [32, 32, 32], 60.0, 8),
            palette: gradient(
                1,
                1,
                &[(0.0, [0.85, 0.9, 1.0, 1.0]), (1.0, [0.85, 0.9, 1.0, 1.0])],
            ),
            tps: 10.0,
            front: false,
        }),
    });
    out.push(Sample {
        file_name: "pyroclastic.caconf",
        title: "3D Pyroclastic (S4-7/B6-8/10)",
        description: "Ten-state Generations rule: expanding fronts leave cooling trails behind them.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: generations_3d("Pyroclastic", &range(4, 7), &range(6, 8), 10, true),
            cells: random_in_box(d3, [16, 16, 16], 40.0, 6),
            palette: gradient(
                1,
                9,
                &[(0.0, [1.0, 0.95, 0.5, 1.0]), (0.4, [1.0, 0.45, 0.1, 1.0]), (1.0, [0.2, 0.05, 0.05, 1.0])],
            ),
            tps: 10.0,
            front: false,
        }),
    });
    out.push(Sample {
        file_name: "amoeba.caconf",
        title: "3D Amoeba (S9-26/B5-7,12-13,15/5)",
        description: "Five-state rule: a small cube swells into a large amoeba-like mass, then stops changing.",
        config: config(Spec {
            dims: d3,
            boundary: BoundaryMode::Toroidal,
            script: generations_3d("Amoeba", &range(9, 26), &[5, 6, 7, 12, 13, 15], 5, true),
            cells: random_in_box(d3, [20, 20, 20], 40.0, 9),
            palette: gradient(
                1,
                4,
                &[(0.0, [0.4, 1.0, 0.6, 1.0]), (1.0, [0.1, 0.3, 0.5, 1.0])],
            ),
            tps: 10.0,
            front: false,
        }),
    });

    let dc = dims(64, 24, 64);
    out.push(Sample {
        file_name: "cloud_formation.caconf",
        title: "3D cloud formation",
        description: "Humid air condenses into clouds that drift and dissipate. Humidity and activation are hidden bit-flags in the cell state; only cloud cells (states 4-7) are drawn.",
        config: config(Spec {
            dims: dc,
            boundary: BoundaryMode::Toroidal,
            script: CLOUDS.to_string(),
            cells: cloud_cells(dc),
            palette: PaletteSettings::Discrete(vec![
                (1, [1.0, 1.0, 1.0, 0.0]),
                (2, [1.0, 1.0, 1.0, 0.0]),
                (3, [1.0, 1.0, 1.0, 0.0]),
                (4, [0.9, 0.93, 1.0, 1.0]),
                (5, [0.9, 0.93, 1.0, 1.0]),
                (6, [0.8, 0.85, 1.0, 1.0]),
                (7, [0.8, 0.85, 1.0, 1.0]),
            ]),
            tps: 10.0,
            front: false,
        }),
    });
    let dr = dims(48, 36, 48);
    out.push(Sample {
        file_name: "rain.caconf",
        title: "3D rain",
        description: "Storms come and go over patchy clouds, and a wind that shifts now and then pushes the raindrops sideways. Dry ground soaks them up and the moisture seeps into deeper and neighboring soil, which then absorbs less. Once the soil is wet, water runs downhill and floods over the rims of basins. Darker brown is wetter soil.",
        config: config(Spec {
            dims: dr,
            boundary: BoundaryMode::Bounded { border_state: 3 },
            script: RAIN.to_string(),
            cells: rain_cells(dr),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.85, 0.87, 0.92, 1.0]),
                (2, [0.4, 0.6, 1.0, 1.0]),
                (3, [0.45, 0.37, 0.27, 1.0]),
                (4, [0.37, 0.3, 0.22, 1.0]),
                (5, [0.29, 0.23, 0.17, 1.0]),
                (6, [0.21, 0.16, 0.12, 1.0]),
                (7, [0.15, 0.35, 0.9, 1.0]),
                (8, [0.15, 0.35, 0.9, 1.0]),
                (9, [0.15, 0.35, 0.9, 1.0]),
                (10, [0.15, 0.35, 0.9, 1.0]),
                (11, [0.15, 0.35, 0.9, 1.0]),
                (12, [0.15, 0.35, 0.9, 1.0]),
            ]),
            tps: 15.0,
            front: false,
        }),
    });
    let dh = dims(120, 2, 10);
    let mut hw = vec![(13u16, [0.45, 0.45, 0.5, 1.0]), (14, [0.7, 0.7, 0.72, 1.0])];
    for i in 0..6u16 {
        let t = i as f32 / 5.0;
        hw.push((1 + i, [0.95 - 0.8 * t, 0.15 + 0.7 * t, 0.15, 1.0]));
    }
    out.push(Sample {
        file_name: "traffic_highway.caconf",
        title: "Highway traffic (Nagel-Schreckenberg)",
        description: "Eight ring-road lanes between guard rails, seen from above. Cars accelerate, brake for the car ahead, dawdle at random and switch lanes when held up, so stop-and-go waves drift backward through the traffic. Red is stopped, green is fast.",
        config: top_view(config(Spec {
            dims: dh,
            boundary: BoundaryMode::Toroidal,
            script: HIGHWAY.to_string(),
            cells: highway_cells(dh),
            palette: PaletteSettings::Discrete(hw),
            tps: 15.0,
            front: false,
        })),
    });
    let db = dims(96, 1, 96);
    out.push(Sample {
        file_name: "traffic_bml.caconf",
        title: "Grid traffic (Biham-Middleton-Levine)",
        description: "Red cars drive east and blue cars drive south, taking turns. Below a critical density they sort into free-flowing diagonal lanes; above it the whole city locks into a jam.",
        config: top_view(config(Spec {
            dims: db,
            boundary: BoundaryMode::Toroidal,
            script: BML.to_string(),
            cells: bml_cells(db, 0.34),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.9, 0.2, 0.2, 1.0]),
                (2, [0.25, 0.45, 1.0, 1.0]),
            ]),
            tps: 20.0,
            front: false,
        })),
    });
    let dg = dims(41, 48, 41);
    out.push(Sample {
        file_name: "snow_globe.caconf",
        title: "Snow globe",
        description: "Snow swirls inside a glass globe around a pine and a small house. The snow falls toward the bottom of your screen, so orbit the camera up and down to tilt the globe and watch it slide the other way. Turn it all the way upside down and the snow settles on the old ceiling.",
        config: config(Spec {
            dims: dg,
            boundary: BoundaryMode::Bounded { border_state: 1 },
            script: SNOW_GLOBE.to_string(),
            cells: globe_cells(dg),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.7, 0.85, 1.0, 0.18]),
                (2, [0.42, 0.27, 0.16, 1.0]),
                (3, [1.0, 1.0, 1.0, 1.0]),
                (4, [0.82, 0.88, 0.95, 1.0]),
                (5, [0.4, 0.27, 0.15, 1.0]),
                (6, [0.1, 0.45, 0.22, 1.0]),
                (7, [0.75, 0.25, 0.2, 1.0]),
                (8, [0.3, 0.2, 0.18, 1.0]),
            ]),
            tps: 20.0,
            front: true,
        }),
    });
    let df = dims(64, 40, 64);
    out.push(Sample {
        file_name: "flood_terrain.caconf",
        title: "3D flood over terrain",
        description: "A spring on the high side of rolling rock keeps pouring water. It runs downhill, fills the valleys from the bottom up and levels out. Use the Y slice to see the water depth.",
        config: config(Spec {
            dims: df,
            boundary: BoundaryMode::Bounded { border_state: 2 },
            script: FLOOD.to_string(),
            cells: flood_cells(df),
            palette: PaletteSettings::Discrete(vec![
                (1, [0.2, 0.5, 1.0, 1.0]),
                (2, [0.45, 0.38, 0.3, 1.0]),
                (3, [0.6, 0.9, 1.0, 1.0]),
            ]),
            tps: 20.0,
            front: false,
        }),
    });
    out.extend(computing::all());
    out.extend(fire::all());
    out.extend(sand::all());
    out.extend(traffic::all());
    for sample in &mut out {
        if let Some(notes) = notes_for(sample.file_name) {
            sample.config.rule_script = format!("{notes}{}", sample.config.rule_script);
        }
    }
    out
}

/// Comment block shown at the top of a sample's script: what to expect and what to tweak.
/// The samples with long headers of their own (rain, cloud formation, traffic, snow globe,
/// flood) do not need one.
fn notes_for(file_name: &str) -> Option<&'static str> {
    Some(match file_name {
        "life_gosper_glider_gun.caconf" => {
            "// Expect: the gun on the left fires a new glider every 30 generations. The gliders stream\n\
// away diagonally, so the number of live cells keeps climbing.\n\
//\n\
// Tweak: this is Conway's Life (B3/S23). Change the lists in step() to try other rules.\n\n"
        }
        "life_r_pentomino.caconf" => {
            "// Expect: a tiny 5-cell shape (the R-pentomino) that grows chaotically for hundreds of\n\
// generations, throwing off gliders, before it settles into still lifes and blinkers.\n\
//\n\
// Tweak: change the lists in step() to see the same shape under another rule.\n\n"
        }
        "life_soup.caconf" => {
            "// Expect: random noise that quickly breaks up and settles into still lifes, blinkers and\n\
// the odd glider. Activity dies down over a few hundred generations, never to zero.\n\
//\n\
// Tweak: the two lists in step() are the rule (B3/S23). Re-seed with the Seed controls to\n\
// get a different soup, or change the density there.\n\n"
        }
        "highlife_soup.caconf" => {
            "// Expect: like Life, but a dead cell with 6 neighbors is also born. That adds a small\n\
// replicator that copies itself every 12 generations, so the soup stays busier.\n\
//\n\
// Tweak: the two lists in step() are the rule (B36/S23); removing 6 from the birth list\n\
// gives back plain Life.\n\n"
        }
        "day_and_night.caconf" => {
            "// Expect: dead and live cells follow the same rules, so the soup coarsens into large\n\
// blobs of both with ragged, slowly moving edges. About a third of the cells stay alive.\n\
//\n\
// Tweak: the two lists in step() are the rule (B3678/S34678). Swapping live and dead\n\
// cells gives the same picture, which is the point of this rule.\n\n"
        }
        "seeds_bloom.caconf" => {
            "// Expect: every live cell dies on the next step, and any dead cell with exactly 2 live\n\
// neighbors is born. A sparse start explodes outward in a chaotic, growing cloud.\n\
//\n\
// Tweak: the birth list in step() is the whole rule (B2). Adding 3 makes it grow much\n\
// faster and saturate sooner.\n\n"
        }
        "maze_growth.caconf" => {
            "// Expect: a few cells grow into winding corridors that fill the area like a maze. Growth\n\
// slows, and after a few hundred generations the maze stops changing.\n\
//\n\
// Tweak: the two lists in step() are the rule (B3/S12345). Try a different start with the\n\
// Seed controls: the maze is different every time.\n\n"
        }
        "brians_brain.caconf" => {
            "// Expect: restless waves of firing and dying cells with small gliders that keep\n\
// moving. It never settles, because a cell cannot stay on.\n\
//\n\
// Tweak: the 2 in step() is how many firing neighbors turn a cell on; changing it\n\
// changes how dense and how lively the waves are.\n\n"
        }
        "wireworld_loop.caconf" => {
            "// Expect: a ring of conductor with electrons (a head followed by a tail) circling it for\n\
// ever. The cell count never changes.\n\
//\n\
// Tweak: the rule is fixed; the circuit is what matters. A conductor (state 3) becomes an\n\
// electron head (state 1) when 1 or 2 heads are next to it: change that to change how\n\
// signals travel.\n\n"
        }
        "cyclic_spirals.caconf" => {
            "// Expect: random noise that organises into rotating spiral waves, which keep turning.\n\
// A cell moves to the next state when 3 neighbors are already in it.\n\
//\n\
// Tweak: the two numbers in the script are the number of states and that threshold. With\n\
// 6 or more states at a threshold of 3 the noise freezes and nothing moves; fewer states\n\
// give bigger, faster spirals. If you change the number of states, also change the\n\
// Color Mapper range so every state has a color.\n\n"
        }
        "forest_fire.caconf" => {
            "// Expect: trees grow back, lightning starts fires, and fire sweeps through dense stands.\n\
// The forest cycles between dense and burnt without ever settling.\n\
//\n\
// Tweak: P is how fast trees grow and F how often lightning strikes. Keep F much smaller\n\
// than P. A larger F makes many small fires; a smaller F makes rare huge ones.\n\n"
        }
        "epidemic_sirs.caconf" => {
            "// Expect: a small outbreak in the middle spreads as a ring, and waves of infection keep\n\
// travelling as immunity wears off and the susceptible cells come back.\n\
//\n\
// Tweak: BETA is how infectious it is, GAMMA how fast people recover, XI how fast immunity\n\
// wears off. A low BETA lets the outbreak die out; a high XI makes it endemic.\n\n"
        }
        "life3d_5766.caconf" => {
            "// Expect: a random cube that collapses within a few generations into a small, mostly\n\
// stable structure with a few oscillating parts.\n\
//\n\
// Tweak: the survive and birth lists in step() are the rule. In 3D a cell has 26 neighbors,\n\
// so the numbers go up to 26. Small changes give very different results.\n\n"
        }
        "life3d_4555.caconf" => {
            "// Expect: a random cube that collapses within a few generations into a small, mostly\n\
// stable structure with a few oscillating parts.\n\
//\n\
// Tweak: the survive and birth lists in step() are the rule. In 3D a cell has 26 neighbors,\n\
// so the numbers go up to 26. Small changes give very different results.\n\n"
        }
        "crystal_growth.caconf" => {
            "// Expect: a single seed cell grows into a faceted crystal that spreads outward, then\n\
// stops changing once it has filled its shape.\n\
//\n\
// Tweak: the survive and birth lists in step() are the rule. Only the 6 face neighbors\n\
// count, which is what gives the crystal flat sides.\n\n"
        }
        "clouds.caconf" => {
            "// Expect: a noisy cube of cells that quickly smooths into rounded blobs. They lose a bit of\n\
// volume, then settle into a stable shape that barely changes.\n\
//\n\
// Tweak: the survive and birth lists in step() are the rule. A cell survives with 13 to 26\n\
// of its 26 neighbors, so the blobs are dense. Lower the first survive number or add birth\n\
// numbers to make them grow more; re-seed with a bigger or sparser cube to get more blobs.\n\n"
        }
        "pyroclastic.caconf" => {
            "// Expect: an expanding, turbulent cloud. The bright front (state 1) moves outward and\n\
// leaves cooling trails (states 2 to 9) behind it, which fade from yellow to dark red.\n\
//\n\
// Tweak: the survive and birth lists set how the front moves. The number of states (10)\n\
// sets how long a trail lasts; change the 10 in the decay code and the Color Mapper range.\n\n"
        }
        "amoeba.caconf" => {
            "// Expect: a small cube that swells into a large mass and fills most of the box, then stops\n\
// changing. The five states are shades of the same mass as cells age.\n\
//\n\
// Tweak: the survive and birth lists in step() are the rule. Fewer birth numbers keep the\n\
// mass smaller and more irregular.\n\n"
        }
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::engine::{RuleState, compile_rule, step_simulation};
    use ca_core::sim::Simulation;

    #[test]
    fn every_sample_round_trips_compiles_and_runs() {
        let samples = all();
        assert!(samples.len() >= 15);
        let mut names = std::collections::HashSet::new();
        for s in samples {
            assert!(names.insert(s.file_name), "duplicate {}", s.file_name);
            let back = WorkbenchConfig::from_bytes(&s.config.to_bytes().unwrap()).unwrap();
            assert_eq!(back, s.config, "{}", s.file_name);
            let rule = compile_rule(&s.config.rule_script)
                .unwrap_or_else(|e| panic!("{}: {e}", s.file_name));
            let mut sim = Simulation::from_cells(
                s.config.dims,
                s.config.boundary,
                s.config.initial_cells.clone(),
            )
            .unwrap();
            let mut state = RuleState::new();
            assert!(sim.count_active() > 0, "{} starts empty", s.file_name);
            for _ in 0..3 {
                step_simulation(&mut sim, &rule, &mut state)
                    .unwrap_or_else(|e| panic!("{}: {e}", s.file_name));
            }
            assert!(sim.count_active() > 0, "{} died immediately", s.file_name);
        }
    }

    #[test]
    fn epidemic_spreads_and_leaves_immunity() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "epidemic_sirs.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let count = |sim: &Simulation, st: u8| sim.current().iter().filter(|&&v| v == st).count();
        let before = count(&sim, 2);
        for _ in 0..40 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        assert!(count(&sim, 2) > before, "infection should spread");
        assert!(count(&sim, 3) > 0, "recovered cells should appear");
    }

    #[test]
    fn rain_soaks_into_ground_and_flows_downhill() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "rain.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let count =
            |sim: &Simulation, f: fn(u8) -> bool| sim.current().iter().filter(|&&v| f(v)).count();
        let mut max_water = 0;
        let (mut min_rain, mut max_rain, mut windy) = (f64::MAX, 0.0f64, false);
        for _ in 0..400 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            max_water = max_water.max(count(&sim, |v| v >= 7));
            let g = state.globals();
            let rain = g.get("rain").unwrap().as_f64();
            min_rain = min_rain.min(rain);
            max_rain = max_rain.max(rain);
            windy |= g.get("wind_x").unwrap().as_f64() != 0.0
                || g.get("wind_z").unwrap().as_f64() != 0.0;
        }
        assert!(
            min_rain < 0.005 && max_rain > 0.03,
            "storms: {min_rain}..{max_rain}"
        );
        assert!(windy, "the wind should blow at some point");
        assert!(max_water > 0, "water should collect");
        // Moisture reaches ground cells that were never under a raindrop: it seeps downward.
        let d = c.dims;
        let deep_moist = (0..d.depth)
            .flat_map(|z| (0..d.width).map(move |x| (x, z)))
            .filter(|&(x, z)| (4..=6).contains(&sim.current()[d.linear_index(x, 0, z)]))
            .count();
        assert!(deep_moist > 0, "moisture should seep to the bottom layer");
        assert!(
            count(&sim, |v| v == 5 || v == 6) > 0,
            "ground should get wet"
        );
    }

    #[test]
    fn clouds_form_and_persist_without_filling_the_sky() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "cloud_formation.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        for _ in 0..80 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        let clouds = sim.current().iter().filter(|&&v| v & 4 != 0).count();
        let total = c.dims.total_cells();
        assert!(clouds > total / 200, "clouds died out: {clouds}");
        assert!(clouds < total / 2, "sky is saturated: {clouds}");
    }

    #[test]
    fn highway_conserves_cars_and_jams_form() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "traffic_highway.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let cars = |sim: &Simulation| {
            sim.current()
                .iter()
                .filter(|&&v| (1..=12).contains(&v))
                .count()
        };
        let n = cars(&sim);
        for _ in 0..200 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            assert_eq!(cars(&sim), n, "cars must be neither created nor destroyed");
        }
        let stopped = sim.current().iter().filter(|&&v| v == 1).count();
        assert!(stopped > 0, "dense lanes should have stopped cars");
        // Cars switch lanes: the per-lane counts drift away from the seeded ones.
        let d = c.dims;
        let lane = |cells: &[u8], z: usize| {
            (0..d.width)
                .filter(|&x| (1..=6).contains(&cells[d.linear_index(x, 1, z)]))
                .count()
        };
        let changed = (1..d.depth - 1).any(|z| lane(sim.current(), z) != lane(&c.initial_cells, z));
        assert!(changed, "cars should change lanes");
        for x in 0..d.width {
            for z in [0, d.depth - 1] {
                assert_eq!(
                    sim.current()[d.linear_index(x, 1, z)],
                    14,
                    "guard rail intact"
                );
            }
        }
    }

    #[test]
    fn bml_conserves_cars() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "traffic_bml.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let count = |sim: &Simulation, a: u8, b: u8| {
            sim.current().iter().filter(|&&v| v == a || v == b).count()
        };
        let (red, blue) = (count(&sim, 1, 1), count(&sim, 2, 2));
        for _ in 0..100 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            assert_eq!((count(&sim, 1, 1), count(&sim, 2, 2)), (red, blue));
        }
    }

    #[test]
    fn snow_follows_the_view_up_direction() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "snow_globe.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mean = |sim: &Simulation, axis: usize| {
            let d = c.dims;
            let (mut sum, mut n) = (0.0, 0.0);
            for z in 0..d.depth {
                for y in 0..d.height {
                    for x in 0..d.width {
                        if sim.current()[d.linear_index(x, y, z)] == 3 {
                            sum += [x, y, z][axis] as f64;
                            n += 1.0;
                        }
                    }
                }
            }
            (sum / n, n as usize)
        };
        for (up, axis, sign) in [([0.0, 1.0, 0.0], 1, -1.0), ([1.0, 0.1, 0.0], 0, -1.0)] {
            let mut sim =
                Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
            let mut state = RuleState::new();
            state.set_view_up(up);
            let (start, count) = mean(&sim, axis);
            for _ in 0..200 {
                step_simulation(&mut sim, &rule, &mut state).unwrap();
            }
            let (end, now) = mean(&sim, axis);
            assert_eq!(now, count, "flakes are conserved");
            assert!(
                (end - start) * sign > 2.0,
                "axis {axis}: mean moved from {start:.1} to {end:.1}"
            );
        }
    }

    #[test]
    fn snow_settles_and_stays_put() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "snow_globe.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let flakes = c.initial_cells.iter().filter(|&&v| v == 3).count();
        for _ in 0..600 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        let before = sim.current().to_vec();
        for _ in 0..10 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        let moved = before
            .iter()
            .zip(sim.current())
            .filter(|(a, b)| (**a == 3) != (**b == 3))
            .count();
        assert!(
            moved * 100 < flakes,
            "{moved} cells changed in 10 steps with {flakes} flakes"
        );
    }

    #[test]
    fn flood_conserves_water_and_comes_to_rest() {
        let s = all()
            .into_iter()
            .find(|s| s.file_name == "flood_terrain.caconf")
            .unwrap();
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).unwrap();
        let count = |cells: &[u8], v: u8| cells.iter().filter(|&&x| x == v).count();
        // Run the spring: the water grows, never exceeds what the spring has emitted, and settles
        // low in the valleys instead of hanging in the air.
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        for _ in 0..300 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        assert!(count(sim.current(), 1) > 500, "the spring must flood");
        // Without a spring a fixed amount of water is only moved around, never made or lost.
        let mut cells = c.initial_cells.clone();
        for v in &mut cells {
            if *v == 3 {
                *v = 1;
            }
        }
        let water = count(&cells, 1);
        let mut sim = Simulation::from_cells(c.dims, c.boundary, cells).unwrap();
        let mut state = RuleState::new();
        for _ in 0..400 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
        }
        assert_eq!(count(sim.current(), 1), water);
        let before = sim.current().to_vec();
        step_simulation(&mut sim, &rule, &mut state).unwrap();
        let moved = before
            .iter()
            .zip(sim.current())
            .filter(|(a, b)| a != b)
            .count();
        assert!(moved * 20 < water, "{moved} of {water} drops still moving");
    }
}
