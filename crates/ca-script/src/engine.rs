//! Sandboxed Rhai engine builder.

use rhai::Engine;

pub fn create_sandboxed_engine() -> Engine {
    let mut engine = Engine::new();
    engine.set_max_operations(5_000);
    engine.set_max_call_levels(8);
    engine.set_max_string_size(128);
    engine.set_max_array_size(64);
    engine.set_max_map_size(0);
    engine
}

// TODO(phase 2): compile/validate script, probe_quiescence, step_simulation.
