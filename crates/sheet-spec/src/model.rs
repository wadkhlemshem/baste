//! The spreadsheet app's state and behaviour, independent of any UI
//! framework. A UI layer shows a [`Model`] and calls its methods from event
//! handlers; what the methods do is the same for every implementation, so a
//! benchmark script leaves every implementation in the same state.

use std::ops::Range;
use std::time::Duration;

use recalc::{CellId, Input, RowId, Sheet, generate};

use crate::{Button, COLS, Config, Feed, ROWS_PER_SCROLL_LINE, WINDOW_HEIGHT, inserted_value, visible_rows};

/// A key press, as far as the app cares about keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    Enter,
    Escape,
    Backspace,
}

struct SheetState {
    sheet: Sheet,
    /// Display text per cell, indexed by `row id index * COLS + col`. Kept
    /// here, and refreshed from the recalc engine's changed-cell sets, so
    /// that showing a cell never formats a number.
    text: Vec<String>,
    /// First row shown, when virtualized.
    top: usize,
    /// Column last sorted by, and whether descending.
    sort: Option<(u16, bool)>,
    /// Cells whose text changed since [`Model::take_changed`] was last called.
    /// Only recorded once [`Model::track_changes`] has been called.
    changed: Vec<CellId>,
    tracking: bool,
}

