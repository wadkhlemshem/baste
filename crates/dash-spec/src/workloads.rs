//! The benchmark workloads of the dashboard: the interaction steps of the
//! gui-bench runner, as scripts of real input at the window points it uses.
//!
//! Where the runner alternates a toggle and pools both directions (which its
//! author flags as a flaw for actions that are not symmetric), each direction
//! is a workload of its own here: the other direction runs as uncounted
//! set-up frames in between.

use harness::{Input, Key, Script, click};

use crate::spec;

pub struct Workload {
    pub name: String,
    pub script: Script,
}

/// Uncounted frames at the start of every script.
const WARM_UP: usize = 3;
/// How often a discrete action is repeated.
const REPEATS: usize = 50;

/// Where the pointer rests between actions: the empty top bar.
const PARK: (f32, f32) = (500.0, 32.0);
const COMPARE: (f32, f32) = (1216.0, 426.0);
/// The "Refunded" checkbox.
const FILTER: (f32, f32) = (949.0, 384.0);
/// The "AMOUNT" column title.
const SORT: (f32, f32) = (264.0 + 848.0 + 90.0, 574.0);
const EXPORT: (f32, f32) = (1148.0, 32.0);
const SEARCH: (f32, f32) = (816.0, 32.0);
const LIVE: (f32, f32) = (996.0, 32.0);
/// Over the orders, where the runner scrolls.
const SCROLL: (f32, f32) = (760.0, 720.0);

fn nav(item: usize) -> (f32, f32) {
    (120.0, spec::NAV_TOP + spec::NAV_STRIDE * item as f32 + 20.0)
}

fn order_row(row: usize) -> (f32, f32) {
    (
        760.0,
        spec::TABLE_TOP + spec::TABLE_HEADER_HEIGHT + spec::ORDER_ROW_HEIGHT * (row as f32 + 0.5),
    )
}

fn script() -> Script {
    let mut script = Script::new();
    script.setup([Input::CursorMoved { x: PARK.0, y: PARK.1 }]);
    for _ in 1..WARM_UP {
        script.setup([]);
    }
    script
}

fn moved((x, y): (f32, f32)) -> [Input; 1] {
    [Input::CursorMoved { x, y }]
}

/// A toggle as two workloads: `on` counts the clicks at `point` that switch
/// it on, `off` the ones that switch it back.
fn toggle(out: &mut Vec<Workload>, on: &str, off: &str, point: (f32, f32), before: impl Fn(&mut Script)) {
    for (name, count_on) in [(on, true), (off, false)] {
        let mut s = script();
        before(&mut s);
        for _ in 0..REPEATS {
            if count_on {
                s.frame(click(point));
                s.setup(click(point));
            } else {
                s.setup(click(point));
                s.frame(click(point));
            }
        }
        out.push(Workload {
            name: format!("dash/{name}"),
            script: s,
        });
    }
}

