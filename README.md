# 3D Cellular Automata Workbench

Cross-platform (Linux / Windows) workbench for designing, running and rendering 2D and 3D
cellular automata. Rules are Rhai scripts; simulation runs on a background thread; rendering
is instanced wgpu with an egui interface. See `docs/requirements.md` (not tracked) for the spec.

| | |
|---|---|
| ![Rain falling from clouds onto terrain](docs/img/rain.gif) | ![Pyroclastic growth with a color gradient](docs/img/pyroclastic.gif) |

![Pyroclastic: a 3D rule with ten states and a color gradient](docs/img/pyroclastic.png)

| | |
|---|---|
| ![Rain falling from clouds onto terrain](docs/img/rain.png) | ![Crystal growth](docs/img/crystal_growth.png) |

Above: the `rain`, `pyroclastic` and `crystal_growth` samples. Regenerate the stills with
`make screenshots` and the GIFs with `make gifs` (needs `ffmpeg`; uses `--screenshot` and
`--record`, see below).

```
crates/ca-core    grid, boundaries, neighborhoods, seeding, snapshots, parallel stepping
crates/ca-script  sandboxed Rhai engine, rule API, presets
crates/ca-app     winit + wgpu + egui application
assets/presets    rule templates (.rhai)
```

## Common tasks (inside the Rust devShell)

| Command | What it does |
|---|---|
| `make run` / `make run-release` | start the workbench |
| `make ci` | fmt check, clippy (`-D warnings`), all tests |
| `make windows` | cross-compile `ca-app.exe` (MinGW) |
| `make windows-run` | build, then run the `.exe` on Windows via WSL interop |

Smoke-test flags: `--frames N`, `--play`, `--ghosts`, `--load FILE`, `--save FILE`,
`--config FILE`, `--save-config FILE`, `--screenshot FILE` (PNG of the window after
`--frames N`, default 120), `--record DIR` with `--record-every K` and `--orbit DEG`
(numbered PNG frames, optionally with an orbiting camera).

UI scale: set `CA_UI_SCALE=2` (0.5–4) to enlarge the interface when the compositor
reports no HiDPI scale (WSLg), e.g. `CA_UI_SCALE=2 make run`.

## Files

| Extension | Contains | Loading it |
|---|---|---|
| `.caconf` | the whole setup: rule script, grid size and boundary, seed options, speed, colors, camera, slice bounds, view toggles, and the initial (t = 0) state | resets the simulation to that initial state, paused |
| `.casnap` | one generation: cells, boundary, rule, palette and camera | continues from that generation |

## Writing rules

Full reference with examples: [`docs/scripting.md`](docs/scripting.md).

```rhai
fn step(ctx) {            // returns the next state, 0..=255
    let n = ctx.count_moore_nonzero();   // 26 neighbors (use *_2d_* variants on flat grids)
    if ctx.state() == 1 { if n >= 5 && n <= 7 { 1 } else { 0 } }
    else { if n == 6 { 1 } else { 0 } }
}
```

API: `state()`, `x() y() z()`, `neighbor(dx,dy,dz)`, `count_moore(s)`, `count_moore_nonzero()`,
`count_von_neumann(s)`, `count_moore_2d(s)`, `count_moore_2d_nonzero()`.
Randomness: `random()` (float in 0..1), `chance(p)` (true with probability p), `random_int(n)` (0..n).
Draws are reproducible: they depend only on the generation number, the cell and the draw index, so
Resetting replays the same run and thread timing never matters. Rules that use them skip no dead regions.
Budget: 5000 operations and 8 call levels per cell; no maps, modules, `eval` or I/O.
Ctrl+R compiles and applies; a failed edit never interrupts the running rule.
Rules that read `x()/y()/z()` disable the dead-region skip optimisation.

## Samples

`samples/*.caconf` holds ready-made models: Life variants (Gosper gun, R-pentomino, HighLife,
Day & Night, Seeds, Maze), Brian's Brain, Wireworld, a cyclic CA, a stochastic forest fire, an epidemic (SIRS), 3D rain and 3D cloud formation, 3D Life,
3D Generations rules (crystal growth, clouds, pyroclastic, amoeba) and a 3D flood.
Open one with "Load .caconf". Regenerate with
`cargo run -p ca-script --example gen_samples -- samples`.

## Hiding states

In the Discrete color mapper, untick a state's checkbox (or give its color alpha 0) to hide it:
it still simulates and counts as active, but is not drawn. This lets a rule keep hidden flags
in the cell state, as the cloud-formation sample does.
