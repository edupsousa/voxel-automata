//! Highway traffic with trucks, lane etiquette and breakdowns.

use super::{Sample, Spec, config, dims, highway_cells, top_view};
use ca_core::BoundaryMode;
use ca_core::settings::PaletteSettings;

/// The highway sample grown up: slower trucks, overtaking on the left, keeping right, following
/// the left lane and breakdowns. Even generations change lanes, odd ones drive forward;
/// `random_at` lets a vehicle and the cell it lands on agree on its random choices.
const HIGHWAY_COMPLEX: &str = r#"// Multi-lane Nagel-Schreckenberg traffic. Lanes run along x (wrapping), one per z row;
// y=0 is road, vehicles drive at y=1. 0 empty, 1..6 car going 0..5 cells per step, 7..10 truck
// going 0..3 cells per step, 11 broken-down car, 12 broken-down truck, 13 road, 14 guard rail. Even generations change lanes, odd
// generations drive forward. Generation 0 turns the cars in the two right lanes into trucks.
//
// Lane etiquette (the right lane is the highest z):
//  - a held-up vehicle overtakes on the left (likely) or on the right (rare, a bad driver);
//  - a vehicle that is not held up drifts back to the right lane when it is free;
//  - a vehicle drives no faster than a slower vehicle beside or just ahead of it in the lane to
//    its left, so it does not overtake on the right by accident;
//  - rarely a vehicle breaks down and blocks its lane until it is fixed (each step a broken
//    vehicle has a small chance of being fixed, so repairs take a random time).
//
// Expect: red-to-green cars (stopped to fast) mostly keep to the right lanes and swing left to
// overtake. Blue trucks start in the two right lanes, are slower and speed up lazily, and keep
// out of the two left lanes. Now and then a vehicle breaks down (yellow car, orange truck) and
// blocks its lane for a while: traffic piles up behind it, squeezes into the next lane and
// the lane beside it slows down too, then the jam thins out once it is fixed.
//
// Tweak: BREAKDOWN and REPAIR set how often vehicles fail and how long it lasts. CHANGE_RIGHT
// is the share of drivers who overtake on the right anyway, KEEP_RIGHT how quickly they return
// to the right lane and SYMPATHY how many ease off for slower traffic on their left. TRUCK_SPEED,
// TRUCK_LAZY and TRUCK_LANE shape the trucks.

fn car(s) { s >= 1 && s <= 10 }          // any vehicle
fn truck(s) { s >= 7 && s <= 10 }
fn broken(s) { s == 11 || s == 12 }
fn sp(s) { if s >= 11 { 1 } else if s >= 7 { s - 6 } else { s } }   // speed + 1, whatever the kind
fn base(s) { if s >= 7 { 7 } else { 1 } }     // state of the same kind standing still

// Other independent-looking numbers from the same r.
fn r2(r) { (r * 1000.0) % 1.0 }
fn r3(r) { (r * 1000000.0) % 1.0 }
fn r4(r) { (r * 1000000000.0) % 1.0 }

// Free cells ahead (up to 5) of whatever sits at lane offset oz.
fn gap_at(ctx, oz) { ctx.distance_to(0, 0, oz, 1, 0, 0, 5) - 1 }

// Top speed of a vehicle: trucks are slower.
fn cap(s) { if truck(s) { TRUCK_SPEED } else { 5 } }

// The speed a vehicle would like this step: one faster, up to its top speed.
fn want(s) { let v = sp(s); let m = cap(s); if v < m { v } else { m } }

// New speed of vehicle s with `gap` free cells ahead; dx is its x offset from the calling cell
// and r its random number this step. Accelerate by one, (trucks only) sometimes fail to, brake
// for the gap, follow a slower vehicle in the left lane, then dawdle.
fn drive(ctx, s, gap, dx, r) {
    let m = cap(s);
    let v = sp(s);
    let a = if v < m { v } else { m };
    if truck(s) && a == v && r2(r) < TRUCK_LAZY { a = v - 1; }
    if a > gap { a = gap; }
    if r3(r) < SYMPATHY {
        // Nearest vehicle beside or up to SIGHT cells ahead of us in the left lane.
        let d = ctx.distance_to(dx - 1, 0, -1, 1, 0, 0, SIGHT + 1);
        if d <= SIGHT + 1 {
            let sl = ctx.neighbor(dx - 1 + d, 0, -1);
            if (car(sl) || broken(sl)) && a > sp(sl) - 1 + FOLLOW_SLACK { a = sp(sl) - 1 + FOLLOW_SLACK; }
        }
    }
    if a > 0 && r < DAWDLE { a -= 1; }
    a
}

