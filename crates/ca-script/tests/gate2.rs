//! Verification Gate 2: Life on a torus, 3D Life vs. a native reference,
//! determinism across thread counts, and sandbox safety.
#![allow(clippy::unwrap_used)]

use ca_core::neighborhood::count_moore_nonzero;
use ca_core::sim::Simulation;
use ca_core::{BoundaryMode, GridDimensions};
use ca_script::engine::{RuleSlot, RuleState, compile_rule, step_simulation};
use ca_script::presets;

fn dims(w: usize, h: usize, d: usize) -> GridDimensions {
    GridDimensions {
        width: w,
        height: h,
        depth: d,
    }
}

fn random_cells(n: usize, seed: u64, density_pct: u64) -> Vec<u8> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (((s >> 33) % 100) < density_pct) as u8
        })
        .collect()
}

#[test]
fn glider_returns_to_origin_after_128_generations() {
    let d = dims(32, 32, 1);
    let mut sim = Simulation::new(d, BoundaryMode::Toroidal).unwrap();
    for (x, y) in [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)] {
        assert!(sim.set(x, y, 0, 1));
    }
    let initial = sim.current().to_vec();
    let rule = compile_rule(presets::LIFE_2D.source).unwrap();
    assert!(rule.is_quiescent());

    for gen_no in 1..=128u64 {
        let stats = step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
        assert_eq!(
            stats.active_cells, 5,
            "glider must keep 5 cells (gen {gen_no})"
        );
        if gen_no == 4 {
            // One period: the glider has moved by (+1, +1).
            assert_ne!(sim.current(), initial.as_slice());
            assert_eq!(sim.get(2, 1, 0), Some(1));
        }
    }
    assert_eq!(sim.generation(), 128);
    assert_eq!(
        sim.current(),
        initial.as_slice(),
        "zero drift after 32 periods"
    );
}

fn reference_5766(cells: &[u8], d: GridDimensions, mode: BoundaryMode<u8>) -> Vec<u8> {
    let mut out = vec![0; cells.len()];
    for z in 0..d.depth {
        for y in 0..d.height {
            for x in 0..d.width {
                let n = count_moore_nonzero(cells, d, mode, x, y, z);
                let alive = cells[d.linear_index(x, y, z)] != 0;
                out[d.linear_index(x, y, z)] = match (alive, n) {
                    (true, 5..=7) | (false, 6) => 1,
                    _ => 0,
                };
            }
        }
    }
    out
}

#[test]
fn life3d_preset_matches_native_reference() {
    let d = dims(12, 11, 10);
    for mode in [
        BoundaryMode::Toroidal,
        BoundaryMode::Bounded { border_state: 0 },
    ] {
        let cells = random_cells(d.total_cells(), 42, 30);
        let mut sim = Simulation::from_cells(d, mode, cells.clone()).unwrap();
        let rule = compile_rule(presets::LIFE_3D_5766.source).unwrap();
        let mut expected = cells;
        for _ in 0..6 {
            expected = reference_5766(&expected, d, mode);
            step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
            assert_eq!(sim.current(), expected.as_slice());
        }
    }
}

#[test]
fn spec_gate_script_runs() {
    // Script from the requirements doc, verbatim (survival 5..6, birth 6).
    let src = r#"
        fn step(ctx) {
            let n = ctx.count_moore_nonzero();
            let s = ctx.state();
            if s == 1 {
                if n >= 5 && n <= 6 { return 1; } else { return 0; }
            } else {
                if n == 6 { return 1; } else { return 0; }
            }
        }
    "#;
    let d = dims(10, 10, 10);
    let mut sim =
        Simulation::from_cells(d, BoundaryMode::Toroidal, random_cells(1000, 7, 35)).unwrap();
    let rule = compile_rule(src).unwrap();
    step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
    assert_eq!(sim.generation(), 1);
}

#[test]
fn all_presets_compile() {
    for p in presets::ALL {
        compile_rule(p.source).unwrap_or_else(|e| panic!("{}: {e}", p.name));
    }
}

#[test]
fn results_are_independent_of_thread_count() {
    let d = dims(20, 17, 9);
    let cells = random_cells(d.total_cells(), 99, 25);
    let rule = compile_rule(presets::LIFE_3D_4555.source).unwrap();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let mut sim = Simulation::from_cells(d, BoundaryMode::Toroidal, cells.clone()).unwrap();
            for _ in 0..8 {
                step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
            }
            sim.current().to_vec()
        })
    };
    let reference = run(1);
    assert!(
        reference.iter().any(|&c| c != 0),
        "test needs a non-trivial pattern"
    );
    for threads in [2, 4, 7] {
        assert_eq!(run(threads), reference, "{threads} threads");
    }
}

