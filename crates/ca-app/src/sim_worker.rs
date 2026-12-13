//! Background simulation thread.
//!
//! The UI/render thread never steps the simulation. It sends [`Command`]s and polls for the
//! newest [`Frame`]; long steps therefore cannot hitch the event loop. Frames share the cell
//! buffer through an `Arc`, so publishing never copies the lattice.

use ca_core::seed::{self, SeedKind};
use ca_core::sim::Simulation;
use ca_core::{BoundaryMode, GridDimensions};
use ca_script::engine::{CompiledRule, RuleState, step_simulation};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Command {
    Play(bool),
    /// Target ticks per second; `None` runs as fast as possible.
    SetTps(Option<f64>),
    /// Advance exactly one generation (pauses playback).
    Step,
    /// Restore the state captured at the last seed/load/resize and pause.
    ResetToInitial,
    Seed {
        kind: SeedKind,
        state: u8,
    },
    SetRule(Arc<CompiledRule>),
    /// Where the viewer's screen-up points in grid axes; rules read it as `g.view_up()`.
    SetViewUp([f32; 3]),
    SetBoundary(BoundaryMode<u8>),
    /// New all-dead lattice.
    Resize(GridDimensions),
    Load {
        dims: GridDimensions,
        boundary: BoundaryMode<u8>,
        cells: Vec<u8>,
    },
}

/// A published simulation state.
#[derive(Debug, Clone)]
pub struct Frame {
    /// Increases on every publish; lets the consumer detect change cheaply.
    pub version: u64,
    pub generation: u64,
    pub dims: GridDimensions,
    pub cells: Arc<Vec<u8>>,
    pub active: usize,
    /// State at t = 0 (what Reset restores); shared, never copied.
    pub initial: Arc<Vec<u8>>,
    /// Duration of the most recent step, in milliseconds.
    pub step_ms: f64,
    /// Rule globals (name, formatted value), in name order.
    pub globals: Arc<Vec<(String, String)>>,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Frame>>,
    errors: Mutex<Vec<String>>,
    playing: AtomicBool,
}

pub struct SimWorker {
    tx: Sender<Command>,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl SimWorker {
    pub fn spawn(dims: GridDimensions, boundary: BoundaryMode<u8>) -> Result<Self, String> {
        let sim = Simulation::new(dims, boundary).map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let mut worker = Worker::new(sim, Arc::clone(&shared));
        worker.publish(0.0);
        let handle = std::thread::Builder::new()
            .name("ca-sim".into())
            .spawn(move || worker.run(rx))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            shared,
            handle: Some(handle),
        })
    }

    pub fn send(&self, cmd: Command) {
        // A closed channel means the worker already exited; nothing useful to do.
        let _ = self.tx.send(cmd);
    }

    /// Takes the newest frame, if one was published since the last call.
    pub fn poll_frame(&self) -> Option<Frame> {
        self.shared.latest.lock().ok()?.take()
    }

    /// Drains error messages produced by the worker (e.g. rule failures).
    pub fn take_errors(&self) -> Vec<String> {
        self.shared
            .errors
            .lock()
            .map(|mut e| std::mem::take(&mut *e))
            .unwrap_or_default()
    }

    /// Whether the worker is currently running steps (it stops itself on rule errors).
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }
}

