//! Drives the dashboard through its headless driver at the window points the
//! gui-bench runner uses, and checks the model and the pixels. Needs a GPU
//! adapter.

use dash_spec::spec::{self, Page, Status};
use dashboard::{DashDriver, Mode};
use harness::{Driver, Input, Key, Recorder, Script, click};

const MODES: [Mode; 5] = [
    Mode::Coarse,
    Mode::SplitToDepth(1),
    Mode::SplitToDepth(2),
    Mode::SplitToDepth(3),
    Mode::Fine,
];

/// Where the runner rests the pointer: the empty top bar.
const PARK: (f32, f32) = (500.0, 32.0);

/// The runner's layout check: window points and the colours they must have.
const CHECKS: [(u32, u32, u32); 9] = [
    (120, 600, 0x111827),
    (600, 10, 0xffffff),
    (252, 400, 0xf3f4f6),
    (700, 104, 0xffffff),
    (500, 250, 0xffffff),
    (1100, 574, 0xf9fafb),
    (1060, 674, 0xffffff),
    (200, 232, 0x111827),
    (200, 100, 0x1f2937),
];

fn play(rows: usize, mode: Mode, script: &Script) -> DashDriver {
    let mut driver = DashDriver::new(rows, mode);
    driver.run(script, &mut Recorder::new());
    driver
}

fn park() -> Input {
    Input::CursorMoved { x: PARK.0, y: PARK.1 }
}

fn pixel(driver: &DashDriver, x: u32, y: u32) -> u32 {
    let pixels = driver.screenshot();
    let at = ((y * driver.size().0 + x) * 4) as usize;
    (pixels[at] as u32) << 16 | (pixels[at + 1] as u32) << 8 | pixels[at + 2] as u32
}

/// The window y of the top of nav item `i`, and of order row `r`.
fn nav_top(i: u32) -> u32 {
    80 + 44 * i
}

fn row_top(r: u32) -> u32 {
    596 + 52 * r
}

#[test]
fn the_layout_checks_pass_at_every_size_in_every_configuration() {
    let mut script = Script::new();
    script.frame([park()]);
    for rows in [30, 300, 1000, 3000] {
        for mode in MODES {
            let driver = play(rows, mode, &script);
            for (x, y, colour) in CHECKS {
                assert_eq!(pixel(&driver, x, y), colour, "({x}, {y}) at {rows} rows in {mode:?}");
            }
        }
    }
}

#[test]
fn hovering_recolours_a_nav_item_and_an_order_row_and_leaving_restores_them() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let mut script = Script::new();
        script.frame([Input::CursorMoved {
            x: 120.0,
            y: (nav_top(3) + 20) as f32,
        }]);
        let driver = play(30, mode, &script);
        assert_eq!(pixel(&driver, 215, nav_top(3) + 20), spec::NAV_HOVER);
        assert_eq!(pixel(&driver, 215, nav_top(5) + 20), spec::SIDEBAR_BG);
        // The active item does not take the hover colour.
        script.frame([Input::CursorMoved {
            x: 120.0,
            y: (nav_top(0) + 20) as f32,
        }]);
        let driver = play(30, mode, &script);
        assert_eq!(pixel(&driver, 215, nav_top(0) + 20), spec::NAV_ACTIVE);
        assert_eq!(pixel(&driver, 215, nav_top(3) + 20), spec::SIDEBAR_BG);

        let mut script = Script::new();
        script.frame([Input::CursorMoved {
            x: 760.0,
            y: (row_top(1) + 26) as f32,
        }]);
        let driver = play(30, mode, &script);
        assert_eq!(pixel(&driver, 1060, row_top(1) + 26), spec::ROW_HOVER);
        assert_eq!(pixel(&driver, 1060, row_top(2) + 26), spec::CARD_BG);
        script.frame([Input::CursorMoved {
            x: 760.0,
            y: (row_top(3) + 26) as f32,
        }]);
        let driver = play(30, mode, &script);
        assert_eq!(pixel(&driver, 1060, row_top(1) + 26), spec::CARD_BG);
        assert_eq!(pixel(&driver, 1060, row_top(3) + 26), spec::ROW_HOVER);
    }
}

