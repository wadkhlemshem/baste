//! Drives the Iced dashboard through its headless driver and checks it
//! against the spec's layout points and against the engine's dashboard.
//! Needs a GPU adapter.

use dash_spec::workloads;
use dashboard::{DashDriver, Mode};
use dashboard_iced::IcedDashDriver;
use harness::{Driver, Input, Recorder, Script};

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

fn pixel(driver: &mut IcedDashDriver, x: u32, y: u32) -> u32 {
    let pixels = driver.screenshot();
    let at = ((y * driver.size().0 + x) * 4) as usize;
    (pixels[at] as u32) << 16 | (pixels[at + 1] as u32) << 8 | pixels[at + 2] as u32
}

#[test]
fn the_layout_checks_pass_at_every_size() {
    let mut script = Script::new();
    script.frame([Input::CursorMoved { x: 500.0, y: 32.0 }]);
    for rows in [30, 300, 1000, 3000] {
        let mut driver = IcedDashDriver::new(rows);
        driver.run(&script, &mut Recorder::new());
        for (x, y, colour) in CHECKS {
            let found = pixel(&mut driver, x, y);
            assert_eq!(found, colour, "({x}, {y}) at {rows} rows: {found:06x}");
        }
    }
}

#[test]
fn every_workload_goes_through_the_same_states_as_on_the_engine() {
    for workload in workloads::all() {
        let mut iced = IcedDashDriver::new(300);
        let mut engine = DashDriver::new(300, Mode::Fine);
        for (i, frame) in workload.script.frames.iter().enumerate() {
            let step = Script {
                frames: vec![frame.clone()],
            };
            iced.run(&step, &mut Recorder::new());
            engine.run(&step, &mut Recorder::new());
            assert_eq!(
                iced.model().observable(),
                engine.model().observable(),
                "after frame {i} of {}",
                workload.name
            );
        }
    }
}
