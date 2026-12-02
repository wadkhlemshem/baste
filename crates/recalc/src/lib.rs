//! Spreadsheet recalculation engine in plain Rust, with no UI-framework
//! reactivity. Every version of the test app shares it, so only the UI layer
//! varies between them.
//!
//! An edit returns the set of cells whose value changed. Propagation stops at
//! any cell whose recomputed value equals its old one.
//!
//! Rows have stable ids and formulas refer to cells by row id, so sorting is a
//! permutation of the display order and inserting or deleting rows never
//! rewrites a formula. A reference to a deleted row evaluates to an error.

mod generate;
mod parse;

use std::fmt;

pub use generate::{Fanout, Generated, Rng, generate};

/// Stable identity of a row. It survives sorting and insertion of other rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(u32);

impl RowId {
    /// A dense index, unique among all rows the sheet has ever had. Useful
    /// for keeping per-row data in a `Vec` beside the sheet.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellId {
    pub row: RowId,
    pub col: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Empty,
    /// Always finite; a non-finite result becomes [`Value::Error`].
    Num(f64),
    Error,
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Empty => Ok(()),
            Value::Error => f.write_str("#ERR"),
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{n:.0}"),
            Value::Num(n) => write!(f, "{n:.2}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Ref(CellId),
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Sum(Vec<CellId>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Empty,
    Num(f64),
    Formula(Expr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The formula would make a cell depend on itself.
    Cycle,
    /// The target cell's row has been deleted.
    DeadCell,
    Parse(String),
}

struct Cell {
    input: Input,
    value: Value,
    /// Indices of cells whose formula reads this one.
    dependents: Vec<u32>,
}

pub struct Sheet {
    cols: u16,
    /// Display order.
    rows: Vec<RowId>,
    /// Indexed by `row id * cols + col`. Row ids are never reused.
    cells: Vec<Cell>,
    alive: Vec<bool>,
    /// Scratch marks for graph walks, compared against `epoch`.
    visited: Vec<u32>,
    dirty: Vec<u32>,
    epoch: u32,
}

impl Sheet {
    pub fn new(rows: usize, cols: u16) -> Self {
        let mut sheet = Sheet {
            cols,
            rows: Vec::with_capacity(rows),
            cells: Vec::new(),
            alive: Vec::new(),
            visited: Vec::new(),
            dirty: Vec::new(),
            epoch: 0,
        };
        for at in 0..rows {
            sheet.insert_row(at);
        }
        sheet
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// Row ids in display order.
    pub fn rows(&self) -> &[RowId] {
        &self.rows
    }

    /// The value of a cell. A cell in a deleted row is an error.
    pub fn value(&self, id: CellId) -> Value {
        self.cells[self.index(id)].value
    }

    /// What was entered into a cell, or `None` if its row has been deleted.
    pub fn input(&self, id: CellId) -> Option<&Input> {
        self.alive[id.row.0 as usize].then(|| &self.cells[self.index(id)].input)
    }

    /// Parses `text` as typed by a user (a number, `=formula`, or empty) and
    /// sets the cell. `A1`-style references resolve against the current
    /// display order.
    pub fn set_text(&mut self, id: CellId, text: &str) -> Result<Vec<CellId>, EditError> {
        let input = parse::parse(self, text).map_err(EditError::Parse)?;
        self.set(id, input)
    }

    /// Sets a cell and returns every cell whose value changed, each once.
    pub fn set(&mut self, id: CellId, input: Input) -> Result<Vec<CellId>, EditError> {
        if !self.alive[id.row.0 as usize] {
            return Err(EditError::DeadCell);
        }
        let idx = self.index(id) as u32;
        let new_precedents = self.precedents(&input);
        if !new_precedents.is_empty() && self.reaches_any(idx, &new_precedents) {
            return Err(EditError::Cycle);
        }
        for p in self.precedents(&self.cells[idx as usize].input) {
            let deps = &mut self.cells[p as usize].dependents;
            if let Some(pos) = deps.iter().position(|&d| d == idx) {
                deps.swap_remove(pos);
            }
        }
        for &p in &new_precedents {
            self.cells[p as usize].dependents.push(idx);
        }
        self.cells[idx as usize].input = input;
        Ok(self.propagate(&[idx]))
    }

    /// Inserts an empty row at display position `at`.
    pub fn insert_row(&mut self, at: usize) -> RowId {
        let id = RowId(self.alive.len() as u32);
        self.alive.push(true);
        for _ in 0..self.cols {
            self.cells.push(Cell {
                input: Input::Empty,
                value: Value::Empty,
                dependents: Vec::new(),
            });
        }
        self.visited.resize(self.cells.len(), 0);
        self.dirty.resize(self.cells.len(), 0);
        self.rows.insert(at, id);
        id
    }

    /// Deletes the row at display position `at` and returns the cells in the
    /// remaining rows whose value changed.
    pub fn delete_row(&mut self, at: usize) -> Vec<CellId> {
        let row = self.rows.remove(at);
        self.alive[row.0 as usize] = false;
        let mut seeds = Vec::new();
        for col in 0..self.cols {
            let idx = self.index(CellId { row, col }) as u32;
            for p in self.precedents(&self.cells[idx as usize].input) {
                self.cells[p as usize].dependents.retain(|&d| d != idx);
            }
            let cell = &mut self.cells[idx as usize];
            cell.input = Input::Empty;
            cell.value = Value::Error;
            seeds.extend(cell.dependents.iter().copied());
        }
        seeds.retain(|&s| self.alive[s as usize / self.cols as usize]);
        self.propagate(&seeds)
    }

    /// Stable sort of the display order by the values in `col`. Empty and
    /// error cells go last in both directions.
    pub fn sort_by(&mut self, col: u16, descending: bool) {
        let mut rows = std::mem::take(&mut self.rows);
        rows.sort_by(|&a, &b| {
            let key = |row| match self.value(CellId { row, col }) {
                Value::Num(n) => Some(n),
                _ => None,
            };
            match (key(a), key(b)) {
                (Some(x), Some(y)) if descending => y.total_cmp(&x),
                (Some(x), Some(y)) => x.total_cmp(&y),
                (x, y) => y.is_some().cmp(&x.is_some()),
            }
        });
        self.rows = rows;
    }

    fn index(&self, id: CellId) -> usize {
        debug_assert!(id.col < self.cols);
        id.row.0 as usize * self.cols as usize + id.col as usize
    }

    fn id(&self, idx: u32) -> CellId {
        let cols = self.cols as u32;
        CellId {
            row: RowId(idx / cols),
            col: (idx % cols) as u16,
        }
    }

    /// Distinct cells an input reads.
    fn precedents(&self, input: &Input) -> Vec<u32> {
        fn walk(sheet: &Sheet, e: &Expr, out: &mut Vec<u32>) {
            match e {
                Expr::Num(_) => {}
                Expr::Ref(id) => out.push(sheet.index(*id) as u32),
                Expr::Neg(a) => walk(sheet, a, out),
                Expr::Bin(_, a, b) => {
                    walk(sheet, a, out);
                    walk(sheet, b, out);
                }
                Expr::Sum(ids) => out.extend(ids.iter().map(|id| sheet.index(*id) as u32)),
            }
        }
        let mut out = Vec::new();
        if let Input::Formula(e) = input {
            walk(self, e, &mut out);
            out.sort_unstable();
            out.dedup();
        }
        out
    }

    fn next_epoch(&mut self) -> u32 {
        self.epoch += 1;
        self.epoch
    }

    /// Whether `from`, or anything that depends on it, is one of `targets`.
    fn reaches_any(&mut self, from: u32, targets: &[u32]) -> bool {
        let epoch = self.next_epoch();
        let mut stack = vec![from];
        self.visited[from as usize] = epoch;
        while let Some(n) = stack.pop() {
            if targets.binary_search(&n).is_ok() {
                return true;
            }
            for &d in &self.cells[n as usize].dependents {
                if self.visited[d as usize] != epoch {
                    self.visited[d as usize] = epoch;
                    stack.push(d);
                }
            }
        }
        false
    }

    /// Re-evaluates `seeds`, then whatever depends on a cell that changed, in
    /// dependency order. Returns the cells whose value changed.
    fn propagate(&mut self, seeds: &[u32]) -> Vec<CellId> {
        let epoch = self.next_epoch();

        // Everything reachable from the seeds, dependencies before dependents
        // (reverse post-order of a depth-first walk).
        let mut order = Vec::new();
        let mut stack: Vec<(u32, usize)> = Vec::new();
        for &seed in seeds {
            self.dirty[seed as usize] = epoch;
            if self.visited[seed as usize] == epoch {
                continue;
            }
            self.visited[seed as usize] = epoch;
            stack.push((seed, 0));
            while let Some(&mut (n, ref mut next)) = stack.last_mut() {
                if let Some(&d) = self.cells[n as usize].dependents.get(*next) {
                    *next += 1;
                    if self.visited[d as usize] != epoch {
                        self.visited[d as usize] = epoch;
                        stack.push((d, 0));
                    }
                } else {
                    order.push(n);
                    stack.pop();
                }
            }
        }

        let mut changed = Vec::new();
        for &n in order.iter().rev() {
            if self.dirty[n as usize] != epoch {
                continue;
            }
            let value = self.eval(n);
            if value != self.cells[n as usize].value {
                self.cells[n as usize].value = value;
                changed.push(self.id(n));
                for i in 0..self.cells[n as usize].dependents.len() {
                    let d = self.cells[n as usize].dependents[i];
                    self.dirty[d as usize] = epoch;
                }
            }
        }
        changed
    }

    fn eval(&self, idx: u32) -> Value {
        match &self.cells[idx as usize].input {
            Input::Empty => Value::Empty,
            Input::Num(n) => Value::Num(*n),
            Input::Formula(e) => match self.eval_expr(e) {
                Some(n) if n.is_finite() => Value::Num(n),
                _ => Value::Error,
            },
        }
    }

    fn eval_ref(&self, id: CellId) -> Option<f64> {
        match self.value(id) {
            Value::Num(n) => Some(n),
            Value::Empty => Some(0.0),
            Value::Error => None,
        }
    }

    fn eval_expr(&self, e: &Expr) -> Option<f64> {
        Some(match e {
            Expr::Num(n) => *n,
            Expr::Ref(id) => self.eval_ref(*id)?,
            Expr::Neg(a) => -self.eval_expr(a)?,
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.eval_expr(a)?, self.eval_expr(b)?);
                match op {
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => a / b,
                }
            }
            Expr::Sum(ids) => {
                let mut total = 0.0;
                for id in ids {
                    total += self.eval_ref(*id)?;
                }
                total
            }
        })
    }
}
