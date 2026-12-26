//! Byte-preserving text for Cairn's editor.
//!
//! Feed a Loader, finish it, then edit a Document. Byte offsets are zero based.
//! Only Loader::new allocates. All operations on an open document are bounded,
//! including history. Compare version() with the value at the last confirmed save.
//!
//! Letters that the font has and tabs are editable. LF, CR and CRLF each take one step.
//! Insertion takes ASCII only, since no key gives anything else yet. Other controls and
//! what the font lacks are protected. Known neighbours get
//! separate markers. A possible mark stays with its base and any immediately
//! following non-ASCII scalar (see units.rs). Markers are never saved as text.
//! The flat byte buffer trades linear edits and line scans for a fixed footprint.
//! No per-line or per-character index grows with input complexity.

#![no_std]

extern crate alloc;
use alloc::vec::Vec;
use history::{Change, History};

mod history;
mod units;

#[cfg(test)]
mod tests;

pub const LIMIT: usize = 1 << 20;
pub const PIECE: usize = 56 << 10;
pub const HISTORY_STEPS: usize = 4096;
pub const HISTORY_BYTES: usize = 256 << 10;
pub const WINDOW_CELLS: usize = 64 << 10;

// Every accepted operation fits in the log even when it evicts all older operations.
const _: () = assert!(HISTORY_STEPS > 0 && HISTORY_BYTES >= PIECE && PIECE >= 2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Couldn't reserve the document and its history at open.
    NoMemory,
    /// The complete piece or edit would exceed LIMIT.
    TooLarge,
    /// Split the insertion into batches of at most PIECE bytes. Keep CRLF
    /// together or the next batch starting with LF will be refused.
    InsertTooLong,
    /// Input contains something other than printable ASCII, a tab or a line end.
    CannotDisplay,
    /// Deleting this cell would destroy bytes that cannot be shown.
    Protected,
    /// The change would merge neighbouring bytes into a different unit.
    WouldJoin,
    /// Seek would split a protected cell or a CRLF pair.
    InsideUnit,
    /// Seek is past the end of the document.
    Outside,
    /// Too many cells or not enough space in the supplied slice.
    BadWindow,
    /// A new edit could no longer be distinguished from an earlier one.
    CounterFull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Start,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Blank,
    Letter(char),
    Tab,
    Protected,
}

pub struct Loader {
    bytes: Vec<u8>,
    history: History,
}

impl Loader {
    /// Reserve the full working set before accepting any input.
    pub fn new() -> Result<Self, Error> {
        Self::reserve(LIMIT, HISTORY_STEPS, HISTORY_BYTES)
    }

    // Tests can force each reservation to fail without exhausting the host.
    fn reserve(limit: usize, steps: usize, payload: usize) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(limit.max(LIMIT)).map_err(|_| Error::NoMemory)?;
        Ok(Self { bytes, history: History::new(steps, payload)? })
    }

    /// A refused piece leaves the whole previous prefix intact.
    pub fn push(&mut self, piece: &[u8]) -> Result<(), Error> {
        if piece.len() > LIMIT - self.bytes.len() {
            return Err(Error::TooLarge);
        }
        self.bytes.extend_from_slice(piece);
        Ok(())
    }

    pub fn finish(self) -> Document {
        Document { bytes: self.bytes, history: self.history, cursor: 0, goal: None, edits: 0, version: 0 }
    }
}

pub struct Document {
    bytes: Vec<u8>,
    history: History,
    // Always a unit boundary, including after a splice, undo or redo.
    cursor: usize,
    // Preferred column while traversing short lines.
    goal: Option<usize>,
    edits: u64,
    version: u64,
}

impl Document {
    /// Heap capacity in bytes for the document and both history buffers.
    pub fn allocated(&self) -> usize {
        self.bytes.capacity() + self.history.allocated()
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Advances on every successful change, including undo and redo.
    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// Undo restores the earlier version. Editing after undo gets a fresh one.
    /// This identifies a history state only within this document, not a disk revision.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Raw slices may split a line ending or a scalar. Concatenate in order.
    pub fn pieces(&self) -> core::slice::Chunks<'_, u8> {
        self.bytes.chunks(PIECE)
    }

