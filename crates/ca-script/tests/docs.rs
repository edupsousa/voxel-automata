//! Keeps `docs/scripting.md` honest: every ```rhai block must compile and survive a step.

#![allow(clippy::unwrap_used)]

use ca_core::sim::Simulation;
use ca_core::{BoundaryMode, GridDimensions};
use ca_script::engine::{RuleState, compile_rule, step_simulation};

fn rhai_blocks(md: &str) -> Vec<(usize, String)> {
    let mut blocks = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (i, line) in md.lines().enumerate() {
        match (&mut current, line.trim_start()) {
            (None, l) if l.starts_with("```rhai") => current = Some((i + 1, String::new())),
            (Some(_), l) if l.starts_with("```") => blocks.extend(current.take()),
            (Some((_, text)), _) => {
                text.push_str(line);
                text.push('\n');
            }
            _ => {}
        }
    }
    blocks
}

#[test]
fn every_documented_example_compiles_and_runs() {
    let md = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/scripting.md"
    ))
    .unwrap();
    let blocks = rhai_blocks(&md);
    assert!(blocks.len() >= 12, "found only {} examples", blocks.len());
    let dims = GridDimensions {
        width: 12,
        height: 12,
        depth: 12,
    };
    for (line, src) in blocks {
        let rule =
            compile_rule(&src).unwrap_or_else(|e| panic!("example at line {line}: {e}\n{src}"));
        let mut sim = Simulation::new(dims, BoundaryMode::Toroidal).unwrap();
        let cells: Vec<u8> = (0..dims.total_cells())
            .map(|i| u8::from(i % 3 == 0))
            .collect();
        sim.replace_cells(cells).unwrap();
        step_simulation(&mut sim, &rule, &mut RuleState::new())
            .unwrap_or_else(|e| panic!("example at line {line} failed: {e}\n{src}"));
    }
}

/// The troubleshooting table quotes these messages; make sure they still match reality.
#[test]
fn documented_error_messages_are_accurate() {
    let dims = GridDimensions {
        width: 3,
        height: 3,
        depth: 3,
    };
    let run = |src: &str| {
        let rule = match compile_rule(src) {
            Ok(r) => r,
            Err(e) => return e.message,
        };
        let mut sim = Simulation::new(dims, BoundaryMode::Toroidal).unwrap();
        step_simulation(&mut sim, &rule, &mut RuleState::new())
            .err()
            .map(|e| e.diagnostic.message)
            .unwrap_or_default()
    };
    assert!(run("fn other(ctx) { 1 }").contains("must define"));
    assert!(run("fn step(ctx) { LIMIT }").contains("Variable not found"));
    assert!(run("fn step(ctx) { ctx.count_moore(1.5) }").contains("Function not found"));
    assert!(run("fn step(ctx) { let i = 0; while true { i += 1; } 0 }").contains("operations"));
    assert!(
        !run("fn step(ctx) { if ctx.state() == 1 { 1 } }").is_empty(),
        "missing else must fail"
    );
}
