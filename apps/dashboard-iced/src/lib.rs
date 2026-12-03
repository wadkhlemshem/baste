//! The dashboard test app on Iced: the external reference the engine's
//! dashboard is compared against.
//!
//! It is written the way an ordinary Iced app would be: every message goes
//! through [`App::update`], and [`App::view`] rebuilds the whole description
//! of the window. State and behaviour are [`dash_spec::Model`], shared with
//! the engine's version, and the layout follows the same spec.
//!
//! Three things differ from the engine's version on purpose:
//!
//! - Hover highlights come from Iced's buttons, which restyle themselves from
//!   their own status without a message. That is the counterpart of the
//!   engine's hover styling.
//! - The spinner is a still square while the live switch is on. Iced's quads
//!   cannot be rotated.
//! - Every order row is built, in a plain keyed column, as the engine builds
//!   every row. No lazy or virtual list.

mod driver;
mod overview;
mod parts;
mod shell;

use std::time::Duration;

use dash_spec::Model;
use dash_spec::spec::Status;
use harness::Key;
use iced::{Element, Theme};

pub use driver::IcedDashDriver;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Msg {
    Nav(usize),
    Search,
    Key(Key),
    /// The export button.
    Menu,
    MenuItem,
    Segment(usize),
    Status(Status),
    Compare,
    Sort,
    Reset,
    Live,
    /// Virtual time advanced while the live switch is on.
    Tick(Duration),
    /// A press on something that only reacts to the pointer being over it.
    Nothing,
}

pub struct App {
    model: Model,
    /// The time of the frame being handled, which turning the live switch on
    /// needs.
    now: Duration,
    /// The order number and the amount of every order as text, made once.
    numbers: Vec<String>,
    amounts: Vec<String>,
}

impl App {
    /// A dashboard with `rows` orders and messages.
    pub fn new(rows: usize) -> Self {
        let model = Model::new(rows);
        let orders = || (0..rows as u32).map(|i| model.order(i));
        App {
            numbers: orders().map(|order| order.number_text()).collect(),
            amounts: orders().map(|order| order.amount()).collect(),
            model,
            now: Duration::ZERO,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Tells the app the time of the frame it is about to handle.
    pub fn set_now(&mut self, now: Duration) {
        self.now = now;
    }

    pub fn update(&mut self, msg: Msg) {
        let model = &mut self.model;
        match msg {
            Msg::Nav(item) => model.click_nav(item),
            Msg::Search => model.click_search(),
            Msg::Key(key) => model.key(key),
            Msg::Menu => model.toggle_menu(),
            Msg::MenuItem => model.click_menu_item(),
            Msg::Segment(segment) => model.select_segment(segment),
            Msg::Status(status) => model.toggle_status(status),
            Msg::Compare => model.toggle_compare(),
            Msg::Sort => model.toggle_sort(),
            Msg::Reset => model.reset(),
            Msg::Live => model.toggle_live(self.now),
            Msg::Tick(now) => model.advance(now),
            Msg::Nothing => {}
        }
    }

    pub fn view(&self) -> Element<'_, Msg> {
        shell::view(self)
    }

    pub fn theme(&self) -> Theme {
        Theme::Light
    }
}
