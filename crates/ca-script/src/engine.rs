//! Sandboxed Rhai engine, rule compilation, and the parallel step driver.

use crate::api::{CellContext, GridView, register_api};
use ca_core::grid::{BoundaryMode, GridDimensions};
use ca_core::sim::{Simulation, StepStats};
use rhai::module_resolvers::DummyModuleResolver;
use rhai::packages::{Package, StandardPackage};
use rhai::{AST, CallFnOptions, Engine, EvalAltResult, Module, Position, Scope, Shared};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

pub const MAX_OPERATIONS: u64 = 5_000;
pub const MAX_CALL_LEVELS: usize = 8;
const ENTRY_POINT: &str = "step";

static STD_PACKAGE: LazyLock<StandardPackage> = LazyLock::new(StandardPackage::new);

/// A script problem with an optional source location (1-based line and column).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.render())]
pub struct ScriptDiagnostic {
    pub message: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl ScriptDiagnostic {
    fn new(message: impl Into<String>, pos: Position) -> Self {
        Self {
            message: message.into(),
            line: pos.line(),
            column: pos.position(),
        }
    }

    fn render(&self) -> String {
        match (self.line, self.column) {
            (Some(l), Some(c)) => format!("{} (line {l}, column {c})", self.message),
            (Some(l), None) => format!("{} (line {l})", self.message),
            _ => self.message.clone(),
        }
    }
}

impl From<&EvalAltResult> for ScriptDiagnostic {
    fn from(e: &EvalAltResult) -> Self {
        // Strip the redundant "(line N, position M)" suffix; location is kept in fields.
        let pos = e.position();
        Self::new(strip_position(&e.to_string()), pos)
    }
}

fn strip_position(msg: &str) -> String {
    match msg.rfind(" (line ") {
        Some(i) if msg.ends_with(')') => msg[..i].to_string(),
        _ => msg.to_string(),
    }
}

/// A failure while evaluating the rule on a specific cell.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("rule failed at cell ({}, {}, {}): {diagnostic}", .cell.0, .cell.1, .cell.2)]
pub struct ScriptExecutionError {
    pub cell: (usize, usize, usize),
    pub diagnostic: ScriptDiagnostic,
}

/// Base sandboxed engine: operation, call-depth and size budgets; no modules, I/O,
/// `eval`, maps, or output. Cell API functions are added by [`register_api`].
pub fn create_sandboxed_engine() -> Engine {
    let mut engine = Engine::new_raw();
    STD_PACKAGE.register_into_engine(&mut engine);
    engine.set_max_operations(MAX_OPERATIONS);
    engine.set_max_call_levels(MAX_CALL_LEVELS);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(128);
    engine.set_max_array_size(64);
    // A limit of 0 means "unlimited" in Rhai, so maps are disabled at the syntax level
    // and capped at one entry as a second line of defense.
    engine.set_max_map_size(1);
    engine.disable_symbol("#{");
    engine.disable_symbol("eval");
    engine.set_module_resolver(DummyModuleResolver::new());
    engine.on_print(|_| {});
    engine.on_debug(|_, _, _| {});
    engine
}

fn build_engine(
    view: Arc<GridView>,
    position_flag: Option<Arc<AtomicBool>>,
    consts: &Shared<Module>,
) -> Engine {
    let mut engine = create_sandboxed_engine();
    register_api(&mut engine, view, position_flag);
    // Makes the script's top-level constants visible by name inside every function.
    engine.register_global_module(consts.clone());
    engine
}

/// A validated rule: compiled AST plus facts derived at compile time.
#[derive(Debug, Clone)]
pub struct CompiledRule {
    source: String,
    ast: AST,
    quiescent: bool,
    /// The script's top-level `const`s, evaluated once at compile time.
    consts: Shared<Module>,
}

impl CompiledRule {
    pub fn source(&self) -> &str {
        &self.source
    }

