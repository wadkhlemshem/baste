# Baste

An experimental Rust UI framework built to test one hypothesis:

> Change-tracking granularity can be chosen at runtime from measured cost.

Elm-style frameworks re-run the whole view after a change and diff the result.
Signal-based frameworks track every read and re-run only the closures that
read what changed. The first is cheap to create and expensive to update; the
second is the reverse. Baste lets the app mark candidate boundaries cheaply,
and the runtime decides from measurements which of them track their own reads
and which are simply re-run with their parent.

This is a research project. The deliverable is the measurements that confirm
or refute the hypothesis; a usable framework is a possible side effect.
`docs/background.md` has the reasoning, and `CLAUDE.md` has the brief, the
milestones and the decisions made so far.

## Status

| Milestone | State |
|---|---|
| M0: benchmark harness, recalc engine, spreadsheet on Iced as the reference | done |
| M1: minimal engine, `coarse` mode (re-run everything and diff) | done |
| M2: signals, scopes and `fine` mode (every boundary tracks its own reads) | done |
| M3: incremental layout and paint | done |
| M4 groundwork: fixed configurations between `coarse` and `fine` measured on the spreadsheet and on a second app, a dashboard | measured |
| M4: adaptive controller that splits and merges boundaries from measured cost | not built: on a workload made to favour it, a perfect controller would gain 4% over always splitting finely |
| M5: cheap creation and teardown | not started |

The engine has no adaptivity yet. What exists is a small retained-mode engine
with two fixed modes, `coarse` and `fine`, that both match an Iced app's
behaviour on a spreadsheet test app.

## The test app

A spreadsheet, because the number of cells an edit changes can be set exactly,
from one cell to the whole screen. The same recalculation engine, app model and
input scripts drive every implementation, so only the UI layer differs.

Median CPU time per frame at 3,000 rows on an Apple M1 Max, in milliseconds
(frame total minus the wait for the GPU; two passes of five runs each):

| Workload | Iced 0.14 | Baste, `coarse` | Baste, `fine` |
|---|---|---|---|
| Hover, virtualized grid | 0.24 | 0.24 | 0.14 |
| Edit with 1,000 dependents, virtualized | 2.29 | 0.88 | 0.89 |
| Scroll, virtualized | 2.25 | 0.60 | 0.41 |
| Hover, every row built (36,000 cells) | 12.7 | 9.8 | 0.14 |
| Edit with 1,000 dependents, every row built | 16.4 | 11.0 | 1.3 |
| Edit with all dependents, every row built | 173 | 42 | 48 |
| Sort, every row built | 181 | 28.0 | 4.5 |
| Switch sheet, every row built | 180 | 37 | 40 |
| Resize, every row built | 14.6 | 15.6 | 15.2 |

The two Baste modes run the same app code and share layout, text and
rendering, so the difference between those columns is the update strategy:
`fine` wins by a wide margin where little changes and loses by about a tenth
where everything does. In `fine` mode a hover costs the same 0.14 ms whether
the sheet has 300 rows or 10,000.

Iced is the reference for "is the engine competitive at all". It is not used
to attribute speedups to the architecture. Every run is stored under
`bench/results/` with its commit, machine and mode.

## Layout

| Path | What it is |
|---|---|
| `crates/core` | The engine: signals and scopes, elements, retained tree, keyed diff, event routing |
| `crates/layout` | Incremental layout, on Taffy |
| `crates/render` | wgpu renderer: quads and atlas text |
| `crates/platform` | winit window and input |
| `crates/recalc` | Spreadsheet recalculation and generated sheets with known fan-out |
| `crates/sheet-spec` | The test app's model, geometry and benchmark workloads |
| `crates/harness` | Scripted input on a virtual clock, per-stage timing, statistics |
| `apps/spreadsheet` | The test app on Baste |
| `apps/spreadsheet-iced` | The test app on Iced |
| `bench` | Benchmark runner |

## Running it

You need a recent stable Rust toolchain and a GPU that wgpu supports.

```sh
# The spreadsheet in a window, on Baste and on Iced
cargo run --release -p spreadsheet
cargo run --release -p spreadsheet-iced
# add `-- --unvirtualized` to build all 3,000 rows, `-- --fine` for fine mode

# Tests (release, because the parity tests are slow in debug)
cargo test --workspace --release

# Benchmarks: writes a result directory under bench/results/
cargo run --release -p bench -- --mode coarse     # or fine, or iced
cargo run --release -p bench -- --mode iced --grid virtualized --filter hover
```

Benchmark numbers are only meaningful from a quiet machine and a clean commit.
`cargo run --release -p bench --features tracy` streams the per-stage spans to
a running Tracy profiler.
