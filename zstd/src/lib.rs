//! A Zstandard decoder (RFC 8878) for places that have no operating system.
//!
//! It has no `unsafe`, no dependencies and no heap: the caller provides the
//! output buffer and 128 KiB of [`Scratch`]. It uses under 32 KiB of stack.
//! Bad input gives an [`Error`], never a panic.
//!
//! # From compressed bytes back to the file
//!
//! Zstandard compresses twice. It first replaces anything it has seen before by
//! a note saying "copy 20 bytes from 300 back". Then it writes what is left, the
//! new bytes and the notes, with short codes for whatever is common. Decoding
//! undoes that from the outside in, and each layer is a module:
//!
//! 1. [`frame`]: the header, then the blocks of at most 128 KiB.
//! 2. [`literals`]: a block's new bytes, unpacked by [`huffman`].
//! 3. [`sequences`]: its notes, unpacked by `fse`.
//! 4. [`decompress`]: follow the notes, which rebuilds the data.
//! 5. [`xxh64`]: check that the result is what went in.
//!
//! `cargo run -p zstd --example walk FILE.zst` prints these steps for a real file.
//!
//! # Limits
//!
//! Dictionaries aren't supported, and the whole output has to fit in one buffer.

#![no_std]

mod bits;
pub mod frame;
mod fse;
pub mod huffman;
pub mod literals;
pub mod sequences;
pub mod xxh64;

use frame::{BlockHeader, BlockKind};
use sequences::Recent;

/// The most that any block may hold: 128 KiB.
pub const MAX_BLOCK: usize = 128 * 1024;

/// Why some data could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The data ends too early.
    Truncated,
    /// The data doesn't start with Zstandard's magic number.
    NotZstd,
    /// The data uses something reserved, or a window over 3.75 GiB.
    Unsupported,
    /// The data was compressed with a dictionary.
    DictionaryNeeded,
    /// The output buffer is too small.
    OutputFull,
    /// A block is bigger than its frame allows.
    BlockTooBig,
    /// The description of a Huffman or FSE table makes no sense.
    BadTable,
    /// A block uses an earlier block's table, but there isn't one.
    NoEarlierTable,
    /// A stream of codes doesn't end where it should.
    BadBitstream,
    /// A sequence takes more literals than the block has.
    NotEnoughLiterals,
    /// A sequence copies from before the start of the data, or from further
    /// back than the frame's window.
    BadDistance,
    /// The output isn't as long as the header said.
    WrongSize,
    /// The output doesn't match the checksum.
    WrongChecksum,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Error::Truncated => "the data ends too early",
            Error::NotZstd => "this is not Zstandard data",
            Error::Unsupported => "the data uses an unsupported feature",
            Error::DictionaryNeeded => "the data needs a dictionary",
            Error::OutputFull => "the output buffer is too small",
            Error::BlockTooBig => "a block is bigger than its frame allows",
            Error::BadTable => "a table description is invalid",
            Error::NoEarlierTable => "a block refers to a table that does not exist",
            Error::BadBitstream => "a compressed stream does not end where it should",
            Error::NotEnoughLiterals => "a sequence takes more literals than there are",
            Error::BadDistance => "a sequence copies from further back than it may",
            Error::WrongSize => "the output is not as long as the header said",
            Error::WrongChecksum => "the output does not match its checksum",
        })
    }
}

impl core::error::Error for Error {}

/// Room for one block's literals. An app's stack is too small for it, so make it
/// on the heap: `vec![0; MAX_BLOCK].into_boxed_slice().try_into()`.
pub type Scratch = [u8; MAX_BLOCK];

/// Decompresses every frame in `input` to the start of `output`, and returns
/// how many bytes that made. After an error, `output` holds nothing useful. What
/// `scratch` holds makes no difference, before or after.
pub fn decompress(input: &[u8], output: &mut [u8], scratch: &mut Scratch) -> Result<usize, Error> {
    let mut read = 0;
    let mut written = 0;
    loop {
        let rest = &input[read..];
        if let Some(len) = frame::skippable(rest)? {
            read += len;
        } else {
            let (used, made) = decode_frame(rest, &mut output[written..], scratch)?;
            read += used;
            written += made;
        }
        if read == input.len() {
            return Ok(written);
        }
    }
}

/// What one block hands on to the next.
struct Carried {
    huffman: huffman::Table,
    huffman_ready: bool,
    sequences: sequences::Tables,
    sequences_ready: bool,
    recent: Recent,
}