    /// `true` if the rule maps (state 0, all neighbors dead) to 0 regardless of position,
    /// so dispatch can be skipped for cells in dead regions.
    pub fn is_quiescent(&self) -> bool {
        self.quiescent
    }
}

fn empty_view() -> Arc<GridView> {
    let dims = GridDimensions {
        width: 3,
        height: 3,
        depth: 3,
    };
    Arc::new(GridView::new(
        dims,
        BoundaryMode::Toroidal,
        Arc::new(vec![0; 27]),
        0,
    ))
}

fn call_step(engine: &Engine, ast: &AST, ctx: CellContext) -> Result<i64, Box<EvalAltResult>> {
    // Do not re-run top-level statements for every cell.
    let opts = CallFnOptions::new().eval_ast(false);
    engine.call_fn_with_options(opts, &mut Scope::new(), ast, ENTRY_POINT, (ctx,))
}

/// Compiles and validates a rule script. The script must define `fn step(ctx) -> int`,
/// and must evaluate cleanly on an empty context.
pub fn compile_rule(source: &str) -> Result<CompiledRule, ScriptDiagnostic> {
    let engine = create_sandboxed_engine();
    let ast = engine
        .compile(source)
        .map_err(|e| ScriptDiagnostic::new(e.to_string(), e.position()))?;
    let has_step = ast
        .iter_functions()
        .any(|f| f.name == ENTRY_POINT && f.params.len() == 1);
    if !has_step {
        return Err(ScriptDiagnostic {
            message: format!("script must define `fn {ENTRY_POINT}(ctx)`"),
            line: None,
            column: None,
        });
    }
    let (consts, lets) = evaluate_constants(&engine, &ast)?;
    let quiescent = probe_quiescence(&ast, &consts).map_err(|mut d| {
        // A top-level `let` is scratch space, so a function cannot see it. Say what to do.
        if let Some(name) = d.message.strip_prefix("Variable not found: ")
            && lets.iter().any(|l| l == name)
        {
            d.message = format!("{} (declare it with `const` at the top level)", d.message);
        }
        d
    })?;
    Ok(CompiledRule {
        source: source.to_string(),
        ast,
        quiescent,
        consts,
    })
}

/// Runs the script's top-level statements once, with the usual operation budget but no cell
/// API, and keeps every `const` they define. Plain `let`s are scratch space and are dropped
/// (their names are returned so errors can point at them).
fn evaluate_constants(
    engine: &Engine,
    ast: &AST,
) -> Result<(Shared<Module>, Vec<String>), ScriptDiagnostic> {
    let mut scope = Scope::new();
    engine
        .run_ast_with_scope(&mut scope, ast)
        .map_err(|e| ScriptDiagnostic::from(&*e))?;
    let mut module = Module::new();
    let mut lets = Vec::new();
    for (name, is_const, value) in scope.iter() {
        if is_const {
            module.set_var(name, value);
        } else {
            lets.push(name.to_string());
        }
    }
    Ok((module.into(), lets))
}

/// Evaluates the rule on an empty context (state 0, all neighbors dead).
/// `Ok(true)` only if the result is 0 and the rule never consulted its position,
/// which makes skipping dead regions safe. Errors here mean the rule is invalid.
fn probe_quiescence(ast: &AST, consts: &Shared<Module>) -> Result<bool, ScriptDiagnostic> {
    let flag = Arc::new(AtomicBool::new(false));
    let engine = build_engine(empty_view(), Some(Arc::clone(&flag)), consts);
    let ctx = CellContext {
        x: 1,
        y: 1,
        z: 1,
        current_state: 0,
        rng_draws: 0,
    };
    let result = call_step(&engine, ast, ctx).map_err(|e| ScriptDiagnostic::from(&*e))?;
    Ok(result == 0 && !flag.load(Ordering::Relaxed))
}

/// Advances `sim` one generation by running `rule` on every cell in parallel.
/// On error the simulation is left unchanged.
pub fn step_simulation(
    sim: &mut Simulation,
    rule: &CompiledRule,
) -> Result<StepStats, ScriptExecutionError> {
    let view = Arc::new(GridView::new(
        sim.dims(),
        sim.boundary(),
        sim.shared_current(),
        sim.generation(),
    ));
    let engine = build_engine(view, None, &rule.consts);
    let ast = &rule.ast;
    let result = sim.step_parallel(rule.quiescent, |x, y, z, state| {
        let ctx = CellContext {
            x,
            y,
            z,
            current_state: state,
            rng_draws: 0,
        };
        call_step(&engine, ast, ctx)
            .map(|v| v.clamp(0, i64::from(u8::MAX)) as u8)
            .map_err(|e| ScriptExecutionError {
                cell: (x, y, z),
                diagnostic: ScriptDiagnostic::from(&*e),
            })
    });
    // Release the engine's handle on the read buffer so it can be recycled.
    drop(engine);
    result
}

/// Holds the active rule; a failed edit never replaces a working rule.
#[derive(Debug, Default)]
pub struct RuleSlot {
    active: Option<Arc<CompiledRule>>,
}

impl RuleSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compiles `source`; on success it becomes active. On failure the previous
    /// rule (if any) stays active and the diagnostic is returned.
    pub fn apply(&mut self, source: &str) -> Result<(), ScriptDiagnostic> {
        self.active = Some(Arc::new(compile_rule(source)?));
        Ok(())
    }

    pub fn active(&self) -> Option<Arc<CompiledRule>> {
        self.active.clone()
    }
}
