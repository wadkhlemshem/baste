use std::collections::{HashMap, HashSet};

use recalc::{CellId, EditError, Expr, Fanout, Input, Op, Rng, Sheet, Value, generate};

fn cell(sheet: &Sheet, row: usize, col: u16) -> CellId {
    CellId {
        row: sheet.rows()[row],
        col,
    }
}

fn set(sheet: &mut Sheet, row: usize, col: u16, text: &str) -> HashSet<CellId> {
    let id = cell(sheet, row, col);
    sheet.set_text(id, text).unwrap().into_iter().collect()
}

fn num(sheet: &Sheet, row: usize, col: u16) -> f64 {
    match sheet.value(cell(sheet, row, col)) {
        Value::Num(n) => n,
        other => panic!("expected number, got {other:?}"),
    }
}

#[test]
fn editing_a_cell_nobody_reads_changes_only_that_cell() {
    let mut s = Sheet::new(3, 3);
    let changed = set(&mut s, 1, 1, "5");
    assert_eq!(changed, HashSet::from([cell(&s, 1, 1)]));
    assert_eq!(num(&s, 1, 1), 5.0);
}

#[test]
fn a_change_flows_down_a_chain() {
    let mut s = Sheet::new(3, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    set(&mut s, 2, 0, "=A2*10");
    let changed = set(&mut s, 0, 0, "2");
    assert_eq!(changed.len(), 3);
    assert_eq!(num(&s, 2, 0), 30.0);
}

#[test]
fn writing_an_equal_value_changes_nothing() {
    let mut s = Sheet::new(2, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    assert!(set(&mut s, 0, 0, "1").is_empty());
    assert!(set(&mut s, 0, 0, "1.0").is_empty());
}

#[test]
fn propagation_stops_where_a_result_is_unchanged() {
    let mut s = Sheet::new(3, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1*0");
    set(&mut s, 2, 0, "=A2+1");
    let changed = set(&mut s, 0, 0, "7");
    assert_eq!(changed, HashSet::from([cell(&s, 0, 0)]));
}

#[test]
fn a_diamond_is_evaluated_once_with_the_right_value() {
    let mut s = Sheet::new(4, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    set(&mut s, 2, 0, "=A1+2");
    set(&mut s, 3, 0, "=A2+A3");
    let id = cell(&s, 0, 0);
    let changed = s.set_text(id, "10").unwrap();
    assert_eq!(changed.len(), 4, "each cell reported once: {changed:?}");
    assert_eq!(num(&s, 3, 0), 23.0);
}

#[test]
fn a_cycle_is_rejected_and_leaves_the_sheet_untouched() {
    let mut s = Sheet::new(3, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    set(&mut s, 2, 0, "=A2+1");
    let a1 = cell(&s, 0, 0);
    assert_eq!(s.set_text(a1, "=A3"), Err(EditError::Cycle));
    assert_eq!(s.set_text(a1, "=A1"), Err(EditError::Cycle));
    assert_eq!(num(&s, 0, 0), 1.0);
    assert_eq!(num(&s, 2, 0), 3.0);
    // The old dependency edges still work.
    set(&mut s, 0, 0, "5");
    assert_eq!(num(&s, 2, 0), 7.0);
}

#[test]
fn replacing_a_formula_drops_its_old_dependencies() {
    let mut s = Sheet::new(2, 2);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    set(&mut s, 1, 0, "=B1+1");
    let changed = set(&mut s, 0, 0, "9");
    assert_eq!(changed, HashSet::from([cell(&s, 0, 0)]));
}

#[test]
fn formulas_parse_with_precedence_ranges_and_errors() {
    let mut s = Sheet::new(3, 2);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "2");
    set(&mut s, 2, 0, "3");
    set(&mut s, 0, 1, "=A1+A2*-(A3-1)");
    assert_eq!(num(&s, 0, 1), -3.0);
    set(&mut s, 1, 1, "=SUM(A1:A3)/2");
    assert_eq!(num(&s, 1, 1), 3.0);
    set(&mut s, 2, 1, "=A1/0");
    assert_eq!(s.value(cell(&s, 2, 1)), Value::Error);
    let b1 = cell(&s, 0, 1);
    assert!(matches!(s.set_text(b1, "=A1+"), Err(EditError::Parse(_))));
    assert!(matches!(s.set_text(b1, "hello"), Err(EditError::Parse(_))));
    assert!(matches!(s.set_text(b1, "=Z99"), Err(EditError::Parse(_))));
    set(&mut s, 0, 1, "");
    assert_eq!(s.value(b1), Value::Empty);
}

#[test]
fn deleting_a_row_breaks_references_to_it() {
    let mut s = Sheet::new(3, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    set(&mut s, 2, 0, "=A2+1");
    let survivor_mid = cell(&s, 1, 0);
    let survivor_last = cell(&s, 2, 0);
    let changed: HashSet<_> = s.delete_row(0).into_iter().collect();
    assert_eq!(changed, HashSet::from([survivor_mid, survivor_last]));
    assert_eq!(s.rows().len(), 2);
    assert_eq!(s.value(survivor_last), Value::Error);
}

#[test]
fn inserting_a_row_keeps_formulas_pointing_at_the_same_cells() {
    let mut s = Sheet::new(2, 1);
    set(&mut s, 0, 0, "1");
    set(&mut s, 1, 0, "=A1+1");
    let formula_cell = cell(&s, 1, 0);
    let new_row = s.insert_row(0);
    assert_eq!(s.rows()[0], new_row);
    assert_eq!(s.rows().len(), 3);
    assert_eq!(s.value(formula_cell), Value::Num(2.0));
    // The old first row is now display row 2; editing it still feeds the formula.
    set(&mut s, 1, 0, "5");
    assert_eq!(s.value(formula_cell), Value::Num(6.0));
}

#[test]
fn sorting_reorders_rows_without_changing_values() {
    let mut s = Sheet::new(4, 2);
    for (i, v) in ["3", "1", "", "2"].iter().enumerate() {
        set(&mut s, i, 0, v);
        set(&mut s, i, 1, &format!("=A{}*10", i + 1));
    }
    let before: HashMap<CellId, Value> = s
        .rows()
        .iter()
        .map(|&row| (CellId { row, col: 1 }, s.value(CellId { row, col: 1 })))
        .collect();
    s.sort_by(0, false);
    let order: Vec<Value> = (0..4).map(|i| s.value(cell(&s, i, 0))).collect();
    assert_eq!(order, [Value::Num(1.0), Value::Num(2.0), Value::Num(3.0), Value::Empty]);
    for (id, v) in before {
        assert_eq!(s.value(id), v);
    }
    s.sort_by(0, true);
    assert_eq!(num(&s, 0, 0), 3.0);
    assert_eq!(
        s.value(cell(&s, 3, 0)),
        Value::Empty,
        "empty cells sort last either way"
    );
}

// ---- Incremental recalc must agree with recomputing everything from scratch.

fn oracle(sheet: &Sheet, id: CellId, memo: &mut HashMap<CellId, Value>) -> Value {
    if let Some(v) = memo.get(&id) {
        return *v;
    }
    let v = match sheet.input(id) {
        None => Value::Error,
        Some(Input::Empty) => Value::Empty,
        Some(Input::Num(n)) => Value::Num(*n),
        Some(Input::Formula(e)) => match oracle_expr(sheet, e, memo) {
            Some(n) if n.is_finite() => Value::Num(n),
            _ => Value::Error,
        },
    };
    memo.insert(id, v);
    v
}

fn oracle_ref(sheet: &Sheet, id: CellId, memo: &mut HashMap<CellId, Value>) -> Option<f64> {
    match oracle(sheet, id, memo) {
        Value::Num(n) => Some(n),
        Value::Empty => Some(0.0),
        Value::Error => None,
    }
}

fn oracle_expr(sheet: &Sheet, e: &Expr, memo: &mut HashMap<CellId, Value>) -> Option<f64> {
    Some(match e {
        Expr::Num(n) => *n,
        Expr::Ref(id) => oracle_ref(sheet, *id, memo)?,
        Expr::Neg(a) => -oracle_expr(sheet, a, memo)?,
        Expr::Bin(op, a, b) => {
            let (a, b) = (oracle_expr(sheet, a, memo)?, oracle_expr(sheet, b, memo)?);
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
                total += oracle_ref(sheet, *id, memo)?;
            }
            total
        }
    })
}

fn snapshot(sheet: &Sheet, ids: &[CellId]) -> HashMap<CellId, Value> {
    ids.iter().map(|&id| (id, sheet.value(id))).collect()
}

#[test]
fn random_edits_match_a_full_recompute() {
    for seed in 0..20 {
        let mut rng = Rng::new(seed);
        let (rows, cols) = (8, 4u16);
        let mut s = Sheet::new(rows, cols);
        let mut ids: Vec<CellId> = s
            .rows()
            .iter()
            .flat_map(|&row| (0..cols).map(move |col| CellId { row, col }))
            .collect();
        for step in 0..300 {
            let before = snapshot(&s, &ids);
            let pick = |rng: &mut Rng, s: &Sheet| CellId {
                row: s.rows()[rng.below(s.rows().len() as u64) as usize],
                col: rng.below(cols as u64) as u16,
            };
            let reported: HashSet<CellId> = match rng.below(20) {
                0 if s.rows().len() > 2 => {
                    let at = rng.below(s.rows().len() as u64) as usize;
                    s.delete_row(at).into_iter().collect()
                }
                1 => {
                    let at = rng.below(s.rows().len() as u64 + 1) as usize;
                    let row = s.insert_row(at);
                    ids.extend((0..cols).map(|col| CellId { row, col }));
                    HashSet::new()
                }
                _ => {
                    let target = pick(&mut rng, &s);
                    let (a, b) = (pick(&mut rng, &s), pick(&mut rng, &s));
                    let input = match rng.below(6) {
                        0 => Input::Empty,
                        1 | 2 => Input::Num(rng.below(5) as f64),
                        3 => Input::Formula(Expr::Bin(Op::Add, Box::new(Expr::Ref(a)), Box::new(Expr::Ref(b)))),
                        4 => Input::Formula(Expr::Bin(Op::Div, Box::new(Expr::Ref(a)), Box::new(Expr::Ref(b)))),
                        _ => Input::Formula(Expr::Sum(vec![a, b, a])),
                    };
                    match s.set(target, input) {
                        Ok(changed) => changed.into_iter().collect(),
                        Err(EditError::Cycle) => HashSet::new(),
                        Err(e) => panic!("unexpected {e:?}"),
                    }
                }
            };
            let live: Vec<CellId> = ids.iter().copied().filter(|id| s.input(*id).is_some()).collect();
            let mut memo = HashMap::new();
            for &id in &live {
                assert_eq!(
                    s.value(id),
                    oracle(&s, id, &mut memo),
                    "seed {seed} step {step} cell {id:?}"
                );
            }
            let differs: HashSet<CellId> = live
                .iter()
                .copied()
                .filter(|id| before.get(id).is_some_and(|old| *old != s.value(*id)))
                .collect();
            assert_eq!(
                reported, differs,
                "seed {seed} step {step}: reported set != cells that differ"
            );
        }
    }
}

// ---- Generated sheets have exactly the requested fan-out.

#[test]
fn generated_sheets_have_the_requested_fan_out() {
    let (rows, cols) = (200, 12u16);
    for (fanout, expected) in [
        (Fanout::Count(0), 0),
        (Fanout::Count(10), 10),
        (Fanout::Count(1000), 1000),
        (Fanout::All, rows * cols as usize - 1),
        (Fanout::Column, rows),
    ] {
        let mut g = generate(rows, cols, fanout, 42);
        assert_eq!(g.dependents, expected);
        let old = match g.sheet.value(g.source) {
            Value::Num(n) => n,
            v => panic!("source should be a number, got {v:?}"),
        };
        let changed = g.sheet.set(g.source, Input::Num(old + 1.0)).unwrap();
        let unique: HashSet<_> = changed.iter().copied().collect();
        assert_eq!(unique.len(), changed.len());
        assert_eq!(changed.len(), expected + 1, "{fanout:?}");
    }
}

#[test]
fn generation_is_deterministic_per_seed() {
    let values = |seed| {
        let g = generate(50, 6, Fanout::Count(20), seed);
        g.sheet
            .rows()
            .iter()
            .flat_map(|&row| (0..6).map(move |col| CellId { row, col }))
            .map(|id| g.sheet.value(id))
            .collect::<Vec<_>>()
    };
    assert_eq!(values(7), values(7));
    assert_ne!(values(7), values(8));
}

#[test]
fn values_format_for_display() {
    assert_eq!(Value::Num(3.0).to_string(), "3");
    assert_eq!(Value::Num(2.5).to_string(), "2.50");
    assert_eq!(Value::Empty.to_string(), "");
    assert_eq!(Value::Error.to_string(), "#ERR");
}
