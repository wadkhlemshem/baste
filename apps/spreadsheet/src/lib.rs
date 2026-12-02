//! The spreadsheet test app on the engine.
//!
//! Behaviour is [`sheet_spec::Model`], shared with the Iced version. This
//! crate is the UI layer, in two parts:
//!
//! - [`Store`] mirrors what the screen shows of the model into signals.
//!   After every event, [`Store::sync`] copies what changed.
//! - [`view`] describes the screen from those signals, with candidate
//!   boundaries around the grid, each row and each cell. The same view runs
//!   in every engine mode.

mod driver;

use std::cell::RefCell;
use std::rc::Rc;

use baste_core::{Color, El, Runtime, Selector, Signal, column, keyed_column, row, scope, scroll, text};
use recalc::{CellId, RowId};
use sheet_spec::{BUTTON_W, Button, COL_W, COLS, HEADER_H, Model, ROW_H, TEXT_SIZE, TOOLBAR_H, column_name};

pub use baste_core::Mode;
pub use driver::EngineDriver;

const GRID_LINE: Color = Color::rgb8(0xDD, 0xDD, 0xDD);
const HEADER: Color = Color::rgb8(0xEE, 0xEE, 0xEE);
const HOVERED: Color = Color::rgb8(0xD6, 0xE8, 0xFF);
const EDITING: Color = Color::rgb8(0xFF, 0xF4, 0xC2);
const BUTTON: Color = Color::rgb8(0x58, 0x65, 0xF2);

/// The signals the view reads: a mirror of what the model shows.
pub struct Store {
    /// Display text per cell and sheet, indexed like the model's own text.
    /// Grows when rows are inserted.
    cells: RefCell<[Vec<Signal<Rc<str>>>; 2]>,
    active_sheet: Signal<usize>,
    /// The rows to build, in display order.
    shown: Signal<Rc<[RowId]>>,
    /// The hovered cell and the cell being edited, by [`key`].
    hovered: Selector<u64>,
    editing: Selector<u64>,
    /// What has been typed into the cell being edited.
    buffer: Signal<Rc<str>>,
    virtualized: bool,
}

/// A cell as a selector key.
fn key(id: CellId) -> u64 {
    (id.row.index() as u64) << 16 | id.col as u64
}

fn slot(id: CellId) -> usize {
    id.row.index() * COLS as usize + id.col as usize
}

impl Store {
    /// Creates the signals and fills them from the model.
    pub fn new(model: &mut Model, rt: &mut Runtime) -> Rc<Store> {
        let store = Rc::new(Store {
            cells: RefCell::new([Vec::new(), Vec::new()]),
            active_sheet: rt.signal(model.active_sheet()),
            shown: rt.signal(Rc::from(&model.rows()[model.shown_rows()])),
            hovered: rt.selector(None),
            editing: rt.selector(None),
            buffer: rt.signal(Rc::from("")),
            virtualized: model.virtualized(),
        });
        model.track_changes();
        store.sync(model, rt);
        store
    }

    /// Copies into the signals whatever changed in the model since the last
    /// call. Writing an unchanged value to a signal does nothing, so this
    /// only has to be cheap, not clever.
    pub fn sync(&self, model: &mut Model, rt: &mut Runtime) {
        let mut cells = self.cells.borrow_mut();
        for (sheet, id) in model.take_changed() {
            let (signals, slot) = (&mut cells[sheet], slot(id));
            let text = model.sheet_text(sheet, id);
            if slot >= signals.len() {
                // A new row: its cells arrive in order.
                signals.resize_with(slot + 1, || rt.signal(Rc::from("")));
            }
            // Skip the allocation when the text is what the signal holds.
            if signals[slot].peek_with(rt, |old| &**old != text) {
                signals[slot].set(rt, Rc::from(text));
            }
        }

        self.active_sheet.set(rt, model.active_sheet());
        let shown = &model.rows()[model.shown_rows()];
        if self.shown.peek_with(rt, |old| &**old != shown) {
            self.shown.set(rt, Rc::from(shown));
        }
        self.hovered.set(rt, model.hovered().map(key));
        match model.editing() {
            Some((id, buffer)) => {
                self.editing.set(rt, Some(key(id)));
                if self.buffer.peek_with(rt, |old| &**old != buffer) {
                    self.buffer.set(rt, Rc::from(buffer));
                }
            }
            None => {
                self.editing.set(rt, None);
            }
        }
    }

    /// Signals and selectors a store of this size holds.
    pub fn signals(&self) -> usize {
        let cells = self.cells.borrow();
        cells[0].len() + cells[1].len() + 5
    }
}

/// A grid cell: a fixed-size box around one line of text.
fn cell(content: Rc<str>, width: f32, height: f32) -> El<Model> {
    row([text(content).size(TEXT_SIZE)])
        .width(width)
        .height(height)
        .padding(4.0, 0.0)
        .border(1.0, GRID_LINE)
}

/// The function that describes the whole screen from a store's signals.
pub fn view(store: Rc<Store>) -> impl Fn(&mut Runtime) -> El<Model> {
    move |_| {
        let toolbar = scope((), |_: &mut Runtime, _: &()| {
            row(Button::ALL.map(|button| {
                row([text(button.label()).size(TEXT_SIZE).color(Color::WHITE)])
                    .width(BUTTON_W)
                    .height(TOOLBAR_H)
                    .padding(10.0, 8.0)
                    .background(BUTTON)
                    .radius(2.0)
                    .on_press(move |model: &mut Model| model.button(button))
            }))
        });

        let header = scope((), |_: &mut Runtime, _: &()| {
            row((0..COLS).map(|col| {
                cell(column_name(col).into(), COL_W, HEADER_H)
                    .background(HEADER)
                    .on_press(move |model: &mut Model| model.sort(col))
            }))
        });

        let body = scope((), {
            let store = store.clone();
            move |rt: &mut Runtime, _: &()| grid(&store, rt)
        });

        column([toolbar, header, body])
    }
}

fn grid(store: &Rc<Store>, rt: &mut Runtime) -> El<Model> {
    let sheet = store.active_sheet.get(rt);
    let rows = store.shown.get(rt);
    let rows = rows.iter().map(|&row_id| {
        let store = store.clone();
        let line = scope(
            (sheet, row_id),
            move |_: &mut Runtime, &(sheet, row_id): &(usize, RowId)| {
                row((0..COLS).map(|col| {
                    let id = CellId { row: row_id, col };
                    let store = store.clone();
                    scope((sheet, id), move |rt: &mut Runtime, &(sheet, id): &(usize, CellId)| {
                        grid_cell(&store, rt, sheet, id)
                    })
                }))
            },
        );
        (row_id.index() as u64, line)
    });
    let grid = keyed_column(rows);

    if store.virtualized {
        column([grid])
            .fill()
            .on_scroll(|model: &mut Model, lines| model.scrolled(lines))
    } else {
        scroll(grid).fill()
    }
}

fn grid_cell(store: &Store, rt: &mut Runtime, sheet: usize, id: CellId) -> El<Model> {
    let (content, background) = if store.editing.is(rt, key(id)) {
        (store.buffer.get(rt), Some(EDITING))
    } else {
        let signal = store.cells.borrow()[sheet][slot(id)];
        (signal.get(rt), store.hovered.is(rt, key(id)).then_some(HOVERED))
    };
    cell(content, COL_W, ROW_H)
        .background(background)
        .on_enter(move |model: &mut Model| model.hover(id))
        .on_press(move |model: &mut Model| model.press(id))
}