impl Drop for SimWorker {
    fn drop(&mut self) {
        // Dropping the sender disconnects the channel, which ends the worker loop.
        let (dead, _) = channel();
        drop(std::mem::replace(&mut self.tx, dead));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct Worker {
    sim: Simulation,
    rule: Option<Arc<CompiledRule>>,
    /// Globals built by the rule's `init` and `tick`; rebuilt automatically on reset or a new rule.
    rule_state: RuleState,
    initial: Arc<Vec<u8>>,
    playing: bool,
    tps: Option<f64>,
    next_due: Instant,
    version: u64,
    shared: Arc<Shared>,
}

impl Worker {
    fn new(sim: Simulation, shared: Arc<Shared>) -> Self {
        let initial = Arc::new(sim.current().to_vec());
        Self {
            sim,
            rule: None,
            rule_state: RuleState::new(),
            initial,
            playing: false,
            tps: Some(30.0),
            next_due: Instant::now(),
            version: 0,
            shared,
        }
    }

    fn publish(&mut self, step_ms: f64) {
        self.version += 1;
        let frame = Frame {
            version: self.version,
            generation: self.sim.generation(),
            dims: self.sim.dims(),
            cells: self.sim.shared_current(),
            active: self.sim.count_active(),
            initial: Arc::clone(&self.initial),
            step_ms,
            globals: Arc::new(
                self.rule_state
                    .globals()
                    .iter()
                    .map(|(name, v)| (name.to_string(), v.to_string()))
                    .collect(),
            ),
        };
        if let Ok(mut slot) = self.shared.latest.lock() {
            // Keep the last measured step time when a non-step event overwrites a frame.
            *slot = Some(frame);
        }
    }

    fn error(&mut self, msg: String) {
        if let Ok(mut e) = self.shared.errors.lock() {
            e.push(msg);
        }
    }

    fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        self.shared.playing.store(playing, Ordering::Relaxed);
        self.next_due = Instant::now();
    }

    fn step(&mut self) {
        let Some(rule) = self.rule.clone() else {
            self.error("no rule is active; apply a script first".into());
            self.set_playing(false);
            return;
        };
        match step_simulation(&mut self.sim, &rule, &mut self.rule_state) {
            Ok(stats) => self.publish(stats.duration.as_secs_f64() * 1e3),
            Err(e) => {
                self.error(e.to_string());
                self.set_playing(false);
                self.publish(0.0);
            }
        }
    }

    /// Replaces the lattice contents and records them as the initial state.
    fn load_cells(&mut self, cells: Vec<u8>) {
        self.initial = Arc::new(cells.clone());
        if self.sim.replace_cells(cells).is_ok() {
            self.sim.set_generation(0);
        }
        self.set_playing(false);
        self.publish(0.0);
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Play(p) => self.set_playing(p),
            Command::SetTps(t) => self.tps = t.filter(|v| v.is_finite() && *v > 0.0),
            Command::Step => {
                self.set_playing(false);
                self.step();
            }
            Command::ResetToInitial => {
                if self
                    .sim
                    .replace_cells(self.initial.as_ref().clone())
                    .is_ok()
                {
                    self.sim.set_generation(0);
                }
                self.set_playing(false);
                self.publish(0.0);
            }
            Command::Seed { kind, state } => {
                let cells = seed::generate(self.sim.dims(), kind, state);
                self.load_cells(cells);
            }
            Command::SetRule(rule) => self.rule = Some(rule),
            Command::SetViewUp(up) => self.rule_state.set_view_up(up.map(f64::from)),
            Command::SetBoundary(b) => {
                self.sim.set_boundary(b);
                self.publish(0.0);
            }
            Command::Resize(dims) => match Simulation::new(dims, self.sim.boundary()) {
                Ok(sim) => {
                    self.sim = sim;
                    self.initial = Arc::new(self.sim.current().to_vec());
                    self.set_playing(false);
                    self.publish(0.0);
                }
                Err(e) => self.error(format!("cannot resize: {e}")),
            },
            Command::Load {
                dims,
                boundary,
                cells,
            } => match Simulation::from_cells(dims, boundary, cells) {
                Ok(sim) => {
                    self.initial = Arc::new(sim.current().to_vec());
                    self.sim = sim;
                    self.set_playing(false);
                    self.publish(0.0);
                }
                Err(e) => self.error(format!("cannot load: {e}")),
            },
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            let received = if !self.playing {
                rx.recv().map_err(|_| TryRecvError::Disconnected)
            } else if self.tps.is_none() {
                rx.try_recv()
            } else {
                match rx.recv_timeout(self.next_due.saturating_duration_since(Instant::now())) {
                    Ok(c) => Ok(c),
                    Err(RecvTimeoutError::Timeout) => Err(TryRecvError::Empty),
                    Err(RecvTimeoutError::Disconnected) => Err(TryRecvError::Disconnected),
                }
            };
            match received {
                Ok(cmd) => {
                    self.handle(cmd);
                    continue; // drain pending commands before stepping
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            if self.playing && Instant::now() >= self.next_due {
                self.step();
                self.next_due = match self.tps {
                    Some(tps) => {
                        Instant::now().max(self.next_due) + Duration::from_secs_f64(1.0 / tps)
                    }
                    None => Instant::now(),
                };
                // Do not accumulate unbounded debt if steps are slower than requested.
                let now = Instant::now();
                if self.next_due < now {
                    self.next_due = now;
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use ca_script::engine::compile_rule;
    use ca_script::presets;

    const D: GridDimensions = GridDimensions {
        width: 16,
        height: 16,
        depth: 1,
    };

    fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for worker");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn latest(w: &SimWorker, min_version: u64) -> Frame {
        let mut best: Option<Frame> = None;
        wait_for(|| {
            if let Some(f) = w.poll_frame() {
                best = Some(f);
            }
            best.clone().filter(|f| f.version >= min_version)
        })
    }

    fn life() -> Arc<CompiledRule> {
        Arc::new(compile_rule(presets::LIFE_2D.source).unwrap())
    }

    #[test]
    fn publishes_initial_frame_then_steps_on_demand() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        assert_eq!(latest(&w, 1).generation, 0);
        w.send(Command::SetRule(life()));
        w.send(Command::Seed {
            kind: SeedKind::Random {
                seed: 3,
                density_percent: 30.0,
            },
            state: 1,
        });
        let seeded = latest(&w, 2);
        assert!(seeded.active > 0);
        w.send(Command::Step);
        let f = wait_for(|| w.poll_frame().filter(|f| f.generation == 1));
        assert!(f.step_ms >= 0.0);
        assert!(!w.is_playing());
    }

    #[test]
    fn play_advances_and_pause_stops() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        w.send(Command::SetRule(life()));
        w.send(Command::Seed {
            kind: SeedKind::Random {
                seed: 9,
                density_percent: 40.0,
            },
            state: 1,
        });
        w.send(Command::SetTps(None));
        w.send(Command::Play(true));
        let f = wait_for(|| w.poll_frame().filter(|f| f.generation >= 20));
        assert!(f.generation >= 20);
        w.send(Command::Play(false));
        std::thread::sleep(Duration::from_millis(100));
        while w.poll_frame().is_some() {}
        let g1 = {
            std::thread::sleep(Duration::from_millis(100));
            w.poll_frame().map(|f| f.generation)
        };
        assert_eq!(g1, None, "no frames while paused");
    }

    #[test]
    fn reset_restores_seeded_state() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        w.send(Command::SetRule(life()));
        w.send(Command::Seed {
            kind: SeedKind::Random {
                seed: 5,
                density_percent: 35.0,
            },
            state: 1,
        });
        let seeded = latest(&w, 2);
        for _ in 0..5 {
            w.send(Command::Step);
        }
        let _ = wait_for(|| w.poll_frame().filter(|f| f.generation == 5));
        w.send(Command::ResetToInitial);
        let r = wait_for(|| {
            w.poll_frame()
                .filter(|f| f.generation == 0 && f.version > seeded.version)
        });
        assert_eq!(*r.cells, *seeded.cells);
    }

    #[test]
    fn reset_restarts_the_rule_globals() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        let counter = Arc::new(
            compile_rule(
                "fn init(g) { g.set(\"n\", 10); }\n\
                 fn tick(g) { g.set(\"n\", g.get(\"n\") + 1); }\n\
                 fn step(ctx) { ctx.global(\"n\") }",
            )
            .unwrap(),
        );
        w.send(Command::SetRule(counter));
        w.send(Command::Seed {
            kind: SeedKind::Point,
            state: 1,
        });
        for _ in 0..3 {
            w.send(Command::Step);
        }
        let third = wait_for(|| w.poll_frame().filter(|f| f.generation == 3));
        assert!(third.cells.iter().all(|&c| c == 13));
        w.send(Command::ResetToInitial);
        let _ = wait_for(|| w.poll_frame().filter(|f| f.generation == 0));
        w.send(Command::Step);
        let again = wait_for(|| w.poll_frame().filter(|f| f.generation == 1));
        assert!(again.cells.iter().all(|&c| c == 11), "init must run again");
    }

    #[test]
    fn rule_failure_is_reported_and_stops_playback() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        let bad =
            Arc::new(compile_rule("fn step(ctx) { if ctx.state() == 1 { loop {} } 0 }").unwrap());
        w.send(Command::SetRule(bad));
        w.send(Command::Seed {
            kind: SeedKind::Point,
            state: 1,
        });
        w.send(Command::Play(true));
        let errs = wait_for(|| Some(w.take_errors()).filter(|e| !e.is_empty()));
        assert!(errs[0].to_lowercase().contains("operations"), "{errs:?}");
        wait_for(|| (!w.is_playing()).then_some(()));
    }

