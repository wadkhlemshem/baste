//! The engine's spreadsheet in a window, for trying it by hand. Benchmarks
//! use the headless driver instead.

use platform::{App, Key};
use sheet_spec::{Config, Fanout, KeyInput, Model, WINDOW_HEIGHT, WINDOW_WIDTH};

fn main() -> Result<(), platform::EventLoopError> {
    let virtualized = !std::env::args().any(|arg| arg == "--unvirtualized");
    let config = Config {
        rows: 3000,
        virtualized,
        fanout: Fanout::Count(1000),
        seed: 1,
        feed_per_sec: 0,
    };
    platform::run(App {
        title: "Spreadsheet (engine, coarse)",
        size: (WINDOW_WIDTH, WINDOW_HEIGHT),
        state: Model::new(config),
        view: spreadsheet::view,
        on_key: |model, key| {
            model.key(match key {
                Key::Char(c) => KeyInput::Char(c),
                Key::Enter => KeyInput::Enter,
                Key::Escape => KeyInput::Escape,
                Key::Backspace => KeyInput::Backspace,
            })
        },
        on_resize: Model::resized,
    })
}
