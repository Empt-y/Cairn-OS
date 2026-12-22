//! Reading numbers that aren't whole bytes.
//!
//! Zstandard packs values into as few bits as it can, so a 5-bit number may
//! start in the middle of one byte and finish in the next. It does this in two
//! directions. Table descriptions are read [`Forward`]. The compressed data
//! itself is read [`Backward`], from the last byte to the first, because the
//! encoder's last step has to be the decoder's first one.

use crate::Error;

/// Reads from the first byte onwards, lowest bit of each byte first.
pub struct Forward<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Forward<'a> {
    /// Starts at the first bit of `data`.
    pub fn new(data: &'a [u8]) -> Self {
        Forward { data, at: 0 }
    }

    /// The next `count` bits (at most 16), without moving past them. Bits
    /// beyond the end read as zero; [`Forward::bytes_used`] reports the overrun.
    pub fn peek(&self, count: u32) -> u32 {
        let first = self.at / 8;
        let mut word = 0u32;
        let mut i = 0;
        while i < 3 {
            if first + i < self.data.len() {
                word |= (self.data[first + i] as u32) << (8 * i);
            }
            i += 1;
        }
        (word >> (self.at % 8)) & ((1 << count) - 1)
    }

    /// Moves past `count` bits.
    pub fn skip(&mut self, count: u32) {
        self.at += count as usize;
    }

    /// The next `count` bits (at most 16), moving past them.
    pub fn read(&mut self, count: u32) -> u32 {
        let value = self.peek(count);
        self.skip(count);
        value
    }

    /// How many bytes have been started, or an error if that is more than there are.
    pub fn bytes_used(&self) -> Result<usize, Error> {
        let used = self.at.div_ceil(8);
        if used > self.data.len() {
            return Err(Error::Truncated);
        }
        Ok(used)
    }
}

/// Reads from the last byte back to the first, highest bit of each byte first.
pub struct Backward<'a> {
    data: &'a [u8],
    left: usize,
}

impl<'a> Backward<'a> {
    /// Finds where the stream really ends.
    ///
    /// The number of bits is rarely a multiple of eight, so the encoder writes
    /// a single 1 after the last one and fills the byte with zeros. Everything
    /// below that highest 1 is data.
    pub fn new(data: &'a [u8]) -> Result<Self, Error> {
        if data.is_empty() {
            return Err(Error::Truncated);
        }
        let last = data[data.len() - 1];
        if last == 0 {
            return Err(Error::BadBitstream);
        }
        let padding = last.leading_zeros() as usize + 1;
        Ok(Backward { data, left: data.len() * 8 - padding })
    }

    /// How many bits have not been read yet.
    pub fn left(&self) -> usize {
        self.left
    }

    /// The next `count` bits (at most 32), without moving past them. If fewer
    /// are left, the missing low bits read as zero.
    pub fn peek(&self, count: u32) -> u32 {
        let wanted = count as usize;
        if self.left < wanted {
            let have = self.left as u32;
            return (self.bits_from(0, have) << (count - have)) as u32;
        }
        self.bits_from(self.left - wanted, count) as u32
    }

    /// Moves past `count` bits, which must exist.
    pub fn skip(&mut self, count: u32) -> Result<(), Error> {
        let count = count as usize;
        if count > self.left {
            return Err(Error::BadBitstream);
        }
        self.left -= count;
        Ok(())
    }

    /// The next `count` bits (at most 32), moving past them.
    pub fn read(&mut self, count: u32) -> Result<u32, Error> {
        let value = self.peek(count);
        self.skip(count)?;
        Ok(value)
    }

    /// `count` bits (at most 32) starting `start` bits into the data.
    fn bits_from(&self, start: usize, count: u32) -> u64 {
        let first = start / 8;
        let mut bytes = [0u8; 8];
        if first + 8 <= self.data.len() {
            bytes.copy_from_slice(&self.data[first..first + 8]);
        } else {
            let rest = self.data.len() - first;
            bytes[..rest].copy_from_slice(&self.data[first..]);
        }
        (u64::from_le_bytes(bytes) >> (start % 8)) & ((1u64 << count) - 1)
    }
}
