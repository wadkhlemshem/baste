//! Candidate boundaries in both modes: what re-runs, and that the result is
//! the same either way.

use std::cell::Cell;
use std::rc::Rc;

use baste_core::{Event, Mode, Runtime, Selector, Signal, Ui, column, keyed_column, row, scope, text};
use render::TextSystem;

/// A list of counters. Each row is a candidate boundary that reads its own
/// counter; the list reads the order.
struct App {
    ui: Ui<()>,
    rt: Runtime,
    text: TextSystem,
    counters: Vec<Signal<u32>>,
    order: Signal<Vec<usize>>,
    hovered: Selector<usize>,
    /// How many times a row's view ran, in total.
    row_runs: Rc<Cell<usize>>,
    /// How many times the root view ran.
    root_runs: Rc<Cell<usize>>,
}

fn bump(counter: &Rc<Cell<usize>>) {
    counter.set(counter.get() + 1);
}

impl App {
    fn new(mode: Mode, rows: usize) -> App {
        let mut rt = Runtime::new();
        let counters: Vec<Signal<u32>> = (0..rows).map(|i| rt.signal(i as u32 * 10)).collect();
        let order = rt.signal((0..rows).collect::<Vec<_>>());
        let hovered = rt.selector(None);
        let (row_runs, root_runs) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let mut ui = Ui::new(400.0, 400.0, mode);

        let (signals, rows_ran, root_ran) = (counters.clone(), row_runs.clone(), root_runs.clone());
        ui.mount(&mut rt, move |rt| {
            bump(&root_ran);
            let rows = order.get(rt).into_iter().map(|index| {
                let (counter, ran) = (signals[index], rows_ran.clone());
                let row = scope(index, move |rt: &mut Runtime, &index: &usize| {
                    bump(&ran);
                    let label = format!("{}{}", counter.get(rt), if hovered.is(rt, index) { "*" } else { "" });
                    row([text(label).size(12.0)]).width(100.0).height(20.0)
                });
                (index as u64, row)
            });
            column([keyed_column(rows)])
        });

        let mut app = App {
            ui,
            rt,
            text: TextSystem::new(),
            counters,
            order,
            hovered,
            row_runs,
            root_runs,
        };
        app.update();
        app
    }

    /// Updates the tree and returns how many (root, row) views ran.
    fn update(&mut self) -> (usize, usize) {
        let before = (self.root_runs.get(), self.row_runs.get());
        self.ui.update(&mut self.rt, &mut self.text);
        self.ui.layout(&mut self.text);
        (self.root_runs.get() - before.0, self.row_runs.get() - before.1)
    }
}

#[test]
fn the_first_update_runs_everything_once_in_both_modes() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let app = App::new(mode, 5);
        assert_eq!((app.root_runs.get(), app.row_runs.get()), (1, 5), "{mode:?}");
        assert_eq!(app.ui.texts(), ["0", "10", "20", "30", "40"]);
        assert_eq!(app.ui.scopes(), if mode == Mode::Fine { 5 } else { 0 });
    }
}

#[test]
fn a_write_reruns_one_row_when_split_and_the_whole_view_when_merged() {
    let mut fine = App::new(Mode::Fine, 5);
    fine.counters[2].set(&mut fine.rt, 21);
    assert_eq!(fine.update(), (0, 1));

    let mut coarse = App::new(Mode::Coarse, 5);
    coarse.counters[2].set(&mut coarse.rt, 21);
    assert_eq!(coarse.update(), (1, 5));

    assert_eq!(fine.ui.texts(), ["0", "10", "21", "30", "40"]);
    assert_eq!(coarse.ui.texts(), fine.ui.texts());
}

#[test]
fn nothing_runs_when_nothing_changed_or_an_equal_value_was_written() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let mut app = App::new(mode, 5);
        assert_eq!(app.update(), (0, 0), "{mode:?}");
        app.counters[1].set(&mut app.rt, 10);
        assert_eq!(app.update(), (0, 0), "{mode:?}");
    }
}

#[test]
fn several_writes_in_one_frame_run_each_affected_scope_once() {
    let mut app = App::new(Mode::Fine, 5);
    for value in 100..110 {
        app.counters[0].set(&mut app.rt, value);
        app.counters[4].set(&mut app.rt, value);
    }
    assert_eq!(app.update(), (0, 2));
    assert_eq!(app.ui.texts(), ["109", "10", "20", "30", "109"]);
}

