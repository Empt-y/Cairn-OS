//! Finite State Entropy: spending fewer bits on common symbols.
//!
//! Huffman codes cost a whole number of bits, which wastes space when the
//! ideal is, say, 0.3. FSE gets around that with a state machine. The state is
//! a row number in a table. Each row names the symbol it stands for, and how to
//! reach the next row: read a few bits and add them to a base. Common symbols
//! own many rows, so moving on from one of them takes few bits.
//!
//! A stream never carries the table itself, only a [`Distribution`]: how many
//! rows each symbol owns. Both sides build the same table from that.

use crate::Error;
use crate::bits::{Backward, Forward};

/// Rows in the largest table the format allows (2 to the power 9).
pub const MAX_ROWS: usize = 512;

/// How many of a table's rows each symbol owns.
pub struct Distribution {
    /// Rows for each symbol. -1 marks one so rare that it gets a single row
    /// and has to start again from scratch after it.
    pub rows: [i16; 256],
    /// How many of `rows` are in use.
    pub symbols: usize,
    /// The table has 2 to the power `log` rows.
    pub log: u32,
}

impl Distribution {
    /// Reads a distribution from the start of `data`. Returns it with the
    /// number of bytes it took. `max_log` and `max_symbols` are the limits for
    /// the kind of table being described: at most 9 and 256.
    ///
    /// One symbol may own every row. RFC 8878 rules that out in one place and
    /// allows it in another, and the reference accepts it.
    pub fn read(data: &[u8], max_log: u32, max_symbols: usize) -> Result<(Self, usize), Error> {
        let mut bits = Forward::new(data);
        let log = bits.read(4) + 5;
        if log > max_log {
            return Err(Error::BadTable);
        }
        let mut rows = [0i16; 256];
        let mut symbols = 0;
        // Rows not given out yet. The table is complete when this reaches zero.
        let mut left = 1i32 << log;
        while left > 0 {
            if symbols >= max_symbols {
                return Err(Error::BadTable);
            }
            // A value from 0 to left + 1 comes next. That range is rarely a power
            // of two, so the smallest values are written with one bit fewer.
            let highest = left as u32 + 1;
            let width = highest.ilog2() + 1;
            let short = (1u32 << width) - 1 - highest;
            let low_mask = (1u32 << (width - 1)) - 1;
            let mut value = bits.peek(width);
            if value & low_mask < short {
                value &= low_mask;
                bits.skip(width - 1);
            } else {
                if value > low_mask {
                    value -= short;
                }
                bits.skip(width);
            }
            let count = value as i32 - 1;
            rows[symbols] = count as i16;
            symbols += 1;
            left -= count.abs();
            if count == 0 {
                // Unused symbols come in runs: 2 bits say how many more to skip,
                // and 3 means "three, and another 2 bits follow".
                loop {
                    let skip = bits.read(2) as usize;
                    symbols += skip;
                    if symbols > max_symbols {
                        return Err(Error::BadTable);
                    }
                    if skip < 3 {
                        break;
                    }
                }
            }
        }
        let used = bits.bytes_used()?;
        Ok((Distribution { rows, symbols, log }, used))
    }

    /// A distribution fixed by the format rather than read from the stream.
    pub fn fixed(given: &[i16], log: u32) -> Self {
        let mut rows = [0i16; 256];
        rows[..given.len()].copy_from_slice(given);
        Distribution { rows, symbols: given.len(), log }
    }
}

/// One row of a decoding table.
#[derive(Clone, Copy)]
pub struct Row {
    /// What being in this state means.
    pub symbol: u8,
    /// How many bits to read to find the next state...
    pub bits: u8,
    /// ...and what to add to them.
    pub base: u16,
}

/// A decoding table: 2 to the power `log` rows.
pub struct Table {
    rows: [Row; MAX_ROWS],
    log: u32,
}

impl Table {
    /// A table with a single row, which stands for symbol 0.
    pub const fn new() -> Self {
        Table { rows: [Row { symbol: 0, bits: 0, base: 0 }; MAX_ROWS], log: 0 }
    }

    /// The table for a stream that repeats one symbol: it never needs any bits.
    pub fn set_single(&mut self, symbol: u8) {
        self.rows[0] = Row { symbol, bits: 0, base: 0 };
        self.log = 0;
    }

    /// Builds the table that `given` describes.
    pub fn build(&mut self, given: &Distribution) {
        let size = 1usize << given.log;
        self.log = given.log;

        // The rarest symbols take single rows from the bottom of the table up.
        let mut free = size;
        let mut next = [0u16; 256];
        let mut symbol = 0;
        while symbol < given.symbols {
            if given.rows[symbol] == -1 {
                free -= 1;
                self.rows[free].symbol = symbol as u8;
                next[symbol] = 1;
            } else {
                next[symbol] = given.rows[symbol] as u16;
            }
            symbol += 1;
        }

        // The others are scattered over what is left. This step is odd, so it
        // visits every row exactly once before it returns to the first.
        let step = (size >> 1) + (size >> 3) + 3;
        let mut at = 0;
        let mut symbol = 0;
        while symbol < given.symbols {
            let mut i = 0;
            while i < given.rows[symbol] {
                self.rows[at].symbol = symbol as u8;
                at = (at + step) & (size - 1);
                while at >= free && free > 0 {
                    at = (at + step) & (size - 1);
                }
                i += 1;
            }
            symbol += 1;
        }

        // A symbol with n rows shares the whole table between them as targets, so
        // each of its rows needs just enough bits to choose within its share.
        let mut i = 0;
        while i < size {
            let symbol = self.rows[i].symbol as usize;
            let share = next[symbol] as u32;
            next[symbol] += 1;
            let bits = given.log - share.ilog2();
            self.rows[i].bits = bits as u8;
            self.rows[i].base = ((share << bits) - size as u32) as u16;
            i += 1;
        }
    }

    /// Reads the first state of a stream.
    pub fn start(&self, bits: &mut Backward) -> Result<usize, Error> {
        Ok(bits.read(self.log)? as usize)
    }

    /// The row for a state.
    pub fn row(&self, state: usize) -> Row {
        self.rows[state]
    }

    /// Moves to the next state.
    pub fn advance(&self, state: usize, bits: &mut Backward) -> Result<usize, Error> {
        let row = self.rows[state];
        Ok(row.base as usize + bits.read(row.bits as u32)? as usize)
    }
}

impl Default for Table {
    fn default() -> Self {
        Self::new()
    }
}