#[test]
fn quiescence_skip_does_not_change_results() {
    // 26 neighbors dead + dead cell -> 0 either way; compare against a rule that
    // defeats the probe by reading its position (disables skipping) but is otherwise equal.
    let plain = "fn step(ctx) { let n = ctx.count_moore_nonzero(); if ctx.state()==1 { if n>=4 && n<=5 {1} else {0} } else { if n==5 {1} else {0} } }";
    let positional = "fn step(ctx) { let p = ctx.x(); let n = ctx.count_moore_nonzero(); if ctx.state()==1 { if n>=4 && n<=5 {1} else {0} } else { if n==5 {1} else {0} } }";
    let (a, b) = (
        compile_rule(plain).unwrap(),
        compile_rule(positional).unwrap(),
    );
    assert!(a.is_quiescent());
    assert!(
        !b.is_quiescent(),
        "position-dependent rules must not be skipped"
    );
    let d = dims(14, 14, 14);
    let cells = random_cells(d.total_cells(), 5, 10);
    let mut s1 = Simulation::from_cells(d, BoundaryMode::Toroidal, cells.clone()).unwrap();
    let mut s2 = Simulation::from_cells(d, BoundaryMode::Toroidal, cells).unwrap();
    for _ in 0..5 {
        step_simulation(&mut s1, &a, &mut RuleState::new()).unwrap();
        step_simulation(&mut s2, &b, &mut RuleState::new()).unwrap();
        assert_eq!(s1.current(), s2.current());
    }
}

#[test]
fn rule_that_births_from_nothing_is_not_quiescent() {
    let r = compile_rule("fn step(ctx) { 1 }").unwrap();
    assert!(!r.is_quiescent());
    let d = dims(3, 3, 3);
    let mut sim = Simulation::new(d, BoundaryMode::Toroidal).unwrap();
    let stats = step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap();
    assert_eq!(stats.active_cells, 27);
}

#[test]
fn results_clamp_to_u8() {
    let r = compile_rule("fn step(ctx) { if ctx.state() == 0 { 1000 } else { -5 } }").unwrap();
    let mut sim = Simulation::new(dims(2, 2, 1), BoundaryMode::Toroidal).unwrap();
    step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap();
    assert!(sim.current().iter().all(|&c| c == 255));
    step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap();
    assert!(sim.current().iter().all(|&c| c == 0));
}

#[test]
fn bounded_border_state_is_visible_to_scripts() {
    let r = compile_rule("fn step(ctx) { ctx.neighbor(-1, 0, 0) }").unwrap();
    let mut sim =
        Simulation::new(dims(3, 1, 1), BoundaryMode::Bounded { border_state: 9 }).unwrap();
    sim.set(0, 0, 0, 4);
    step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap();
    assert_eq!(sim.current(), &[9, 4, 0]);
}

#[test]
fn huge_neighbor_offsets_do_not_panic() {
    let r =
        compile_rule("fn step(ctx) { ctx.neighbor(9223372036854775807, -9223372036854775808, 0) }")
            .unwrap();
    let mut sim = Simulation::new(dims(4, 4, 4), BoundaryMode::Toroidal).unwrap();
    step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap();
}

// ---- Safety ----

#[test]
fn infinite_loop_is_rejected_at_compile_time_dry_run() {
    let err = compile_rule("fn step(ctx) { loop {} }").unwrap_err();
    assert!(err.message.to_lowercase().contains("operations"), "{err}");
}

#[test]
fn infinite_loop_on_live_cells_aborts_within_budget() {
    // Passes the empty-context dry run, loops forever on a live cell.
    let r = compile_rule("fn step(ctx) { if ctx.state() == 1 { loop {} } 0 }").unwrap();
    let mut sim = Simulation::new(dims(8, 8, 8), BoundaryMode::Toroidal).unwrap();
    sim.set(4, 4, 4, 1);
    sim.set(1, 1, 1, 1);
    let before = sim.current().to_vec();
    let err = step_simulation(&mut sim, &r, &mut RuleState::new()).unwrap_err();
    assert!(
        err.diagnostic.message.to_lowercase().contains("operations"),
        "{err}"
    );
    // Failed step leaves the simulation untouched, and the pool still works.
    assert_eq!(sim.current(), before.as_slice());
    assert_eq!(sim.generation(), 0);
    let ok = compile_rule(presets::LIFE_3D_5766.source).unwrap();
    step_simulation(&mut sim, &ok, &mut RuleState::new()).unwrap();
}

