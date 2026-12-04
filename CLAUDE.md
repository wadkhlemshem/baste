# Baste: adaptive UI framework

This file is the project brief and the working rules. Background on why the
project exists, including the cost model the architecture rests on, is in
`docs/background.md` (referred to below as the Appendix).

## 1. Goal

Build an experimental Rust UI framework that tests one hypothesis:

**Change-tracking granularity can be chosen at runtime from measured cost.** Small scopes are re-run whole and diffed (as Iced does). Tracked reads exist only at scope boundaries. The runtime splits or merges scopes based on what it measures. On a mixed workload, this should match or beat both pure re-run-and-diff (Elm/Iced style) and pure fine-grained signals (run-once style).

This is a research project first. A usable framework is a possible outcome, not the goal. The deliverable is the measurements that confirm or refute the hypothesis.

## 2. Guiding principle: measure, don't guess

- **The cost model (Appendix §7) fixes the architecture. Measurement sets the parameters.** Run-once vs re-run, and whether writes go through `Signal<T>`, are decided up front because they determine what can be measured later. Boundary placement, thresholds and split/merge rules come from measurement.
- No optimisation goes in without a benchmark showing it's needed. No performance claim goes in a commit message or doc without harness numbers behind it.
- Every comparison holds everything constant except the variable under test.

## 3. Architecture decisions (fixed up front)

1. **State.** Tracked values live behind `Signal<T>`: `Copy` generational handles into an arena. A write compares with `PartialEq` and does nothing on an equal value, so no-op writes cost nothing.
2. **Scopes are the unit of re-run.** A scope owns a view function. While it runs, every signal read registers on the current scope (an observer stack). When any of those signals changes, the scope re-runs its view function and diffs the resulting small typed element tree against the previous one. Keyed children are mandatory for lists.
3. **Boundaries are declared by the user and activated by the runtime.** The user marks *candidate* boundaries cheaply (e.g. `scope(|cx| ...)` or components). The runtime decides which are active:
   - **Merged** (inactive): the child is re-run as part of its parent's view, Elm-style.
   - **Split** (active): the child has its own subscriptions and re-runs independently.

   A runtime can't split arbitrary user code, so declared candidates are what make adaptivity possible.
4. **Granularity controller.** Per-scope statistics: re-run cost (build + diff), update rate, subtree size, lifetime, and creation/teardown cost. A scope is split when its re-run cost × update rate is high relative to its own changed content. It is merged when churn (create/destroy rate) is high or the subtree is small. Rules:
   - Decisions use several samples, never a single frame.
   - Split and merge thresholds are separated (hysteresis), so a scope can't oscillate.
   - Every decision is logged as a `tracing` event with the inputs and the reason. Adaptivity must be debuggable.
