//! One bounded log. Undo and redo move the dividing point without copying the log.
//! Each record owns consecutive bytes in the second queue, in the same order.

use crate::{Error, HISTORY_BYTES, HISTORY_STEPS};
use alloc::collections::VecDeque;

#[derive(Clone, Copy)]
pub struct Change {
    pub at: usize,
    pub length: usize,
    pub inserted: bool,
    pub old_cursor: usize,
    pub old_version: u64,
    pub new_version: u64,
}

pub struct History {
    changes: VecDeque<Change>,
    bytes: VecDeque<u8>,
    // Lengths of the prefix already applied to the document.
    applied: usize,
    used: usize,
}

impl History {
    pub fn new(steps: usize, payload: usize) -> Result<Self, Error> {
        let mut changes = VecDeque::new();
        changes.try_reserve_exact(steps.max(HISTORY_STEPS)).map_err(|_| Error::NoMemory)?;
        let mut bytes = VecDeque::new();
        bytes.try_reserve_exact(payload.max(HISTORY_BYTES)).map_err(|_| Error::NoMemory)?;
        Ok(Self { changes, bytes, applied: 0, used: 0 })
    }

    /// Only called after all checks, with at most HISTORY_BYTES bytes.
    pub fn record(&mut self, change: Change, data: &[u8]) {
        self.changes.truncate(self.applied);
        self.bytes.truncate(self.used);
        while self.changes.len() == HISTORY_STEPS || self.bytes.len() + data.len() > HISTORY_BYTES {
            let Some(old) = self.changes.pop_front() else { break };
            self.bytes.drain(..old.length);
        }
        self.changes.push_back(change);
        self.bytes.extend(data.iter().copied());
        self.applied = self.changes.len();
        self.used = self.bytes.len();
    }

    /// On success, the slices are the two parts of one record across the ring seam.
    pub fn step(&mut self, redo: bool) -> Option<(Change, &[u8], &[u8])> {
        let index = if redo { self.applied } else { self.applied.checked_sub(1)? };
        let change = *self.changes.get(index)?;
        let start = if redo { self.used } else { self.used - change.length };
        let end = start + change.length;
        self.applied = if redo { index + 1 } else { index };
        self.used = if redo { end } else { start };
        let (a, b) = self.bytes.as_slices();
        let split = a.len();
        Some((
            change,
            &a[start.min(split)..end.min(split)],
            &b[start.saturating_sub(split)..end.saturating_sub(split)],
        ))
    }

    #[cfg(test)]
    pub fn allocated(&self) -> usize {
        self.bytes.capacity() + self.changes.capacity() * core::mem::size_of::<Change>()
    }
}