// Can the vehicle at lane offset oz safely slip into lane oz + side?
fn can_move(ctx, oz, side) {
    let s = ctx.neighbor(0, 0, oz);
    if truck(s) && ctx.z() + oz + side < TRUCK_LANE { return false; }   // trucks stay out of the left lanes
    if ctx.neighbor(0, 0, oz + side) != 0 { return false; }             // lane taken
    let b = ctx.distance_to(0, 0, oz + side, -1, 0, 0, 5);
    let sb = ctx.neighbor(-b, 0, oz + side);
    !(b <= 5 && car(sb) && sp(sb) >= b)                // would cut someone off
}

// Does the held-up vehicle at lane offset oz overtake into lane oz + side?
fn passes(ctx, oz, side) {
    let s = ctx.neighbor(0, 0, oz);
    if !car(s) { return false; }
    let gap = gap_at(ctx, oz);
    if gap >= want(s) { return false; }                          // not held up
    if !can_move(ctx, oz, side) { return false; }
    if gap_at(ctx, oz + side) <= gap { return false; }           // no better there
    ctx.random_at(0, 0, oz) < (if side < 0 { CHANGE_LEFT } else { CHANGE_RIGHT })
}

// Does the free-running vehicle at lane offset oz move back to the right lane?
fn returns(ctx, oz) {
    let s = ctx.neighbor(0, 0, oz);
    if !car(s) { return false; }
    if gap_at(ctx, oz) < want(s) { return false; }              // held up: passing, not returning
    if !can_move(ctx, oz, 1) { return false; }
    if gap_at(ctx, oz + 1) < want(s) { return false; }            // would be held up there
    ctx.random_at(0, 0, oz) < KEEP_RIGHT
}

// Where the vehicle at lane offset oz goes: -1 left, 1 right, 0 stays. A vehicle that could do
// both prefers the left.
fn choice(ctx, oz) {
    if passes(ctx, oz, -1) { return -1; }
    if passes(ctx, oz, 1) || returns(ctx, oz) { return 1; }
    0
}

const TRUCK_START = 7;  // trucks start in this lane and every lane to its right
const TRUCK_LANE = 3;   // leftmost lane trucks may use (the 2 lanes to its left are banned)
const TRUCK_SPEED = 3;  // truck top speed, cells per step
const TRUCK_LAZY = 0.5; // chance a truck fails to speed up when it could (cars always do)
const BREAKDOWN = 0.0001; // chance per step that a vehicle breaks down where it is
const REPAIR = 0.02;      // chance per step that a broken vehicle gets going again
const DAWDLE = 0.25;     // chance a moving vehicle slows down for no reason
const CHANGE_LEFT = 0.7;  // chance a held-up vehicle overtakes on the left when it can
const CHANGE_RIGHT = 0.05; // same on the right: forbidden, so only bad drivers do it
const KEEP_RIGHT = 0.3;   // chance a free-running vehicle moves back right when it can
const SYMPATHY = 0.8;     // chance a driver matches a slower vehicle in the left lane
const SIGHT = 4;          // how far ahead in the left lane they look (cells)
const FOLLOW_SLACK = 1;   // how much faster than that vehicle they dare to go

