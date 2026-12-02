//! The spreadsheet test app on the engine.
//!
//! The state and behaviour are [`sheet_spec::Model`], shared with the Iced
//! version. This crate is only the UI layer: [`view`] describes the screen
//! for a model, with handlers that call the model's methods.

mod driver;

use baste_core::{Color, El, column, keyed_column, row, scroll, text};
use recalc::CellId;
use sheet_spec::{BUTTON_W, Button, COL_W, COLS, HEADER_H, Model, ROW_H, TEXT_SIZE, TOOLBAR_H, column_name};

pub use driver::EngineDriver;

const GRID_LINE: Color = Color::rgb8(0xDD, 0xDD, 0xDD);
const HEADER: Color = Color::rgb8(0xEE, 0xEE, 0xEE);
const HOVERED: Color = Color::rgb8(0xD6, 0xE8, 0xFF);
const EDITING: Color = Color::rgb8(0xFF, 0xF4, 0xC2);
const BUTTON: Color = Color::rgb8(0x58, 0x65, 0xF2);

/// A grid cell: a fixed-size box around one line of text.
fn cell<'a>(content: &'a str, width: f32, height: f32) -> El<'a, Model> {
    row([text(content).size(TEXT_SIZE)])
        .width(width)
        .height(height)
        .padding(4.0, 0.0)
        .border(1.0, GRID_LINE)
}

pub fn view(model: &Model) -> El<'_, Model> {
    let toolbar = row(Button::ALL.map(|button| {
        row([text(button.label()).size(TEXT_SIZE).color(Color::WHITE)])
            .width(BUTTON_W)
            .height(TOOLBAR_H)
            .padding(10.0, 8.0)
            .background(BUTTON)
            .radius(2.0)
            .on_press(move |model: &mut Model| model.button(button))
    }));

    let names: &'static [String] = column_names();
    let header = row((0..COLS).map(|col| {
        cell(&names[col as usize], COL_W, HEADER_H)
            .background(HEADER)
            .on_press(move |model: &mut Model| model.sort(col))
    }));

    let rows = model.rows()[model.shown_rows()].iter().map(|&row_id| {
        let cells = (0..COLS).map(move |col| {
            let id = CellId { row: row_id, col };
            let (content, background) = match model.editing() {
                Some((editing, buffer)) if editing == id => (buffer, Some(EDITING)),
                _ if model.hovered() == Some(id) => (model.text(id), Some(HOVERED)),
                _ => (model.text(id), None),
            };
            cell(content, COL_W, ROW_H)
                .background(background)
                .on_enter(move |model: &mut Model| model.hover(id))
                .on_press(move |model: &mut Model| model.press(id))
        });
        (row_id.index() as u64, row(cells))
    });
    let grid = keyed_column(rows);

    let body = if model.virtualized() {
        column([grid])
            .fill()
            .on_scroll(|model: &mut Model, lines| model.scrolled(lines))
    } else {
        scroll(grid).fill()
    };

    column([toolbar, header, body])
}

/// Column header labels, which never change.
fn column_names() -> &'static [String] {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| (0..COLS).map(column_name).collect())
}
