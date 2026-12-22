//! The second half of a compressed block: instructions for rebuilding it.
//!
//! Each [`Sequence`] says "take the next few literals, then copy this many
//! bytes from that far back in the output". The three numbers are FSE-coded,
//! each with a table of its own, and their bits are mixed in one stream.

use crate::Error;
use crate::bits::Backward;
use crate::frame::number;
use crate::fse::{Distribution, Table};

/// One instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sequence {
    /// How many literals to take first.
    pub literals: usize,
    /// How many bytes to copy after them.
    pub length: usize,
    /// How far back to copy from, or a reference to a recent distance: see
    /// [`Recent::resolve`].
    pub offset: u32,
}

/// The tables for the three numbers. They outlive a block, because the next
/// one may use them again.
pub struct Tables {
    literals: Table,
    offsets: Table,
    lengths: Table,
}

impl Tables {
    /// Empty tables. The first block has to say what they are.
    pub const fn new() -> Self {
        Tables { literals: Table::new(), offsets: Table::new(), lengths: Table::new() }
    }
}

impl Default for Tables {
    fn default() -> Self {
        Self::new()
    }
}

/// What a code stands for: `base`, plus a number that is `bits` wide.
#[derive(Clone, Copy)]
struct Range {
    base: u32,
    bits: u8,
}

/// Every range starts where the one before it ends.
const fn ranges<const N: usize>(first: u32, bits: [u8; N]) -> [Range; N] {
    let mut all = [Range { base: 0, bits: 0 }; N];
    let mut base = first;
    let mut i = 0;
    while i < N {
        all[i] = Range { base, bits: bits[i] };
        base += 1 << bits[i];
        i += 1;
    }
    all
}

const LITERALS: [Range; 36] = ranges(
    0,
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11,
        12, 13, 14, 15, 16,
    ],
);
const LENGTHS: [Range; 53] = ranges(
    3,
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    ],
);

/// What the format fixes about each of the three tables.
struct Rules {
    /// The most rows it may have, as a power of two.
    max_log: u32,
    /// How many codes there are.
    codes: usize,
    /// The usual distribution, for blocks too small to be worth describing
    /// their own.
    usual: &'static [i16],
    usual_log: u32,
}

const LITERAL_RULES: Rules = Rules {
    max_log: 9,
    codes: LITERALS.len(),
    usual: &[
        4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1,
        1, -1, -1, -1, -1,
    ],
    usual_log: 6,
};
const OFFSET_RULES: Rules = Rules {
    max_log: 8,
    codes: 32,
    usual: &[
        1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1,
    ],
    usual_log: 5,
};
const LENGTH_RULES: Rules = Rules {
    max_log: 9,
    codes: LENGTHS.len(),
    usual: &[
        1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1,
    ],
    usual_log: 6,
};

/// How many sequences there are, and how many bytes said so.
pub fn count(data: &[u8]) -> Result<(usize, usize), Error> {
    let first = number(data, 0, 1)? as usize;
    if first < 128 {
        Ok((first, 1))
    } else if first < 255 {
        Ok((((first - 128) << 8) + number(data, 1, 1)? as usize, 2))
    } else {
        Ok((number(data, 1, 2)? as usize + 0x7F00, 3))
    }
}

/// Sets up one table in the way that `mode` says. Returns the bytes it took.
fn set_up(
    table: &mut Table,
    rules: &Rules,
    mode: u8,
    ready: bool,
    data: &[u8],
) -> Result<usize, Error> {
    match mode {
        0 => {
            table.build(&Distribution::fixed(rules.usual, rules.usual_log));
            Ok(0)
        }
        1 => {
            let symbol = number(data, 0, 1)? as u8;
            if symbol as usize >= rules.codes {
                return Err(Error::BadTable);
            }
            table.set_single(symbol);
            Ok(1)
        }
        2 => {
            let (given, used) = Distribution::read(data, rules.max_log, rules.codes)?;
            table.build(&given);
            Ok(used)
        }
        _ => {
            if !ready {
                return Err(Error::NoEarlierTable);
            }
            Ok(0)
        }
    }
}