fn step(ctx) {
    let s = ctx.state();
    if s >= 13 { return s; }
    if ctx.generation() == 0 {
        return if s != 0 && ctx.z() >= TRUCK_START { 7 } else { s };
    }
    if ctx.generation() % 2 == 0 {
        if s == 0 {
            // A vehicle moving left wins a contested cell over one moving right.
            if choice(ctx, 1) == -1 { return ctx.neighbor(0, 0, 1); }
            if choice(ctx, -1) == 1 { return ctx.neighbor(0, 0, -1); }
            return 0;
        }
        let c = choice(ctx, 0);
        if c == -1 { return 0; }
        if c == 1 && choice(ctx, 2) != -1 { return 0; }
        return s;
    }
    if s == 0 {
        // Is there a car behind that ends its move exactly here?
        let k = ctx.distance_to(-1, 0, 0, 5);
        if k > 5 { return 0; }
        let sb = ctx.neighbor(-k, 0, 0);
        if !car(sb) { return 0; }
        let gap = k + ctx.distance_to(1, 0, 0, 5) - 1;
        let r = ctx.random_at(-k, 0, 0);
        if r4(r) < BREAKDOWN { return 0; }              // it breaks down where it is
        let a = drive(ctx, sb, gap, -k, r);
        return if a == k { base(sb) + a } else { 0 };
    }
    let r = ctx.random_at(0, 0, 0);
    if broken(s) { return if r < REPAIR { if s == 12 { 7 } else { 1 } } else { s }; }
    if r4(r) < BREAKDOWN { return if truck(s) { 12 } else { 11 }; }
    let a = drive(ctx, s, gap_at(ctx, 0), 0, r);
    if a == 0 { base(s) } else { 0 }
}
"#;

pub(super) fn all() -> Vec<Sample> {
    let d = dims(240, 2, 10);
    let mut palette = vec![(13u16, [0.45, 0.45, 0.5, 1.0]), (14, [0.7, 0.7, 0.72, 1.0])];
    for i in 0..6u16 {
        let t = i as f32 / 5.0;
        palette.push((1 + i, [0.95 - 0.8 * t, 0.15 + 0.7 * t, 0.15, 1.0]));
    }
    for i in 0..4u16 {
        let t = i as f32 / 3.0;
        palette.push((7 + i, [0.5 - 0.3 * t, 0.15 + 0.5 * t, 0.6 + 0.35 * t, 1.0]));
    }
    palette.push((11, [1.0, 0.9, 0.1, 1.0]));
    palette.push((12, [1.0, 0.55, 0.0, 1.0]));
    vec![Sample {
        file_name: "traffic_highway_complex.caconf",
        title: "Highway traffic with trucks and breakdowns",
        description: "A long eight-lane ring road seen from above. Cars overtake on the left and drift back right, slower blue trucks keep out of the two left lanes, and now and then a vehicle breaks down (yellow, orange) and blocks its lane until it is fixed.",
        config: top_view(config(Spec {
            dims: d,
            boundary: BoundaryMode::Toroidal,
            script: HIGHWAY_COMPLEX.to_string(),
            cells: highway_cells(d),
            palette: PaletteSettings::Discrete(palette),
            tps: 15.0,
            front: false,
        })),
    }]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::engine::{RuleState, compile_rule, step_simulation};
    use ca_core::sim::Simulation;

    #[test]
    fn vehicles_are_conserved_trucks_keep_right_and_some_break_down() {
        let s = super::super::all()
            .into_iter()
            .find(|s| s.file_name == "traffic_highway_complex.caconf")
            .unwrap();
        let c = &s.config;
        let d = c.dims;
        let rule = compile_rule(&c.rule_script).unwrap();
        let mut sim = Simulation::from_cells(d, c.boundary, c.initial_cells.clone()).unwrap();
        let mut state = RuleState::new();
        let vehicles = |sim: &Simulation| {
            sim.current()
                .iter()
                .filter(|&&v| (1..=12).contains(&v))
                .count()
        };
        let n = vehicles(&sim);
        let mut trucks_seen = 0;
        let mut broken_seen = 0;
        for g in 0..500 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            assert_eq!(vehicles(&sim), n, "gen {g}: vehicles created or destroyed");
            let cells = sim.current();
            for x in 0..d.width {
                for z in 1..=2 {
                    let v = cells[d.linear_index(x, 1, z)];
                    assert!(
                        !(7..=10).contains(&v) && v != 12,
                        "gen {g}: a truck is in lane {z}"
                    );
                }
            }
            trucks_seen = trucks_seen.max(cells.iter().filter(|&&v| (7..=10).contains(&v)).count());
            broken_seen = broken_seen.max(cells.iter().filter(|&&v| v == 11 || v == 12).count());
        }
        assert!(trucks_seen > 0, "the right lanes should hold trucks");
        assert!(
            broken_seen > 0,
            "some vehicle should break down in 500 steps"
        );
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
}
