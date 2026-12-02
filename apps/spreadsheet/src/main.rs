//! The engine's spreadsheet in a window, for trying it by hand. Benchmarks
//! use the headless driver instead.
//!
//! `--fine` splits every candidate boundary; the default is `coarse`.
//! `--unvirtualized` builds all 3,000 rows.

use platform::{App, Key};
use sheet_spec::{Config, Fanout, KeyInput, Model, WINDOW_HEIGHT, WINDOW_WIDTH};
use spreadsheet::{Mode, Store};

fn main() -> Result<(), platform::EventLoopError> {
    let flag = |name: &str| std::env::args().any(|arg| arg == name);
    let mode = if flag("--fine") { Mode::Fine } else { Mode::Coarse };
    let config = Config {
        rows: 3000,
        virtualized: !flag("--unvirtualized"),
        fanout: Fanout::Count(1000),
        seed: 1,
        feed_per_sec: 0,
    };

    // The store is created by `mount` and then used by `sync`.
    let store = std::rc::Rc::new(std::cell::OnceCell::new());
    let mounted = store.clone();
    platform::run(App {
        title: "Spreadsheet (engine)",
        size: (WINDOW_WIDTH, WINDOW_HEIGHT),
        mode,
        state: Model::new(config),
        mount: Box::new(move |model, rt| {
            let store = mounted.get_or_init(|| Store::new(model, rt)).clone();
            Box::new(spreadsheet::view(store))
        }),
        sync: Box::new(move |model, rt| {
            if let Some(store) = store.get() {
                store.sync(model, rt);
            }
        }),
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
