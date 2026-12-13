//! Sandboxed Rhai engine, rule compilation, and the parallel step driver.

use crate::api::{CellContext, Globals, GridView, ProbeFlags, TickHandle, register_api};
use ca_core::grid::{BoundaryMode, GridDimensions};
use ca_core::sim::{Simulation, StepStats};
use rhai::module_resolvers::DummyModuleResolver;
use rhai::packages::{Package, StandardPackage};
use rhai::{AST, CallFnOptions, Dynamic, Engine, EvalAltResult, Module, Position, Scope, Shared};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

pub const MAX_OPERATIONS: u64 = 5_000;
pub const MAX_CALL_LEVELS: usize = 8;
const ENTRY_POINT: &str = "step";
const INIT_HOOK: &str = "init";
const TICK_HOOK: &str = "tick";

/// Gives every compiled rule its own identity, so a [`RuleState`] can tell rules apart.
static NEXT_RULE_ID: AtomicU64 = AtomicU64::new(1);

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

/// Where a script failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorSite {
    /// `step` on the cell at these coordinates.
    Cell(usize, usize, usize),
    Init,
    Tick,
}

/// A failure while running the rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.render())]
pub struct ScriptExecutionError {
    pub site: ErrorSite,
    pub diagnostic: ScriptDiagnostic,
}

impl ScriptExecutionError {
    fn render(&self) -> String {
        match self.site {
            ErrorSite::Cell(x, y, z) => {
                format!("rule failed at cell ({x}, {y}, {z}): {}", self.diagnostic)
            }
            ErrorSite::Init => format!("init failed: {}", self.diagnostic),
            ErrorSite::Tick => format!("tick failed: {}", self.diagnostic),
        }
    }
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

fn build_engine(view: Arc<GridView>, flags: Option<ProbeFlags>, consts: &Shared<Module>) -> Engine {
    let mut engine = create_sandboxed_engine();
    register_api(&mut engine, view, flags);
    // Makes the script's top-level constants visible by name inside every function.
    engine.register_global_module(consts.clone());
    engine
}

/// A validated rule: compiled AST plus facts derived at compile time.
#[derive(Debug, Clone)]
pub struct CompiledRule {
    source: String,
    ast: AST,
    /// Empty cells stay empty (checked with the initial globals, at generation 0).
    quiescent: bool,
    /// An empty cell's result can depend on its position or on randomness: never skip.
    position_dependent: bool,
    /// An empty cell's result can depend on `generation()` or a global: probe every step.
    time_dependent: bool,
    /// The script's top-level `const`s, evaluated once at compile time.
    consts: Shared<Module>,
    id: u64,
    has_init: bool,
    has_tick: bool,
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
    let has_hook = |name: &str| {
        ast.iter_functions()
            .any(|f| f.name == name && f.params.len() == 1)
    };
    let mut rule = CompiledRule {
        source: source.to_string(),
        has_init: has_hook(INIT_HOOK),
        has_tick: has_hook(TICK_HOOK),
        ast,
        quiescent: false,
        position_dependent: false,
        time_dependent: false,
        consts,
        id: NEXT_RULE_ID.fetch_add(1, Ordering::Relaxed),
    };
    // Dry-run the hooks on an empty grid: errors here mean the rule is invalid, and the
    // resulting globals are what the quiescence probe sees.
    let view = empty_view();
    let globals = run_hooks(&rule, &view, true, &Globals::default(), [0.0, 1.0, 0.0])
        .map_err(|e| e.diagnostic)?;
    let probe =
        probe_quiescence(&rule.ast, &rule.consts, Arc::new(globals), 0).map_err(|mut d| {
            // A top-level `let` is scratch space, so a function cannot see it. Say what to do.
            if let Some(name) = d.message.strip_prefix("Variable not found: ")
                && lets.iter().any(|l| l == name)
            {
                d.message = format!("{} (declare it with `const` at the top level)", d.message);
            }
            d
        })?;
    rule.quiescent = probe.empty_stays_empty && !probe.position_dependent;
    rule.position_dependent = probe.position_dependent;
    rule.time_dependent = probe.time_dependent;
    Ok(rule)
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

/// What evaluating the rule on an empty cell (state 0, all neighbors dead) showed.
#[derive(Debug, Clone, Copy)]
struct Probe {
    /// The result was 0.
    empty_stays_empty: bool,
    position_dependent: bool,
    time_dependent: bool,
}

/// Evaluates the rule on an empty context at `generation` with `globals`. Skipping dead regions
/// is safe only if the result is 0 and the script did not look at its position or use random
/// numbers. Errors here mean the rule is invalid.
fn probe_quiescence(
    ast: &AST,
    consts: &Shared<Module>,
    globals: Arc<Globals>,
    generation: u64,
) -> Result<Probe, ScriptDiagnostic> {
    let flags = ProbeFlags::default();
    let dims = GridDimensions {
        width: 3,
        height: 3,
        depth: 3,
    };
    let view = GridView::new(
        dims,
        BoundaryMode::Toroidal,
        Arc::new(vec![0; 27]),
        generation,
    )
    .with_globals(globals);
    let engine = build_engine(Arc::new(view), Some(flags.clone()), consts);
    let ctx = CellContext {
        x: 1,
        y: 1,
        z: 1,
        current_state: 0,
        rng_draws: 0,
    };
    let result = call_step(&engine, ast, ctx).map_err(|e| ScriptDiagnostic::from(&*e))?;
    Ok(Probe {
        empty_stays_empty: result == 0,
        position_dependent: flags.position.load(Ordering::Relaxed),
        time_dependent: flags.time.load(Ordering::Relaxed),
    })
}

/// The globals a rule has built up while running, tied to the rule and generation they belong to.
///
/// The state rebuilds itself (running `init`) whenever the rule changes or the generation is not
/// the one it expects, so Reset, Seed, Clear and Load need no special handling.
#[derive(Debug, Clone, Default)]
pub struct RuleState {
    rule_id: u64,
    next_generation: u64,
    globals: Arc<Globals>,
    /// Which way the viewer's screen-up points, in grid axes; survives rebuilds.
    view_up: Option<[f64; 3]>,
}

impl RuleState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the unit vector `g.view_up()` reports to `tick` (default: +Y). Non-finite or zero
    /// vectors are ignored; others are normalized.
    pub fn set_view_up(&mut self, up: [f64; 3]) {
        let len = up.iter().map(|c| c * c).sum::<f64>().sqrt();
        if len.is_finite() && len > 1e-9 {
            self.view_up = Some(up.map(|c| c / len));
        }
    }

