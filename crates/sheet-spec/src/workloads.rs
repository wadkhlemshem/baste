//! The benchmark workloads: for each, an app configuration and an input
//! script. They use only real input events aimed at the shared screen
//! geometry, so the same scripts run against every implementation of the app.

use crate::{Button, COLS, Config, Fanout, WINDOW_HEIGHT, WINDOW_WIDTH, cell_center, header_center};
use harness::{Input, Key, Script, click};

pub struct Workload {
    pub name: String,
    pub config: Config,
    pub script: Script,
}

/// Uncounted frames at the start of every script, so one-off costs such as
/// rasterizing glyphs for the first time stay out of the numbers.
const WARM_UP: usize = 3;

/// How often a discrete action (an edit, a sort, a click) is repeated. With
/// fewer counted frames, the median of a run moves by more than 5% between
/// runs on an otherwise quiet machine.
const REPEATS: usize = 100;

/// Counted frames in each phase of the phased session, and how many times
/// the three phases repeat.
pub const PHASE: usize = 30;
pub const PHASED_ROUNDS: usize = 3;

fn script() -> Script {
    let mut script = Script::new();
    for _ in 0..WARM_UP {
        script.setup([]);
    }
    script
}

fn digits(script: &mut Script, n: usize) {
    script.setup(
        n.to_string()
            .chars()
            .map(|c| Input::Key(Key::Char(c)))
            .collect::<Vec<_>>(),
    );
}

/// Every workload for one grid variant. Names are prefixed with `virt/` or
/// `full/` (every row built).
pub fn all(rows: usize, virtualized: bool) -> Vec<Workload> {
    let base = Config {
        rows,
        virtualized,
        fanout: Fanout::Count(1000),
        seed: 1,
        feed_per_sec: 0,
    };
    let plain = Config {
        fanout: Fanout::Count(0),
        ..base
    };
    let mut out = Vec::new();
    let mut add = |name: &str, config: Config, script: Script| {
        let grid = if virtualized { "virt" } else { "full" };
        out.push(Workload {
            name: format!("{grid}/{name}"),
            config,
            script,
        });
    };

    // Hover: a new cell under the cursor every frame.
    let mut s = script();
    for i in 0..120 {
        let (x, y) = cell_center((i / COLS as usize) % 30, (i % COLS as usize) as u16);
        s.frame([Input::CursorMoved { x, y }]);
    }
    add("hover", base, s);

    // Edit the source cell of a sheet with a known fan-out. Only the frame
    // that commits the edit counts.
    for (label, fanout) in [
        ("0", Fanout::Count(0)),
        ("10", Fanout::Count(10)),
        ("1000", Fanout::Count(1000)),
        ("all", Fanout::All),
    ] {
        let mut s = script();
        for i in 0..REPEATS {
            s.setup(click(cell_center(0, 0)));
            digits(&mut s, i + 2);
            s.frame([Input::Key(Key::Enter)]);
        }
        add(&format!("edit_fanout_{label}"), Config { fanout, ..base }, s);
    }

    // Type into one cell, a character per frame.
    let mut s = script();
    s.setup(click(cell_center(3, 3)));
    for i in 0..40u8 {
        s.frame([Input::Key(Key::Char(char::from(b'0' + i % 10)))]);
    }
    add("typing", base, s);

    // Live feed: 100 single-cell writes per second for three seconds.
    let mut s = script();
    for _ in 0..180 {
        s.frame([]);
    }
    add(
        "feed_100_per_sec",
        Config {
            feed_per_sec: 100,
            ..plain
        },
        s,
    );

    // Sort by a column, alternating direction.
    let mut s = script();
    for _ in 0..REPEATS {
        s.frame(click(header_center(5)));
    }
    add("sort", base, s);

    // Structural churn at the top of the sheet.
    let mut s = script();
    for _ in 0..REPEATS {
        s.frame(click(Button::InsertRow.center()));
    }
    add("insert_row", plain, s);
    let mut s = script();
    for _ in 0..REPEATS {
        s.frame(click(Button::DeleteRow.center()));
    }
    add("delete_row", plain, s);

    // Switch between two sheets: everything on screen is replaced.
    let mut s = script();
    for i in 0..REPEATS {
        s.frame(click(if i % 2 == 0 { Button::Sheet2 } else { Button::Sheet1 }.center()));
    }
    add("switch_sheet", base, s);

    // Scroll one wheel line per frame.
    let mut s = script();
    let (x, y) = cell_center(10, 5);
    s.setup([Input::CursorMoved { x, y }]);
    for _ in 0..120 {
        s.frame([Input::Scroll { lines: 1.0 }]);
    }
    add("scroll", base, s);

    // Drag-resize: shrink the window for 30 frames, then grow it back.
    let mut s = script();
    for i in (1..=30).chain((0..30).rev()) {
        s.frame([Input::Resize {
            width: WINDOW_WIDTH - 8 * i,
            height: WINDOW_HEIGHT - 4 * i,
        }]);
    }
    add("resize", base, s);

    // A session: every kind of interaction in turn, several times over. No
    // single frame time describes it; what counts is the total.
    let mut s = script();
    for round in 0..5 {
        for i in 0..30 {
            let at = round * 30 + i;
            let (x, y) = cell_center((at / COLS as usize) % 30, (at % COLS as usize) as u16);
            s.frame([Input::CursorMoved { x, y }]);
        }
        // Type into a cell nothing depends on, then into the source cell.
        for (row, col) in [(3, 3), (0, 0)] {
            s.frame(click(cell_center(row, col)));
            for digit in (round + 2).to_string().chars().chain("57".chars()) {
                s.frame([Input::Key(Key::Char(digit))]);
            }
            s.frame([Input::Key(Key::Enter)]);
        }
        for _ in 0..2 {
            s.frame(click(header_center(5)));
        }
        let (x, y) = cell_center(10, 5);
        s.frame([Input::CursorMoved { x, y }]);
        for lines in [1.0, -1.0] {
            for _ in 0..10 {
                s.frame([Input::Scroll { lines }]);
            }
        }
        for button in [Button::Sheet2, Button::Sheet1, Button::InsertRow, Button::DeleteRow] {
            s.frame(click(button.center()));
        }
    }
    add("mixed", base, s);

    // Edit the source cell of a sheet where one cell in every row depends on
    // it: as many changed cells as rows, and no two in the same row.
    let column = Config {
        fanout: Fanout::Column,
        ..base
    };
    let mut s = script();
    for i in 0..REPEATS {
        s.setup(click(cell_center(0, 0)));
        digits(&mut s, i + 2);
        s.frame([Input::Key(Key::Enter)]);
    }
    add("edit_column", column, s);

    // A session in phases that each suit a different granularity: a column
    // of values changing, everything being replaced, and one cell at a time.
    // Every phase counts `PHASE` frames, so the frame number gives the phase.
    let mut s = script();
    for round in 0..PHASED_ROUNDS {
        for i in 0..PHASE {
            s.setup(click(cell_center(0, 0)));
            digits(&mut s, round * PHASE + i + 2);
            s.frame([Input::Key(Key::Enter)]);
        }
        for i in 0..PHASE {
            s.frame(click(if i % 2 == 0 { Button::Sheet2 } else { Button::Sheet1 }.center()));
        }
        for i in 0..PHASE / 2 {
            let at = round * PHASE + i;
            let (x, y) = cell_center((at / COLS as usize) % 30, (at % COLS as usize) as u16);
            s.frame([Input::CursorMoved { x, y }]);
        }
        s.setup(click(cell_center(3, 3)));
        for i in 0..PHASE / 2 {
            s.frame([Input::Key(Key::Char(char::from(b'0' + (i % 10) as u8)))]);
        }
        s.setup([Input::Key(Key::Enter)]);
    }
    add("phased", column, s);

    out
}