    /// Go to a byte offset, refusing the middle of a line end or protected unit.
    pub fn seek(&mut self, at: usize) -> Result<(), Error> {
        if at > self.len() {
            return Err(Error::Outside);
        }
        if units::joins(&self.bytes[..at], &self.bytes[at..]) {
            return Err(Error::InsideUnit);
        }
        self.cursor = at;
        self.goal = None;
        Ok(())
    }

    /// Home and End stay on this line. Start and Finish span the document.
    pub fn move_cursor(&mut self, motion: Motion) {
        let bytes = &self.bytes;
        let at = self.cursor;
        let goal = self.goal.take();
        self.cursor = match motion {
            Motion::Left => units::previous(bytes, at),
            Motion::Right => units::next(bytes, at),
            Motion::Start => 0,
            Motion::Finish => bytes.len(),
            Motion::Home => units::start(bytes, at),
            Motion::End => units::end(bytes, at),
            Motion::Up | Motion::Down => {
                let col = goal.unwrap_or_else(|| units::column(bytes, at));
                self.goal = Some(col);
                let line = if motion == Motion::Up {
                    let start = units::start(bytes, at);
                    if start == 0 {
                        return;
                    }
                    units::start(bytes, units::previous(bytes, start))
                } else {
                    let end = units::end(bytes, at);
                    if end == bytes.len() {
                        return;
                    }
                    units::next(bytes, end)
                };
                units::advance(bytes, line, col)
            }
        };
    }

    /// Split this line using its terminator. At EOF inherit the previous one.
    /// LF immediately after a lone CR would merge two breaks, so use CR there.
    pub fn newline(&mut self) -> Result<(), Error> {
        let at = self.cursor;
        let end = units::end(&self.bytes, at);
        let mut ending: &[u8] = if end < self.len() {
            &self.bytes[end..units::next(&self.bytes, end)]
        } else {
            let start = units::start(&self.bytes, at);
            if start == 0 {
                b"\n"
            } else {
                &self.bytes[units::previous(&self.bytes, start)..start]
            }
        };
        if ending == b"\n" && self.bytes[..at].ends_with(b"\r") {
            ending = b"\r";
        }
        // Use static slices so the document is not borrowed during insertion.
        match ending {
            b"\r\n" => self.insert(b"\r\n"),
            b"\r" => self.insert(b"\r"),
            _ => self.insert(b"\n"),
        }
    }

    /// Insert a single undoable batch of at most PIECE bytes. Supply the exact
    /// line endings wanted. Empty input is a no-op.
    pub fn insert(&mut self, data: &[u8]) -> Result<(), Error> {
        if data.is_empty() {
            return Ok(());
        }
        if data.len() > LIMIT - self.len() {
            return Err(Error::TooLarge);
        }
        if data.len() > PIECE {
            return Err(Error::InsertTooLong);
        }
        for &b in data {
            if !units::printable(b) && b != b'\t' && !units::ending(b) {
                return Err(Error::CannotDisplay);
            }
        }
        let at = self.cursor;
        if units::joins(&self.bytes[..at], data) || units::joins(data, &self.bytes[at..]) {
            return Err(Error::WouldJoin);
        }
        let change = self.change(at, data.len(), true)?;
        self.history.record(change, data);
        put(&mut self.bytes, at, data, &[]);
        self.finish_change(at + data.len(), change.new_version);
        Ok(())
    }

    /// Delete the next unit. At the end there is nothing to do.
    pub fn delete(&mut self) -> Result<bool, Error> {
        self.remove(self.cursor, units::next(&self.bytes, self.cursor))
    }

    /// Delete the preceding unit. At the start there is nothing to do.
    pub fn backspace(&mut self) -> Result<bool, Error> {
        self.remove(units::previous(&self.bytes, self.cursor), self.cursor)
    }

    fn remove(&mut self, at: usize, end: usize) -> Result<bool, Error> {
        if at == end {
            return Ok(false);
        }
        if units::cell(&self.bytes, at, end) == Cell::Protected
            && !self.bytes[at..end].iter().copied().all(units::ending)
        {
            return Err(Error::Protected);
        }
        if units::joins(&self.bytes[..at], &self.bytes[end..]) {
            return Err(Error::WouldJoin);
        }
        let change = self.change(at, end - at, false)?;
        self.history.record(change, &self.bytes[at..end]);
        self.bytes.drain(at..end);
        self.finish_change(at, change.new_version);
        Ok(true)
    }