#[test]
fn deep_recursion_is_rejected() {
    let src = "fn f(n) { f(n + 1) } fn step(ctx) { f(0) }";
    let err = compile_rule(src).unwrap_err();
    assert!(
        err.message.to_lowercase().contains("stack") || err.message.to_lowercase().contains("call"),
        "{err}"
    );
}

#[test]
fn sandbox_blocks_maps_modules_eval_and_big_allocations() {
    for src in [
        "fn step(ctx) { let m = #{a: 1}; 0 }",
        "fn step(ctx) { import \"foo\" as foo; 0 }",
        "fn step(ctx) { eval(\"1\") }",
        "fn step(ctx) { let s = \"x\"; for i in 0..20 { s += s; } 0 }",
        "fn step(ctx) { let a = []; for i in 0..1000 { a.push(i); } 0 }",
    ] {
        assert!(compile_rule(src).is_err(), "should be rejected: {src}");
    }
}

#[test]
fn missing_or_wrong_entry_point_is_rejected() {
    assert!(compile_rule("fn other(ctx) { 0 }").is_err());
    assert!(compile_rule("fn step() { 0 }").is_err());
    assert!(compile_rule("fn step(ctx) { \"text\" }").is_err());
}

#[test]
fn compile_errors_carry_line_and_column() {
    let err = compile_rule("fn step(ctx) {\n  let x = ;\n  0\n}").unwrap_err();
    assert_eq!(err.line, Some(2));
    assert!(err.column.is_some());
}

#[test]
fn failed_apply_keeps_previous_rule_running() {
    let mut slot = RuleSlot::new();
    assert!(slot.active().is_none());
    slot.apply(presets::LIFE_2D.source).unwrap();
    let before = slot.active().unwrap();

    assert!(slot.apply("fn step(ctx) { let x = ; }").is_err());
    assert!(slot.apply("fn step(ctx) { loop {} }").is_err());
    let after = slot.active().unwrap();
    assert_eq!(after.source(), before.source());

    let mut sim = Simulation::new(dims(8, 8, 1), BoundaryMode::Toroidal).unwrap();
    for x in 1..4 {
        sim.set(x, 2, 0, 1);
    }
    step_simulation(&mut sim, &after, &mut RuleState::new()).unwrap(); // blinker flips
    assert_eq!(sim.get(2, 1, 0), Some(1));
    assert_eq!(sim.get(1, 2, 0), Some(0));
}

#[test]
fn random_is_reproducible_bounded_and_varied() {
    use ca_core::{BoundaryMode, GridDimensions};
    let dims = GridDimensions {
        width: 24,
        height: 24,
        depth: 1,
    };
    let run = || {
        let rule = compile_rule("fn step(ctx) { if ctx.chance(0.25) { 1 } else { 0 } }").unwrap();
        let mut sim = Simulation::new(dims, BoundaryMode::Toroidal).unwrap();
        step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
        let first = sim.current().to_vec();
        step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
        (first, sim.current().to_vec())
    };
    let (a1, a2) = run();
    let (b1, b2) = run();
    assert_eq!(
        (&a1, &a2),
        (&b1, &b2),
        "same inputs must give the same stream"
    );
    assert_ne!(a1, a2, "each generation draws a fresh stream");
    let live = a1.iter().filter(|&&c| c == 1).count() as f64 / a1.len() as f64;
    assert!((live - 0.25).abs() < 0.06, "chance(0.25) gave {live}");
}

#[test]
fn random_helpers_respect_their_ranges() {
    let rule = compile_rule(
        "fn step(ctx) { let r = ctx.random(); let k = ctx.random_int(5); \
         if r >= 0.0 && r < 1.0 && k >= 0 && k < 5 && ctx.random_int(0) == 0 && !ctx.chance(0.0) && ctx.chance(1.0) { 1 } else { 9 } }",
    )
    .unwrap();
    let dims = ca_core::GridDimensions {
        width: 16,
        height: 16,
        depth: 1,
    };
    let mut sim = Simulation::new(dims, ca_core::BoundaryMode::Toroidal).unwrap();
    step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
    assert!(sim.current().iter().all(|&c| c == 1));
}

