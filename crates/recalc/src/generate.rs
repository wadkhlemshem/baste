//! Generated sheets with a known fan-out, so the number of cells an edit
//! changes is a benchmark parameter and not an accident of the test data.

use crate::{CellId, Expr, Input, Op, Sheet};

/// How many cells change, besides the source itself, when the source is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fanout {
    Count(usize),
    /// Every other cell in the sheet.
    All,
    /// One cell in every row: the second cell of each. The counted fan-outs
    /// fill whole rows, which is the best case for an interface that updates
    /// a row at a time; this is the opposite shape.
    Column,
}

pub struct Generated {
    pub sheet: Sheet,
    /// The cell to edit: the first cell of the first row.
    pub source: CellId,
    /// Exactly how many other cells change when `source` changes.
    pub dependents: usize,
}

/// Longest run of dependents chained one after another before the next one
/// reads the source directly again. Gives a mix of direct and transitive
/// dependents.
const CHAIN: usize = 8;

/// Builds a `rows` x `cols` sheet. In row-major order, the first cell is the
/// source, the next `fanout` cells depend on it, and the rest are constants.
/// With [`Fanout::Column`] the dependents are the second cell of every row
/// instead.
///
/// Every dependent is `precedent + constant`, so any change to the source
/// changes all of them.
pub fn generate(rows: usize, cols: u16, fanout: Fanout, seed: u64) -> Generated {
    let total = rows * cols as usize;
    assert!(total > 0, "a generated sheet needs at least one cell");
    let dependents = match fanout {
        Fanout::Count(n) => {
            assert!(n < total, "fan-out {n} does not fit in {total} cells");
            n
        }
        Fanout::All => total - 1,
        Fanout::Column => {
            assert!(cols >= 2, "a column of dependents needs a second column");
            rows
        }
    };
    let column = fanout == Fanout::Column;
    let mut rng = Rng::new(seed);
    let mut sheet = Sheet::new(rows, cols);
    let at = |sheet: &Sheet, i: usize| CellId {
        row: sheet.rows()[i / cols as usize],
        col: (i % cols as usize) as u16,
    };
    let source = at(&sheet, 0);
    for i in 0..total {
        let input = if i == 0 {
            Input::Num(1.0)
        } else if column && i % cols as usize == 1 {
            // The dependent of this row, chained to the one in the row above.
            let row = i / cols as usize;
            let precedent = if row.is_multiple_of(CHAIN) {
                source
            } else {
                at(&sheet, i - cols as usize)
            };
            let offset = (1 + rng.below(9)) as f64;
            Input::Formula(Expr::Bin(
                Op::Add,
                Box::new(Expr::Ref(precedent)),
                Box::new(Expr::Num(offset)),
            ))
        } else if !column && i <= dependents {
            let precedent = if (i - 1) % CHAIN == 0 {
                source
            } else {
                at(&sheet, i - 1)
            };
            let offset = (1 + rng.below(9)) as f64;
            Input::Formula(Expr::Bin(
                Op::Add,
                Box::new(Expr::Ref(precedent)),
                Box::new(Expr::Num(offset)),
            ))
        } else {
            Input::Num(rng.below(1000) as f64)
        };
        sheet
            .set(at(&sheet, i), input)
            .expect("generated formulas only read earlier cells");
    }
    Generated {
        sheet,
        source,
        dependents,
    }
}

/// SplitMix64: a small seeded generator, so sheets and benchmark scripts are
/// reproducible without a dependency.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n`. The slight modulo bias does not matter here.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}
