//! A cursor only stops between units. The same rule serves movement, edits and drawing.
//! No decoding across input pieces is needed: we look at the assembled bytes.

use crate::Cell;

pub fn ending(b: u8) -> bool {
    b == b'\r' || b == b'\n'
}

pub fn printable(b: u8) -> bool {
    (b' '..=b'~').contains(&b)
}

/// Protect the base of a possible combining sequence as well as the unseen bytes.
/// Cairn has no Unicode tables. Err on the side of keeping too much: the first
/// valid scalar from U+0300 upwards may extend the character to its left.
/// A malformed lead byte by itself must not lock the preceding ASCII letter.
fn may_extend(right: &[u8]) -> bool {
    let size = match right.first() {
        Some(0xcc..=0xdf) => 2,
        Some(0xe0..=0xef) => 3,
        Some(0xf0..=0xf4) => 4,
        _ => return false,
    };
    match right.get(..size) {
        Some(bytes) => core::str::from_utf8(bytes).is_ok(),
        None => false,
    }
}

/// Would these neighbours form one unit? Never create a new join at a splice.
/// In particular, removing X in "\rX\n" would silently remove a second line too.
pub fn joins(left: &[u8], right: &[u8]) -> bool {
    match (left.last(), right.first()) {
        (Some(b'\r'), Some(b'\n')) => true,
        (Some(&a), Some(&b)) if b >= 128 => a >= 128 || (printable(a) && may_extend(right)),
        _ => false,
    }
}

pub fn next(bytes: &[u8], at: usize) -> usize {
    if at >= bytes.len() {
        return bytes.len();
    }
    let mut end = at + 1;
    while joins(&bytes[..end], &bytes[end..]) {
        end += 1;
    }
    end
}

pub fn previous(bytes: &[u8], at: usize) -> usize {
    let mut start = at.saturating_sub(1);
    while joins(&bytes[..start], &bytes[start..]) {
        start -= 1;
    }
    start
}

/// Line endings are handled by the caller. A whole opaque run takes one cell.
/// Tabs have their own visible symbol, distinct from both a space and padding.
pub fn cell(bytes: &[u8], at: usize, end: usize) -> Cell {
    match bytes[at] {
        b'\t' => Cell::Tab,
        b if printable(b) && end == at + 1 => Cell::Letter(b),
        _ => Cell::Protected,
    }
}

pub fn start(bytes: &[u8], mut at: usize) -> usize {
    while at != 0 && !ending(bytes[at - 1]) {
        at -= 1;
    }
    at
}

pub fn end(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && !ending(bytes[at]) {
        at += 1;
    }
    at
}

pub fn column(bytes: &[u8], at: usize) -> usize {
    let mut i = start(bytes, at);
    let mut count = 0;
    while i < at {
        i = next(bytes, i);
        count += 1;
    }
    count
}

pub fn advance(bytes: &[u8], mut at: usize, mut count: usize) -> usize {
    while count > 0 && at < bytes.len() && !ending(bytes[at]) {
        at = next(bytes, at);
        count -= 1;
    }
    at
}