#[test]
fn reordering_reruns_the_list_but_keeps_split_rows_as_they_are() {
    let mut fine = App::new(Mode::Fine, 5);
    fine.order.set(&mut fine.rt, vec![4, 3, 2, 1, 0]);
    let stats = fine.ui.update(&mut fine.rt, &mut fine.text);
    assert_eq!((fine.root_runs.get(), fine.row_runs.get()), (2, 5), "no row ran again");
    assert_eq!((stats.created, stats.removed), (0, 0));
    assert_eq!(fine.ui.texts(), ["40", "30", "20", "10", "0"]);

    // A moved row still answers to its own counter.
    fine.counters[4].set(&mut fine.rt, 41);
    assert_eq!(fine.update(), (0, 1));
    assert_eq!(fine.ui.texts()[0], "41");

    let mut coarse = App::new(Mode::Coarse, 5);
    coarse.order.set(&mut coarse.rt, vec![4, 3, 2, 1, 0]);
    coarse.counters[4].set(&mut coarse.rt, 41);
    assert_eq!(coarse.update(), (1, 5));
    assert_eq!(coarse.ui.texts(), fine.ui.texts());
}

#[test]
fn a_removed_row_stops_listening_and_a_new_one_starts() {
    let mut app = App::new(Mode::Fine, 5);
    app.order.set(&mut app.rt, vec![0, 1, 3, 4]);
    assert_eq!(app.update(), (1, 0));
    assert_eq!((app.ui.scopes(), app.ui.texts().len()), (4, 4));

    app.counters[2].set(&mut app.rt, 999);
    assert_eq!(app.update(), (0, 0), "the removed row's scope is gone");

    app.order.set(&mut app.rt, vec![0, 1, 2, 3, 4]);
    assert_eq!(app.update(), (1, 1), "only the row that came back is built");
    assert_eq!(app.ui.texts(), ["0", "10", "999", "30", "40"]);
}

#[test]
fn moving_the_selection_reruns_two_rows_out_of_many() {
    let mut app = App::new(Mode::Fine, 200);
    app.hovered.set(&mut app.rt, Some(7));
    assert_eq!(app.update(), (0, 1));
    app.hovered.set(&mut app.rt, Some(150));
    assert_eq!(app.update(), (0, 2));
    let texts = app.ui.texts();
    assert_eq!((texts[7].as_str(), texts[150].as_str()), ("70", "1500*"));

    let mut coarse = App::new(Mode::Coarse, 200);
    coarse.hovered.set(&mut coarse.rt, Some(150));
    assert_eq!(coarse.update(), (1, 200));
    assert_eq!(coarse.ui.texts(), texts);
}

#[test]
fn a_scope_is_rerun_by_its_parent_only_when_its_deps_change() {
    let mut rt = Runtime::new();
    let mut text_system = TextSystem::new();
    let parent_value = rt.signal(1u32);
    let child_dep = rt.signal(5u32);
    let child_runs = Rc::new(Cell::new(0));
    let mut ui: Ui<()> = Ui::new(200.0, 200.0, Mode::Fine);
    let ran = child_runs.clone();
    ui.mount(&mut rt, move |rt| {
        let ran = ran.clone();
        let child = scope(child_dep.get(rt), move |_: &mut Runtime, dep: &u32| {
            bump(&ran);
            row([text(format!("child {dep}"))])
        });
        column([text(format!("parent {}", parent_value.get(rt))), child])
    });
    ui.update(&mut rt, &mut text_system);
    assert_eq!(child_runs.get(), 1);

    parent_value.set(&mut rt, 2);
    ui.update(&mut rt, &mut text_system);
    assert_eq!(child_runs.get(), 1, "same deps: the child is left alone");
    assert_eq!(ui.texts(), ["parent 2", "child 5"]);

    child_dep.set(&mut rt, 6);
    ui.update(&mut rt, &mut text_system);
    assert_eq!(child_runs.get(), 2);
    assert_eq!(ui.texts(), ["parent 2", "child 6"]);
}