#[test]
fn the_runner_s_click_points_reach_their_controls() {
    for mode in [Mode::Coarse, Mode::Fine] {
        // The compare switch.
        let mut script = Script::new();
        script.frame(click((1216.0, 426.0)));
        let driver = play(30, mode, &script);
        assert!(driver.model().compare(), "{mode:?}");
        // With compare on, a slot holds a previous-period bar at its left.
        let bar_x = spec::PLOT_X as u32 + 3 + 4;
        assert_eq!(pixel(&driver, bar_x, spec::PLOT_BOTTOM as u32 - 5), spec::BAR_PREVIOUS);

        // The "Refunded" checkbox.
        let mut script = Script::new();
        script.frame(click((949.0, 384.0)));
        let driver = play(30, mode, &script);
        assert!(!driver.model().status_shown(Status::Refunded));
        assert_eq!(&driver.model().shown_orders()[..3], [0, 2, 3]);

        // The amount title.
        let mut script = Script::new();
        script.frame(click((264.0 + 848.0 + 90.0, 574.0)));
        let driver = play(30, mode, &script);
        assert!(driver.model().sorted());
        script.frame(click((264.0 + 848.0 + 90.0, 574.0)));
        assert!(!play(30, mode, &script).model().sorted());

        // The export button opens the menu over the content; an item closes it.
        let mut script = Script::new();
        script.frame(click((1148.0, 32.0)));
        script.frame([park()]);
        let driver = play(30, mode, &script);
        assert!(driver.model().menu_open());
        assert_eq!(
            pixel(&driver, 1250, 70),
            spec::CARD_BG,
            "the menu covers the page background"
        );
        script.frame([Input::CursorMoved { x: 1180.0, y: 76.0 }]);
        let driver = play(30, mode, &script);
        assert_eq!(pixel(&driver, 1250, 76), spec::MENU_HOVER);
        script.frame(click((1180.0, 76.0)));
        script.frame([park()]);
        let driver = play(30, mode, &script);
        assert!(!driver.model().menu_open());
        assert_eq!(pixel(&driver, 1250, 70), spec::PAGE_BG);
    }
}

#[test]
fn search_hides_and_restores_the_orders() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let mut script = Script::new();
        script.frame(click((816.0, 32.0)));
        script.frame([Input::Key(Key::Char('z'))]);
        let driver = play(300, mode, &script);
        assert_eq!((driver.model().search(), driver.model().shown_orders().len()), ("z", 0));
        // With no rows, the page background shows where the first row was.
        assert_eq!(pixel(&driver, 1060, row_top(1) + 26), spec::PAGE_BG);
        script.frame([Input::Key(Key::Backspace)]);
        let driver = play(300, mode, &script);
        assert_eq!(driver.model().shown_orders().len(), 300);
        assert_eq!(pixel(&driver, 1060, row_top(1) + 26), spec::CARD_BG);
    }
}

#[test]
fn nav_items_switch_pages_and_back() {
    for mode in [Mode::Coarse, Mode::Fine] {
        let mut script = Script::new();
        script.frame(click((120.0, (nav_top(6) + 20) as f32)));
        script.frame([park()]);
        let driver = play(30, mode, &script);
        assert_eq!(driver.model().page(), Page::Messages);
        assert_eq!(pixel(&driver, 200, nav_top(6) + 5), spec::NAV_ACTIVE);
        // A message card starts at the top of the content.
        assert_eq!(pixel(&driver, 700, 64 + 24 + 8), spec::CARD_BG);

        script.frame(click((120.0, (nav_top(3) + 20) as f32)));
        assert_eq!(play(30, mode, &script).model().page(), Page::Empty);
        script.frame(click((120.0, (nav_top(0) + 20) as f32)));
        script.frame([park()]);
        let driver = play(30, mode, &script);
        assert_eq!(driver.model().page(), Page::Overview);
        for (x, y, colour) in CHECKS {
            assert_eq!(pixel(&driver, x, y), colour, "({x}, {y}) after coming back in {mode:?}");
        }
    }
}

