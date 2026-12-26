//! Terminal state without devices. Only construction allocates.
#![no_std]

extern crate alloc;
use abi::{
    row::{self, Cell, BLANK},
    Error,
};
use alloc::vec::Vec;
pub mod display;
mod keys;
mod utf8;
pub use keys::Keys;
pub use utf8::Utf8;

/// A checked ROW request. No pointer is looked up until the request has
/// passed these bounds. A query has no payload and ignores the coordinates.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub y: usize,
    pub count: usize,
    pub cursor: Option<(usize, usize)>,
}

impl Row {
    pub fn request((cols, rows): (usize, usize), args: [u64; 6]) -> Result<Option<Self>, Error> {
        let [_, y, _, count, x, line] = args;
        if count == 0 {
            return Ok(None);
        }
        if y >= rows as u64 || count > cols as u64 || count > row::MAX_COLUMNS as u64 {
            return Err(Error::BadRequest);
        }
        let cursor = match (x, line) {
            (u64::MAX, u64::MAX) => None,
            (x, line) if x < cols as u64 && line < rows as u64 => Some((x as usize, line as usize)),
            _ => return Err(Error::BadRequest),
        };
        Ok(Some(Self { y: y as usize, count: count as usize, cursor }))
    }
}

pub struct Grid {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
    // When streaming this is the next character position. Row writes can
    // put the cursor anywhere or hide it, independently of the row changed.
    cursor: Option<usize>,
    row_mode: bool,
    color: u8,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Result<Self, Error> {
        if cols == 0 || cols > row::MAX_COLUMNS || rows == 0 {
            return Err(Error::BadRequest);
        }
        let count = cols.checked_mul(rows).ok_or(Error::BadRequest)?;
        let mut cells = Vec::new();
        cells.try_reserve_exact(count).map_err(|_| Error::LimitReached)?;
        cells.resize(count, BLANK);
        Ok(Self { cols, rows, cells, cursor: Some(0), row_mode: false, color: row::PLAIN })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    /// Validate the complete request before changing any state. The cursor
    /// coordinates are (column, row). Empty requests only query the size.
    pub fn row(&mut self, y: usize, cells: &[Cell], cursor: Option<(usize, usize)>) -> Result<(), Error> {
        if cells.is_empty() {
            return Ok(());
        }
        if y >= self.rows || cells.len() > self.cols {
            return Err(Error::BadRequest);
        }
        let next = match cursor {
            None => None,
            Some((col, line)) if col < self.cols && line < self.rows => Some(line * self.cols + col),
            _ => return Err(Error::BadRequest),
        };
        for &cell in cells {
            let Some(letter) = char::from_u32(row::code(cell)) else { return Err(Error::BadRequest) };
            if letter.is_control() || row::color(cell) > row::ACCENT {
                return Err(Error::BadRequest);
            }
        }
        let start = y * self.cols;
        self.cells[start..start + cells.len()].copy_from_slice(cells);
        self.cells[start + cells.len()..start + self.cols].fill(BLANK);
        self.row_mode = true;
        self.cursor = next;
        Ok(())
    }

    /// Letters wrap at the edge, including the last column of the last row. Each takes one
    /// cell, whatever it is. Only the control characters named here do anything.
    pub fn put(&mut self, letter: char) {
        if self.row_mode {
            self.cells.fill(BLANK);
            self.cursor = Some(0);
            self.color = row::PLAIN;
            self.row_mode = false;
        }
        let mut at = self.cursor.unwrap_or(0);
        match letter {
            '\n' => at += self.cols - (at % self.cols),
            '\x08' if at > 0 => {
                at -= 1;
                self.cells[at] = BLANK;
            }
            '\x0c' => {
                self.cells.fill(BLANK);
                at = 0;
            }
            '\x10'..='\x14' => self.color = letter as u8 - 0x10,
            _ if letter.is_control() => {}
            _ => {
                self.cells[at] = row::cell(letter, self.color);
                at += 1;
            }
        }
        if at == self.cells.len() {
            self.cells.copy_within(self.cols.., 0);
            at -= self.cols;
            self.cells[at..].fill(BLANK);
        }
        self.cursor = Some(at);
    }
}
