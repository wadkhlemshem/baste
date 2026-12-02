//! Parser for what a user types into a cell: empty, a number, or `=formula`.
//!
//! ```text
//! expr  = term (('+' | '-') term)*
//! term  = unary (('*' | '/') unary)*
//! unary = '-' unary | atom
//! atom  = number | ref | 'SUM' '(' ref ':' ref ')' | '(' expr ')'
//! ref   = letters digits        e.g. B12: column B, display row 12
//! ```

use crate::{CellId, Expr, Input, Op, Sheet};

pub(crate) fn parse(sheet: &Sheet, text: &str) -> Result<Input, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Input::Empty);
    }
    let Some(formula) = text.strip_prefix('=') else {
        return match text.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Input::Num(n)),
            _ => Err(format!("not a number: {text}")),
        };
    };
    let mut p = Parser {
        sheet,
        src: formula.as_bytes(),
        pos: 0,
    };
    let expr = p.expr()?;
    p.skip_space();
    if p.pos != p.src.len() {
        return Err(format!("unexpected input at column {}", p.pos + 2));
    }
    Ok(Input::Formula(expr))
}

struct Parser<'a> {
    sheet: &'a Sheet,
    src: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        while self.src.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.src.get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let hit = self.peek() == Some(byte);
        self.pos += hit as usize;
        hit
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(format!("expected '{}'", byte as char))
        }
    }

    fn take_while(&mut self, pred: impl Fn(&u8) -> bool) -> &str {
        let start = self.pos;
        while self.src.get(self.pos).is_some_and(&pred) {
            self.pos += 1;
        }
        std::str::from_utf8(&self.src[start..self.pos]).expect("only ASCII is consumed")
    }

    fn expr(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        loop {
            let op = if self.eat(b'+') {
                Op::Add
            } else if self.eat(b'-') {
                Op::Sub
            } else {
                return Ok(left);
            };
            left = Expr::Bin(op, Box::new(left), Box::new(self.term()?));
        }
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let op = if self.eat(b'*') {
                Op::Mul
            } else if self.eat(b'/') {
                Op::Div
            } else {
                return Ok(left);
            };
            left = Expr::Bin(op, Box::new(left), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat(b'-') {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        match self.peek() {
            Some(b'(') => {
                self.pos += 1;
                let inner = self.expr()?;
                self.expect(b')')?;
                Ok(inner)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let digits = self.take_while(|c| c.is_ascii_digit() || *c == b'.');
                digits
                    .parse()
                    .map(Expr::Num)
                    .map_err(|_| format!("bad number: {digits}"))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.pos;
                let word = self.take_while(u8::is_ascii_alphabetic).to_ascii_uppercase();
                if word == "SUM" && self.peek() == Some(b'(') {
                    self.pos += 1;
                    let (r0, c0) = self.reference()?;
                    self.expect(b':')?;
                    let (r1, c1) = self.reference()?;
                    self.expect(b')')?;
                    let rows = self.sheet.rows();
                    let cells = (r0.min(r1)..=r0.max(r1))
                        .flat_map(|r| (c0.min(c1)..=c0.max(c1)).map(move |col| CellId { row: rows[r], col }))
                        .collect();
                    return Ok(Expr::Sum(cells));
                }
                self.pos = start;
                let (row, col) = self.reference()?;
                Ok(Expr::Ref(CellId {
                    row: self.sheet.rows()[row],
                    col,
                }))
            }
            _ => Err("expected a number, a cell or '('".into()),
        }
    }

    /// A cell reference as (display row index, column), checked against the
    /// sheet's bounds.
    fn reference(&mut self) -> Result<(usize, u16), String> {
        self.skip_space();
        let letters = self.take_while(u8::is_ascii_alphabetic).to_ascii_uppercase();
        let digits = self.take_while(u8::is_ascii_digit).to_owned();
        let name = format!("{letters}{digits}");
        if letters.is_empty() || digits.is_empty() || letters.len() > 3 {
            return Err(format!("bad cell reference: {name}"));
        }
        let col = letters
            .bytes()
            .fold(0usize, |acc, b| acc * 26 + (b - b'A') as usize + 1)
            - 1;
        let row = digits.parse::<usize>().ok().and_then(|r| r.checked_sub(1));
        match row {
            Some(row) if row < self.sheet.rows().len() && col < self.sheet.cols() as usize => Ok((row, col as u16)),
            _ => Err(format!("cell {name} is outside the sheet")),
        }
    }
}