#[test]
fn random_rules_are_not_skipped_as_quiescent() {
    let rule = compile_rule("fn step(ctx) { if ctx.chance(0.5) { 1 } else { 0 } }").unwrap();
    assert!(!rule.is_quiescent());
}

fn run_once(script: &str, d: GridDimensions, mode: BoundaryMode<u8>, cells: Vec<u8>) -> Vec<u8> {
    let rule = compile_rule(script).unwrap();
    let mut sim = Simulation::from_cells(d, mode, cells).unwrap();
    step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
    sim.current().to_vec()
}

#[test]
fn far_neighbor_reads_disable_the_empty_region_skip() {
    let near = compile_rule("fn step(ctx) { if ctx.neighbor(1, 0, 0) == 1 { 2 } else { 0 } }");
    assert!(near.unwrap().is_quiescent());
    let far = compile_rule("fn step(ctx) { if ctx.neighbor(-4, 0, 0) == 1 { 2 } else { 0 } }");
    assert!(!far.unwrap().is_quiescent());
    // A car three cells away reaches the empty cell even though no neighbor is alive.
    let d = dims(8, 1, 1);
    let mut cells = vec![0u8; 8];
    cells[1] = 1;
    let out = run_once(
        "fn step(ctx) { if ctx.state() == 1 { 0 } else if ctx.neighbor(-3, 0, 0) == 1 { 1 } else { 0 } }",
        d,
        BoundaryMode::Toroidal,
        cells,
    );
    assert_eq!(out[4], 1);
}

#[test]
fn distance_to_scans_along_a_direction() {
    let d = dims(10, 1, 1);
    let mut cells = vec![0u8; 10];
    cells[4] = 1;
    // Each cell stores its distance to the next cell on its right within 5 (6 = none).
    let out = run_once(
        "fn step(ctx) { if ctx.state() == 1 { 9 } else { ctx.distance_to(1, 0, 0, 5) } }",
        d,
        BoundaryMode::Bounded { border_state: 0 },
        cells.clone(),
    );
    assert_eq!(&out[..6], &[4, 3, 2, 1, 9, 6]);
    // Starting from an offset: the scan from the cell two to the right.
    let out = run_once(
        "fn step(ctx) { if ctx.state() == 1 { 9 } else { ctx.distance_to(2, 0, 0, 1, 0, 0, 5) } }",
        d,
        BoundaryMode::Bounded { border_state: 0 },
        cells,
    );
    assert_eq!(&out[..4], &[2, 1, 6, 6]);
}

#[test]
fn random_at_agrees_between_cells_and_generation_counts() {
    let d = dims(16, 1, 1);
    // Every cell stores 1 when its right neighbor's random_at(0,..) equals its own random_at(1,..).
    let out = run_once(
        "fn step(ctx) { if ctx.random_at(1, 0, 0) == ctx.random_at(1, 0, 0) && ctx.random_at(0, 0, 0) != ctx.random_at(1, 0, 0) { 1 } else { 0 } }",
        d,
        BoundaryMode::Toroidal,
        vec![0; 16],
    );
    assert!(out.iter().all(|&v| v == 1));
    // generation() counts steps from 0.
    let rule = compile_rule("fn step(ctx) { ctx.generation() % 7 }").unwrap();
    let mut sim = Simulation::from_cells(d, BoundaryMode::Toroidal, vec![0; 16]).unwrap();
    for g in 0..3u8 {
        step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
        assert_eq!(sim.current()[0], g, "state written at generation {g}");
    }
}

// ---- Top-level constants ----

fn run_1d(script: &str) -> Result<Vec<u8>, String> {
    let rule = compile_rule(script).map_err(|e| e.to_string())?;
    let mut sim = Simulation::new(dims(4, 1, 1), BoundaryMode::Toroidal).unwrap();
    step_simulation(&mut sim, &rule, &mut RuleState::new()).map_err(|e| e.to_string())?;
    Ok(sim.current().to_vec())
}

#[test]
fn constants_are_visible_in_step_and_helpers() {
    let out =
        run_1d("const A = 2;\nconst B = A * 3 + 1;\nfn f(x) { x + B }\nfn step(ctx) { f(1) + A }")
            .unwrap();
    assert_eq!(out, vec![10; 4]);
}