/// The edit workload at each of the given fan-outs: how frame time depends
/// on the number of cells one edit changes. A fan-out must be smaller than
/// the number of cells in the sheet.
pub fn fanout_sweep(rows: usize, virtualized: bool, fanouts: &[usize]) -> Vec<Workload> {
    let grid = if virtualized { "virt" } else { "full" };
    fanouts
        .iter()
        .map(|&fanout| {
            let mut s = script();
            for i in 0..REPEATS {
                s.setup(click(cell_center(0, 0)));
                digits(&mut s, i + 2);
                s.frame([Input::Key(Key::Enter)]);
            }
            Workload {
                name: format!("{grid}/edit_fanout_{fanout}"),
                config: Config {
                    rows,
                    virtualized,
                    fanout: Fanout::Count(fanout),
                    seed: 1,
                    feed_per_sec: 0,
                },
                script: s,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_workload_has_frames_to_count_and_a_unique_name() {
        let workloads: Vec<Workload> = [true, false].into_iter().flat_map(|v| all(100, v)).collect();
        assert_eq!(workloads.len(), 2 * 16);
        let mut names: Vec<&str> = workloads.iter().map(|w| w.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), workloads.len());
        for w in &workloads {
            assert!(
                w.script.frames.iter().filter(|f| f.measured).count() >= 20,
                "{}",
                w.name
            );
            assert!(!w.script.frames[0].measured, "{} starts with warm-up", w.name);
            assert!(!w.name.contains(','), "names go into CSV unquoted");
        }
    }
}
