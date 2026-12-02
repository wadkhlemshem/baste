//! The spreadsheet test app on Iced: the external reference the engine is
//! compared against.
//!
//! It is written the way an ordinary Iced app would be. All state is one
//! struct, every message goes through [`App::update`], and [`App::view`]
//! rebuilds the whole description of the screen. Cell text is kept as strings
//! in the state and refreshed from the recalc engine's changed-cell sets, so
//! `view` never formats numbers.

mod driver;

use std::time::Duration;

use iced::widget::{button, column, container, keyed_column, mouse_area, row, scrollable, text};
use iced::{Border, Color, Element, Fill, Theme, mouse};
use recalc::{CellId, Input, Sheet, generate};
use sheet_spec::{
    BUTTON_W, Button, COL_W, COLS, Config, Feed, HEADER_H, ROW_H, ROWS_PER_SCROLL_LINE, TEXT_SIZE, TOOLBAR_H,
    WINDOW_HEIGHT, column_name, inserted_value, visible_rows,
};

pub use driver::IcedDriver;

/// A key press, as far as the app cares about keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    Enter,
    Escape,
    Backspace,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Msg {
    Hover(CellId),
    /// A cell was clicked: start editing it with an empty buffer.
    Press(CellId),
    Key(KeyInput),
    /// A column header was clicked: sort by it, ascending first.
    Header(u16),
    Button(Button),
    /// Wheel lines over the virtualized grid; positive is toward later rows.
    Scrolled(f32),
    /// The window's height changed.
    Resized(f32),
    /// Virtual time advanced; applies live-feed writes that came due.
    Tick(Duration),
}

struct SheetState {
    sheet: Sheet,
    /// Display text per cell, indexed by `row id index * COLS + col`.
    text: Vec<String>,
    /// First row shown, when virtualized.
    top: usize,
    /// Column last sorted by, and whether descending.
    sort: Option<(u16, bool)>,
}

impl SheetState {
    fn new(config: &Config, seed: u64) -> Self {
        let sheet = generate(config.rows, COLS, config.fanout, seed).sheet;
        let mut state = SheetState {
            sheet,
            text: Vec::new(),
            top: 0,
            sort: None,
        };
        let all: Vec<CellId> = state
            .sheet
            .rows()
            .iter()
            .flat_map(|&row| (0..COLS).map(move |col| CellId { row, col }))
            .collect();
        state.refresh(&all);
        state
    }

    fn slot(id: CellId) -> usize {
        id.row.index() * COLS as usize + id.col as usize
    }

    fn refresh(&mut self, changed: &[CellId]) {
        for &id in changed {
            let slot = Self::slot(id);
            if slot >= self.text.len() {
                self.text.resize(slot + 1, String::new());
            }
            self.text[slot] = self.sheet.value(id).to_string();
        }
    }

    fn text(&self, id: CellId) -> &str {
        self.text.get(Self::slot(id)).map_or("", String::as_str)
    }
}

pub struct App {
    config: Config,
    sheets: [SheetState; 2],
    active: usize,
    hovered: Option<CellId>,
    editing: Option<(CellId, String)>,
    window_height: f32,
    feed: Option<Feed>,
}

impl App {
    pub fn new(config: Config) -> Self {
        App {
            sheets: [
                SheetState::new(&config, config.seed),
                SheetState::new(&config, config.seed + 1),
            ],
            active: 0,
            hovered: None,
            editing: None,
            window_height: WINDOW_HEIGHT as f32,
            feed: (config.feed_per_sec > 0).then(|| Feed::new(config.feed_per_sec, config.seed)),
            config,
        }
    }

    pub fn has_feed(&self) -> bool {
        self.feed.is_some()
    }

    pub fn active_sheet(&self) -> usize {
        self.active
    }

    pub fn row_count(&self) -> usize {
        self.sheets[self.active].sheet.rows().len()
    }

    /// First row shown, when virtualized.
    pub fn top_row(&self) -> usize {
        self.sheets[self.active].top
    }

    /// The hovered cell as (display row, column).
    pub fn hovered(&self) -> Option<(usize, u16)> {
        let id = self.hovered?;
        let row = self.sheets[self.active]
            .sheet
            .rows()
            .iter()
            .position(|&r| r == id.row)?;
        Some((row, id.col))
    }

