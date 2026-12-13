//! `CellContext` and the Rhai API bindings.
//!
//! Rhai needs `'static` registered types, so a script's `ctx` is a small `Copy` handle
//! (position + state) and the read-only grid lives in a [`GridView`] captured by the
//! registered functions. No per-cell allocation or reference counting happens.

use ca_core::grid::{BoundaryMode, GridDimensions};
use ca_core::neighborhood::{
    cell_at, count_moore, count_moore_2d, count_moore_2d_nonzero, count_moore_nonzero,
    count_von_neumann,
};
use rhai::{Dynamic, Engine, EvalAltResult, Position};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Per-cell handle passed to `fn step(ctx)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellContext {
    pub x: usize,
    pub y: usize,
    pub z: usize,
    pub current_state: u8,
    /// Number of random draws this cell has made this step (part of the RNG stream position).
    pub rng_draws: u32,
}

/// Most named globals a script may define, and the longest name.
pub const MAX_GLOBALS: usize = 32;
pub const MAX_GLOBAL_NAME: usize = 64;

/// A number stored in a global.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Num::Int(i) => write!(f, "{i}"),
            Num::Float(x) => write!(f, "{x:.4}"),
        }
    }
}

impl Num {
    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    /// The value as a script number (`int` or `float`).
    pub fn to_dynamic(self) -> Dynamic {
        match self {
            Num::Int(i) => Dynamic::from(i),
            Num::Float(f) => Dynamic::from(f),
        }
    }
}

/// Named numbers that change only between generations: `tick` writes them, cells read them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Globals {
    values: BTreeMap<String, Num>,
}

impl Globals {
    pub fn get(&self, name: &str) -> Option<Num> {
        self.values.get(name).copied()
    }

    pub fn set(&mut self, name: &str, value: Num) -> Result<(), String> {
        if name.len() > MAX_GLOBAL_NAME {
            return Err(format!("global name longer than {MAX_GLOBAL_NAME} bytes"));
        }
        if !self.values.contains_key(name) && self.values.len() >= MAX_GLOBALS {
            return Err(format!("more than {MAX_GLOBALS} globals"));
        }
        self.values.insert(name.to_string(), value);
        Ok(())
    }

    /// All globals in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Num)> {
        self.values.iter().map(|(k, v)| (k.as_str(), *v))
    }
}

/// Read-only view of generation `t`.
#[derive(Debug, Clone)]
pub struct GridView {
    dims: GridDimensions,
    boundary: BoundaryMode<u8>,
    cells: Arc<Vec<u8>>,
    /// Mixed from the generation number, so every step draws a fresh, reproducible stream.
    rng_stream: u64,
    generation: u64,
    globals: Arc<Globals>,
}

/// SplitMix64 finalizer.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Signature shared by the `ca_core::neighborhood` counters that take a target state.
type CountFn = fn(&[u8], GridDimensions, BoundaryMode<u8>, usize, usize, usize, u8) -> u8;

fn to_isize(v: i64) -> isize {
    v.clamp(isize::MIN as i64, isize::MAX as i64) as isize
}

fn to_state(v: i64) -> Option<u8> {
    u8::try_from(v).ok()
}

impl GridView {
    pub fn new(
        dims: GridDimensions,
        boundary: BoundaryMode<u8>,
        cells: Arc<Vec<u8>>,
        generation: u64,
    ) -> Self {
        Self {
            dims,
            boundary,
            cells,
            rng_stream: mix(generation ^ 0xA5A5_5A5A_1234_5678),
            generation,
            globals: Arc::new(Globals::default()),
        }
    }

    /// The globals cells see through `ctx.global(name)`.
    #[must_use]
    pub fn with_globals(mut self, globals: Arc<Globals>) -> Self {
        self.globals = globals;
        self
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Cells in the whole grid holding `state`.
    pub fn count_all(&self, state: i64) -> i64 {
        to_state(state).map_or(0, |s| self.cells.iter().filter(|&&c| c == s).count() as i64)
    }

    /// Uniform in `[0, 1)` for `tick`, on a stream separate from every cell's.
    pub fn tick_random(&self, draws: &mut u32) -> f64 {
        let h = mix(self.rng_stream ^ 0x71C4_5EED_0000_0000 ^ u64::from(*draws).rotate_left(40));
        *draws = draws.wrapping_add(1);
        (h >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `[0, 1)`; a pure function of (generation, cell, draw index), so runs are
    /// reproducible and independent of thread scheduling.
    pub fn random(&self, c: &mut CellContext) -> f64 {
        let cell = (c.z as u64)
            .wrapping_mul(0x1_0000_0001)
            .wrapping_add((c.y as u64) << 20)
            .wrapping_add(c.x as u64);
        let h = mix(self.rng_stream ^ mix(cell) ^ u64::from(c.rng_draws).rotate_left(40));
        c.rng_draws = c.rng_draws.wrapping_add(1);
        (h >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `[0, 1)` tied to the cell at the given offset and this generation, not to
    /// who asks: every cell that asks about the same target gets the same number. Outside a
    /// bounded grid it returns 1.0.
    pub fn random_at(&self, c: &CellContext, dx: i64, dy: i64, dz: i64) -> f64 {
        let axis = |base: usize, d: i64, len: usize| -> Option<u64> {
            let v = (base as i128) + i128::from(d);
            let len = len as i128;
            match self.boundary {
                BoundaryMode::Toroidal => Some(v.rem_euclid(len) as u64),
                BoundaryMode::Bounded { .. } => (0..len).contains(&v).then_some(v as u64),
            }
        };
        let (Some(x), Some(y), Some(z)) = (
            axis(c.x, dx, self.dims.width),
            axis(c.y, dy, self.dims.height),
            axis(c.z, dz, self.dims.depth),
        ) else {
            return 1.0;
        };
        let cell = z
            .wrapping_mul(0x1_0000_0001)
            .wrapping_add(y << 20)
            .wrapping_add(x);
        let h = mix(self.rng_stream ^ mix(cell) ^ 0x5EED_0FA7);
        (h >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Steps `1..=max` along `dir`, starting at offset `from`, to the first non-empty cell;
    /// `max + 1` if none.
    pub fn distance_to(&self, c: &CellContext, from: [i64; 3], dir: [i64; 3], max: i64) -> i64 {
        let max = max.clamp(0, 4096);
        for k in 1..=max {
            let at = |i: usize| from[i].saturating_add(dir[i].saturating_mul(k));
            if self.neighbor(c, at(0), at(1), at(2)) != 0 {
                return k;
            }
        }
        max + 1
    }

    pub fn neighbor(&self, c: &CellContext, dx: i64, dy: i64, dz: i64) -> i64 {
        let at = |base: usize, d: i64| (base as isize).saturating_add(to_isize(d));
        i64::from(cell_at(
            &self.cells,
            self.dims,
            self.boundary,
            at(c.x, dx),
            at(c.y, dy),
            at(c.z, dz),
        ))
    }

    fn count(&self, c: &CellContext, target: i64, f: CountFn) -> i64 {
        // A target outside 0..=255 can never match.
        to_state(target).map_or(0, |t| {
            i64::from(f(&self.cells, self.dims, self.boundary, c.x, c.y, c.z, t))
        })
    }
}

/// Flags the quiescence probe uses to learn what an empty-cell evaluation depended on.
#[derive(Debug, Clone, Default)]
pub struct ProbeFlags {
    /// Raised by anything that makes an empty cell's result unpredictable: `x()`, `y()`, `z()`,
    /// random functions, and reads beyond the 3x3x3 block.
    pub position: Arc<AtomicBool>,
    /// Raised by `generation()` and `global()`: the result may differ between generations, so
    /// the probe has to be repeated with each generation's values.
    pub time: Arc<AtomicBool>,
}

/// Registers `CellContext` and its methods on `engine`. With `flags` set (the quiescence
/// probe), they record what the script read.
pub fn register_api(engine: &mut Engine, view: Arc<GridView>, flags: Option<ProbeFlags>) {
    let position_flag = flags.as_ref().map(|f| Arc::clone(&f.position));
    let time_flag = flags.map(|f| f.time);
    engine.register_type_with_name::<CellContext>("CellContext");
    register_globals_api(engine, &view, time_flag.clone());
    engine.register_fn("state", |c: &mut CellContext| i64::from(c.current_state));

    macro_rules! coord {
        ($name:literal, $field:ident) => {{
            let flag = position_flag.clone();
            engine.register_fn($name, move |c: &mut CellContext| {
                if let Some(f) = &flag {
                    f.store(true, Ordering::Relaxed);
                }
                c.$field as i64
            });
        }};
    }
    coord!("x", x);
    coord!("y", y);
    coord!("z", z);

    // Randomness makes an empty cell's outcome unpredictable, so it disables the
    // dead-region skip exactly like position reads do.
    macro_rules! rng {
        ($flag:expr) => {
            if let Some(f) = &$flag {
                f.store(true, Ordering::Relaxed);
            }
        };
    }
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn("random", move |c: &mut CellContext| {
        rng!(flag);
        v.random(c)
    });
    // chance(p): true with probability p (clamped to 0..=1).
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn("chance", move |c: &mut CellContext, p: f64| {
        rng!(flag);
        v.random(c) < p
    });
    // random_int(n): uniform integer in 0..n (0 if n <= 0).
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn("random_int", move |c: &mut CellContext, n: i64| {
        rng!(flag);
        if n <= 0 {
            0
        } else {
            ((v.random(c) * n as f64) as i64).min(n - 1)
        }
    });

    // Reading beyond the 3x3x3 block means an empty cell may react to cells the skip
    // would never look at, so such a read also disables the empty-region skip.
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn(
        "neighbor",
        move |c: &mut CellContext, dx: i64, dy: i64, dz: i64| {
            if dx
                .unsigned_abs()
                .max(dy.unsigned_abs())
                .max(dz.unsigned_abs())
                > 1
            {
                rng!(flag);
            }
            v.neighbor(c, dx, dy, dz)
        },
    );
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn(
        "distance_to",
        move |c: &mut CellContext, dx: i64, dy: i64, dz: i64, max: i64| {
            if max > 1 {
                rng!(flag);
            }
            v.distance_to(c, [0; 3], [dx, dy, dz], max)
        },
    );
    // distance_to(ox, oy, oz, dx, dy, dz, max): the same scan, started at offset (ox, oy, oz).
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn(
        "distance_to",
        move |c: &mut CellContext,
              ox: i64,
              oy: i64,
              oz: i64,
              dx: i64,
              dy: i64,
              dz: i64,
              max: i64| {
            rng!(flag);
            v.distance_to(c, [ox, oy, oz], [dx, dy, dz], max)
        },
    );
    let (v, flag) = (Arc::clone(&view), position_flag.clone());
    engine.register_fn(
        "random_at",
        move |c: &mut CellContext, dx: i64, dy: i64, dz: i64| {
            rng!(flag);
            v.random_at(c, dx, dy, dz)
        },
    );
    let (v, flag) = (Arc::clone(&view), time_flag);
    engine.register_fn("generation", move |_: &mut CellContext| {
        rng!(flag);
        v.generation as i64
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_moore", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_moore)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_von_neumann", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_von_neumann)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_moore_2d", move |c: &mut CellContext, t: i64| {
        v.count(c, t, count_moore_2d)
    });
    let v = Arc::clone(&view);
    engine.register_fn("count_moore_nonzero", move |c: &mut CellContext| {
        i64::from(count_moore_nonzero(
            &v.cells, v.dims, v.boundary, c.x, c.y, c.z,
        ))
    });
    let v = view;
    engine.register_fn("count_moore_2d_nonzero", move |c: &mut CellContext| {
        i64::from(count_moore_2d_nonzero(
            &v.cells, v.dims, v.boundary, c.x, c.y, c.z,
        ))
    });
}

/// The `g` argument of `init` and `tick`: the globals plus a few helpers. `tick` runs on a single
/// thread, so the shared handle never contends.
#[derive(Clone)]
pub struct TickHandle {
    inner: Arc<Mutex<TickInner>>,
    view: Arc<GridView>,
    generation: u64,
    view_up: [f64; 3],
}

struct TickInner {
    globals: Globals,
    draws: u32,
}

impl TickHandle {
    pub fn new(globals: Globals, view: Arc<GridView>, generation: u64, view_up: [f64; 3]) -> Self {
        Self {
            inner: Arc::new(Mutex::new(TickInner { globals, draws: 0 })),
            view,
            generation,
            view_up,
        }
    }

    /// The globals as the script left them.
    pub fn globals(&self) -> Globals {
        self.lock().globals.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TickInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn runtime_error(msg: impl Into<String>) -> Box<EvalAltResult> {
    EvalAltResult::ErrorRuntime(Dynamic::from(msg.into()), Position::NONE).into()
}

/// Registers `ctx.global(name)` and the `g` handle used by `init` and `tick`.
pub fn register_globals_api(
    engine: &mut Engine,
    view: &Arc<GridView>,
    time_flag: Option<Arc<AtomicBool>>,
) {
    let (v, flag) = (Arc::clone(view), time_flag);
    engine.register_fn(
        "global",
        move |_: &mut CellContext, name: &str| -> Result<Dynamic, Box<EvalAltResult>> {
            // An empty cell may now depend on a global, so the empty-region skip must go.
            if let Some(f) = &flag {
                f.store(true, Ordering::Relaxed);
            }
            v.globals
                .get(name)
                .map(Num::to_dynamic)
                .ok_or_else(|| runtime_error(format!("unknown global \"{name}\"")))
        },
    );

    engine.register_type_with_name::<TickHandle>("Globals");
    engine.register_fn(
        "get",
        |g: &mut TickHandle, name: &str| -> Result<Dynamic, Box<EvalAltResult>> {
            g.lock()
                .globals
                .get(name)
                .map(Num::to_dynamic)
                .ok_or_else(|| runtime_error(format!("unknown global \"{name}\"")))
        },
    );
    engine.register_fn(
        "set",
        |g: &mut TickHandle, name: &str, value: Dynamic| -> Result<(), Box<EvalAltResult>> {
            let num = if let Ok(i) = value.as_int() {
                Num::Int(i)
            } else if let Ok(f) = value.as_float() {
                Num::Float(f)
            } else {
                return Err(runtime_error("a global must be a number"));
            };
            g.lock().globals.set(name, num).map_err(runtime_error)
        },
    );
    engine.register_fn("generation", |g: &mut TickHandle| g.generation as i64);
    engine.register_fn("random", |g: &mut TickHandle| {
        let mut inner = g.lock();
        g.view.tick_random(&mut inner.draws)
    });
    engine.register_fn("chance", |g: &mut TickHandle, p: f64| {
        let mut inner = g.lock();
        g.view.tick_random(&mut inner.draws) < p
    });
    engine.register_fn("random_int", |g: &mut TickHandle, n: i64| {
        let mut inner = g.lock();
        if n <= 0 {
            0
        } else {
            ((g.view.tick_random(&mut inner.draws) * n as f64) as i64).min(n - 1)
        }
    });
    engine.register_fn("view_up", |g: &mut TickHandle| -> rhai::Array {
        g.view_up.iter().map(|&c| Dynamic::from_float(c)).collect()
    });
    engine.register_fn("count", |g: &mut TickHandle, state: i64| {
        g.view.count_all(state)
    });
}