/// Every dashboard workload. The number of rows is the app's, not the
/// script's: the same scripts run at every size.
pub fn all() -> Vec<Workload> {
    let mut out = Vec::new();
    let mut add = |name: &str, script: Script| {
        out.push(Workload {
            name: format!("dash/{name}"),
            script,
        })
    };

    // The pointer enters one element from another of the same kind.
    for (name, at, away) in [("hover_nav", nav(3), nav(5)), ("hover_row", order_row(1), order_row(3))] {
        let mut s = script();
        for i in 0..2 * REPEATS {
            s.frame(moved(if i % 2 == 0 { at } else { away }));
        }
        add(name, s);
    }

    // A key into the search input while the messages page shows: only the
    // input changes on screen.
    let mut s = script();
    s.setup(click(nav(spec::MESSAGES_ITEM)));
    s.setup(click(SEARCH));
    for _ in 0..REPEATS {
        s.frame([Input::Key(Key::Char('a'))]);
        s.setup([Input::Key(Key::Backspace)]);
    }
    add("key_type", s);

    // Wheel scrolling over the orders, down and back up.
    let mut s = script();
    s.setup(moved(SCROLL));
    for lines in [1.0, -1.0] {
        for _ in 0..REPEATS {
            s.frame([Input::Scroll { lines }]);
        }
    }
    add("scroll_wheel", s);

    // Resizing from 640x480 to 1200x800 and back, on both pages.
    for (name, page) in [("resize_overview", 0), ("resize_messages", spec::MESSAGES_ITEM)] {
        let mut s = script();
        s.setup(click(nav(page)));
        let steps = 28;
        for i in (0..=steps).chain((0..steps).rev()) {
            s.frame([Input::Resize {
                width: 640 + 20 * i,
                height: 480 + (320 * i) / steps,
            }]);
        }
        add(name, s);
    }

    // Four live values at 10 Hz and the spinner, for two seconds.
    let mut s = script();
    s.setup(click(LIVE));
    s.setup(moved(PARK));
    for _ in 0..120 {
        s.frame([]);
    }
    add("live", s);

    // A session: every kind of interaction in turn, several times over.
    let mut s = script();
    for round in 0..5 {
        for i in 0..20 {
            s.frame(moved(order_row((round + i) % 4)));
        }
        for i in 0..6 {
            s.frame(moved(nav(1 + (round + i) % 8)));
        }
        for point in [COMPARE, COMPARE, FILTER, FILTER, SORT, SORT, EXPORT, EXPORT] {
            s.frame(click(point));
        }
        s.frame(click(SEARCH));
        s.frame([Input::Key(Key::Char('z'))]);
        s.frame([Input::Key(Key::Backspace)]);
        s.frame(moved(SCROLL));
        for lines in [1.0, -1.0] {
            for _ in 0..10 {
                s.frame([Input::Scroll { lines }]);
            }
        }
        s.frame(click(nav(spec::MESSAGES_ITEM)));
        for _ in 0..5 {
            s.frame([Input::Scroll { lines: 1.0 }]);
        }
        s.frame(click(nav(0)));
        s.frame(click(LIVE));
        for _ in 0..12 {
            s.frame([]);
        }
        s.frame(click(LIVE));
    }
    add("mixed", s);

    let none = |_: &mut Script| {};
    toggle(&mut out, "compare_on", "compare_off", COMPARE, none);
    toggle(&mut out, "filter_hide", "filter_show", FILTER, none);
    toggle(&mut out, "sort", "unsort", SORT, none);
    toggle(&mut out, "menu_open", "menu_close", EXPORT, none);

    // A key that hides every order, and the backspace that restores them.
    for (name, count_hide) in [("search_hide", true), ("search_restore", false)] {
        let mut s = script();
        s.setup(click(SEARCH));
        for _ in 0..REPEATS {
            let (hide, restore) = ([Input::Key(Key::Char('z'))], [Input::Key(Key::Backspace)]);
            if count_hide {
                s.frame(hide);
                s.setup(restore);
            } else {
                s.setup(hide);
                s.frame(restore);
            }
        }
        out.push(Workload {
            name: format!("dash/{name}"),
            script: s,
        });
    }

    // A nav click that replaces the page, and the one that brings it back.
    for (name, count_to) in [("page_messages", true), ("page_overview", false)] {
        let mut s = script();
        for _ in 0..REPEATS {
            let (to, back) = (click(nav(spec::MESSAGES_ITEM)), click(nav(0)));
            if count_to {
                s.frame(to);
                s.setup(back);
            } else {
                s.setup(to);
                s.frame(back);
            }
        }
        out.push(Workload {
            name: format!("dash/{name}"),
            script: s,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Model;
    use crate::spec::{Page, Status};

    #[test]
    fn every_workload_has_frames_to_count_and_a_unique_name() {
        let workloads = all();
        assert_eq!(workloads.len(), 20);
        let mut names: Vec<&str> = workloads.iter().map(|w| w.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), workloads.len());
        for w in &workloads {
            assert!(
                w.script.frames.iter().filter(|f| f.measured).count() >= 50,
                "{}",
                w.name
            );
            assert!(!w.script.frames[0].measured, "{} starts with warm-up", w.name);
            assert!(!w.name.contains(','), "names go into CSV unquoted");
        }
    }

    #[test]
    fn the_points_match_the_spec_s_geometry() {
        assert_eq!(nav(0), (120.0, 100.0));
        assert_eq!(order_row(1), (760.0, 674.0));
        // The model agrees with what the search workload expects of a `z`.
        let mut model = Model::new(300);
        model.click_search();
        model.key(Key::Char('z'));
        assert!(model.shown_orders().is_empty());
        assert_eq!(model.page(), Page::Overview);
        assert!(model.status_shown(Status::Refunded));
    }
}
