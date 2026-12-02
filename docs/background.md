# Background: UI frameworks from first principles

This is the design note the project started from. Its §7 cost model is what fixes the engine's architecture; see `CLAUDE.md` for the project brief.

*Exported from the design doc "UI Frameworks from First Principles: Change Tracking and When It Pays Off" (Dec 2026). Two diagrams are replaced with text descriptions.*

## Context

Every UI framework is an incremental computation engine, and the real design choice is what you pay up front (tracking) versus what you pay per change (re-running). Sections 1–6 build that idea from first principles. Sections 7–10 answer: when does each approach pay off, and can one framework do both?

This started from two posts by Zortax: [A Critique of GPUI](https://blog.zortax.de/posts/a-critique-of-gpui) and [Benchmarking GUI Frameworks](https://blog.zortax.de/posts/benchmarking-gui-frameworks). The author ported GPUI's Linux renderer to wgpu, built the benchmark harness, and develops zgui, a signal-based Rust framework that appears in his charts. His argument is strong, but it argues for his own framework's design.

All benchmark numbers below come from his harness: one Linux machine (i9-13900K, RTX 3080 Ti), 1280×800 at 1× scale, apps he wrote himself. Treat them as relative evidence, not absolute figures for your hardware.

## 1. What a framework does each frame

*Diagram (text form):* `Input (click, key) → State (count += 1) → Build (run UI code into a tree) → Layout (sizes and positions) → Paint (draw commands) → GPU (pixels on screen)`. Build, layout and paint are marked "where frameworks differ: how much re-runs". The whole pipeline must fit one frame: 6.9 ms at 144 Hz, 16.7 ms at 60 Hz.

Build, layout and paint are where the cost lives. Every model in section 3 is a different answer to how much of them re-runs after a change.

- **Build:** your UI code runs and produces a tree that describes the screen.
- **Layout:** computes each box's size and position (flexbox rules, text wrapping; in Rust usually Taffy).
- **Paint:** turns positioned boxes into GPU draw commands.

GPU acceleration speeds up paint and compositing only; build and layout run on the CPU. Every framework in the benchmark is GPU-rendered, so the bottleneck has moved upstream to build and layout.

Re-running everything is fine for 30 rows and too slow for 30,000 elements. The goal is work proportional to what changed, not to the size of the UI. The author calls this *incrementalization*.

## 2. The one question: when a value changes, what runs?

It splits into three sub-problems:

1. **Change detection:** how does anything find out that a value changed?
2. **Dependency tracking:** which parts of the UI read that value?
3. **Downstream incrementality:** can layout and paint also skip the parts that didn't change?

The ideal is a **spreadsheet**. When you edit A1, Excel recomputes only the cells whose formulas read A1. It can, because it sees the edit and it knows the dependencies. Every framework below is a compromise on those two abilities.

In database terms: state is the base tables and the UI is a materialized view. The question is whether you have a precise change feed, and whether you know which parts of the view read which rows.

| Term | Meaning |
| --- | --- |
| Retained mode | The framework keeps a tree of UI objects alive between frames |
| Immediate mode | Your UI code re-runs every frame; nothing is kept between frames |
| Write barrier | Code that intercepts a write, so the system knows something changed |
| Dirty flag | A manual marker saying "this changed, recompute me" |
| Signal | A mutable cell whose reads are tracked, so the framework knows who depends on it |
| Memo | A cached derived value that recomputes only when its inputs change |
| Effect | A side effect that runs when its tracked inputs change |
| Reactive hole | A closure inside an otherwise static tree that re-runs when its inputs change |
| Run-once component | A component function that runs once when created; only its closures re-run |
| Virtualization | Building only the rows currently visible in a long list |

## 3. Five answers, in historical order

The running example: a sidebar label showing "N unread", derived from a list of threads.

**A. Retained widgets, synced by hand** (Win32, Cocoa, Qt, GTK). Widget objects live between frames and you change them directly. Updates are perfectly precise, but you hold two copies of the truth, and one missed call leaves the UI wrong.

```rust
thread.unread = false;
unread_label.set_text(format!("{} unread", count_unread(&threads))); // forget this once = stale UI
```

**B. Data binding and observables** (WPF, Knockout, AngularJS). You declare "this label shows `model.unread`" and the framework keeps it in sync, either by wrapping fields so writes notify, or by comparing every bound value after each event (dirty checking). Two-way bindings caused update cascades nobody could trace.

**C. Re-render and diff** (React, Elm, Redux; Iced). Track nothing. Re-run the UI function, build a new tree, diff against the old one, patch the differences. Cost follows the size of the re-run subtree. Every optimisation (`memo`, `Lazy`) is a manual "trust me, this didn't change".

```rust
fn view(&self) -> El {
    text(format!("{} unread", self.threads.iter().filter(|t| t.unread).count()))
}
```

**D. Immediate mode** (Dear ImGui, egui). Keep no widget tree. Re-run all UI code every frame. State can never drift out of sync, but every frame costs roughly the size of the UI.

**E. Tracked reads, a.k.a. signals** (Solid, Vue 3, Svelte 5, Angular signals; Leptos, Floem, zgui). The spreadsheet, automated. While a closure runs, the runtime records every signal it reads; a write re-runs only the closures that read it.

```rust
fn sidebar(threads: Signal<Vec<Thread>>) -> impl View {     // runs once
    let unread = memo(move || threads.with(|t| t.iter().filter(|t| t.unread).count()));
    text(move || format!("{} unread", unread.get()))          // the reactive hole
}
```

Two flavours remain. **Run-once** (Solid, Floem, zgui): component bodies never re-run, only closures. **Re-run** (Jetpack Compose, SwiftUI `@Observable`, Freya): tracked reads choose which component bodies re-run, then a diff happens inside them.

**Where GPUI fits:** model C with a manual write barrier per view. `cx.notify()` carries only the entity ID. GPUI then re-renders every view not behind a valid `.cached()` boundary.

| Model | Example | What a write runs | Who finds the change |
| --- | --- | --- | --- |
| Immediate | egui | All UI code, next frame | Nobody |
| Elm / re-render | Iced | All of `view`, then a diff | The diff |
| Views + notify | GPUI | Every view without a cache | The developer |
| Signals, re-run | Freya, Compose | Components that read it | The framework |
| Signals, run-once | Floem, Solid, zgui | Closures that read it | The framework |

## 4. Why Rust makes this harder: no write barrier

`self.count += 1` through a `&mut` is a plain memory write that nobody can observe. JavaScript intercepts writes with `Proxy` and setters, Swift with `@Observable`'s generated accessors, Kotlin with Compose's compiler plugin. Rust has no compiler plugin that can rewrite arbitrary `render` functions into tracked scopes.

Rust can have write barriers through wrapper types. Bevy's `Mut<T>` stamps a change tick on `DerefMut`, so queries can filter on `Changed<T>`. Signals do the same with `Signal<T>`. The cost is that every tracked value lives behind the wrapper.

| Strategy | Framework | Cost |
| --- | --- | --- |
| Don't detect; re-run everything | egui | Each frame costs the size of the UI |
| Detect by diffing | Iced | Re-running `view` costs the size of the UI |
| Developer announces it (`notify`) | GPUI | Per-view granularity; can't tell an equal write from a real one |
| Route writes through a wrapper | Leptos, Floem, zgui | Arena handles, `move` closures, graph setup cost |

Equal writes matter: in the author's benchmark, a hand-written equality guard cut a GPUI write from 7.9 ms to 0.9 µs. A signal can skip equal writes automatically.

## 5. Why the field is converging on tracked reads

**Cost should follow the change, not the tree.** Per 1,000 extra elements, a hover costs egui about 0.72 ms more and GPUI about 3.57 ms more, while zgui, Freya and Tauri + Solid stay nearly flat.

**Responsibility moves from people to the framework.** A forgotten reactive hole goes visibly stale on the first update; a forgotten `notify` may work by accident.

**The industry already moved.** Angular, Vue, Svelte, Solid and Preact switched to tracked reads; Apple and Google kept re-running bodies but choose which ones with tracked reads.

## 6. Where the argument is weaker

**Signals fix only the build step.** Floem runs 5 effects in 0.01 ms for a label change, then spends ~14 ms in layout. Vizia walks 120,091 entities (46 ms). Slint: equal write 4 µs, real label change 172 ms. Layout and paint must be incremental too.

**Creating UI is where tracked graphs lose.** Restoring 3,000 rows: egui 45 ms, Iced 30 ms, GPUI 143 ms, zgui 239 ms, Freya 2.7 s.

**Small UIs don't care.** At 30 rows every framework answered a hover in under 4 ms. Iced was strong across the board.

**Signals have their own failure modes.** Effects can cascade; run-once moves logic into closures, so `if` and `for` become special components.

**Method.** One machine, one GPU vendor, 1× scale, no accessibility bus, every app written by the author.

## 7. When does tracking pay off? A cost model

A dependency graph is an index: you pay to build it when UI is created, and it pays back on every small update before that UI is thrown away.

```
session cost ≈ Σ_updates C_update + Σ_created_elements C_create
```

| Model | Cost per update | Cost to create n elements |
| --- | --- | --- |
| Immediate | ∝ N, the whole live UI | ∝ n; nothing extra |
| Re-render + diff | ∝ the re-run subtree | ∝ n (allocate widgets) |
| Tracked reads | ∝ k (readers of the changed value) + downstream work | ∝ n + graph setup (subscriptions, closures, arena slots) |

**Lifetime decides the break-even.** A tracked subtree pays off when (updates during its lifetime) × (savings per update) exceeds its setup cost. Query planners scan small tables for the same reason.

**Deadlines decide whether cost matters at all.** Continuous interactions must fit one frame (6.9 ms at 144 Hz, 16.7 ms at 60 Hz). Discrete ones feel instant up to ~100 ms.

| Interaction | How much changes | Favours |
| --- | --- | --- |
| Hover, typing, a live counter | A few elements, every frame | Tracked reads |
| Page switch, new search results, opening a large view | Everything replaced | Cheap creation |
| Sort, theme change, window resize | Nearly everything | Neither |
| Scrolling a virtualized list | Only what's on screen | Either |

Virtualization caps the live tree: Iced answers in 0.19 ms on a virtualized list.

*Chart (data form), Zortax benchmarks, 3,000-row table:*

| Framework | Hover at 3.5k elements (ms) | Restore 3,000 rows (ms) |
| --- | --- | --- |
| zgui | 0.8 | 239 |
| Iced | 1.4 | 30 |
| Freya | 1.9 | 2,700 |
| egui | 4.0 | 45 |
| GPUI | 11.7 | 143 |

Only Iced and egui stay under both the 144 Hz frame budget and the 100 ms threshold. At 33,000 elements egui's hover rises to 25.4 ms.

## 8. Are games Elm-like?

Not quite. Games redraw every frame, but retain GPU resources and world state, and track changes where it pays (Bevy's `Changed<T>`). They live where most of the screen changes every frame, so tracking saves nothing for rendering. Game UIs rediscover the same tradeoffs: Unity advises splitting static and dynamic canvases; Unreal's Slate has invalidation and retainer boxes.

## 9. Combining both: track coarsely, re-run small, retain layout

| Technique | What it fixes | Who does it today |
| --- | --- | --- |
| Tracked reads at component level, re-run and diff inside | Re-running the whole UI | Compose, SwiftUI, Dioxus, Freya |
| Compile-time static/dynamic split | Diffing static parts | Svelte, Solid, Vue Vapor, Million.js; Dioxus RSX templates |
| Retained layout and paint trees with dirty flags and boundaries | Layout/paint walking the whole tree | Flutter (`markNeedsLayout`, `RepaintBoundary`) |
| Virtualization | Large live trees | Most frameworks |
| Cheap graph creation (arenas, pooling, subscribe on first read) | Creation cost | Partly Solid and Leptos |

Flutter is the clearest worked example: cheap rebuilt widget descriptions, persistent elements, and render objects with dirty bits and boundaries.

The adaptive version (re-run small regions whole, track large or hot ones finely, boundaries moved by measured cost) is not done by any mainstream framework as far as I know. The risk: performance that depends on a heuristic you can't see, which is why every controller decision must be logged.

## 10. Decision checklist

1. Count elements on the densest screen after virtualization.
2. Check continuous interactions against 6.9 ms / 16.7 ms.
3. Check discrete transitions against ~100 ms.
4. Verify layout and paint are incremental, not just build.
5. Measure creation and teardown, not only updates.
6. Test on the slowest target machine.

## Sources

- [A Critique of GPUI](https://blog.zortax.de/posts/a-critique-of-gpui), Zortax, Nov 2026
- [Benchmarking GUI Frameworks](https://blog.zortax.de/posts/benchmarking-gui-frameworks), Zortax, Dec 2026