#[test]
fn the_live_switch_runs_the_metric_values_and_the_spinner() {
    let mut script = Script::new();
    script.frame(click((996.0, 32.0)));
    for _ in 0..30 {
        script.frame([]);
    }
    let driver = play(30, Mode::Fine, &script);
    assert!(driver.model().live());
    // Thirty frames at 60 Hz are half a second: five ticks.
    assert_eq!(driver.model().tick(), 5);
    // The spinner shows in its place in the top bar.
    assert_eq!(pixel(&driver, spec::SPINNER_X as u32 + 12, 32), spec::PRIMARY);
    script.frame(click((996.0, 32.0)));
    script.frame([park()]);
    let driver = play(30, Mode::Fine, &script);
    assert!(!driver.model().live());
    assert_eq!(pixel(&driver, spec::SPINNER_X as u32 + 12, 32), spec::TOPBAR_BG);
}

#[test]
fn every_configuration_draws_the_same_pixels_through_a_session() {
    let mut script = Script::new();
    script.frame(click((1216.0, 426.0)));
    script.frame(click((949.0, 384.0)));
    script.frame(click((264.0 + 848.0 + 90.0, 574.0)));
    script.frame([Input::CursorMoved { x: 760.0, y: 720.0 }, Input::Scroll { lines: 3.0 }]);
    script.frame(click((996.0, 32.0)));
    script.frame([]);
    script.frame(click((816.0, 32.0)));
    script.frame([Input::Key(Key::Char('s'))]);
    script.frame(click((1148.0, 32.0)));
    script.frame([Input::Resize {
        width: 1000,
        height: 700,
    }]);
    let stops = [3, 6, 8, script.frames.len()];
    for upto in stops {
        let part = Script {
            frames: script.frames[..upto].to_vec(),
        };
        let shots: Vec<Vec<u8>> = MODES.iter().map(|&mode| play(300, mode, &part).screenshot()).collect();
        for (mode, shot) in MODES.iter().zip(&shots).skip(1) {
            assert!(shots[0] == *shot, "{mode:?} differs from coarse after {upto} frames");
        }
    }
    // The messages page too, where text wraps.
    let mut script = Script::new();
    script.frame(click((120.0, (nav_top(6) + 20) as f32)));
    script.frame([Input::CursorMoved { x: 760.0, y: 400.0 }, Input::Scroll { lines: 5.0 }]);
    script.frame([Input::Resize {
        width: 900,
        height: 700,
    }]);
    let shots: Vec<Vec<u8>> = MODES
        .iter()
        .map(|&mode| play(300, mode, &script).screenshot())
        .collect();
    for (mode, shot) in MODES.iter().zip(&shots).skip(1) {
        assert!(shots[0] == *shot, "{mode:?} differs from coarse on the messages page");
    }
}

#[test]
fn every_configuration_draws_the_same_pixels_after_every_frame_of_every_workload() {
    for workload in dash_spec::workloads::all() {
        let mut drivers: Vec<DashDriver> = MODES.iter().map(|&mode| DashDriver::new(300, mode)).collect();
        for (i, frame) in workload.script.frames.iter().enumerate() {
            let step = Script {
                frames: vec![frame.clone()],
            };
            let shots: Vec<Vec<u8>> = drivers
                .iter_mut()
                .map(|driver| {
                    driver.run(&step, &mut Recorder::new());
                    driver.screenshot()
                })
                .collect();
            for (mode, shot) in MODES.iter().zip(&shots).skip(1) {
                assert!(
                    shots[0] == *shot,
                    "{mode:?} differs from coarse after frame {i} of {}",
                    workload.name
                );
            }
        }
    }
}
