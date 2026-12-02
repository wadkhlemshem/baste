//! The Iced spreadsheet in a window, for trying it by hand. Benchmarks use the
//! headless driver instead.

use iced::keyboard::{self, Key, key::Named};
use iced::{Subscription, window};
use sheet_spec::{Config, Fanout, KeyInput, WINDOW_HEIGHT, WINDOW_WIDTH};
use spreadsheet_iced::{App, Msg};

fn key(event: keyboard::Event) -> Option<Msg> {
    let keyboard::Event::KeyPressed { key, text, .. } = event else {
        return None;
    };
    let input = match key {
        Key::Named(Named::Enter) => KeyInput::Enter,
        Key::Named(Named::Escape) => KeyInput::Escape,
        Key::Named(Named::Backspace) => KeyInput::Backspace,
        _ => KeyInput::Char(text?.chars().next()?),
    };
    Some(Msg::Key(input))
}

fn subscription(_: &App) -> Subscription<Msg> {
    Subscription::batch([
        keyboard::listen().filter_map(key),
        window::resize_events().map(|(_, size)| Msg::Resized(size.height)),
    ])
}

fn main() -> iced::Result {
    let virtualized = !std::env::args().any(|arg| arg == "--unvirtualized");
    let config = Config {
        rows: 3000,
        virtualized,
        fanout: Fanout::Count(1000),
        seed: 1,
        feed_per_sec: 0,
    };
    iced::application(move || App::new(config), App::update, App::view)
        .title("Spreadsheet (Iced)")
        .theme(App::theme)
        .subscription(subscription)
        .window_size((WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32))
        .run()
}
