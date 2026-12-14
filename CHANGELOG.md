# Changelog

All notable changes to this project are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/) (before 1.0, a minor bump may break things).

## [Unreleased]

### Added

- Sample: a highway with trucks and breakdowns (`traffic_highway_complex`). Slower trucks keep
  out of the two left lanes, vehicles overtake on the left and drift back right, drivers ease
  off for slower traffic in the left lane, and now and then a vehicle breaks down and blocks its
  lane until it is fixed.

## [0.3.0] - 2026-12-13

### Added

- Samples: Rule 110 spacetime diagram, Langton's ant, a Turing machine (4-state busy beaver), an
  Abelian sandpile, the Ising model, an HPP lattice gas, a spatial prisoner's dilemma, an
  odd-even sorting network, a 2D fire, a 3D bonfire (the wind grows with height) and a 3D sand
  pile with gravity (the sand sticks, then slumps in avalanches; gusts blow the falling grains).
  Each starts with comments on what to expect and what to tweak.
- Docs: how an early exit for empty cells keeps the empty-region speedup in rules that use
  positions or random numbers.

### Changed

- The simulation hands out work in smaller chunks, so rules that are slow per cell now use all
  the CPU cores on small grids (the lattice gas and prisoner's dilemma samples are 2 to 3 times
  faster, the 3D bonfire about 8 times faster together with its early exit).

### Fixed

- The prisoner's dilemma sample ignored a cell's own score when picking the best neighbor, and
  was close to the 5000 operation limit. It now follows the Nowak and May rule and runs faster.

## [0.2.1] - 2026-12-13

### Fixed

- The cyclic spirals sample froze after a few generations; it now uses 5 states and keeps turning.
- The flood sample now conserves water: a spring feeds drops that fall, slide downhill and level out,
  instead of an endless wall of water that flooded everything up to the source's height.
- The clouds and amoeba sample descriptions now say what the rules do (they settle into a stable shape).

### Added

- Sample scripts now start with comments on what to expect and what to tweak.

## [0.2.0] - 2026-12-13

### Added

- Scripting: top-level `const` values, computed once when the rule compiles.
- Scripting: `init(g)` and `tick(g)` hooks that keep named numeric globals between generations.
  Cells read them with `ctx.global(name)`. `g` can also use `count`, `random`, `chance`,
  `random_int` and `generation`.
- Scripting: `g.view_up()` gives `tick` the direction of the top of the viewer's screen.
- Scripting: `ctx.generation()`, `ctx.random_at(dx, dy, dz)` and `ctx.distance_to(...)`.
- Samples: multi-lane highway traffic (Nagel-Schreckenberg with lane changes), grid traffic
  (Biham-Middleton-Levine) and a snow globe whose "down" follows the camera.
- Rain sample: soil moisture, absorption and downhill water flow, plus storms and a wind that
  shifts over time.
- The stats panel lists the current rule globals.
- The camera can orbit past the poles, so a model can be turned upside down.
- Bounding box edges are colored by axis: X red, Y green, Z blue.
- Translucent voxels blend correctly from every side.
- Documentation for the pull pattern, with traffic recipes.

### Changed

- Rules that read the generation or globals keep the empty-region speed-up.
- Sample tunables are now top-level constants.
- The Configuration panel moved to the top of the right sidebar.
- Samples use a top view where it suits them, such as the traffic samples.

### Removed

- Snapshot save and load (`.casnap`, `--load` and `--save`). Use `.caconf` files, which keep
  the rule, settings and initial state.

## [0.1.1] - 2026-12-12

### Added

- `SHA256SUMS` published with each release, and a note that the Windows build is unsigned.

### Changed

- Removed the preset dropdown. The editor now shows whether the current rule is applied.

## [0.1.0] - 2026-12-12

First release: Rhai rule scripts, a parallel 3D cellular automata engine, a voxel renderer, and
sample configurations.

[Unreleased]: https://github.com/edupsousa/voxel-automata/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/edupsousa/voxel-automata/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/edupsousa/voxel-automata/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/edupsousa/voxel-automata/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/edupsousa/voxel-automata/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/edupsousa/voxel-automata/releases/tag/v0.1.0
