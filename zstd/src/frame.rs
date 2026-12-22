//! The outer layers: a frame holds a header, then blocks, then a checksum.

use crate::{Error, MAX_BLOCK};

/// The four bytes that start a frame, as a little-endian number.
pub const MAGIC: u32 = 0xFD2F_B528;

/// `count` bytes (at most 8) from `at`, lowest first.
pub(crate) fn number(data: &[u8], at: usize, count: usize) -> Result<u64, Error> {
    if at > data.len() || data.len() - at < count {
        return Err(Error::Truncated);
    }
    let mut value = 0u64;
    let mut i = 0;
    while i < count {
        value |= (data[at + i] as u64) << (8 * i);
        i += 1;
    }
    Ok(value)
}

/// If `data` starts with a skippable frame, which holds something other than
/// compressed data, its length.
pub fn skippable(data: &[u8]) -> Result<Option<usize>, Error> {
    if number(data, 0, 4)? & 0xFFFF_FFF0 != 0x184D_2A50 {
        return Ok(None);
    }
    let size = number(data, 4, 4)?;
    if size > (data.len() - 8) as u64 {
        return Err(Error::Truncated);
    }
    Ok(Some(8 + size as usize))
}

/// What a frame says about itself before its first block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// The size of the original data, if the frame gives it.
    pub content_size: Option<u64>,
    /// How far back a sequence may copy from.
    pub window: u64,
    /// Whether a checksum follows the last block.
    pub checksum: bool,
    /// The bytes that the header takes.
    pub len: usize,
}

impl Header {
    /// Reads the header at the start of `data`.
    pub fn read(data: &[u8]) -> Result<Self, Error> {
        if number(data, 0, 4)? != MAGIC as u64 {
            return Err(Error::NotZstd);
        }
        let flags = number(data, 4, 1)?;
        if flags & 0b1000 != 0 {
            return Err(Error::Unsupported);
        }
        let single_segment = flags & 0b10_0000 != 0;
        let mut at = 5;

        let mut window = 0;
        if !single_segment {
            let byte = number(data, at, 1)?;
            at += 1;
            let log = 10 + (byte >> 3);
            if log > 31 {
                return Err(Error::Unsupported);
            }
            window = (1u64 << log) + (1u64 << log) / 8 * (byte & 7);
        }

        let id_len = [0, 1, 2, 4][(flags & 3) as usize];
        if number(data, at, id_len)? != 0 {
            return Err(Error::DictionaryNeeded);
        }
        at += id_len;

        let size_len = match flags >> 6 {
            0 => single_segment as usize,
            1 => 2,
            2 => 4,
            _ => 8,
        };
        let mut content_size = None;
        if size_len > 0 {
            let size = number(data, at, size_len)?;
            // Two bytes start at 256, since smaller sizes fit in one.
            content_size = Some(if size_len == 2 { size + 256 } else { size });
        }
        at += size_len;
        if let (true, Some(size)) = (single_segment, content_size) {
            window = size;
        }
        Ok(Header { content_size, window, checksum: flags & 0b100 != 0, len: at })
    }

    /// The most that one block of this frame may hold, packed or unpacked.
    pub fn max_block(&self) -> usize {
        if self.window < MAX_BLOCK as u64 { self.window as usize } else { MAX_BLOCK }
    }
}

/// How a block stores its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// As it is.
    Raw,
    /// As one byte to repeat.
    Repeat,
    /// As literals and sequences.
    Compressed,
}

/// The three bytes before each block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockHeader {
    /// Whether the frame's blocks end with this one.
    pub last: bool,
    /// How it stores its data.
    pub kind: BlockKind,
    /// For [`BlockKind::Repeat`], the size of the output. Otherwise, the
    /// number of bytes that follow.
    pub size: usize,
}

impl BlockHeader {
    /// Reads the block header at `at`.
    pub fn read(data: &[u8], at: usize) -> Result<Self, Error> {
        let head = number(data, at, 3)? as usize;
        let kind = match head >> 1 & 3 {
            0 => BlockKind::Raw,
            1 => BlockKind::Repeat,
            2 => BlockKind::Compressed,
            _ => return Err(Error::Unsupported),
        };
        Ok(BlockHeader { last: head & 1 != 0, kind, size: head >> 3 })
    }
}
