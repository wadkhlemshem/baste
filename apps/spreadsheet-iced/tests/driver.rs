//! Drives the Iced app through the headless driver. Needs a GPU adapter.

use std::time::Duration;

use harness::{Driver, Input, Key, Recorder, Script, Stage, StageLayer, click};
use sheet_spec::{Button, COLS, Config, Fanout, cell_center, header_center, inserted_value, visible_rows};
use spreadsheet_iced::IcedDriver;
use tracing_subscriber::layer::SubscriberExt;

fn config(virtualized: bool) -> Config {
    Config {
        rows: 200,
        virtualized,
        fanout: Fanout::Count(10),
        seed: 3,
        feed_per_sec: 0,
    }
}

/// Plays `script` on a fresh driver with stage collection installed.
fn play(config: Config, script: &Script) -> (IcedDriver, Recorder) {
    let mut driver = IcedDriver::new(config);
    let mut recorder = Recorder::new();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(StageLayer), || {
        driver.run(script, &mut recorder);
    });
    (driver, recorder)
}

fn type_text(script: &mut Script, text: &str) {
    for c in text.chars() {
        script.frame([Input::Key(Key::Char(c))]);
    }
}

/// The hovered cell as (display row, column).
fn hovered(driver: &IcedDriver) -> Option<(usize, u16)> {
    let id = driver.model().hovered()?;
    Some((driver.model().rows().iter().position(|&row| row == id.row)?, id.col))
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or_else(|_| panic!("not a number: {text:?}"))
}

#[test]
fn hovering_reaches_the_cell_under_the_cursor() {
    for virtualized in [true, false] {
        let mut script = Script::new();
        let (x, y) = cell_center(4, 2);
        script.frame([Input::CursorMoved { x, y }]);
        let (driver, _) = play(config(virtualized), &script);
        assert_eq!(hovered(&driver), Some((4, 2)), "virtualized: {virtualized}");
    }
}

#[test]
fn editing_the_source_cell_updates_its_dependents() {
    let mut script = Script::new();
    script.frame([]);
    let (driver, _) = play(config(true), &script);
    let before: Vec<f64> = (0..COLS).map(|col| number(driver.model().cell_text(0, col))).collect();

    let mut script = Script::new();
    script.frame(click(cell_center(0, 0)));
    type_text(&mut script, "50");
    script.frame([Input::Key(Key::Enter)]);
    let (driver, _) = play(config(true), &script);
    let app = driver.model();
    assert_eq!(app.editing(), None);
    assert_eq!(app.cell_text(0, 0), "50");
    // The source was 1, and every dependent is the source plus constants.
    for col in 1..=10 {
        assert_eq!(
            number(app.cell_text(0, col)),
            before[col as usize] + 49.0,
            "column {col}"
        );
    }
    assert_eq!(
        number(app.cell_text(0, 11)),
        before[11],
        "the 11th cell is not a dependent"
    );
}

#[test]
fn typing_shows_in_the_edit_buffer_and_escape_cancels() {
    let mut script = Script::new();
    script.frame(click(cell_center(2, 1)));
    type_text(&mut script, "12");
    script.frame([Input::Key(Key::Backspace)]);
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().editing().map(|(_, buffer)| buffer), Some("1"));

    script.frame([Input::Key(Key::Escape)]);
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().editing(), None);
}

#[test]
fn clicking_a_header_sorts_and_clicking_again_reverses() {
    let column = |driver: &IcedDriver| -> Vec<f64> {
        (0..driver.model().rows().len())
            .map(|row| number(driver.model().cell_text(row, 5)))
            .collect()
    };
    let mut script = Script::new();
    script.frame(click(header_center(5)));
    let (driver, _) = play(config(false), &script);
    let ascending = column(&driver);
    assert!(ascending.is_sorted(), "ascending after one click");
    assert!(ascending.first() < ascending.last());

    script.frame(click(header_center(5)));
    let (driver, _) = play(config(false), &script);
    assert!(
        column(&driver).is_sorted_by(|a, b| a >= b),
        "descending after two clicks"
    );
}