5. **Incremental layout and paint, independent of build.** A retained layout tree with dirty flags and relayout boundaries; only nodes whose inputs changed are marked dirty (Taffy with per-node caching, or a custom flex subset if Taffy's invalidation turns out too coarse; measure first). Retained paint/display lists per repaint boundary. The benchmark posts show precise tracking is wasted if layout walks the whole tree.
6. **Renderer stays deliberately simple.** wgpu, instanced quads (rounded rects, borders), a glyph atlas for text (cosmic-text or parley + swash: pick one, then measure). The renderer is not the experiment.
7. **Platform.** winit, Linux first.
8. **Three engine modes behind one switch:**
   - `coarse`: one root scope, every candidate merged. Pure re-run and diff. **This is the internal control baseline.**
   - `fine`: every candidate split. Approximates pure signals.
   - `adaptive`: the controller decides.

   The same app code runs in all three modes, so differences come only from the update strategy.

## 4. Measurement plan

- **Per-stage timing** with `tracing` spans: input → state update, build (re-run + diff), layout, paint, GPU submit, GPU complete (wgpu timestamp queries). Export to Tracy for interactive work, and to CSV for benchmark runs.
- **End-to-end latency:** from input event timestamp to the presented frame that reflects it.
- **Headless runner:** the same renderer, a fixed virtual clock and scripted input, so runs are deterministic and reproducible in CI.
- **Metrics per workload:** p50/p95/p99 latency, missed frames at 60 Hz (16.7 ms) and 144 Hz (6.9 ms), memory per element, creation and teardown time.
- **Deadlines:** continuous interactions must fit one frame; discrete transitions should stay under ~100 ms.
- **Baselines:**
  - Internal control: the `coarse` mode (same layout, text and renderer).
  - Internal comparison: the `fine` mode.
  - External reference: the same spreadsheet app on Iced, and ideally egui, run through the same harness. This tells us whether the engine is competitive at all; it is not used to attribute speedups to the architecture.
- Results are stored in `bench/results/` with commit hash, machine description and mode, so every run can be compared with earlier ones.

## 5. Test app: spreadsheet

The spreadsheet lets the number of changed cells per edit be set precisely, sweeping from one element to nearly the whole screen.

- **Shared recalc engine in plain Rust,** with no framework reactivity. It takes edits and emits the set of changed cells. Every version of the app (all three modes, Iced, egui) uses the same engine, so only the UI layer varies.
- **Generated sheets with known fan-out,** so changed-cells-per-edit is a parameter, not an accident of the test data.
- **Grid both virtualized (realistic) and unvirtualized at 3,000 rows** (stress case, comparable with the Zortax benchmark numbers in the Appendix).

| Workload | What it tests | Expected winner |
|---|---|---|
| Hover across the grid | Tiny change, every frame | Fine-grained |
| Edit a cell with 0 / 10 / 1,000 / all dependents | Sweep from small to whole-screen change | Crossover point: the key result |
| Type into a cell | Continuous input, one cell | Fine-grained |
| Live feed updating 100 cells/s | Many small writes per frame | Fine-grained, if writes are batched |
| Sort a column | Nearly everything changes | Neither; tests keyed lists |
| Insert / delete rows | Structural churn | Cheap creation |
| Switch sheets / open a file | Full teardown and rebuild | Coarse |
| Scroll | Virtualization | Either |
| Resize the window | Layout over the whole tree | Neither; tests incremental layout |

**Key output:** for each mode, a curve of frame time against changed cells per edit, and where the curves cross. That crossover sets the controller's thresholds.

Optional later: check whether the Zortax benchmark dashboard and his headless Wayland compositor harness are public. If they are, port that dashboard too for direct comparison with nine published frameworks.

## 6. Milestones

- **M0 — Harness and baseline.** Benchmark harness, headless runner, CSV/Tracy output, recalc engine, sheet generator, and the spreadsheet built on Iced. Exit: reproducible Iced numbers for every workload.
- **M1 — Minimal engine, coarse mode only.** winit + wgpu window, quads, text, layout, input, keyed diff. Spreadsheet runs in `coarse` mode. Exit: correctness parity with the Iced version, and numbers in the same ballpark.
- **M2 — Signals and scopes.** Arena signals, equality-on-write, observer stack, candidate boundaries, `fine` mode. Exit: hover and single-cell edits flat with sheet size in `fine` mode.
- **M3 — Incremental layout and paint.** Dirty flags, relayout and repaint boundaries. Exit: layout time follows changed nodes, not tree size, on single-cell edits.
- **M4 — Adaptive controller.** Statistics, split/merge with hysteresis, decision log. Run the fan-out sweep for all three modes. Exit criteria (set before starting M4): adaptive within an agreed margin of the best mode on every workload.
- **M5 — Creation cost.** Arena pooling, subscribing lazily on first read, cheap teardown. Exit: sheet switch and row insertion within the ~100 ms budget at 3,000 rows.
### Status

- **M0: done.** Iced baseline of record at commit `2b7f66a`.
- **M1: done.** Engine results of record in `coarse` mode at `ccd980b`.
  Accepted on: state parity with the Iced app on every workload, and CPU-only
  median within 2× of Iced's (measured range 0.07× to 1.54×).
- **M2: done.** Results of record for `coarse` and `fine` at `00b988e`, with a sheet-size sweep. Accepted on parity and the flatness bound, with `coarse` slower than M1 (see "M2 results" and "To do").
- **M3: done.** Results of record for `coarse` and `fine` at `2fcc7ac`, with the sheet-size sweep. All three exit bounds are met (see "M3").
- **M4 phase 0: done.** Four fixed configurations measured at `f335a89`; one of them is enough on the spreadsheet (see "M4").
- **M4a, dashboard port: done.** Results of record at `7779bba`; one fixed configuration is enough here too (see "M4a results"). Next, in the agreed order: the Iced dashboard (done, results of record at `bb63580`; see "Iced dashboard"), the GPU wait (done, results of record at `5edf788`; see "GPU wait"), the arena spike (done, not adopted; see "Arena spike"), then the question of whether M4b (the controller) is still worth building.
- **M4b, the controller: not built.** Decided on a workload made to separate the configurations: a perfect controller would gain 4% over always using `fine` (see "M4b decision"). To be revisited much later, if at all. M5 is next.

## 7. Working rules for Claude Code

- Work one milestone at a time. Propose a plan, wait for approval, then implement.
- Ask before adding dependencies beyond: winit, wgpu, taffy, cosmic-text or parley/swash, tracing (+ tracing-tracy), iced, egui, criterion if useful. Also approved so far: tracing-subscriber, pollster, clap, serde, serde_json, bytemuck. (bumpalo was approved for the arena spike only, which is over.)
- After any change that could affect performance, run the relevant benchmarks and report the before/after numbers from `bench/results/`.
- No optimisation without a measurement showing it is needed. Known slow spots are recorded as findings, not fixed on sight.
- Architecture changes (anything in §3) need explicit approval; parameter changes need numbers.
- Prefer simple, readable code over cleverness until a measurement says otherwise.
- Commit when a piece of work is done and tested. Push only when asked.
- **Before any benchmark run of record, stop and tell the user**, so they can leave the machine alone. Do not start one unannounced. Quick single-run checks while developing are fine.

## 8. Workspace

| Path | What it is |
|---|---|
| `crates/recalc` | Spreadsheet recalculation in plain Rust; edits return the set of changed cells. Sheet generator with known fan-out. |
| `crates/sheet-spec` | What every version of the test app shares: the app `Model` (state and behaviour), screen geometry, config, live feed, and the benchmark workloads. |
| `crates/dash-spec` | What every version of the dashboard test app shares: the upstream spec file and the app `Model`. |
| `crates/harness` | Scripts on a virtual clock, per-stage timing through `tracing` spans, CSV rows, percentiles, counting allocator. |
| `crates/render` | wgpu renderer: instanced quads and atlas text in one draw call. |
| `crates/layout` | Incremental layout over Taffy: does nothing when clean, and lays out from the nearest fixed-size node above a change. |
| `crates/core` | The engine (package `baste-core`): signals, selectors and scopes; elements, retained tree, diff, event routing; the `coarse` and `fine` modes and fixed configurations in between. The controller goes here. |
| `crates/platform` | winit window and input. |
| `apps/spreadsheet` | The test app on the engine: a `Store` of signals mirrored from the `Model`, a view with candidate boundaries, a headless driver and a windowed binary. |
| `apps/dashboard` | The dashboard test app on the engine: a `Store` of signals, views for the shell and the overview, and a headless driver. |
| `apps/spreadsheet-iced` | The test app on Iced 0.14: the external reference. |
| `apps/dashboard-iced` | The dashboard on Iced 0.14, with a headless driver: the external reference for the dashboard. |
| `bench` | The runner. Results go to `bench/results/<commit>_<machine>_<mode>_<UTC time>/`. |

Commands:

```sh
cargo test --workspace --release      # release: the parity tests take minutes in debug
cargo clippy --workspace --all-targets
cargo fmt --all
cargo run --release -p bench -- --mode iced|coarse|fine|split1|split2|split3 [--runs 5] [--rows 3000] [--grid virtualized|full|both] [--filter NAME[,NAME]] [--fanouts N[,N]]
cargo run --release -p bench -- --app dashboard --mode iced|coarse|split1|split2|split3|fine --rows 30|300|1000|3000
cargo run --release -p spreadsheet [-- --fine] [-- --unvirtualized]   # the engine app in a window
cargo run --release -p spreadsheet-iced [-- --unvirtualized]   # the Iced app in a window
```

Tests that render need a GPU adapter.

## 9. Measurement practice

Learned the hard way in M0; follow these when producing numbers of record.

- Run on a quiet machine, from a clean commit, so the result directory carries a real hash. Never compile while a benchmark runs.
- A result of record is two passes of five runs. Workload medians must agree between the passes within 5%.
- Runs are interleaved (every workload once per round), so a slow stretch of the machine spreads over all workloads.
- Compare engines on the CPU-only total (`cpu_*` columns: the frame total minus the wait for the GPU) as well as the full total. On Metal the GPU wait moves in steps of about 0.2 ms.
- Drivers spin while waiting for the GPU. wgpu's blocking wait sleeps in 1 ms steps on Metal and hides the real time.
- GPU timestamp queries returned zero on Metal in a spike; "GPU complete" is wall-clock time. Revisit on Linux.
- The machine of record is an Apple M1 Max (Metal) until a Linux box is brought in. Numbers from the two are not comparable.
- A result set measured with a method later found to be flawed is deleted, not kept beside the good ones.

## 10. Decisions so far

Platform and versions:

- wgpu 27, winit 0.30 and cosmic-text 0.15 are pinned to what Iced 0.14 uses, so the GPU layer and text shaping are the same on both sides of a comparison.
- The GitHub repository uses SHA-256 object hashes.
- egui is deferred.

Test app:

- State and behaviour live in the shared plain `Model`; each UI layer only shows it and calls its methods. Parity tests compare `Model::observable()` between implementations.
- Rows have stable ids; sorting permutes display order, and inserting or deleting rows never rewrites formulas.
- Inserted rows carry values, so the screen never fills with empty cells.
- Virtualized scrolling moves in whole rows, three per wheel line.
- When a scroll container moves content under a still cursor, hover updates on the next frame. Content the app moves by rebuilding does not trigger this. Both mirror Iced.

M2 (signals, scopes, `fine` mode):

- **App state is mirrored, not native.** `Model` stays the one source of behaviour, and the engine app copies what changed into signals after each event. The alternative is keeping state natively in signals. **Flag it to the user whenever the mirror gets in the way**: a cost that shows up in measurements, a feature that is awkward because of the sync step, or anything else that would be a reason to go native.
- Signals are reached through an explicit context argument (`signal.get(cx)`), not a thread-local runtime.
- A `Selector<K>` primitive is included, so that hover re-runs two cells instead of all of them. Keys map to 64 bits (`SelectorKey`).
- `scope(deps, |cx, deps| element)` marks a candidate boundary without adding a node. A child scope is kept without re-running when its parent re-runs, unless its `deps` changed.
- In `coarse` mode candidates run inline and their reads land on the root scope; in `fine` mode every candidate is split.
- Element text becomes a shared `Rc<str>`, because a scope's closure outlives the frame.
- Handlers still mutate the plain `Model`; after each event the app's `Store::sync` copies what changed into signals.
- A scope keeps its subscriptions across re-runs when its reads repeat, matching each read against the previous run's at the same place or up to 48 entries ahead. This was the project's first optimisation, justified by `coarse` build time going from 5.2 ms (M1) to 23 ms with every row built.
- Exit check: (1) both modes end every workload in the same state as Iced; (2) in `fine` mode with every row built, the build-stage median for hover, typing and a zero-dependent edit is under 0.1 ms at 300, 1,000, 3,000 and 10,000 rows (an absolute bound; the original "within 25% across sizes" was dropped because the growth is microseconds); (3) `coarse` after the port is within 10% of the M1 numbers at `ccd980b`.

M2 results (commit `00b988e`, CPU-only p50 at 3,000 rows):

- (1) is met, and the two modes draw identical pixels.
- (2) is met: the build stage is 0.001 to 0.037 ms at every size.
- (3) is not met: `coarse` is 1.07x to 1.46x M1 on most workloads and 2.38x on sort with every row built. The user accepted M2 with this; profiling it is under "To do".
- With every row built, `fine` takes 0.26x to 0.53x of `coarse`'s CPU time on small changes (hover 3.6 ms against 13.8 ms) and 1.04x to 1.05x on whole-screen changes (all-dependents edit, sheet switch). Virtualized, `fine` is 0.58x to 0.78x on small changes and equal on large ones.
- In `fine` mode what remains of a hover with every row built is layout: 3.2 ms of 3.6 ms.

M3 (incremental layout and paint):

- Taffy stays. Measured alone on the 75,000-node grid, a compute with nothing changed took 2.9 ms (all of it Taffy's rounding pass), one text changed took 4.3 ms laid out from the root, and 0.0004 ms laid out from its fixed-size cell.
- The layout tree does nothing when no layout input changed; lays out from the nearest fixed-size node at or above a change (a relayout boundary); and does its own pixel rounding, from absolute positions, for the nodes it laid out. Taffy's rounding is off.
- Painting and hit-testing find the part of a long row or column that is in view by binary search.
- **Retained display lists (§3.5) are deferred**, with the user's approval: with search-based culling, repainting what is visible costs about 0.02 ms.
- **Structural changes are left proportional to row count**, with the user's approval: inserting, deleting or sorting rows resizes the content column, which has no boundary below the root. Resize is a full layout too. Revisit only if a measurement asks for it.
- Exit check: in `fine` mode with every row built, for hover, typing and a zero-dependent edit, (1) the layout-stage median is under 0.05 ms at 300, 1,000, 3,000 and 10,000 rows; (2) the paint-stage median at 10,000 rows is within 25% of its value at 300; (3) parity and pixel identity hold, and no workload's CPU-only median is more than 10% slower than at `00b988e`.

M3 results (commit `2fcc7ac`, CPU-only p50 at 3,000 rows unless stated):

- (1) is met: 0.000 to 0.001 ms at every size.
- (2) is met: paint is 10% to 12% higher at 10,000 rows than at 300 (0.024 ms against 0.022 ms).
- (3) is met: no workload is slower than in M2, and most are faster.
- With every row built, a `fine` hover is 0.14 ms (3.6 ms in M2) and stays between 0.14 and 0.15 ms from 300 to 10,000 rows. `coarse` hover is 9.8 ms, nearly all of it build.
- With every row built, `fine` takes 0.01x to 0.02x of `coarse`'s CPU time on single-cell changes, 0.12x on an edit with 1,000 dependents, and 1.08x to 1.14x on whole-screen changes (sheet switch, all-dependents edit). The crossover lies between 1,000 and 36,000 changed cells and has not been located.
- Whole-screen changes are faster than in M2 in both modes (all-dependents edit: `coarse` 70 to 42 ms, `fine` 74 to 48 ms), because laying out 36,000 cells from their own boundaries is cheaper than one layout from the root.

To do:

- (Done) **Profile `coarse`.** A sample of the full-grid hover showed about half of the main thread's time in `malloc` and `free`, and about 5% in signal and selector reads. Each cell cost five allocations per rebuild against M1's three: the cell's child list and two handlers as before, plus a boxed `deps` and an `Rc` view for its candidate. Holding `deps` and view in one allocation took the build stage from 9.9 ms to 8.6 ms in a three-run pass. The rest of the gap to M1's 5.2 ms is one allocation per candidate and the allocations elements already had; removing those would mean allocating elements from a per-frame arena, which has not been tried.

M4 (adaptive controller), phase 0 in progress:

- The crossover is at about 21,000 changed cells of 36,000 (three-run pass, every row built): `coarse` costs about 9 ms per frame plus about 1 microsecond per changed cell, `fine` about 0.2 ms plus about 1.4 microseconds per changed cell.
- `fine` is at worst 18% slower than `coarse` (every cell changed); `coarse` is at worst about 50x slower than `fine`. So "always `fine`" is within 18% of the best mode everywhere measured, and the controller's possible gain on this app is small unless an intermediate granularity or another workload changes that.
- Phase 0, done: `coarse` profiled; fixed intermediate configurations added (`split1`: only the grid's candidate split; `split2`: the grid and each row split, cells merged into rows); a mixed workload added, scored by total CPU time per run; all four configurations run as results of record at `f335a89`.
- **Phase 0 result: one fixed configuration is enough on the spreadsheet.** `split2` is the best configuration or within 6% of it on every workload and every fan-out. On the fan-out sweep with every row built it is within 1% of the best up to 30,000 changed cells and 6% behind `coarse` when all 36,000 change. `fine` is up to 19% behind there, and 7% to 12% behind `split2` from 1,000 to 30,000 changed cells.
- Mixed workload, total CPU per run: with every row built `split2` 1,025 ms, `fine` 1,053 ms, `split1` 4,422 ms, `coarse` 4,461 ms; virtualized `fine` 124 ms, `split2` 128 ms, `coarse` 156 ms, `split1` 160 ms.
- `split1` behaves as `coarse` everywhere (within 2%): splitting the grid alone changes nothing, because every change still re-runs it.
- Tearing down the full grid: `coarse` 13.0 ms, `split1` 16.7 ms, `split2` 22.1 ms, `fine` 25.4 ms. Retained memory per cell differs by under 4% between configurations.
- (Corrected later: every fan-out measured here fills whole rows, the best case for `split2`. On a change of one cell per row `split2` costs what `coarse` does; see "M4b decision".)
- So on this app a controller could gain at most about 6% over always using `split2`. Whether to build it depends on a workload that separates the configurations; the user asked for the Zortax dashboard (`github.com/zortax/gui-bench`, Apache-2.0) to be ported for that.
- The exit check for M4 is agreed in shape, not yet in numbers: compare `adaptive` with the best fixed configuration (not the best of two modes), on frame time, teardown and memory, with the mixed workload's total as the main test.
- **Decided:** the dashboard port is the next milestone, before any controller work. After it, a time-boxed spike allocates elements from a per-frame arena (`bumpalo` approved), measured on both apps; adopt it only if `coarse`'s build floor falls by at least a third.

M4a (dashboard port):

- The app is the `app` scenario of `github.com/zortax/gui-bench`: an analytics dashboard at 30 / 300 / 1,000 / 3,000 rows. Its spec file is copied unchanged into `crates/dash-spec/src/spec.rs` (Apache-2.0, see that crate's `NOTICE`); do not edit or reformat it.
- `dash_spec::Model` holds the app's state and behaviour, as `sheet_spec::Model` does for the spreadsheet. Hover highlights are not model state: the engine gets its own hover styling, as a framework's built-in widgets have.
- Done so far: spec and model; the engine features; the app, passing the author's nine layout checks and drawing identical pixels in five configurations; 20 workloads (`dash_spec::workloads`); the runner's `--app dashboard`. Runs of record done; the Iced version is next.
- The dashboard's candidates nest four deep: page, sidebar, top-bar parts and menu at the top; cards, the orders table, nav items and message cards below; then order rows; then cells. So `split1` to `split3` and `fine` are four distinct configurations, plus `coarse`.
- A font finding: cosmic-text's default sans-serif family (Open Sans) is not installed on the machine of record, so each weight fell back to a different font (bold came out monospace). The dashboard's text system picks an installed family that has regular and bold (`TextSystem::use_family_with_weights`); the spreadsheet keeps the default, so its earlier results stand. An Iced dashboard will need the same family set.
- A layout bug found and fixed here: a fixed-size node queued for layout inside another queued one lost its position after a later full layout. The spreadsheet has no nested fixed-size nodes, so its M3 results are unaffected.
- Filling now depends on the parent's direction: a node that fills across its parent's direction is no longer shrinkable along it.
- Original order of work: spec and model (done); engine features (layout gaps, per-side padding, alignment and shared width; wrapping, weighted and right-aligned text; shadows and circles; an overlay layer; hover styling and a leave handler; a clock tick); the app in `apps/dashboard` with candidates at page, card, row, cell, nav item and message card; the author's nine layout checks as tests; workloads; runs.
- Each direction of a toggle is its own workload (the author pools them and flags that as a flaw).
- Left out, agreed: the `list` scenario (virtual list), touchpad glide and fling, and any comparison with the author's published numbers.
- Exit check: the nine layout checks pass at every size in every configuration; all configurations draw identical pixels on every workload; results of record for every fixed configuration at the four sizes, with a table of the best configuration per workload. No speed bar.
- A first set of runs at `41c97f8` was deleted: three passes disagreed by more than 5% on about a third of the medians, whole jobs at a time, while a browser and a virtual machine (Kiri.app) were intermittently busy. Before a run, check the load average and the busiest processes, not only that the user is away.

M4a results (commit `7779bba`, two passes of five runs, CPU-only p50, mean of the passes):

- Pass agreement: 392 of 400 medians within 5%. Of the eight misses, six differ by under 0.01 ms; the other two are `coarse` resize at 1,000 rows (5.31 against 4.95 ms) and `fine` mixed total at 30 rows (64.2 against 67.6 ms). Neither bears on a conclusion below.
- **One fixed configuration is enough on the dashboard too.** `split3` (everything split except the cells of an order row) is within 4% of the best configuration on every workload at every size.
- Worst case against the best configuration at 3,000 rows: `split3` 1.04x, `fine` 1.18x (search hiding orders: 12.3 against 10.4 ms), `split2` 1.89x (sort: 12.3 against 6.5 ms), `split1` 35x (compare switch: 4.4 against 0.13 ms), `coarse` 44x (live values: 4.4 against 0.10 ms).
- Mixed session, total CPU per run at 3,000 rows: `split3` 1,285 ms, `fine` 1,323, `split2` 1,380, `split1` 1,508, `coarse` 1,836.
- What separates the configurations is the small updates: live values, the compare switch, typing and the menu cost `coarse` 4x to 44x at 3,000 rows, growing with row count. Sort and filter cost the configurations that merge order rows about 1.9x and 1.5x.
- Large rebuilds do not separate them: page switches, search restore and resize are within 5% across all five at every size (page switch to overview 67.7 to 70.1 ms at 3,000 rows).
- Hover and scroll cost about 0.1 ms in every configuration, since hover is styled by the engine at paint.
- Creation, teardown and memory differ little: first frame 76 to 79 ms, teardown 7.9 to 9.2 ms, 2,976 to 3,068 bytes retained per node at 3,000 rows.
- So on both apps a controller could gain at most 4% to 6% over one well-chosen fixed configuration, and that configuration differs between the apps only in name (cells merged into their rows, everything else split). Whether M4b is worth building is the open question.
- The layout checks pass at 30, 300, 1,000 and 3,000 rows in all five configurations (`8aeefed`).
- All five configurations draw identical pixels after every frame of every workload at 300 rows (a test of about 100 seconds).
- After this milestone: an Iced version of the dashboard in our harness, as the external reference (the user asked for it; order left to Claude).

Iced dashboard (done):

- `apps/dashboard-iced` shows the same `dash_spec::Model` and runs the same 20 workloads through a headless driver adapted from the Iced spreadsheet's. It is written as an ordinary Iced app: every message rebuilds the whole view.
- Agreed with the user: every order row is built in a plain keyed column, with no lazy or virtual list, so both sides do the same work.
- Differences from the engine's version, on purpose: hover highlights come from Iced buttons restyling on their own status (order rows are buttons that send a message that does nothing); the spinner is a still square, because Iced's quads cannot be rotated; pixels are not compared.
- The driver sets the same font family as the engine's dashboard, by the same rule.
- An Iced trap: a widget whose width or height is fixed at zero is dropped from its row or column, so a spacer must leave the other dimension unset.
- Exit check: the nine layout checks pass at all four sizes (met); the Iced app goes through the same model states as the engine's on every workload (met, compared after every frame at 300 rows); results of record at the four sizes with a table against the engine's `split3` and `coarse`. No speed bar.

Iced dashboard results (commit `bb63580`; Iced, `split3` and `coarse` in one session, two passes of five runs, CPU-only p50, mean of the passes):

- Pass agreement: 238 of 240 medians within 5%. The two misses are Iced at 30 rows (scroll 0.152 against 0.134 ms, mixed total 137 against 130 ms).
- The engine's numbers repeat those at `7779bba` (mixed total at 3,000 rows, `split3`: 1,289 against 1,285 ms).
- At 3,000 rows Iced takes 7x to 76x `split3`'s CPU time on small updates: live values 7.7 against 0.10 ms, compare switch 9.0 against 0.13, hover 2.2 against 0.10, scroll 1.7 against 0.12, menu 9.0 against 1.3. A small update on Iced costs about 2 ms of view, 2 ms of diff and layout, 1 ms of paint and 1 to 2 ms of event handling, all proportional to row count.
- Iced takes 1.5x to 2.1x `coarse`'s CPU time on the same small updates, and 23x on hover, where `coarse` rebuilds nothing.
- Sort and filter: Iced 53 to 69 ms against `split3`'s 5.7 to 20 ms. Iced's keyed column re-lays out every row's text when rows move, so a sort costs as much as building the page.
- Building the page is level: page switch to overview 74 against 69 ms, search restoring every order 64 against 61 ms, first frame 78 against 76 ms. The messages page is not: 145 against 39 ms.
- **The engine loses on two workloads at every size from 300 rows:** resize of the overview (16.2 against 9.9 ms at 3,000 rows) and a search that hides every order (10.7 against 6.3 ms).
- Mixed session, total CPU per run: Iced 4,126 ms, `coarse` 1,839, `split3` 1,289 at 3,000 rows; Iced 134, `coarse` 72, `split3` 66 at 30 rows.
- **On the full frame time the engine's lead is smaller, and at 30 rows Iced is ahead.** The engine waits about 1.2 ms for the GPU on every frame against Iced's 0.6 to 0.9 ms, so a hover frame at 30 rows takes 0.96 ms on the engine and 0.73 ms on Iced. This is the earlier "GPU wait is longer than Iced's" finding, now about 0.5 ms and larger than the engine's whole CPU time on small updates.
- Iced retains 1.7 kB per element against the engine's 3.0 kB, and tears down in 3.9 against 8.5 ms at 3,000 rows.

GPU wait (done):

- The user chose to look at the engine's GPU wait before the arena spike, since it had become the largest part of a small update's frame.
- Measured on the dashboard at 30 rows by removing parts of the scene: an empty frame waits 0.37 ms, text adds nothing, and the large rectangles (window and page backgrounds, cards, shadows) add about 0.7 ms. With the fragment shader returning a flat colour the wait was 0.53 ms, so the cost was the per-fragment distance maths over large fills, not the amount of fill.
- Two changes to `shader.wgsl`, both byte-identical in output to the old shader on every frame of every dashboard workload (2,298 frames) and on 1,648 spreadsheet frames: fragments well inside a rectangle or a shadow return the fill colour before any distance maths; and upright instances are cut to their clip rectangle in the vertex stage, so only turned ones test the clip per fragment and nothing is discarded.

GPU wait results (commit `5edf788`, two passes of five runs; dashboard `split3` and `coarse` at the four sizes against `bb63580`, spreadsheet `fine` and `split2` at 3,000 rows against `f335a89`):

- Pass agreement on CPU-only medians: 215 of 216 within 5% (the miss is `split3` menu open at 30 rows, 0.121 against 0.114 ms). On the full frame 19 of 216 differ by more than 5%, all of it the GPU wait landing one step (about 0.14 ms) higher or lower in one pass; figures for the wait below are good to about 0.1 ms.
- The dashboard's GPU wait fell on every workload at every size, by 0.43 ms at the median: `split3`'s median wait is 0.74 ms at 30 rows (1.18 before; Iced 0.56) and 0.91 ms at 3,000 rows (1.24 before; Iced 0.90). CPU time is unchanged (0.96x to 1.02x, median 1.00x).
- A hover frame in `split3` now takes 0.84 ms at 30 rows (1.27 before; Iced 0.74) and 0.79 ms at 3,000 rows (Iced 3.08).
- On the full frame, `split3` is ahead of Iced on 7 of 19 workloads at 30 rows (2 before), 14 at 300 (10 before), 16 at 1,000 (14 before) and 16 at 3,000 (unchanged). At 1,000 and 3,000 rows the three it loses are the two resizes and the search that hides every order, on CPU time.
- On the spreadsheet the wait fell by about 0.05 ms (0.60 to 0.54 ms on light frames): its fills are small cells, so there was little to gain.
- **What remains:** at 30 and 300 rows the engine still waits about 0.18 ms longer than Iced (0.74 against 0.56 ms); at 1,000 and 3,000 rows the waits are level. Not traced.

M4b decision (controller not built; results of record at `cd105ff`):

- The question, agreed beforehand: find a workload that separates the configurations over time, and build the controller only if an oracle (the best configuration in each phase, summed) beats the best single fixed configuration by at least 20% on the session's total with every row built.
- What the earlier results could not show: the generator placed dependents in row-major order, so an edit with 1,000 dependents changed 83 whole rows. `Fanout::Column` puts one dependent in every row instead.
- Two workloads use it: `edit_column` (edit the source: 3,001 cells change, one or two per row) and `phased` (three phases of 30 counted frames, three times over: column edits, sheet switches, then hover and typing in one cell).
- Two passes of five runs, all four configurations, 3,000 rows, both grids; 46 of 48 figures agree within 5% between passes (the misses are the virtualized column edit's total in `coarse` and `split1`, 6% and 8%; their medians agree).
- **The column edit separates the configurations.** CPU-only p50 with every row built: `fine` 5.70 ms, `coarse` 15.2, `split1` 15.2, `split2` 15.4. Splitting at rows gains nothing when every row holds a change. Virtualized: 1.02 against 1.14 to 1.16 ms.
- **So the earlier "cells merged into their rows is enough" was an artefact of row-shaped test data.** The fixed configuration that is never far behind is `fine`: its worst cases are 15% behind `coarse` on an edit that changes every cell (53.2 against 46.3 ms) and 5% behind `split2` on a sheet switch, while `split2` is 2.7x behind `fine` on the column edit and `coarse` far more on single cells.
- Phased session, total CPU per run with every row built, by phase (column edits, sheet switches, single cells): `fine` 534 + 3,969 + 16 = 4,518 ms; `split2` 1,387 + 3,785 + 16 = 5,189; `coarse` 1,378 + 3,838 + 922 = 6,138; `split1` as `coarse`.
- **The oracle totals 4,335 ms: 4.1% better than always `fine`** (4.3% and 4.5% in the two passes taken alone). Virtualized: 0.2%.
- No weighting of phases reaches the bar: a session of nothing but every-cell edits would give a perfect controller 13% over `fine`, and any mix gives less.
- So the hypothesis, as far as these two apps test it: granularity does matter by large factors, but the cost of splitting too finely is small and bounded while the cost of splitting too coarsely is not, so a fixed fine split leaves a runtime controller almost nothing to win. What would change this is a cheaper merged path or a dearer split one (creation and teardown, which M5 looks at), or an app whose boundaries nest in a way neither test app has.

Arena spike (done, not adopted):

- The bar, set beforehand: adopt a per-frame arena for elements only if `coarse`'s build floor falls by at least a third on both apps. It fell by 18% on the spreadsheet and 11% on the dashboard, so the spike was dropped and its branch deleted. `bumpalo` is not a dependency.
- Before: a sample of the `coarse` full-grid hover at `53d7705` showed about half of the build in `malloc` and `free`, 22% in the diff itself and 11% in `memmove` (elements are moved by value).
- The spike was the most favourable version: a thread-local arena handed out with a made-up `'static` lifetime (unsafe, no lifetime in any signature), emptied after each build. Child lists of elements came from it in every mode, and candidate records in `coarse` only, since a split scope keeps its record past the frame.
- Single runs, two alternations of the two binaries, build-stage median at 3,000 rows in `coarse` (the machine was busy, load about 5; the pairs repeat within 1%): spreadsheet full-grid hover 9.75 to 8.00 ms, typing 9.22 to 7.74 ms; dashboard live values 4.25 to 3.76 ms, compare switch 4.23 to 3.76 ms. Full rebuilds: sheet switch 21.1 to 19.6 ms, dashboard page switch 45.5 to 46.0 ms.
- `split2` and `split3` were level or slightly slower (sheet switch build 21.2 to 21.9 ms, page switch 46.3 to 47.4 ms).
- Why it falls short: of a spreadsheet cell's five allocations per `coarse` rebuild, an arena can take two (the element's child list and the candidate record). The two handlers are kept by the retained node until its next rebuild, which with split scopes is not the next frame, and the fifth is the retained node's own new child list, which is the engine's and not an element's.
- Seen on the way, not acted on: the diff allocates a new child-id list for every node with children on every rebuild, where it could reuse the old one when nothing moved; and each handler is its own `Rc` even when the closure captures only a cell id.

Findings recorded, not acted on:

- **The spreadsheet's full-grid rebuilds are slower than at `f335a89`,** seen in the runs at `5edf788` and not caused by the shader change (a single run with the old shader gave the same times). With every row built, `split2`: sheet switch 34.6 to 42.5 ms CPU, all-dependents edit 42.7 to 50.9 ms, mixed total 1,025 to 1,119 ms; `fine` the same shape (mixed 1,053 to 1,143 ms). Build went from 17.2 to 20.7 ms and layout from about 17.5 to 22 ms per rebuild, and retained memory from 5.0 to 5.7 kB per cell. Small updates and the virtualized grid are level or slightly faster. Traced with single runs, commit by commit and by experiment (times here are from a busier session, so only the differences count):
  - Layout: all of it arrives in `170b629`. About 2.7 ms per rebuild is the check added there that a queued fixed-size node has no queued fixed-size node above it: it walks from each of the 36,000 queued cells to the root. About 1 to 1.7 ms is the per-node layout record growing by the node's `LayoutStyle`, kept so a child can be converted again for its parent's direction (adding 64 unused bytes to the record one commit earlier cost 1.7 ms of layout and 0.8 ms of build). Converting children again in `set_children` costs nothing measurable.
  - Build: it creeps up over `6d99aab`, `7ed0282` and `170b629` (17.8, 19.1, 19.5, 20.6 ms) as retained memory per cell grows (5,044, 5,190, 5,452, 5,656 bytes). That the cause is the size of elements, styles and layout records is an inference from the padding experiment, not separately measured.
  - The check now looks at each ancestor once per pass (`53d7705`; nodes carry the pass in which they were last found clear). Results of record at `53d7705` against `5edf788`, two passes of five runs, 94 of 96 CPU-only medians within 5% between passes (the misses are `split2` virtualized typing, 0.151 against 0.160 ms, and full-grid row insertion, 10.6 against 10.0 ms). With every row built, `split2`: sheet switch 42.5 to 40.6 ms CPU (layout 21.5 to 20.1), all-dependents edit 50.9 to 49.8 ms (layout 22.6 to 21.7), sort 4.75 to 4.49 ms; `fine` the same (sheet switch 44.4 to 42.7 ms). That is about 1.3 ms of the 4 ms recovered, less than the 2.7 ms the single-run experiment suggested. Everything else is within 2.5% either way, including the mixed totals (full grid 1,119 to 1,134 ms in `split2`) and the dashboard's `split3` at 300 and 3,000 rows (0.92x to 1.01x).
  - Still not fixed: the size of the per-node layout record (keep only what re-conversion needs instead of the whole style), and the build creep. Full-grid rebuilds remain about 6 ms slower than at `f335a89` (sheet switch 34.6 then, 40.6 now).

- After M3, inserting or deleting a row with every row built still spends about 9 ms in layout at 3,000 rows (38 ms CPU at 10,000 rows in a single run), sort 3.3 to 4.5 ms, and resize 15 ms.
- After M3, retained memory per cell with every row built is 5.0 kB in `coarse` and 5.2 kB in `fine`, and tearing the full grid down takes 11.6 ms and 26.9 ms.
- What remains of a `fine` single-cell change is GPU submit (about 0.12 ms) and paint (0.02 ms); build and layout together are under 0.02 ms.

- The mirror's sync step costs about 1.5 ms on an all-dependents edit (state stage 5.3 ms in M1, 6.8 to 7.5 ms now, for 36,000 changed cells) and under 0.02 ms elsewhere.
- `coarse` sort with every row built spends 24 ms in build: a reordered list reads its signals in a new order, so every subscription is redone.
- `fine` teardown of the full grid takes 21.5 ms against `coarse`'s 8.3 ms, and it retains 5.0 kB per cell against 4.8 kB. M5 covers creation and teardown.
- `fine` hover build time with every row built grows from 0.001 ms at 300 rows to 0.003 ms at 3,000 and stays there at 10,000.
- Resize with every row built: engine 1.54× Iced's CPU time (layout). M3 covers incremental layout.
- Retained memory per cell with every row built: engine 4.4 kB, Iced 2.4 kB.
- The engine's GPU wait on the dashboard is about 0.18 ms longer than Iced's at 30 and 300 rows after the shader change (see "GPU wait results"); cause unknown.
- With every row built, hover spends 5.2 ms in build and 3.8 ms in layout. Virtualized, build is 0.07 ms, so `fine` mode can only show a difference on the full grid until M3.
- (Resolved in M3) Hit-testing scanned a container's children linearly.