    fn change(&self, at: usize, length: usize, inserted: bool) -> Result<Change, Error> {
        let new_version = self.edits.checked_add(1).ok_or(Error::CounterFull)?;
        Ok(Change { at, length, inserted, old_cursor: self.cursor, old_version: self.version, new_version })
    }

    fn finish_change(&mut self, cursor: usize, version: u64) {
        self.edits += 1;
        self.version = version;
        self.cursor = cursor;
        self.goal = None;
    }

    /// False means there is no older retained change.
    pub fn undo(&mut self) -> Result<bool, Error> {
        self.replay(false)
    }
    /// A fresh edit discards redo. A rejected edit leaves redo intact.
    pub fn redo(&mut self) -> Result<bool, Error> {
        self.replay(true)
    }

    fn replay(&mut self, redo: bool) -> Result<bool, Error> {
        if self.edits == u64::MAX {
            return Err(Error::CounterFull);
        }
        let Some((change, a, b)) = self.history.step(redo) else { return Ok(false) };
        let at = change.at;
        let end = at + change.length;
        // These are exact inverses. Both document lengths fit the original reservation.
        if change.inserted == redo {
            put(&mut self.bytes, at, a, b);
        } else {
            self.bytes.drain(at..end);
        }
        if redo {
            self.finish_change(if change.inserted { end } else { at }, change.new_version);
        } else {
            self.finish_change(change.old_cursor, change.old_version);
        }
        Ok(true)
    }

    /// Zero-based (line, column) in display cells. A trailing line end starts an empty line.
    pub fn position(&self) -> (usize, usize) {
        let mut at = 0;
        let mut row = 0;
        loop {
            let end = units::end(&self.bytes[..self.cursor], at);
            if end >= self.cursor {
                break;
            }
            row += 1;
            at = units::next(&self.bytes, end);
        }
        (row, units::distance(&self.bytes, at, self.cursor))
    }

    /// Draw a rectangular slice, without wrapping, into caller-owned cells in row
    /// order. Only the first width * height cells change. Rows and columns start
    /// at zero. Out-of-document cells are blank. No work depends on offscreen
    /// coordinates beyond the size of the document.
    pub fn window(
        &self,
        top: usize,
        left: usize,
        width: usize,
        height: usize,
        cells: &mut [Cell],
    ) -> Result<(), Error> {
        self.window_with_edges(top, left, width, height, cells, &mut [])
    }

    /// As window(), optionally reporting hidden cells to the left and right
    /// of each row. Blank padding and empty lines never count as hidden text.
    pub fn window_with_edges(
        &self,
        top: usize,
        left: usize,
        width: usize,
        height: usize,
        cells: &mut [Cell],
        edges: &mut [(bool, bool)],
    ) -> Result<(), Error> {
        let count = width.checked_mul(height).ok_or(Error::BadWindow)?;
        if count > WINDOW_CELLS || count > cells.len() || (!edges.is_empty() && edges.len() < height) {
            return Err(Error::BadWindow);
        }
        if count == 0 {
            return Ok(());
        }
        cells[..count].fill(Cell::Blank);
        if !edges.is_empty() {
            edges[..height].fill((false, false));
        }
        let bytes = &self.bytes;
        let mut at = 0;
        let mut line = 0;
        while at < bytes.len() && line < top {
            at = units::next(bytes, units::end(bytes, at));
            line += 1;
        }
        for (index, row) in cells[..count].chunks_mut(width).enumerate() {
            if at == bytes.len() {
                break;
            }
            let start = at;
            at = units::advance(bytes, at, left);
            let hidden = at != start;
            for cell in row {
                if at == bytes.len() || units::ending(bytes[at]) {
                    break;
                }
                let end = units::next(bytes, at);
                *cell = units::cell(bytes, at, end);
                at = end;
            }
            if let Some(edge) = edges.get_mut(index) {
                *edge = (hidden, at < bytes.len() && !units::ending(bytes[at]));
            }
            at = units::next(bytes, units::end(bytes, at));
        }
        Ok(())
    }
}

// The backing store has room for LIMIT bytes throughout its lifetime.
fn put(bytes: &mut Vec<u8>, at: usize, a: &[u8], b: &[u8]) {
    let old = bytes.len();
    let length = a.len() + b.len();
    bytes.resize(old + length, 0);
    bytes.copy_within(at..old, at + length);
    bytes[at..at + a.len()].copy_from_slice(a);
    bytes[at + a.len()..at + length].copy_from_slice(b);
}
