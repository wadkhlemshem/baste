//! What every version of the spreadsheet test app has in common besides the
//! recalc engine: the app's state and behaviour ([`Model`]), screen geometry,
//! configuration and the live-feed data source. Benchmark scripts aim at these coordinates, so each UI
//! implementation must lay the app out to match.
//!
//! ```text
//! +--------------------------------------------------+
//! | [Insert row] [Delete row] [Sheet 1] [Sheet 2]    |  TOOLBAR_H
//! +--------------------------------------------------+
//! |    A    |    B    |    C    | ...                |  HEADER_H (click: sort)
//! +--------------------------------------------------+
//! |  cells, COL_W x ROW_H each, COLS per row         |
//! ```

mod model;
pub mod workloads;

use std::time::Duration;

pub use model::{KeyInput, Model, Observable};

pub use recalc::Fanout;
use recalc::Rng;

pub const WINDOW_WIDTH: u32 = 1280;
pub const WINDOW_HEIGHT: u32 = 800;
pub const TOOLBAR_H: f32 = 32.0;
pub const BUTTON_W: f32 = 120.0;
pub const HEADER_H: f32 = 24.0;
pub const ROW_H: f32 = 20.0;
pub const COL_W: f32 = 100.0;
pub const COLS: u16 = 12;
pub const TEXT_SIZE: f32 = 12.0;
/// Rows one wheel line scrolls.
pub const ROWS_PER_SCROLL_LINE: usize = 3;

/// Toolbar buttons, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Inserts a row at the top of the sheet, filled by [`inserted_value`].
    InsertRow,
    /// Deletes the top row of the sheet.
    DeleteRow,
    Sheet1,
    Sheet2,
}

impl Button {
    pub const ALL: [Button; 4] = [Button::InsertRow, Button::DeleteRow, Button::Sheet1, Button::Sheet2];

    pub fn label(self) -> &'static str {
        match self {
            Button::InsertRow => "Insert row",
            Button::DeleteRow => "Delete row",
            Button::Sheet1 => "Sheet 1",
            Button::Sheet2 => "Sheet 2",
        }
    }

    pub fn center(self) -> (f32, f32) {
        ((self as usize as f32 + 0.5) * BUTTON_W, TOOLBAR_H / 2.0)
    }
}

/// Centre of a column header. Clicking it sorts by that column, ascending
/// first, then toggling.
pub fn header_center(col: u16) -> (f32, f32) {
    ((col as f32 + 0.5) * COL_W, TOOLBAR_H + HEADER_H / 2.0)
}

/// Centre of the cell in the `screen_row`-th row currently shown.
pub fn cell_center(screen_row: usize, col: u16) -> (f32, f32) {
    (
        (col as f32 + 0.5) * COL_W,
        TOOLBAR_H + HEADER_H + (screen_row as f32 + 0.5) * ROW_H,
    )
}

/// Rows that fit, fully or partly, in a window of the given height.
pub fn visible_rows(window_height: f32) -> usize {
    ((window_height - TOOLBAR_H - HEADER_H) / ROW_H).ceil().max(0.0) as usize
}

/// The number an inserted row holds in column `col`, where `nth` counts the
/// rows the sheet has ever had. Inserted rows carry values so that inserting
/// many of them never leaves the screen full of empty cells.
pub fn inserted_value(nth: usize, col: u16) -> f64 {
    ((nth * 7 + col as usize * 13) % 1000) as f64
}

pub fn column_name(col: u16) -> String {
    char::from(b'A' + (col % 26) as u8).to_string()
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub rows: usize,
    /// Build only the rows on screen. When false, every row is built and the
    /// grid sits in the framework's ordinary scroll container.
    pub virtualized: bool,
    /// Fan-out of the first cell of each sheet.
    pub fanout: Fanout,
    /// Seed of sheet 1. Sheet 2 uses `seed + 1`.
    pub seed: u64,
    /// Live-feed writes per second of virtual time. Zero turns the feed off.
    pub feed_per_sec: u32,
}

/// Rows the live feed writes into: the top of the sheet, so the writes are on
/// screen.
pub const FEED_ROWS: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeedEdit {
    /// Display row.
    pub row: usize,
    pub col: u16,
    pub value: f64,
}

/// A deterministic stream of single-cell writes at a fixed rate, standing in
/// for an external data feed.
pub struct Feed {
    per_sec: u32,
    emitted: u64,
    rng: Rng,
}

impl Feed {
    pub fn new(per_sec: u32, seed: u64) -> Self {
        Feed {
            per_sec,
            emitted: 0,
            rng: Rng::new(seed),
        }
    }

    /// The writes that have come due by virtual time `now` since the last call.
    /// Never targets the first cell, which is the fan-out source.
    pub fn due(&mut self, now: Duration) -> Vec<FeedEdit> {
        let total = (now.as_secs_f64() * self.per_sec as f64) as u64;
        let edits = (self.emitted..total)
            .map(|_| {
                let cell = 1 + self.rng.below(FEED_ROWS as u64 * COLS as u64 - 1);
                FeedEdit {
                    row: (cell / COLS as u64) as usize,
                    col: (cell % COLS as u64) as u16,
                    value: self.rng.below(1000) as f64,
                }
            })
            .collect();
        self.emitted = self.emitted.max(total);
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_emits_at_its_rate_and_is_reproducible() {
        let mut a = Feed::new(100, 1);
        let mut b = Feed::new(100, 1);
        assert_eq!(a.due(Duration::ZERO).len(), 0);
        let first = a.due(Duration::from_millis(500));
        assert_eq!(first.len(), 50);
        assert_eq!(a.due(Duration::from_millis(500)).len(), 0);
        assert_eq!(a.due(Duration::from_secs(1)).len(), 50);
        assert_eq!(b.due(Duration::from_millis(500)), first);
        assert!(
            first
                .iter()
                .all(|e| e.row < FEED_ROWS && e.col < COLS && (e.row, e.col) != (0, 0))
        );
    }

    #[test]
    fn geometry_lines_up() {
        assert_eq!(Button::Sheet1.center(), (300.0, 16.0));
        assert_eq!(header_center(1), (150.0, 44.0));
        assert_eq!(cell_center(0, 0), (50.0, 66.0));
        assert_eq!(visible_rows(800.0), 38);
        assert!(COLS as f32 * COL_W <= WINDOW_WIDTH as f32);
    }
}
