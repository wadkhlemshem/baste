//! The engine app, in every mode, and the Iced app must end every benchmark
//! script in the same state, and the engine's modes must draw the same pixels. Needs a GPU adapter.

use harness::{Driver, Input, Key, Recorder, Script, click};
use sheet_spec::{Config, Fanout, cell_center, workloads};
use spreadsheet::{EngineDriver, Mode};
use spreadsheet_iced::IcedDriver;

const ROWS: usize = 200;

fn check(virtualized: bool) {
    for workload in workloads::all(ROWS, virtualized) {
        // Compare part-way through as well as at the end, so that two
        // differences cannot cancel out.
        let len = workload.script.frames.len();
        for upto in [len / 3, len * 2 / 3, len] {
            let script = Script {
                frames: workload.script.frames[..upto].to_vec(),
            };
            let mut iced = IcedDriver::new(workload.config);
            iced.run(&script, &mut Recorder::new());
            let expected = iced.model().observable();
            let mut pixels = Vec::new();
            for mode in [Mode::Coarse, Mode::Fine, Mode::SplitToDepth(1), Mode::SplitToDepth(2)] {
                let mut engine = EngineDriver::new(workload.config, mode);
                engine.run(&script, &mut Recorder::new());
                let actual = engine.model().observable();
                assert!(
                    expected == actual,
                    "{} in {mode:?} differs after {upto} of {len} frames:\n\
                     iced:   sheet {} top {} hovered {:?} editing {:?}\n\
                     engine: sheet {} top {} hovered {:?} editing {:?}\n\
                     rows equal: {}, cells equal: {}",
                    workload.name,
                    expected.active_sheet,
                    expected.top_row,
                    expected.hovered,
                    expected.editing,
                    actual.active_sheet,
                    actual.top_row,
                    actual.hovered,
                    actual.editing,
                    expected.rows == actual.rows,
                    expected.cells == actual.cells,
                );
                pixels.push(engine.screenshot());
            }
            // Which boundaries are active must not change what is drawn.
            for other in &pixels[1..] {
                assert!(
                    pixels[0] == *other,
                    "{}: two modes drew different pixels after {upto} frames",
                    workload.name
                );
            }
        }
    }
}

#[test]
fn virtualized_workloads_end_in_the_same_state_as_on_iced() {
    check(true);
}

#[test]
fn full_grid_workloads_end_in_the_same_state_as_on_iced() {
    check(false);
}

#[test]
fn input_in_the_very_first_frame_is_handled() {
    let config = Config {
        rows: ROWS,
        virtualized: true,
        fanout: Fanout::Count(10),
        seed: 1,
        feed_per_sec: 0,
    };
    let mut script = Script::new();
    script.frame(click(cell_center(2, 1)));
    script.frame([Input::Key(Key::Char('4')), Input::Key(Key::Char('2'))]);
    let mut iced = IcedDriver::new(config);
    iced.run(&script, &mut Recorder::new());
    for mode in [Mode::Coarse, Mode::Fine, Mode::SplitToDepth(1), Mode::SplitToDepth(2)] {
        let mut engine = EngineDriver::new(config, mode);
        engine.run(&script, &mut Recorder::new());
        assert_eq!(engine.model().editing().map(|(_, buffer)| buffer), Some("42"));
        assert!(iced.model().observable() == engine.model().observable());
    }
}