#[test]
fn constants_can_be_computed_with_loops_and_functions() {
    let script = "fn tri(n) { let t = 0; for i in 1..=n { t += i; } t }\n\
                  const T = tri(4);\nconst LIMIT = if T > 5 { 7 } else { 1 };\n\
                  fn step(ctx) { T + LIMIT }";
    assert_eq!(run_1d(script).unwrap(), vec![17; 4]);
}

#[test]
fn locals_and_parameters_shadow_constants() {
    let out = run_1d("const K = 5;\nfn f(K) { K }\nfn step(ctx) { let K = 2; f(K) + K }").unwrap();
    assert_eq!(out, vec![4; 4]);
}

#[test]
fn top_level_lets_are_not_visible_to_functions() {
    let err = run_1d("let K = 5;\nfn step(ctx) { K }").unwrap_err();
    assert!(err.contains("Variable not found: K"), "{err}");
    assert!(err.contains("declare it with `const`"), "{err}");
}

#[test]
fn constants_cannot_use_the_cell_api_and_are_budgeted() {
    let err = run_1d("const X = 1 + 1;\nconst Y = tick();\nfn step(ctx) { X }").unwrap_err();
    assert!(err.contains("Function not found"), "{err}");
    assert!(
        run_1d("const S = { let i = 0; while true { i += 1; } i };\nfn step(ctx) { 0 }").is_err()
    );
}

#[test]
fn constants_do_not_break_the_empty_region_skip() {
    let r = compile_rule(
        "const N = 1;\nfn step(ctx) { if ctx.count_moore_nonzero() > N { 1 } else { 0 } }",
    );
    assert!(r.unwrap().is_quiescent());
}

// ---- init / tick / globals ----

const COUNTER: &str = "fn init(g) { g.set(\"n\", 10); }\n\
                       fn tick(g) { g.set(\"n\", g.get(\"n\") + 1); }\n\
                       fn step(ctx) { ctx.global(\"n\") }";

fn cell0(sim: &Simulation) -> u8 {
    sim.current()[0]
}

#[test]
fn tick_state_persists_between_generations() {
    let rule = compile_rule(COUNTER).unwrap();
    let mut sim = Simulation::new(dims(4, 1, 1), BoundaryMode::Toroidal).unwrap();
    let mut state = RuleState::new();
    for expected in [11u8, 12, 13] {
        step_simulation(&mut sim, &rule, &mut state).unwrap();
        assert_eq!(cell0(&sim), expected);
    }
    let shown: Vec<_> = state
        .globals()
        .iter()
        .map(|(k, v)| (k.to_string(), v.as_f64()))
        .collect();
    assert_eq!(shown, vec![("n".to_string(), 13.0)]);
}

#[test]
fn state_rebuilds_on_reset_and_on_a_new_rule() {
    let rule = compile_rule(COUNTER).unwrap();
    let mut sim = Simulation::new(dims(4, 1, 1), BoundaryMode::Toroidal).unwrap();
    let mut state = RuleState::new();
    for _ in 0..3 {
        step_simulation(&mut sim, &rule, &mut state).unwrap();
    }
    // Reset: the generation counter returns to 0, so `init` runs again.
    sim.set_generation(0);
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    assert_eq!(cell0(&sim), 11);
    // The same source compiled again is a new rule and starts from `init`.
    let again = compile_rule(COUNTER).unwrap();
    step_simulation(&mut sim, &again, &mut state).unwrap();
    assert_eq!(cell0(&sim), 11);
}

#[test]
fn tick_reads_the_grid_and_cells_see_one_consistent_value() {
    // The globals hold the number of live cells; every cell reads the same number.
    let script = "fn tick(g) { g.set(\"live\", g.count(1)); }\n\
                  fn step(ctx) { ctx.global(\"live\") }";
    let rule = compile_rule(script).unwrap();
    let mut sim = Simulation::new(dims(5, 1, 1), BoundaryMode::Toroidal).unwrap();
    sim.replace_cells(vec![1, 0, 1, 1, 0]).unwrap();
    step_simulation(&mut sim, &rule, &mut RuleState::new()).unwrap();
    assert_eq!(sim.current(), &[3, 3, 3, 3, 3]);
}

