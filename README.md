# 3D Cellular Automata Workbench

Design, run and watch 2D and 3D cellular automata. You write the rule as a small
[Rhai](https://rhai.rs) script, and the workbench simulates it in parallel and draws every
live cell as a voxel. It runs on Linux and Windows.

| Rain (3D, random) | Pyroclastic growth (3D, color gradient) |
|---|---|
| ![Rain falling from clouds onto terrain](docs/img/rain.gif) | ![Pyroclastic growth](docs/img/pyroclastic.gif) |

## Features

- **Rules are scripts.** Edit the rule in the app and press Ctrl+R. A script with an error never
  stops the rule that is running.
- **Fast.** The simulation runs on its own threads (Rayon) and skips empty regions. Rendering is
  instanced wgpu, so large grids stay smooth.
- **2D and 3D.** Toroidal or bounded edges, with an optional "ghost" layer that shows the wrap-around.
- **Random numbers that replay.** `random()` and `chance(p)` give the same run every time you reset.
- **Color mapping.** Give each state its own color, use a gradient, or hide states you do not want to see.
- **Slice isolation** cuts the grid on any axis to see inside it.
- **Save everything.** `.caconf` stores a full setup: rule, grid, seed, colors, camera and the initial state.
- **36 ready-made samples**: Game of Life and relatives, Wireworld, Langton's ant, a Turing machine, a sandpile, forest fire, epidemic, rain, clouds and more.

![The workbench: grid, seed and slice controls on the left, the 3D view in the middle, the rule editor below, and color and file controls on the right](docs/img/rain.png)

## Download

Get the latest build from the [Releases page](https://github.com/edupsousa/voxel-automata/releases).
Each archive holds the app, the samples, the README and the license.

- **Windows:** unzip and run `voxel-automata.exe`. The app is not code-signed, so Windows
  SmartScreen may show "Windows protected your PC" or "Unknown publisher". Click **More info**,
  then **Run anyway**. To check the file first, compare its hash with `SHA256SUMS`.
- **Linux:** `tar xzf` the archive and run `./voxel-automata`. You need a Vulkan driver
  (or Mesa's software one) and Wayland or X11 on the system.

Every release has a `SHA256SUMS` file. To verify a download, run `sha256sum -c --ignore-missing SHA256SUMS`
on Linux, or `Get-FileHash <file>` in PowerShell and compare the value.

## Quick start

**With Nix (recommended).** The repo has a `flake.nix` with the pinned nightly Rust toolchain,
the graphics libraries, `cargo-nextest`, `ffmpeg` and the Windows cross-compiler. Run
`nix develop`, or run `direnv allow` once and the shell loads when you enter the folder.

**Without Nix.** Install a recent nightly Rust and, on Linux, the development packages for
Wayland or X11, `libxkbcommon`, Vulkan and EGL/GL. `cargo-nextest` is needed for `make test`.

```sh
make run-release                                                       # start the workbench
cargo run --release -p ca-app -- --config samples/rain.caconf --play   # open a sample and play
```

Then:

1. Load a sample with **Load .caconf** (see Samples below), or edit the rule in the script editor and press Ctrl+R.
2. Press **Seed grid** to fill the grid, then **Play** (or press Space).
3. Drag with the left mouse button to orbit, the right button to pan, and use the wheel to zoom.

| Key | Action |
|---|---|
| Space | play / pause |
| N | one step |
| R | reset to the initial state |
| 1 2 3 4 | isometric, front (XY), top (XZ), side (ZY) view |
| F | frame the whole grid |
| Ctrl+R | compile and apply the rule |

On WSL with a high-resolution screen the interface can look tiny. Set `CA_UI_SCALE=2` (any
value from 0.5 to 4), for example `CA_UI_SCALE=2 make run`.

## Writing a rule

A rule is one function. It gets a cell and returns that cell's state in the next generation
(0 to 255, where 0 means empty).

```rhai
// 3D Life "5766": a cell survives with 5-7 neighbors, and is born with exactly 6.
fn step(ctx) {
    let n = ctx.count_moore_nonzero();     // the 26 neighbors in 3D
    if ctx.state() == 1 { if n >= 5 && n <= 7 { 1 } else { 0 } }
    else { if n == 6 { 1 } else { 0 } }
}
```

| You want | Use |
|---|---|
| this cell's state, position, the step number, or a global | `state()`, `x()`, `y()`, `z()`, `generation()`, `global(name)` |
| one neighbor, or the distance to the next occupied cell | `neighbor(dx, dy, dz)`, `distance_to(dx, dy, dz, max)` |
| neighbors with state `s`, or any non-zero | `count_moore(s)`, `count_moore_nonzero()` (26 in 3D) |
| the six face neighbors | `count_von_neumann(s)` |
| flat (2D) grids | `count_moore_2d(s)`, `count_moore_2d_nonzero()` (8 neighbors) |
| randomness | `random()`, `chance(p)`, `random_int(n)`, `random_at(dx,dy,dz)` |

The full reference, with examples and recipes, is in **[docs/scripting.md](docs/scripting.md)**.

Rules run in a sandbox: 5000 operations per cell, no file access, no `eval`.

## Samples

The `samples/` folder holds ready-made `.caconf` files. Open one with **Load .caconf**, or start
the app with `--config`.

![Crystal growth in 3D](docs/img/crystal_growth.png)

![Brian's Brain in 2D](docs/img/brians_brain.png)

| Kind | Samples |
|---|---|
| Life and relatives (2D) | Gosper glider gun, R-pentomino, random soup, HighLife, Day & Night, Seeds, Maze |
| Other 2D models | Brian's Brain, Wireworld, cyclic spirals, forest fire, epidemic (SIRS) |
| Computation and games | Rule 110 spacetime diagram, Langton's ant, Turing machine (busy beaver), odd-even sorting, spatial prisoner's dilemma |
| Physics | Abelian sandpile, sand pile with gravity (3D), Ising model, HPP lattice gas, fire (2D), bonfire (3D) |
| 3D Life | rules 5766 and 4555 |
| 3D Generations | crystal growth, clouds, pyroclastic, amoeba |
| 3D natural models | rain, cloud formation, flood, snow globe (tilts with the camera) |
| Traffic | multi-lane highway (Nagel-Schreckenberg), highway with trucks and breakdowns, grid traffic (Biham-Middleton-Levine) |

The samples are generated from code. To rebuild them, run
`cargo run -p ca-script --example gen_samples -- samples`.

### Hiding states

In the **Discrete** color mapper, untick a state to hide it (or set its color alpha to 0). A hidden
state still runs and still counts as active. It is only not drawn. The cloud sample uses this to keep
hidden flags inside the cell state.

## Files

| File | Holds | When you load it |
|---|---|---|
| `.caconf` | the whole setup: rule, grid size, edges, seed, speed, colors, camera, slice bounds, view options and the initial state | the simulation resets to that initial state and waits, paused |

The window title shows the name of the loaded `.caconf`.

## Command-line options

| Option | Effect |
|---|---|
| `--config FILE` | load a `.caconf` at start |
| `--play` | start playing |
| `--ghosts` | show the ghost layer |
| `--frames N` | draw N frames, print a summary line, then exit |
| `--save-config FILE` | write a `.caconf` when `--frames` ends |
| `--screenshot FILE` | save a PNG of the window when `--frames` ends (default 120 frames) |
| `--record DIR` | save numbered PNG frames into `DIR` while running `--frames N` |
| `--record-every K`, `--orbit DEG` | capture every Kth frame (default 3) and turn the camera `DEG` degrees after each one |

## Development

Run these inside the dev shell (`nix develop`).

| Command | What it does |
|---|---|
| `make run` / `make run-release` | start the workbench |
| `make ci` | format check, clippy with warnings as errors, all tests |
| `make windows` | cross-compile `ca-app.exe` (MinGW) |
| `make windows-run` | build, then run the `.exe` on Windows through WSL |
| `make screenshots` | rebuild the still images in `docs/img` |
| `make gifs` | rebuild the animations in `docs/img` (needs `ffmpeg`) |
| `make help` | list every target |

The code is split into three crates:

```
crates/ca-core    grid, boundaries, neighborhoods, seeding, `.caconf` files, parallel stepping
crates/ca-script  sandboxed Rhai engine, rule API, presets, samples
crates/ca-app     window, renderer and UI (winit + wgpu + egui)
assets/presets    example rule scripts (.rhai)
```

On WSL the native Linux build runs on the CPU renderer (llvmpipe) and can be slow.
`make windows-run` runs the Windows build on your GPU.

## License

[MIT](LICENSE).