impl SheetState {
    fn new(config: &Config, seed: u64) -> Self {
        let sheet = generate(config.rows, COLS, config.fanout, seed).sheet;
        let mut state = SheetState {
            sheet,
            text: Vec::new(),
            top: 0,
            sort: None,
            changed: Vec::new(),
            tracking: false,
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
        if self.tracking {
            self.changed.extend_from_slice(changed);
        }
    }

    fn text(&self, id: CellId) -> &str {
        self.text.get(Self::slot(id)).map_or("", String::as_str)
    }
}

pub struct Model {
    config: Config,
    sheets: [SheetState; 2],
    active: usize,
    hovered: Option<CellId>,
    editing: Option<(CellId, String)>,
    window_height: f32,
    feed: Option<Feed>,
}

/// Everything a user could see of a [`Model`], for comparing implementations.
#[derive(Debug, Clone, PartialEq)]
pub struct Observable {
    pub active_sheet: usize,
    /// Row ids of the active sheet in display order.
    pub rows: Vec<RowId>,
    /// Text of every cell of the active sheet, row by row in display order.
    pub cells: Vec<String>,
    pub hovered: Option<CellId>,
    pub editing: Option<(CellId, String)>,
    pub top_row: usize,
}

impl Model {
    pub fn new(config: Config) -> Self {
        Model {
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

    // ---- What a UI shows.

    pub fn virtualized(&self) -> bool {
        self.config.virtualized
    }

    pub fn has_feed(&self) -> bool {
        self.feed.is_some()
    }

    pub fn active_sheet(&self) -> usize {
        self.active
    }

    /// Row ids of the active sheet in display order.
    pub fn rows(&self) -> &[RowId] {
        self.sheets[self.active].sheet.rows()
    }

    /// The display rows a UI should build: those on screen when virtualized,
    /// otherwise all of them.
    pub fn shown_rows(&self) -> Range<usize> {
        let len = self.rows().len();
        if self.config.virtualized {
            let top = self.top_row().min(len);
            top..(top + visible_rows(self.window_height)).min(len)
        } else {
            0..len
        }
    }

    /// Cells a UI builds for [`Model::shown_rows`].
    pub fn built_cells(&self) -> usize {
        self.shown_rows().len() * COLS as usize
    }

    /// First row shown, when virtualized.
    pub fn top_row(&self) -> usize {
        self.sheets[self.active].top
    }

    pub fn hovered(&self) -> Option<CellId> {
        self.hovered
    }

    /// The cell being edited and the text typed into it so far.
    pub fn editing(&self) -> Option<(CellId, &str)> {
        self.editing.as_ref().map(|(id, buffer)| (*id, buffer.as_str()))
    }

    /// Display text of a cell of the active sheet.
    pub fn text(&self, id: CellId) -> &str {
        self.sheets[self.active].text(id)
    }

    /// Display text of a cell of either sheet.
    pub fn sheet_text(&self, sheet: usize, id: CellId) -> &str {
        self.sheets[sheet].text(id)
    }

    /// Starts recording which cells' text changes, for a UI layer that keeps
    /// its own copy of cell text. Every existing cell is recorded as changed,
    /// so the first [`Model::take_changed`] reports them all.
    pub fn track_changes(&mut self) {
        for state in &mut self.sheets {
            state.tracking = true;
            let rows = state.sheet.rows();
            state.changed = rows
                .iter()
                .flat_map(|&row| (0..COLS).map(move |col| CellId { row, col }))
                .collect();
        }
    }

    /// The cells whose text changed since the last call, as (sheet, cell),
    /// possibly with repeats. Empty unless [`Model::track_changes`] was called.
    pub fn take_changed(&mut self) -> Vec<(usize, CellId)> {
        let mut out = Vec::new();
        for (index, sheet) in self.sheets.iter_mut().enumerate() {
            out.extend(sheet.changed.drain(..).map(|id| (index, id)));
        }
        out
    }

    /// Display text of the cell at a display row of the active sheet.
    pub fn cell_text(&self, display_row: usize, col: u16) -> &str {
        self.text(CellId {
            row: self.rows()[display_row],
            col,
        })
    }

    pub fn observable(&self) -> Observable {
        let rows = self.rows().to_vec();
        Observable {
            active_sheet: self.active,
            cells: rows
                .iter()
                .flat_map(|&row| (0..COLS).map(move |col| CellId { row, col }))
                .map(|id| self.text(id).to_owned())
                .collect(),
            rows,
            hovered: self.hovered,
            editing: self.editing.clone(),
            top_row: self.top_row(),
        }
    }

    // ---- What event handlers call.

    /// The cursor moved onto a cell.
    pub fn hover(&mut self, id: CellId) {
        self.hovered = Some(id);
    }

    /// A cell was clicked: start editing it with an empty buffer.
    pub fn press(&mut self, id: CellId) {
        self.editing = Some((id, String::new()));
    }

    pub fn key(&mut self, key: KeyInput) {
        let state = &mut self.sheets[self.active];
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

    /// A column header was clicked: sort by it, ascending first, then toggling.
    pub fn sort(&mut self, col: u16) {
        let state = &mut self.sheets[self.active];
        let descending = matches!(state.sort, Some((c, false)) if c == col);
        state.sheet.sort_by(col, descending);
        state.sort = Some((col, descending));
    }

    pub fn button(&mut self, button: Button) {
        let state = &mut self.sheets[self.active];
        match button {
            Button::InsertRow => {
                let row = state.sheet.insert_row(0);
                for col in 0..COLS {
                    let value = inserted_value(row.index(), col);
                    if let Ok(changed) = state.sheet.set(CellId { row, col }, Input::Num(value)) {
                        state.refresh(&changed);
                    }
                }
            }
            Button::DeleteRow => {
                if let Some(&row) = state.sheet.rows().first() {
                    let changed = state.sheet.delete_row(0);
                    state.refresh(&changed);
                    self.hovered = self.hovered.filter(|id| id.row != row);
                    self.editing = self.editing.take().filter(|(id, _)| id.row != row);
                }
            }
            Button::Sheet1 | Button::Sheet2 => {
                self.active = (button == Button::Sheet2) as usize;
                self.hovered = None;
                self.editing = None;
            }
        }
    }

    /// The wheel turned over the virtualized grid; positive is toward later rows.
    pub fn scrolled(&mut self, lines: f32) {
        let state = &mut self.sheets[self.active];
        let max = state
            .sheet
            .rows()
            .len()
            .saturating_sub(visible_rows(self.window_height));
        let target = state.top as f32 + lines * ROWS_PER_SCROLL_LINE as f32;
        state.top = (target.max(0.0) as usize).min(max);
    }

    /// The window's height changed.
    pub fn resized(&mut self, height: f32) {
        self.window_height = height;
    }

    /// Virtual time advanced: applies the live-feed writes that came due.
    pub fn tick(&mut self, now: Duration) {
        let state = &mut self.sheets[self.active];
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