/// Reads a block's sequences one at a time.
pub struct Reader<'a> {
    tables: &'a Tables,
    bits: Backward<'a>,
    literals: usize,
    offsets: usize,
    lengths: usize,
    left: usize,
}

impl<'a> Reader<'a> {
    /// Sets up the tables for `count` sequences, which mustn't be zero. `data`
    /// starts after the count and runs to the end of the block. `ready` says
    /// whether `tables` hold an earlier block's, and is updated.
    pub fn new(
        data: &'a [u8],
        count: usize,
        tables: &'a mut Tables,
        ready: &mut bool,
    ) -> Result<Self, Error> {
        let modes = number(data, 0, 1)? as u8;
        if modes & 3 != 0 {
            return Err(Error::Unsupported);
        }
        let earlier = *ready;
        *ready = false;
        let mut at = 1;
        let (literals, offsets, lengths) = (modes >> 6, modes >> 4 & 3, modes >> 2 & 3);
        at += set_up(&mut tables.literals, &LITERAL_RULES, literals, earlier, &data[at..])?;
        at += set_up(&mut tables.offsets, &OFFSET_RULES, offsets, earlier, &data[at..])?;
        at += set_up(&mut tables.lengths, &LENGTH_RULES, lengths, earlier, &data[at..])?;
        *ready = true;

        let mut bits = Backward::new(&data[at..])?;
        let literals = tables.literals.start(&mut bits)?;
        let offsets = tables.offsets.start(&mut bits)?;
        let lengths = tables.lengths.start(&mut bits)?;
        Ok(Reader { tables, bits, literals, offsets, lengths, left: count })
    }

    /// The next sequence, or `None` after the last, when the stream has to be
    /// used up exactly.
    pub fn read(&mut self) -> Result<Option<Sequence>, Error> {
        if self.left == 0 {
            if self.bits.left() != 0 {
                return Err(Error::BadBitstream);
            }
            return Ok(None);
        }
        let tables = self.tables;
        let offset_code = tables.offsets.row(self.offsets).symbol as u32;
        let length = LENGTHS[tables.lengths.row(self.lengths).symbol as usize];
        let literals = LITERALS[tables.literals.row(self.literals).symbol as usize];

        let offset = (1u32 << offset_code) + self.bits.read(offset_code)?;
        let length = length.base + self.bits.read(length.bits as u32)?;
        let literals = literals.base + self.bits.read(literals.bits as u32)?;

        self.left -= 1;
        if self.left > 0 {
            self.literals = tables.literals.advance(self.literals, &mut self.bits)?;
            self.lengths = tables.lengths.advance(self.lengths, &mut self.bits)?;
            self.offsets = tables.offsets.advance(self.offsets, &mut self.bits)?;
        }
        Ok(Some(Sequence { literals: literals as usize, length: length as usize, offset }))
    }
}

/// The last three distances copied from, latest first. Data often repeats at
/// the same distance (think of the rows of a table), so using one again is
/// cheaper than spelling it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recent([u32; 3]);

impl Recent {
    /// What every frame starts with.
    pub const fn new() -> Self {
        Recent([1, 4, 8])
    }

    /// Turns a sequence's `offset` into a distance, and remembers it.
    ///
    /// Values above 3 are a distance plus 3. The values 1 to 3 pick a recent
    /// distance. After no literals, picking the latest would only have made the
    /// previous copy longer, so the choices shift by one, and 3 means "the
    /// latest, less 1".
    pub fn resolve(&mut self, sequence: Sequence) -> Result<usize, Error> {
        let [first, second, third] = self.0;
        let choice = sequence.offset + (sequence.literals == 0) as u32;
        let now = if sequence.offset > 3 {
            [sequence.offset - 3, first, second]
        } else {
            match choice {
                1 => [first, second, third],
                2 => [second, first, third],
                3 => [third, first, second],
                _ => [first - 1, first, second],
            }
        };
        if now[0] == 0 {
            return Err(Error::BadDistance);
        }
        self.0 = now;
        Ok(now[0] as usize)
    }
}

impl Default for Recent {
    fn default() -> Self {
        Self::new()
    }
}