/// Decodes the frame at the start of `input`. Returns the bytes read and written.
fn decode_frame(
    input: &[u8],
    output: &mut [u8],
    scratch: &mut Scratch,
) -> Result<(usize, usize), Error> {
    let header = frame::Header::read(input)?;
    if let Some(size) = header.content_size {
        if size > output.len() as u64 {
            return Err(Error::OutputFull);
        }
    }
    let max = header.max_block();
    let mut carried = Carried {
        huffman: huffman::Table::new(),
        huffman_ready: false,
        sequences: sequences::Tables::new(),
        sequences_ready: false,
        recent: Recent::new(),
    };
    let mut read = header.len;
    let mut written = 0;
    loop {
        let block = BlockHeader::read(input, read)?;
        read += 3;
        if block.size > max {
            return Err(Error::BlockTooBig);
        }
        let stored = if block.kind == BlockKind::Repeat { 1 } else { block.size };
        if input.len() - read < stored {
            return Err(Error::Truncated);
        }
        let data = &input[read..read + stored];
        read += stored;

        if block.kind == BlockKind::Compressed {
            written = decode_block(data, output, written, &header, &mut carried, scratch)?;
        } else {
            if output.len() - written < block.size {
                return Err(Error::OutputFull);
            }
            let target = &mut output[written..written + block.size];
            if block.kind == BlockKind::Raw {
                target.copy_from_slice(data);
            } else {
                target.fill(data[0]);
            }
            written += block.size;
        }
        if block.last {
            break;
        }
    }

    if let Some(size) = header.content_size {
        if size != written as u64 {
            return Err(Error::WrongSize);
        }
    }
    if header.checksum {
        // Only the low half of the hash is stored.
        let stored = frame::number(input, read, 4)?;
        read += 4;
        if stored != xxh64::hash(&output[..written]) & 0xFFFF_FFFF {
            return Err(Error::WrongChecksum);
        }
    }
    Ok((read, written))
}

/// Decodes one compressed block to `output[start..]`, where everything before
/// `start` is the frame so far. Returns where the output now ends.
fn decode_block(
    block: &[u8],
    output: &mut [u8],
    start: usize,
    header: &frame::Header,
    carried: &mut Carried,
    scratch: &mut Scratch,
) -> Result<usize, Error> {
    let max = header.max_block();
    let (literal_count, used) = literals::decode(
        block,
        max,
        &mut carried.huffman,
        &mut carried.huffman_ready,
        scratch,
    )?;
    let literals = &scratch[..literal_count];
    let rest = &block[used..];
    let (count, used) = sequences::count(rest)?;
    let rest = &rest[used..];

    // The output may not grow past either limit.
    let room = output.len() - start;
    let (limit, too_big) =
        if room < max { (output.len(), Error::OutputFull) } else { (start + max, Error::BlockTooBig) };

    let mut at = start;
    let mut taken = 0;
    if count == 0 {
        if !rest.is_empty() {
            return Err(Error::BadBitstream);
        }
    } else {
        let mut reader = sequences::Reader::new(
            rest,
            count,
            &mut carried.sequences,
            &mut carried.sequences_ready,
        )?;
        while let Some(sequence) = reader.read()? {
            if sequence.literals > literals.len() - taken {
                return Err(Error::NotEnoughLiterals);
            }
            if sequence.literals + sequence.length > limit - at {
                return Err(too_big);
            }
            let next = &literals[taken..taken + sequence.literals];
            output[at..at + sequence.literals].copy_from_slice(next);
            taken += sequence.literals;
            at += sequence.literals;

            let distance = carried.recent.resolve(sequence)?;
            // The reference allows some copies from beyond the window. RFC 8878 doesn't.
            if distance > at || distance as u64 > header.window {
                return Err(Error::BadDistance);
            }
            copy_back(output, at, distance, sequence.length);
            at += sequence.length;
        }
    }

    // Literals that no sequence took go on the end.
    let next = &literals[taken..];
    if next.len() > limit - at {
        return Err(too_big);
    }
    output[at..at + next.len()].copy_from_slice(next);
    Ok(at + next.len())
}

/// Copies `length` bytes to `at` from `distance` before it. The two may
/// overlap: a distance of 1 repeats a single byte, and so on.
fn copy_back(output: &mut [u8], at: usize, distance: usize, length: usize) {
    let from = at - distance;
    // Everything from `from` onwards repeats every `distance` bytes, so the
    // stretch that is safe to copy at once doubles each time.
    let mut done = 0;
    while done < length {
        let ready = distance + done;
        let step = if ready < length - done { ready } else { length - done };
        output.copy_within(from..from + step, at + done);
        done += step;
    }
}