#[test]
fn toolbar_buttons_insert_delete_and_switch_sheets() {
    let mut script = Script::new();
    script.frame(click(Button::InsertRow.center()));
    script.frame(click(Button::InsertRow.center()));
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().rows().len(), 202);
    // Rows 200 and 201 are the 201st and 202nd the sheet has had; the later one is on top.
    assert_eq!(number(driver.model().cell_text(0, 3)), inserted_value(201, 3));
    assert_eq!(number(driver.model().cell_text(1, 3)), inserted_value(200, 3));

    script.frame(click(Button::DeleteRow.center()));
    script.frame(click(Button::DeleteRow.center()));
    script.frame(click(Button::DeleteRow.center()));
    // With a fan-out of 20, dependents reach into the second row.
    let (driver, _) = play(
        Config {
            fanout: Fanout::Count(20),
            ..config(true)
        },
        &script,
    );
    assert_eq!(driver.model().rows().len(), 199);
    // The original first row is gone. The 17th dependent, in what is now the
    // top row, read the source cell directly.
    assert_eq!(driver.model().cell_text(0, 5), "#ERR");

    let mut script = Script::new();
    script.frame(click(Button::Sheet2.center()));
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().active_sheet(), 1);
    script.frame(click(Button::Sheet1.center()));
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().active_sheet(), 0);
}

#[test]
fn scrolling_and_resizing_move_the_virtual_window() {
    let (x, y) = cell_center(5, 5);
    let mut script = Script::new();
    script.frame([Input::CursorMoved { x, y }, Input::Scroll { lines: 2.0 }]);
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().top_row(), 6);
    assert_eq!(driver.model().built_cells(), visible_rows(800.0) * COLS as usize);

    script.frame([Input::Resize {
        width: 1000,
        height: 600,
    }]);
    script.frame([Input::Scroll { lines: -10.0 }]);
    let (driver, _) = play(config(true), &script);
    assert_eq!(driver.model().top_row(), 0);
    assert_eq!(driver.model().built_cells(), visible_rows(600.0) * COLS as usize);

    let (driver, _) = play(config(false), &Script::new());
    assert_eq!(driver.model().built_cells(), 200 * COLS as usize);
}

#[test]
fn the_live_feed_writes_cells_as_virtual_time_passes() {
    let feeding = Config {
        fanout: Fanout::Count(0),
        feed_per_sec: 100,
        ..config(true)
    };
    let mut script = Script::new();
    for _ in 0..61 {
        script.frame([]);
    }
    let text = |driver: &IcedDriver| -> Vec<String> {
        (0..30)
            .flat_map(|row| (0..COLS).map(move |col| (row, col)))
            .map(|(r, c)| driver.model().cell_text(r, c).to_owned())
            .collect()
    };
    let (still, _) = play(
        Config {
            feed_per_sec: 0,
            ..feeding
        },
        &script,
    );
    let (fed, _) = play(feeding, &script);
    let changed = text(&still).iter().zip(text(&fed)).filter(|(a, b)| *a != b).count();
    // 100 writes in one second, onto 359 cells: some collide or rewrite the same value.
    assert!((60..=100).contains(&changed), "{changed} cells changed");
}

#[test]
fn a_frame_records_every_stage_it_went_through() {
    let (x, y) = cell_center(1, 1);
    let mut script = Script::new();
    script.frame([Input::CursorMoved { x, y }]);
    script.frame([]);
    let (_, recorder) = play(config(true), &script);
    let [hover, idle] = &recorder.samples[..] else {
        panic!("expected two samples")
    };
    for stage in [
        Stage::Input,
        Stage::State,
        Stage::Build,
        Stage::Layout,
        Stage::Paint,
        Stage::GpuSubmit,
        Stage::GpuComplete,
    ] {
        assert!(
            hover.stages[stage as usize] > Duration::ZERO,
            "{stage:?} missing from the hover frame"
        );
    }
    assert!(hover.total >= hover.stages.iter().sum());
    // Nothing changed, so Iced does not rebuild; it still draws.
    assert_eq!(idle.stages[Stage::Build as usize], Duration::ZERO);
    assert_eq!(idle.stages[Stage::Layout as usize], Duration::ZERO);
    assert!(idle.stages[Stage::Paint as usize] > Duration::ZERO);
}

#[test]
fn the_same_script_gives_the_same_pixels() {
    let mut script = Script::new();
    script.frame(click(cell_center(0, 0)));
    type_text(&mut script, "7");
    script.frame([Input::Key(Key::Enter)]);
    let (x, y) = cell_center(3, 3);
    script.frame([Input::CursorMoved { x, y }, Input::Scroll { lines: 1.0 }]);
    script.frame(click(header_center(2)));

    let shots: Vec<Vec<u8>> = (0..2).map(|_| play(config(true), &script).0.screenshot()).collect();
    assert_eq!(shots[0].len(), 1280 * 800 * 4);
    assert!(shots[0] == shots[1], "two runs of one script rendered different pixels");

    let (mut other, _) = play(
        config(true),
        &Script {
            frames: script.frames[..1].to_vec(),
        },
    );
    assert!(
        other.screenshot() != shots[0],
        "a different script should render differently"
    );
}
