//! The first half of a compressed block: the bytes that aren't copies of
//! anything earlier, all together and usually Huffman-coded.

use crate::frame::number;
use crate::huffman::{Table, Weights};
use crate::{Error, MAX_BLOCK};

/// How the literals are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// As they are.
    Raw,
    /// As one byte to repeat.
    Repeat,
    /// Huffman-coded, starting with a new table.
    Huffman,
    /// Huffman-coded with the last table that an earlier block sent.
    SameTable,
}

/// What the literals section says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// How the literals are stored.
    pub kind: Kind,
    /// How many literals there are.
    pub count: usize,
    /// The bytes that follow this header.
    pub packed: usize,
    /// Whether the Huffman codes are split into four streams, which a fast
    /// decoder can read side by side.
    pub four_streams: bool,
    /// The bytes that this header takes.
    pub len: usize,
}

impl Header {
    /// Reads the header at the start of a compressed block.
    pub fn read(block: &[u8]) -> Result<Self, Error> {
        let first = number(block, 0, 1)?;
        let format = first >> 2 & 3;
        let kind = match first & 3 {
            0 => Kind::Raw,
            1 => Kind::Repeat,
            2 => Kind::Huffman,
            _ => Kind::SameTable,
        };
        if kind == Kind::Raw || kind == Kind::Repeat {
            let (len, shift) = match format {
                1 => (2, 4),
                3 => (3, 4),
                _ => (1, 3),
            };
            let count = (number(block, 0, len)? >> shift) as usize;
            let packed = if kind == Kind::Raw { count } else { 1 };
            return Ok(Header { kind, count, packed, four_streams: false, len });
        }
        // Two numbers of the same width: the unpacked size, then the packed one.
        let (len, width) = match format {
            2 => (4, 14),
            3 => (5, 18),
            _ => (3, 10),
        };
        let head = number(block, 0, len)?;
        let mask = (1u64 << width) - 1;
        Ok(Header {
            kind,
            count: (head >> 4 & mask) as usize,
            packed: (head >> (4 + width) & mask) as usize,
            four_streams: format != 0,
            len,
        })
    }
}

/// Unpacks a block's literals to the start of `out`. Returns how many there
/// are, and how many bytes of the block they took. There may be at most `max`,
/// which is [`crate::frame::Header::max_block`]. `ready` says whether `table` holds
/// an earlier block's table, and is updated.
pub fn decode(
    block: &[u8],
    max: usize,
    table: &mut Table,
    ready: &mut bool,
    out: &mut [u8; MAX_BLOCK],
) -> Result<(usize, usize), Error> {
    let header = Header::read(block)?;
    let count = header.count;
    if count > max || count > out.len() {
        return Err(Error::BlockTooBig);
    }
    if block.len() - header.len < header.packed {
        return Err(Error::Truncated);
    }
    let end = header.len + header.packed;
    let data = &block[header.len..end];
    let out = &mut out[..count];
    match header.kind {
        Kind::Raw => out.copy_from_slice(data),
        Kind::Repeat => out.fill(data[0]),
        Kind::Huffman => {
            let (weights, used) = Weights::read(data)?;
            *ready = false;
            table.build(&weights)?;
            *ready = true;
            decode_streams(&data[used..], header.four_streams, table, out)?;
        }
        Kind::SameTable => {
            if !*ready {
                return Err(Error::NoEarlierTable);
            }
            decode_streams(data, header.four_streams, table, out)?;
        }
    }
    Ok((count, end))
}

fn decode_streams(data: &[u8], four: bool, table: &Table, out: &mut [u8]) -> Result<(), Error> {
    if !four {
        return table.decode(data, out);
    }
    // Three sizes come first. The fourth stream is whatever remains.
    let a = number(data, 0, 2)? as usize;
    let b = number(data, 2, 2)? as usize;
    let c = number(data, 4, 2)? as usize;
    let streams = &data[6..];
    if a + b + c > streams.len() {
        return Err(Error::Truncated);
    }
    // Each fills a quarter of the output, rounded up, and the last fills the rest.
    if out.len() < 6 {
        return Err(Error::BadBitstream);
    }
    let quarter = out.len().div_ceil(4);
    table.decode(&streams[..a], &mut out[..quarter])?;
    table.decode(&streams[a..a + b], &mut out[quarter..2 * quarter])?;
    table.decode(&streams[a + b..a + b + c], &mut out[2 * quarter..3 * quarter])?;
    table.decode(&streams[a + b + c..], &mut out[3 * quarter..])
}
