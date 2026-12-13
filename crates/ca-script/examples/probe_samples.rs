//! Prints how many cells are alive over time for each sample (used to tune initial states).
//! Usage: `cargo run -p ca-script --release --example probe_samples [GENERATIONS]`

use ca_core::sim::Simulation;
use ca_script::engine::{RuleState, compile_rule, step_simulation};
use ca_script::samples;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let gens: u64 = std::env::args()
        .nth(1)
        .and_then(|g| g.parse().ok())
        .unwrap_or(100);
    for s in samples::all() {
        let c = &s.config;
        let rule = compile_rule(&c.rule_script).map_err(|e| format!("{}: {e}", s.file_name))?;
        let mut sim = Simulation::from_cells(c.dims, c.boundary, c.initial_cells.clone())?;
        let mut state = RuleState::new();
        let mut trace = vec![sim.count_active()];
        let marks = [gens / 4, gens / 2, 3 * gens / 4, gens];
        for g in 1..=gens {
            step_simulation(&mut sim, &rule, &mut state)
                .map_err(|e| format!("{}: {e}", s.file_name))?;
            if marks.contains(&g) {
                trace.push(sim.count_active());
            }
        }
        println!(
            "{:<30} {:>9?}  (of {})",
            s.file_name,
            trace,
            c.dims.total_cells()
        );
    }
    Ok(())
}