#[test]
fn a_scope_whose_view_returns_another_kind_of_element_replaces_its_node() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let mut rt = Runtime::new();
        let mut text_system = TextSystem::new();
        let expanded = rt.signal(false);
        let mut ui: Ui<u32> = Ui::new(200.0, 200.0, mode);
        ui.mount(&mut rt, move |_| {
            let body = scope((), move |rt: &mut Runtime, _: &()| {
                if expanded.get(rt) {
                    row([text::<u32>("a"), text("b")])
                        .width(100.0)
                        .height(40.0)
                        .on_press(|count: &mut u32| *count += 1)
                } else {
                    text("closed")
                }
            });
            column([text("title"), body, text("footer")])
        });
        ui.update(&mut rt, &mut text_system);
        assert_eq!(ui.texts(), ["title", "closed", "footer"]);

        expanded.set(&mut rt, true);
        let stats = ui.update(&mut rt, &mut text_system);
        ui.layout(&mut text_system);
        assert_eq!(ui.texts(), ["title", "a", "b", "footer"], "{mode:?}");
        assert_eq!((stats.created, stats.removed), (3, 1), "{mode:?}");

        // The replacement is in the tree for layout and events too.
        let mut count = 0;
        ui.route(Event::CursorMoved { x: 50.0, y: 40.0 });
        if let Some(action) = ui.route(Event::MouseDown) {
            action.run(&mut count);
        }
        assert_eq!(count, 1, "{mode:?}");

        // And the scope still listens after being moved to the new node.
        expanded.set(&mut rt, false);
        ui.update(&mut rt, &mut text_system);
        assert_eq!(ui.texts(), ["title", "closed", "footer"], "{mode:?}");
    }
}

/// A two-level list: groups of items, with a candidate around each group and
/// around each item.
#[allow(clippy::type_complexity)]
fn nested(
    mode: Mode,
) -> (
    Ui<()>,
    Runtime,
    TextSystem,
    Vec<Signal<u32>>,
    Rc<Cell<usize>>,
    Rc<Cell<usize>>,
) {
    let mut rt = Runtime::new();
    let values: Vec<Signal<u32>> = (0..6).map(|i| rt.signal(i)).collect();
    let (group_runs, item_runs) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut ui = Ui::new(400.0, 400.0, mode);
    let (signals, groups_ran, items_ran) = (values.clone(), group_runs.clone(), item_runs.clone());
    ui.mount(&mut rt, move |_| {
        column((0..2usize).map(|group| {
            let (signals, groups_ran, items_ran) = (signals.clone(), groups_ran.clone(), items_ran.clone());
            scope(group, move |_: &mut Runtime, &group: &usize| {
                bump(&groups_ran);
                row((0..3usize).map(|item| {
                    let (value, items_ran) = (signals[group * 3 + item], items_ran.clone());
                    scope(item, move |rt: &mut Runtime, _: &usize| {
                        bump(&items_ran);
                        text(value.get(rt).to_string())
                    })
                }))
            })
        }))
    });
    let mut text_system = TextSystem::new();
    ui.update(&mut rt, &mut text_system);
    (ui, rt, text_system, values, group_runs, item_runs)
}

#[test]
fn a_depth_limit_splits_outer_candidates_and_merges_inner_ones() {
    // (mode, split scopes, groups re-run and items re-run after one value changes)
    for (mode, scopes, groups, items) in [
        (Mode::Coarse, 0, 2, 6),
        (Mode::SplitToDepth(0), 0, 2, 6),
        (Mode::SplitToDepth(1), 2, 1, 3),
        (Mode::SplitToDepth(2), 8, 0, 1),
        (Mode::Fine, 8, 0, 1),
    ] {
        let (mut ui, mut rt, mut text_system, values, group_runs, item_runs) = nested(mode);
        assert_eq!(ui.scopes(), scopes, "{mode:?}");
        assert_eq!((group_runs.get(), item_runs.get()), (2, 6), "{mode:?}");
        values[4].set(&mut rt, 40);
        ui.update(&mut rt, &mut text_system);
        assert_eq!((group_runs.get() - 2, item_runs.get() - 6), (groups, items), "{mode:?}");
        assert_eq!(ui.texts(), ["0", "1", "2", "3", "40", "5"], "{mode:?}");
        // A second change behaves the same: depth is tracked across re-runs.
        values[0].set(&mut rt, 7);
        ui.update(&mut rt, &mut text_system);
        assert_eq!(
            (group_runs.get() - 2, item_runs.get() - 6),
            (groups * 2, items * 2),
            "{mode:?}"
        );
    }
}
