# Rule scripting reference

Rules are written in [Rhai](https://rhai.rs), a small Rust-like scripting language. A rule is a
function named `step` that receives one cell and returns that cell's **next state**. The engine
calls it once per cell, every generation, always reading the *previous* generation, so the order
in which cells are visited never matters.

```rhai
fn step(ctx) {
    ctx.state()      // a rule that changes nothing
}
```

Press **Ctrl+R** in the editor to compile and apply the script. If it has an error, the editor shows
the message with its line and column, and the previous working rule keeps running.

## Contents

- [The rule function](#the-rule-function)
- [Cells and states](#cells-and-states)
- [Reading the cell and its neighbors](#reading-the-cell-and-its-neighbors)
- [Randomness](#randomness)
- [Boundaries](#boundaries)
- [The language in five minutes](#the-language-in-five-minutes)
- [Limits](#limits)
- [Performance notes](#performance-notes)
- [Recipes](#recipes)
- [Troubleshooting](#troubleshooting)

Every ` ```rhai ` block in this file is compiled by the test suite, so the examples stay valid.

## The rule function

```text
fn step(ctx) -> int
```

| Part | Meaning |
|---|---|
| `ctx` | A handle to the cell being computed. All the methods below are called on it. |
| return value | The cell's state in the next generation. Any integer: values are clamped to `0..=255`. |

The script must define exactly one function named `step` with one parameter. You may define
helper functions too (see [functions](#the-language-in-five-minutes)).

## Cells and states

Each cell holds one state, an integer from `0` to `255`.

- State **`0` is "dead" or empty**. Dead cells are not drawn, and `*_nonzero` counters treat every
  other state as alive.
- States `1..=255` are free for you to give meaning to. Many rules use `1` for alive and
  `2, 3, …` for "dying" or other stages.
- A state can also pack several flags into its bits, see [bit flags](#bit-flags).

The color mapper decides how each state is drawn and can hide states (untick one in the Discrete
palette). A hidden state is still simulated, it is only not drawn.

## Reading the cell and its neighbors

All methods are called on `ctx`.

### Cell

| Method | Returns | Description |
|---|---|---|
| `ctx.state()` | int | The cell's current state. |
| `ctx.x()` `ctx.y()` `ctx.z()` | int | The cell's coordinates, from 0. **Y is up.** Using these turns off the [empty-region skip](#performance-notes). |
| `ctx.generation()` | int | The step number, from 0. Handy for rules that alternate phases (`ctx.generation() % 2`). |
| `ctx.global(name)` | int or float | The value of a [global](#globals-init-and-tick) set by `init` or `tick`. An unknown name is an error. |
| `ctx.neighbor(dx, dy, dz)` | int | State of the cell at offset `(dx, dy, dz)`. Offsets may be any size; out-of-range cells follow the [boundary mode](#boundaries). Reading further than 1 cell away turns off the [empty-region skip](#performance-notes). |
| `ctx.distance_to(dx, dy, dz, max)` | int | Walks from the cell in direction `(dx, dy, dz)` and returns the number of steps (`1..=max`) to the first non-zero cell, or `max + 1` if there is none. Free cells ahead = result - 1. |
| `ctx.distance_to(ox, oy, oz, dx, dy, dz, max)` | int | The same walk, started at offset `(ox, oy, oz)`, for example along a neighboring lane. |

```rhai
// Falling sand: a grain moves down when the cell below is empty.
fn step(ctx) {
    let s = ctx.state();
    if s == 1 {
        if ctx.neighbor(0, -1, 0) == 0 { 0 } else { 1 }     // leave if it can fall
    } else {
        if ctx.neighbor(0, 1, 0) == 1 { 1 } else { s }      // receive a grain from above
    }
}
```

### Counting neighbors

The counters are fast native code, so prefer them to looping over `neighbor` calls.

| Method | Neighborhood | Counts |
|---|---|---|
| `ctx.count_moore(s)` | the 26 cells of the surrounding 3×3×3 cube | neighbors whose state equals `s` |
| `ctx.count_moore_nonzero()` | same 26 cells | neighbors with any non-zero state |
| `ctx.count_von_neumann(s)` | the 6 face neighbors (±x, ±y, ±z) | neighbors whose state equals `s` |
| `ctx.count_moore_2d(s)` | the 8 neighbors in the same `z` layer | neighbors whose state equals `s` |
| `ctx.count_moore_2d_nonzero()` | same 8 cells | neighbors with any non-zero state |

A state `s` outside `0..=255` matches nothing, so the count is `0`.

> **Use the `_2d` counters on flat grids (depth 1).** On a toroidal lattice of depth 1 the 3D
> neighborhood wraps onto the same layer and counts every in-plane neighbor three times.

```rhai
// Conway's Life on a flat grid: B3/S23
fn step(ctx) {
    let n = ctx.count_moore_2d_nonzero();
    if ctx.state() == 1 {
        if n == 2 || n == 3 { 1 } else { 0 }
    } else {
        if n == 3 { 1 } else { 0 }
    }
}
```

```rhai
// 3D Life 5766: survive with 5..7 neighbors, birth with 6.
fn step(ctx) {
    let n = ctx.count_moore_nonzero();
    if ctx.state() == 1 {
        if n >= 5 && n <= 7 { 1 } else { 0 }
    } else {
        if n == 6 { 1 } else { 0 }
    }
}
```

## Randomness

| Method | Returns | Description |
|---|---|---|
| `ctx.random()` | float | Uniform in `[0, 1)`. |
| `ctx.chance(p)` | bool | `true` with probability `p` (a float; `0.0` never, `1.0` always). |
| `ctx.random_int(n)` | int | Uniform in `0..n`. Returns `0` when `n <= 0`. |
| `ctx.random_at(dx, dy, dz)` | float | Uniform in `[0, 1)` that belongs to the cell at that offset, not to the caller. Every cell that asks about the same target in the same generation gets the same number, so a source and the cell it moves into can agree on a random choice without a handshake. `ctx.random_at(0, 0, 0)` is the cell's own value. Outside a bounded grid it returns `1.0`. |

Randomness is **reproducible**. Each draw depends only on the generation number, the cell's
position and how many draws that cell has already made this step. So Reset replays exactly the
same run, and thread timing never changes a result. Two cells never share a `random()` stream, and every
generation gets a fresh one. When two cells must agree on one random outcome, for example a
car and the cell it moves into, both call `random_at` on the same target instead.

```rhai
// Forest fire: 0 empty, 1 tree, 2 burning.
const GROWTH = 0.01;        // chance an empty cell grows a tree
const LIGHTNING = 0.00005;  // chance a tree is struck

fn step(ctx) {
    let s = ctx.state();
    if s == 2 { 0 }
    else if s == 1 {
        if ctx.count_moore_2d(2) > 0 || ctx.chance(LIGHTNING) { 2 } else { 1 }
    }
    else if ctx.chance(GROWTH) { 1 } else { 0 }
}
```

```rhai
// A noisy rule: each cell picks one of three states at random each generation.
fn step(ctx) {
    ctx.random_int(3)
}
```

## Boundaries

What a neighbor lookup returns outside the lattice depends on the boundary mode, chosen in the
left panel and stored in `.caconf` files.

| Mode | Behavior |
|---|---|
| **Toroidal** | Coordinates wrap around, so opposite faces touch. |
| **Bounded** | Outside cells read as a fixed *border state* (default `0`). |

The rule itself never has to handle the edge: `neighbor` and the counters do it for you.

## The language in five minutes

Rhai syntax is close to Rust or JavaScript. The parts you need:

```rhai
fn describe(n) {                       // helper functions take values and return the last expression
    if n > 3 { 1 } else { 0 }
}

fn step(ctx) {
    let n = ctx.count_moore_nonzero(); // variables: let
    let alive = ctx.state() != 0;      // comparison: == != < <= > >=
    let a = n > 2 && alive;            // logic: && || !
    let total = 0;
    for i in 0..3 {                    // loops: for / while / loop, with break and continue
        total += i;                    // 0..3 is 0,1,2 and 0..=3 is 0,1,2,3
    }
    if a { return 1; }                 // early return
    describe(n) + total - total        // the last expression (no semicolon) is the result
}
```

- `if`/`else` is an **expression**: `let x = if c { 1 } else { 2 };`.
- Integers are 64-bit and floats are 64-bit. Mixing them needs a conversion: `n.to_float()`,
  `x.to_int()`.
- Operators: `+ - * / %`, `**` (power), bitwise `& | ^ << >>`, and compound forms such as `+=`.
- Arrays exist (`[1, 2, 3]`, `a[i]`, `a.len()`), strings too, but rarely help in a rule.
- Comments: `// line` and `/* block */`.

### Constants

A `const` at the top level of the script, outside any function, is visible by name in `step` and
in every helper. Use it for tunable numbers and lookup tables, so they sit at the top of the file.

```rhai
// Tunables and state names up front.
const GROWTH = 0.01;        // chance an empty cell grows a tree
const LIGHTNING = 0.00005;  // chance a tree is struck
const BURNING = 2;          // state of a burning tree

fn step(ctx) {
    let s = ctx.state();
    if s == BURNING { 0 }
    else if s == 1 {
        if ctx.count_moore_2d(BURNING) > 0 || ctx.chance(LIGHTNING) { BURNING } else { 1 }
    }
    else if ctx.chance(GROWTH) { 1 } else { 0 }
}
```

- A constant's value may be any expression, including loops and calls to your own helper
  functions. It is worked out **once**, when the script is compiled, so it cannot use `ctx`
  or anything else that depends on a cell.
- Constants are read-only, and a local variable or parameter with the same name hides them.
- Only `const` is shared. A top-level `let` is scratch space for working out constants and is
  not visible inside functions.
- The same 5000-operation budget applies to the top-level statements as a whole.
- Arrays work as lookup tables (`const COST = [1, 2, 4];`), but reading one copies it, so keep
  them small.

### Globals: init and tick

Cells cannot write to shared data while they run, because they run in parallel. Values that
change **between generations**, such as a wind direction or a storm's strength, are called
globals. A script sets them in two optional functions and every cell reads them.

```rhai
// Rain whose strength rises and falls in storms, with a wind that shifts now and then.
// 0 air, 1 cloud, 2 raindrop.
const STORM_PERIOD = 200;

fn init(g) {
    g.set("rain", 0.001);
    g.set("wind", 0);
}

fn tick(g) {
    let phase = (g.generation() % STORM_PERIOD).to_float() / STORM_PERIOD.to_float();
    g.set("rain", 0.002 + 0.03 * sin(phase * 3.14159).abs());
    if g.generation() % 120 == 0 { g.set("wind", g.random_int(3) - 1); }   // -1, 0 or +1
}

fn step(ctx) {
    let wind = ctx.global("wind");
    let s = ctx.state();
    if s == 0 {
        if ctx.neighbor(-wind, 1, 0) == 2 { return 2; }                    // a drop drifts in
        if ctx.neighbor(0, 1, 0) == 1 && ctx.chance(ctx.global("rain")) { return 2; }
        return 0;
    }
    if s == 2 && ctx.neighbor(0, -1, 0) == 0 { 0 } else { s }
}
```

| Function | When it runs |
|---|---|
| `fn init(g)` | Once when the rule starts, and again after Reset, Seed, Clear, loading a configuration or applying a new rule. |
| `fn tick(g)` | Once per generation, **before** the cells step, on a single thread. |

`g` has these methods:

| Method | Returns | Description |
|---|---|---|
| `g.set(name, value)` | | Stores an int or a float under `name`. |
| `g.get(name)` | int or float | Reads a global; an unknown name is an error. |
| `g.generation()` | int | The generation about to be computed, from 0. |
| `g.count(state)` | int | How many cells in the whole grid hold `state`. Use it for feedback, such as "stop raining once enough water has collected". |
| `g.view_up()` | array of 3 floats | Which way points to the top of the viewer's screen, as a unit vector in grid axes `[x, y, z]`. A rule can use it to make "down" follow the camera, as in the snow globe sample. It is `[0.0, 1.0, 0.0]` when nobody is watching, such as in tests. Only `tick` can read it. |
| `g.random()` `g.chance(p)` `g.random_int(n)` | | The same as the [cell versions](#randomness), reproducible from the generation number. |

- `g.view_up()` makes a run depend on the viewer: the same seed gives a different result if you
  move the camera. Orbiting up or down tilts the vector away from `+Y`, all the way to `-Y` when the
  scene is upside down. The camera cannot roll sideways.
- The cells see the values `tick` left, all at once. `ctx.global(name)` cannot set anything.
- Globals are numbers only, at most 32 of them, with names up to 64 bytes long.
- `init` and `tick` have the same 5000-operation budget as a cell, and can use constants and
  helper functions. They cannot use `ctx`.
- An error in `init` or `tick` stops the simulation, like an error in `step`, and the message
  starts with `init failed:` or `tick failed:`.

### Bit flags

A state can hold several yes/no flags, one per bit. Test with `&`, set by adding the bit value.

```rhai
// Bits: 1 = humid, 2 = active, 4 = cloud. States 0..7 hold any combination.
fn step(ctx) {
    let s = ctx.state();
    let humid = (s & 1) != 0;
    let cloud = (s & 4) != 0;
    let next = 0;
    if humid { next += 1; }
    if cloud && !ctx.chance(0.05) { next += 4; }
    next
}
```

Hide the flag-only states in the palette (see the cloud-formation sample) so only the ones you
want to see are drawn.

### Things that differ from what you may expect

- **Functions cannot see top-level `let` variables.** Use a top-level [`const`](#constants)
  instead, or put the number inside `step`, or pass it as an argument.
- **No maps** (`#{ ... }`), **no `eval`**, **no `import`**, no printing and no file access.
- Top-level statements run once, when the script is compiled, with no access to `ctx`. Only the
  `const`s they define stay visible to your functions; everything else they do is discarded.
- An `if` used as the last expression needs both branches, or the result is `()` (nothing),
  which counts as an error. Return a value on every path.

## Limits

Scripts run in a sandbox so a mistake cannot freeze the app.

| Limit | Value | When exceeded |
|---|---|---|
| Operations per cell, per generation | 5000 | the step fails |
| Nested function calls | 8 | the step fails |
| String length | 128 | error |
| Array length | 64 | error |
| Globals | 32 values, names up to 64 bytes | `init` or `tick` fails |
| Expression nesting | 32 inside a function | compile error "exceeds maximum complexity" |

A runtime failure stops the simulation and names the cell, for example
`rule failed at cell (3, 4, 5): ...`. The grid is left exactly as it was before the failing step.

If you hit "maximum complexity", split a long `||` chain, a deeply nested `if`, or a big
arithmetic expression into several statements or small helper functions.

## Performance notes

- **Empty-region skip.** If the rule returns `0` for a cell with state `0` and no live
  neighbors, the engine skips empty regions entirely, which makes sparse patterns much faster.
  This is detected automatically when the script is compiled. It is switched off when the rule
  reads `x()`, `y()` or `z()`, looks more than 1 cell away (`neighbor` with a larger offset, or
  `distance_to` with `max` above 1), or uses any [random function](#randomness), because then an
  empty cell's result is no longer predictable. A rule that reads `generation()` or a
  [global](#globals-init-and-tick) keeps the skip: the engine repeats the check with each
  generation's values, so a rule that wakes up empty cells later still works.
- **Keep the skip with an early exit.** The check runs the rule once on an empty cell and
  records only what that run actually touched. So if a rule that needs `x()`, `y()` or random
  numbers starts with an early exit for the empty case, such as
  `if ctx.state() == 0 && ctx.count_moore_nonzero() == 0 { return 0; }`, the skip stays on.
  Only do this when it is true: nothing may appear out of nothing. The 3D bonfire sample went
  from about 160 ms to about 20 ms per step this way.
- Prefer the counters (`count_*`) over many `neighbor` calls: they are native and take a fast
  path for interior cells.
- Each operation counts toward the 5000 budget, so tight loops over big ranges are
  expensive and may hit the limit.

## Recipes

### Generations rules (S/B/states)

Many 3D rules are written `S/B/N`: survive counts, birth counts and number of states. State 1 is
alive, states `2..N-1` count down to death, and only state 1 counts as a neighbor.

```rhai
// "Amoeba" S9-26 / B5-7,12-13,15 / 5 states, Moore neighborhood.
fn in_set(n, lo, hi) { n >= lo && n <= hi }

fn step(ctx) {
    let s = ctx.state();
    let n = ctx.count_moore(1);
    if s == 0 {
        if in_set(n, 5, 7) || in_set(n, 12, 13) || n == 15 { 1 } else { 0 }
    } else if s == 1 {
        if in_set(n, 9, 26) { 1 } else { 2 }
    } else if s + 1 < 5 { s + 1 } else { 0 }
}
```

### Brian's Brain (3 states)

```rhai
// 0 off, 1 on, 2 dying. An off cell with exactly two 'on' neighbors turns on.
fn step(ctx) {
    let s = ctx.state();
    if s == 1 { 2 }
    else if s == 2 { 0 }
    else if ctx.count_moore_2d(1) == 2 { 1 } else { 0 }
}
```

### Epidemic (stochastic, 2D)

```rhai
// 1 susceptible, 2 infected, 3 recovered and immune. Immunity fades over time.
const INFECT = 0.18;
const RECOVER = 0.2;
const FADE = 0.04;

fn step(ctx) {
    let s = ctx.state();
    if s == 1 {
        let n = ctx.count_moore_2d(2);
        let i = 0;
        while i < n {
            if ctx.chance(INFECT) { return 2; }
            i += 1;
        }
        1
    }
    else if s == 2 { if ctx.chance(RECOVER) { 3 } else { 2 } }
    else if s == 3 { if ctx.chance(FADE) { 1 } else { 3 } }
    else { 0 }
}
```

### Gravity and rain (3D, Y is up)

```rhai
// 0 air, 1 cloud, 2 raindrop, 3 ground, 4 water. Drops spawn under clouds, fall, and pool.
fn step(ctx) {
    let s = ctx.state();
    if s == 0 {
        let above = ctx.neighbor(0, 1, 0);
        if above == 2 { 2 } else if above == 1 && ctx.chance(0.004) { 2 } else { 0 }
    }
    else if s == 2 {
        let below = ctx.neighbor(0, -1, 0);
        if below == 0 { 0 } else if below == 3 || below == 4 { 4 } else { 2 }
    }
    else { s }
}
```

### Moving things: the pull pattern

A cell can only rewrite itself, so a thing cannot "move". Instead, the cell it leaves and the
cell it arrives at both look at the same cells and reach the same answer: the source turns
empty, and the target pulls the thing in. The recipes below follow this pattern. If things
vanish or duplicate, the two sides are checking different cells or using different random
numbers (use `random_at` for the latter).

### Alternating phases (1D/2D, wraps)

```rhai
// Biham-Middleton-Levine traffic. 1 red car (drives +x), 2 blue car (drives +z).
// Red cars move on even generations and blue cars on odd ones.
fn step(ctx) {
    let s = ctx.state();
    if ctx.generation() % 2 == 0 {
        if s == 0 { return if ctx.neighbor(-1, 0, 0) == 1 { 1 } else { 0 }; }
        if s == 1 { return if ctx.neighbor(1, 0, 0) == 0 { 0 } else { 1 }; }
    } else {
        if s == 0 { return if ctx.neighbor(0, 0, -1) == 2 { 2 } else { 0 }; }
        if s == 2 { return if ctx.neighbor(0, 0, 1) == 0 { 0 } else { 2 }; }
    }
    s
}
```

### Traffic on a ring road (1D, wraps in x)

```rhai
// Nagel-Schreckenberg. 0 empty, 1..6 car going 0..5 cells per step (state = speed + 1).
// A car speeds up, brakes for the car ahead and sometimes dawdles. The empty cell it lands
// on works out the same result from the nearest car behind it.
fn speed_after(s, gap) {
    let a = if s < 5 { s } else { 5 };
    if a > gap { gap } else { a }
}

const DAWDLE = 0.25;

fn step(ctx) {
    let s = ctx.state();
    if s == 0 {
        let k = ctx.distance_to(-1, 0, 0, 5);          // distance to the car behind
        if k > 5 { return 0; }
        let gap = k + ctx.distance_to(1, 0, 0, 5) - 1; // free cells ahead of that car
        let a = speed_after(ctx.neighbor(-k, 0, 0), gap);
        if a > 0 && ctx.random_at(-k, 0, 0) < DAWDLE { a -= 1; }
        return if a == k { 1 + a } else { 0 };
    }
    let a = speed_after(s, ctx.distance_to(1, 0, 0, 5) - 1);
    if a > 0 && ctx.random_at(0, 0, 0) < DAWDLE { a -= 1; }
    if a == 0 { 1 } else { 0 }
}
```

### Growing from a single cell

Seed with **Point**, then use a rule where a cell is born when it has a live face neighbor:

```rhai
fn step(ctx) {
    if ctx.state() == 1 { 1 }
    else if ctx.count_von_neumann(1) > 0 { 1 }
    else { 0 }
}
```

### Position-dependent rules

`x()`, `y()` and `z()` let a rule treat regions differently, at the cost of the empty-region skip.

```rhai
// Cells below y = 10 are frozen rock (state 9); everything else is a coin flip.
fn step(ctx) {
    if ctx.y() < 10 { 9 } else if ctx.chance(0.5) { 1 } else { 0 }
}
```

More complete models live in `samples/` (the highway adds lane changes to the ring road above), generated from `crates/ca-script/src/samples.rs`.

## Troubleshooting

| Message | Cause and fix |
|---|---|
| `script must define fn step(ctx)` | The function is missing, misspelled, or takes a different number of parameters. |
| `unknown global "NAME"` | `ctx.global` or `g.get` asked for a name that `init` or `tick` never set. |
| `Variable not found: NAME` | A function cannot see a top-level `let`. Declare it as a top-level `const`, or make it a `let` inside the function. |
| `Function not found: ...` | A misspelled method, or a wrong argument type, such as passing a float to `count_moore`. |
| `Expression exceeds maximum complexity` | Break the expression into statements or helper functions. |
| `Too many operations` | The 5000-operation budget ran out. Use the counters instead of long loops. |
| Result is `()` / a type error | A branch returns nothing. Make sure every path ends in an integer. |
| Nothing is drawn | Everything is dead, or the states you use are hidden in the palette. |
| Things vanish or duplicate when they move | The cell they leave and the cell they enter must check the same cells and use the same random number: see [the pull pattern](#moving-things-the-pull-pattern) and `random_at`. |
| A flat grid behaves oddly on a torus | Use the `_2d` counters when depth is 1. |