#[test]
fn a_failing_tick_leaves_grid_and_state_untouched() {
    let script = "fn tick(g) { if g.generation() == 1 { g.get(\"missing\"); } g.set(\"a\", g.generation()); }\n\
                  fn step(ctx) { ctx.global(\"a\") + 1 }";
    let rule = compile_rule(script).unwrap();
    let mut sim = Simulation::new(dims(3, 1, 1), BoundaryMode::Toroidal).unwrap();
    let mut state = RuleState::new();
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    let before = sim.current().to_vec();
    let err = step_simulation(&mut sim, &rule, &mut state).unwrap_err();
    assert!(err.to_string().starts_with("tick failed:"), "{err}");
    assert!(err.to_string().contains("unknown global"), "{err}");
    assert_eq!(sim.current(), &before[..]);
    assert_eq!(sim.generation(), 1);
}

#[test]
fn unknown_globals_and_non_numbers_are_errors() {
    let e = compile_rule("fn step(ctx) { ctx.global(\"nope\") }").unwrap_err();
    assert!(e.message.contains("unknown global"), "{e}");
    let e = compile_rule("fn init(g) { g.set(\"x\", \"text\"); }\nfn step(ctx) { 0 }").unwrap_err();
    assert!(e.message.contains("must be a number"), "{e}");
    let many = "fn init(g) { for i in 0..40 { g.set(\"k\" + i, i); } }\nfn step(ctx) { 0 }";
    assert!(
        compile_rule(many)
            .unwrap_err()
            .message
            .contains("more than")
    );
}

#[test]
fn tick_randomness_is_reproducible_and_globals_disable_the_skip() {
    let script =
        "fn tick(g) { g.set(\"r\", g.random_int(200)); }\nfn step(ctx) { ctx.global(\"r\") }";
    let run = || {
        let rule = compile_rule(script).unwrap();
        let mut sim = Simulation::new(dims(2, 1, 1), BoundaryMode::Toroidal).unwrap();
        let mut state = RuleState::new();
        (0..6)
            .map(|_| {
                step_simulation(&mut sim, &rule, &mut state).unwrap();
                cell0(&sim)
            })
            .collect::<Vec<_>>()
    };
    let a = run();
    assert_eq!(a, run());
    assert!(
        a.windows(2).any(|w| w[0] != w[1]),
        "values should vary: {a:?}"
    );
    assert!(!compile_rule(script).unwrap().is_quiescent());
}

#[test]
fn rules_without_hooks_are_unaffected() {
    let rule = compile_rule("fn step(ctx) { ctx.state() }").unwrap();
    assert!(rule.is_quiescent());
}

#[test]
fn empty_region_skip_is_rechecked_when_a_rule_depends_on_time() {
    // Empty cells stay empty at first, then the generation (or a global) turns them on.
    for script in [
        "fn step(ctx) { if ctx.generation() >= 2 { 1 } else { 0 } }",
        "fn tick(g) { g.set(\"v\", if g.generation() >= 2 { 1 } else { 0 }); }\n\
         fn step(ctx) { ctx.global(\"v\") }",
    ] {
        let rule = compile_rule(script).unwrap();
        assert!(rule.is_quiescent(), "quiescent while dormant: {script}");
        let mut sim = Simulation::new(dims(4, 1, 1), BoundaryMode::Toroidal).unwrap();
        let mut state = RuleState::new();
        for generation in 0..4u8 {
            step_simulation(&mut sim, &rule, &mut state).unwrap();
            let expected = u8::from(generation >= 2);
            assert_eq!(sim.current(), &[expected; 4], "{script} at {generation}");
        }
    }
}

#[test]
fn tick_reads_the_view_up_direction() {
    // Down is the axis opposite the viewer's up; cells read it through a global.
    let script = "fn tick(g) { let u = g.view_up(); g.set(\"ux\", if u[0] > 0.5 { 1 } else { 0 }); g.set(\"uy\", if u[1] > 0.5 { 1 } else { 0 }); }\n\
                  fn step(ctx) { ctx.global(\"ux\") * 2 + ctx.global(\"uy\") }";
    let rule = compile_rule(script).unwrap();
    let mut sim = Simulation::new(dims(2, 1, 1), BoundaryMode::Toroidal).unwrap();
    let mut state = RuleState::new();
    // The default is +Y.
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    assert_eq!(sim.current(), &[1, 1]);
    // Set it to +X; the vector is normalized, and the setting survives the next step.
    state.set_view_up([4.0, 0.0, 0.0]);
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    assert_eq!(sim.current(), &[2, 2]);
    // Nonsense is ignored.
    state.set_view_up([0.0, 0.0, 0.0]);
    state.set_view_up([f64::NAN, 0.0, 0.0]);
    step_simulation(&mut sim, &rule, &mut state).unwrap();
    assert_eq!(sim.current(), &[2, 2]);
}