    #[test]
    fn stepping_without_rule_reports_error() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        w.send(Command::Step);
        let errs = wait_for(|| Some(w.take_errors()).filter(|e| !e.is_empty()));
        assert!(errs[0].contains("no rule"));
    }

    #[test]
    fn resize_and_load_replace_the_lattice() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        let big = GridDimensions {
            width: 8,
            height: 8,
            depth: 8,
        };
        w.send(Command::Resize(big));
        assert_eq!(latest(&w, 2).dims, big);
        let mut cells = vec![0u8; 27];
        cells[13] = 7;
        let small = GridDimensions {
            width: 3,
            height: 3,
            depth: 3,
        };
        w.send(Command::Load {
            dims: small,
            boundary: BoundaryMode::Bounded { border_state: 1 },
            cells,
        });
        let f = latest(&w, 3);
        assert_eq!((f.dims, f.active), (small, 1));
        // Bad input is reported, not fatal.
        w.send(Command::Load {
            dims: small,
            boundary: BoundaryMode::Toroidal,
            cells: vec![0; 3],
        });
        let errs = wait_for(|| Some(w.take_errors()).filter(|e| !e.is_empty()));
        assert!(errs[0].contains("cannot load"));
    }

    #[test]
    fn drop_joins_the_thread_even_while_playing() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        w.send(Command::SetRule(life()));
        w.send(Command::SetTps(None));
        w.send(Command::Play(true));
        drop(w); // must not hang
    }

    /// The spec's final integration checklist, driven headlessly through the worker.
    #[test]
    fn end_to_end_workflow_from_the_spec() {
        use ca_script::engine::RuleSlot;

        let dims = GridDimensions {
            width: 40,
            height: 40,
            depth: 40,
        };
        let w = SimWorker::spawn(dims, BoundaryMode::Toroidal).unwrap();

        // Load the 3D Life preset, seed a random 40^3 cube at 15 %.
        let mut slot = RuleSlot::new();
        slot.apply(presets::LIFE_3D_5766.source).unwrap();
        w.send(Command::SetRule(slot.active().unwrap()));
        w.send(Command::Seed {
            kind: SeedKind::Random {
                seed: 1,
                density_percent: 15.0,
            },
            state: 1,
        });
        let seeded = latest(&w, 2);
        assert!((seeded.active as f64 / 64_000.0 - 0.15).abs() < 0.01);

        // Step 50 ticks.
        w.send(Command::SetTps(None));
        for _ in 0..50 {
            w.send(Command::Step);
        }
        let stepped = wait_for(|| w.poll_frame().filter(|f| f.generation == 50));

        // Remember the checkpoint to reload later.
        let checkpoint = stepped.cells.as_ref().clone();
        let rule_script = slot.active().map(|r| r.source().to_string());

        // An invalid edit reports line/column and leaves the running rule untouched.
        let err = slot.apply("fn step(ctx) {\n  let x = ;\n}").unwrap_err();
        assert_eq!(err.line, Some(2));
        assert_eq!(
            slot.active().unwrap().source(),
            presets::LIFE_3D_5766.source
        );
        w.send(Command::Step);
        let still_running = wait_for(|| w.poll_frame().filter(|f| f.generation == 51));
        assert_eq!(still_running.dims, dims);

        // Clear, then reload the checkpoint: dimensions and cells restore.
        w.send(Command::Seed {
            kind: SeedKind::Clear,
            state: 1,
        });
        assert_eq!(
            wait_for(|| w.poll_frame().filter(|f| f.generation == 0)).active,
            0
        );
        w.send(Command::Load {
            dims,
            boundary: BoundaryMode::Toroidal,
            cells: checkpoint,
        });
        let restored = wait_for(|| w.poll_frame().filter(|f| f.active > 0));
        assert_eq!(*restored.cells, *stepped.cells);
        assert_eq!(restored.dims, dims);
        assert_eq!(rule_script.as_deref(), Some(presets::LIFE_3D_5766.source));
    }

    #[test]
    fn frames_carry_the_initial_state_unchanged_by_stepping() {
        let w = SimWorker::spawn(D, BoundaryMode::Toroidal).unwrap();
        w.send(Command::SetRule(life()));
        w.send(Command::Seed {
            kind: SeedKind::Random {
                seed: 2,
                density_percent: 30.0,
            },
            state: 1,
        });
        let seeded = latest(&w, 2);
        assert_eq!(*seeded.initial, *seeded.cells);
        for _ in 0..4 {
            w.send(Command::Step);
        }
        let later = wait_for(|| w.poll_frame().filter(|f| f.generation == 4));
        assert_eq!(
            *later.initial, *seeded.cells,
            "initial state must survive stepping"
        );
        assert_ne!(*later.cells, *seeded.cells);
    }
}