    /// The text being typed into a cell, if one is being edited.
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_ref().map(|(_, buffer)| buffer.as_str())
    }

    /// Display text of the cell at a display row of the active sheet.
    pub fn cell_text(&self, display_row: usize, col: u16) -> &str {
        let state = &self.sheets[self.active];
        state.text(CellId {
            row: state.sheet.rows()[display_row],
            col,
        })
    }

    /// Cells `view` currently builds.
    pub fn built_cells(&self) -> usize {
        self.shown_rows().len() * COLS as usize
    }

    fn shown_rows(&self) -> std::ops::Range<usize> {
        let state = &self.sheets[self.active];
        let len = state.sheet.rows().len();
        if self.config.virtualized {
            let top = state.top.min(len);
            top..(top + visible_rows(self.window_height)).min(len)
        } else {
            0..len
        }
    }

    pub fn update(&mut self, msg: Msg) {
        let state = &mut self.sheets[self.active];
        match msg {
            Msg::Hover(id) => self.hovered = Some(id),
            Msg::Press(id) => self.editing = Some((id, String::new())),
            Msg::Key(key) => {
                let Some((id, buffer)) = &mut self.editing else { return };
                match key {
                    KeyInput::Char(c) => buffer.push(c),
                    KeyInput::Backspace => {
                        buffer.pop();
                    }
                    KeyInput::Escape => self.editing = None,
                    KeyInput::Enter => {
                        // A rejected entry (parse error, cycle) leaves the cell as it was.
                        if let Ok(changed) = state.sheet.set_text(*id, buffer) {
                            state.refresh(&changed);
                        }
                        self.editing = None;
                    }
                }
            }
            Msg::Header(col) => {
                let descending = matches!(state.sort, Some((c, false)) if c == col);
                state.sheet.sort_by(col, descending);
                state.sort = Some((col, descending));
            }
            Msg::Button(Button::InsertRow) => {
                let row = state.sheet.insert_row(0);
                for col in 0..COLS {
                    let id = CellId { row, col };
                    let value = inserted_value(row.index(), col);
                    if let Ok(changed) = state.sheet.set(id, Input::Num(value)) {
                        state.refresh(&changed);
                    }
                }
            }
            Msg::Button(Button::DeleteRow) => {
                if let Some(&row) = state.sheet.rows().first() {
                    let changed = state.sheet.delete_row(0);
                    state.refresh(&changed);
                    self.hovered = self.hovered.filter(|id| id.row != row);
                    self.editing = self.editing.take().filter(|(id, _)| id.row != row);
                }
            }
            Msg::Button(sheet @ (Button::Sheet1 | Button::Sheet2)) => {
                self.active = (sheet == Button::Sheet2) as usize;
                self.hovered = None;
                self.editing = None;
            }
            Msg::Scrolled(lines) => {
                let max = state
                    .sheet
                    .rows()
                    .len()
                    .saturating_sub(visible_rows(self.window_height));
                let target = state.top as f32 + lines * ROWS_PER_SCROLL_LINE as f32;
                state.top = (target.max(0.0) as usize).min(max);
            }
            Msg::Resized(height) => self.window_height = height,
            Msg::Tick(now) => {
                let Some(feed) = &mut self.feed else { return };
                for edit in feed.due(now) {
                    let Some(&row) = state.sheet.rows().get(edit.row) else {
                        continue;
                    };
                    if let Ok(changed) = state.sheet.set(CellId { row, col: edit.col }, Input::Num(edit.value)) {
                        state.refresh(&changed);
                    }
                }
            }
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

        let state = &self.sheets[self.active];
        let rows = state.sheet.rows()[self.shown_rows()].iter().map(|&row_id| {
            let cells = (0..COLS).map(move |col| {
                let id = CellId { row: row_id, col };
                let (content, background) = match &self.editing {
                    Some((editing, buffer)) if *editing == id => {
                        (buffer.as_str(), Some(Color::from_rgb8(0xFF, 0xF4, 0xC2)))
                    }
                    _ if self.hovered == Some(id) => (state.text(id), Some(Color::from_rgb8(0xD6, 0xE8, 0xFF))),
                    _ => (state.text(id), None),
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

        let body: Element<'_, Msg> = if self.config.virtualized {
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