    fn view_up(&self) -> [f64; 3] {
        self.view_up.unwrap_or([0.0, 1.0, 0.0])
    }

    /// The current globals, for display.
    pub fn globals(&self) -> &Globals {
        &self.globals
    }

    fn is_fresh_for(&self, rule: &CompiledRule, generation: u64) -> bool {
        self.rule_id == rule.id && self.next_generation == generation
    }
}

/// Runs `init` (when `run_init`) and then `tick`, starting from `globals`.
fn run_hooks(
    rule: &CompiledRule,
    view: &Arc<GridView>,
    run_init: bool,
    globals: &Globals,
    view_up: [f64; 3],
) -> Result<Globals, ScriptExecutionError> {
    if !(rule.has_init && run_init) && !rule.has_tick {
        return Ok(globals.clone());
    }
    let engine = build_engine(Arc::clone(view), None, &rule.consts);
    let handle = TickHandle::new(
        globals.clone(),
        Arc::clone(view),
        view.generation(),
        view_up,
    );
    let hooks = [
        (rule.has_init && run_init, INIT_HOOK, ErrorSite::Init),
        (rule.has_tick, TICK_HOOK, ErrorSite::Tick),
    ];
    for (wanted, name, site) in hooks {
        if !wanted {
            continue;
        }
        let opts = CallFnOptions::new().eval_ast(false);
        engine
            .call_fn_with_options::<Dynamic>(
                opts,
                &mut Scope::new(),
                &rule.ast,
                name,
                (handle.clone(),),
            )
            .map(drop)
            .map_err(|e| ScriptExecutionError {
                site,
                diagnostic: ScriptDiagnostic::from(&*e),
            })?;
    }
    Ok(handle.globals())
}

/// Advances `sim` one generation by running `rule` on every cell in parallel.
/// First `init` (if the state is new) and `tick` run once on a single thread; the cells then
/// read the resulting globals. On error the simulation and `state` are left unchanged.
pub fn step_simulation(
    sim: &mut Simulation,
    rule: &CompiledRule,
    state: &mut RuleState,
) -> Result<StepStats, ScriptExecutionError> {
    let generation = sim.generation();
    let fresh = state.is_fresh_for(rule, generation);
    let start = if fresh {
        (*state.globals).clone()
    } else {
        Globals::default()
    };
    let hook_view = Arc::new(GridView::new(
        sim.dims(),
        sim.boundary(),
        sim.shared_current(),
        generation,
    ));
    let globals = Arc::new(run_hooks(
        rule,
        &hook_view,
        !fresh,
        &start,
        state.view_up(),
    )?);
    drop(hook_view);

    let view = Arc::new(
        GridView::new(sim.dims(), sim.boundary(), sim.shared_current(), generation)
            .with_globals(Arc::clone(&globals)),
    );
    let engine = build_engine(view, None, &rule.consts);
    let ast = &rule.ast;
    // A rule that reads the generation or a global gets its empty-cell check repeated with this
    // generation's values; otherwise the compile-time answer holds.
    let skip_empty = if rule.time_dependent && !rule.position_dependent {
        probe_quiescence(&rule.ast, &rule.consts, Arc::clone(&globals), generation)
            .is_ok_and(|p| p.empty_stays_empty && !p.position_dependent)
    } else {
        rule.quiescent
    };
    let result = sim.step_parallel(skip_empty, |x, y, z, state| {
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
                site: ErrorSite::Cell(x, y, z),
                diagnostic: ScriptDiagnostic::from(&*e),
            })
    });
    // Release the engine's handle on the read buffer so it can be recycled.
    drop(engine);
    if result.is_ok() {
        *state = RuleState {
            rule_id: rule.id,
            next_generation: sim.generation(),
            globals,
            view_up: state.view_up,
        };
    }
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
