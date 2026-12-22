//! Huffman codes: short codes for common bytes, long codes for rare ones.
//!
//! No code is the start of another, so the codes can be run together without
//! separators. The decoder looks at the next [`Table::log`] bits, uses them as
//! a row number, and the row says which byte it was and how many of those bits
//! really belonged to it.

use crate::Error;
use crate::bits::Backward;
use crate::fse;

/// The longest code the format allows, in bits.
pub const MAX_BITS: u32 = 11;

#[derive(Clone, Copy)]
struct Row {
    byte: u8,
    bits: u8,
}

/// A decoding table with a row for every possible next `log` bits.
pub struct Table {
    rows: [Row; 1 << MAX_BITS],
    log: u32,
}

/// How often each byte occurs, on a rough scale: one step up is twice as
/// often, and so a code one bit shorter. Zero means never.
pub struct Weights {
    /// The weight of each byte value.
    pub of: [u8; 256],
    /// How many of `of` are in use. The last one is left out: see [`Weights::last`].
    pub count: usize,
}

impl Weights {
    /// Reads the weights from the start of `data`. Returns them with the
    /// number of bytes they took.
    pub fn read(data: &[u8]) -> Result<(Self, usize), Error> {
        if data.is_empty() {
            return Err(Error::Truncated);
        }
        let head = data[0] as usize;
        let mut weights = Weights { of: [0; 256], count: 0 };
        let used;
        if head >= 128 {
            // Plain: 4 bits each, two to a byte.
            weights.count = head - 127;
            used = 1 + weights.count.div_ceil(2);
            if data.len() < used {
                return Err(Error::Truncated);
            }
            let mut i = 0;
            while i < weights.count {
                let pair = data[1 + i / 2];
                weights.of[i] = if i % 2 == 0 { pair >> 4 } else { pair & 15 };
                i += 1;
            }
        } else {
            used = 1 + head;
            if data.len() < used {
                return Err(Error::Truncated);
            }
            weights.read_packed(&data[1..used])?;
        }
        Ok((weights, used))
    }

    /// The weight of the last byte value, and the length of the longest code.
    ///
    /// The last weight isn't stored, because it can only be the one that makes
    /// the number of rows in the table up to a power of two.
    pub fn last(&self) -> Result<(u8, u32), Error> {
        if self.count >= self.of.len() {
            return Err(Error::BadTable);
        }
        // A byte of weight w fills 2^(w-1) rows.
        let mut rows = 0u32;
        let mut i = 0;
        while i < self.count {
            if self.of[i] as u32 > MAX_BITS {
                return Err(Error::BadTable);
            }
            rows += (1u32 << self.of[i]) >> 1;
            i += 1;
        }
        if rows == 0 {
            return Err(Error::BadTable);
        }
        let log = rows.ilog2() + 1;
        if log > MAX_BITS {
            return Err(Error::BadTable);
        }
        let missing = (1u32 << log) - rows;
        if !missing.is_power_of_two() {
            return Err(Error::BadTable);
        }
        Ok((missing.ilog2() as u8 + 1, log))
    }

    /// Weights that are themselves compressed with FSE. Two states take turns,
    /// and the stream says it is over by running out of bits.
    fn read_packed(&mut self, data: &[u8]) -> Result<(), Error> {
        let (given, used) = fse::Distribution::read(data, 6, 256)?;
        let mut table = fse::Table::new();
        table.build(&given);
        let mut bits = Backward::new(&data[used..])?;
        let mut current = table.start(&mut bits)?;
        let mut other = table.start(&mut bits)?;
        loop {
            // This weight, and at least one more after it, have to fit.
            if self.count + 2 > 255 {
                return Err(Error::BadTable);
            }
            let row = table.row(current);
            self.of[self.count] = row.symbol;
            self.count += 1;
            if row.bits as usize > bits.left() {
                self.of[self.count] = table.row(other).symbol;
                self.count += 1;
                return Ok(());
            }
            let next = table.advance(current, &mut bits)?;
            current = other;
            other = next;
        }
    }
}

impl Table {
    /// An empty table. [`Table::build`] has to fill it before use.
    pub const fn new() -> Self {
        Table { rows: [Row { byte: 0, bits: 0 }; 1 << MAX_BITS], log: 0 }
    }

    /// The longest code in the table, in bits.
    pub fn log(&self) -> u32 {
        self.log
    }

    /// Builds the table that `weights` describe.
    pub fn build(&mut self, weights: &Weights) -> Result<(), Error> {
        let mut of = weights.of;
        let (last, log) = weights.last()?;
        of[weights.count] = last;
        let count = weights.count + 1;

        // Rows go to the longest codes first, and in byte order among equals.
        let mut at = 0usize;
        let mut weight = 1u32;
        while weight <= log {
            let mut byte = 0;
            while byte < count {
                if of[byte] as u32 == weight {
                    let end = at + (1usize << (weight - 1));
                    let row = Row { byte: byte as u8, bits: (log + 1 - weight) as u8 };
                    self.rows[at..end].fill(row);
                    at = end;
                }
                byte += 1;
            }
            // The longest codes come in pairs, or the table is twice too big.
            if weight == 1 && at < 2 {
                return Err(Error::BadTable);
            }
            weight += 1;
        }
        self.log = log;
        Ok(())
    }

    /// Fills `out` from one stream, which has to end exactly there.
    pub fn decode(&self, data: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let mut bits = Backward::new(data)?;
        let mut i = 0;
        while i < out.len() {
            let row = self.rows[bits.peek(self.log) as usize];
            bits.skip(row.bits as u32)?;
            out[i] = row.byte;
            i += 1;
        }
        if bits.left() != 0 {
            return Err(Error::BadBitstream);
        }
        Ok(())
    }
}

impl Default for Table {
    fn default() -> Self {
        Self::new()
    }
}
