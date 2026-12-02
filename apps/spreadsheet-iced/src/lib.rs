//! The spreadsheet test app on Iced: the external reference the engine is
//! compared against.
//!
//! It is written the way an ordinary Iced app would be. Every message goes
//! through [`App::update`], and [`App::view`] rebuilds the whole description
//! of the screen. The state and what each message does to it live in
//! [`sheet_spec::Model`], shared with the other implementations.

mod driver;

use std::time::Duration;

use iced::widget::{button, column, container, keyed_column, mouse_area, row, scrollable, text};
use iced::{Border, Color, Element, Fill, Theme, mouse};
use recalc::CellId;
use sheet_spec::{
    BUTTON_W, Button, COL_W, COLS, Config, HEADER_H, KeyInput, Model, ROW_H, TEXT_SIZE, TOOLBAR_H, column_name,
};

pub use driver::IcedDriver;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Msg {
    Hover(CellId),
    Press(CellId),
    Key(KeyInput),
    Header(u16),
    Button(Button),
    /// Wheel lines over the virtualized grid; positive is toward later rows.
    Scrolled(f32),
    /// The window's height changed.
    Resized(f32),
    /// Virtual time advanced.
    Tick(Duration),
}

pub struct App {
    model: Model,
}

impl App {
    pub fn new(config: Config) -> Self {
        App {
            model: Model::new(config),
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Hover(id) => self.model.hover(id),
            Msg::Press(id) => self.model.press(id),
            Msg::Key(key) => self.model.key(key),
            Msg::Header(col) => self.model.sort(col),
            Msg::Button(button) => self.model.button(button),
            Msg::Scrolled(lines) => self.model.scrolled(lines),
            Msg::Resized(height) => self.model.resized(height),
            Msg::Tick(now) => self.model.tick(now),
        }
    }

    pub fn view(&self) -> Element<'_, Msg> {
        let toolbar = row(Button::ALL.map(|b| {
            button(text(b.label()).size(TEXT_SIZE))
                .width(BUTTON_W)
                .height(TOOLBAR_H)
                .on_press(Msg::Button(b))
                .into()
        }));

        let header = row((0..COLS).map(|col| {
            let label = container(text(column_name(col)).size(TEXT_SIZE))
                .width(COL_W)
                .height(HEADER_H)
                .padding([0, 4])
                .style(|_| cell_style(Some(Color::from_rgb8(0xEE, 0xEE, 0xEE))));
            mouse_area(label).on_press(Msg::Header(col)).into()
        }));

        let model = &self.model;
        let rows = model.rows()[model.shown_rows()].iter().map(|&row_id| {
            let cells = (0..COLS).map(move |col| {
                let id = CellId { row: row_id, col };
                let (content, background) = match model.editing() {
                    Some((editing, buffer)) if editing == id => (buffer, Some(Color::from_rgb8(0xFF, 0xF4, 0xC2))),
                    _ if model.hovered() == Some(id) => (model.text(id), Some(Color::from_rgb8(0xD6, 0xE8, 0xFF))),
                    _ => (model.text(id), None),
                };
                let cell = container(text(content).size(TEXT_SIZE))
                    .width(COL_W)
                    .height(ROW_H)
                    .padding([0, 4])
                    .style(move |_| cell_style(background));
                mouse_area(cell)
                    .on_enter(Msg::Hover(id))
                    .on_press(Msg::Press(id))
                    .into()
            });
            (row_id, row(cells).into())
        });
        let grid = keyed_column(rows);

        let body: Element<'_, Msg> = if model.virtualized() {
            mouse_area(container(grid).width(Fill).height(Fill))
                .on_scroll(|delta| {
                    let lines = match delta {
                        mouse::ScrollDelta::Lines { y, .. } => -y,
                        // Matches the scroll container, which moves 60 px per line.
                        mouse::ScrollDelta::Pixels { y, .. } => -y / 60.0,
                    };
                    Msg::Scrolled(lines)
                })
                .into()
        } else {
            scrollable(grid).width(Fill).height(Fill).into()
        };

        column![toolbar, header, body].into()
    }

    pub fn theme(&self) -> Theme {
        Theme::Light
    }
}

fn cell_style(background: Option<Color>) -> container::Style {
    container::Style {
        background: background.map(Into::into),
        border: Border {
            color: Color::from_rgb8(0xDD, 0xDD, 0xDD),
            width: 1.0,
            ..Border::default()
        },
        ..container::Style::default()
    }
}
