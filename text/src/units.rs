//! A cursor only stops between units. The same rule serves movement, edits and drawing.
//! No decoding across input pieces is needed: we look at the assembled bytes.

use crate::Cell;

pub fn ending(b: u8) -> bool {
    b == b'\r' || b == b'\n'
}

pub fn printable(b: u8) -> bool {
    (b' '..=b'~').contains(&b)
}

/// Decode only the first non-ASCII scalar. An incomplete or invalid prefix
/// must not lock a printable letter on its left.
fn scalar(bytes: &[u8]) -> Option<(u32, usize)> {
    let &lead = bytes.first()?;
    let (size, minimum, mask) = match lead {
        0xc2..=0xdf => (2, 0x80, 0x1f),
        0xe0..=0xef => (3, 0x800, 0x0f),
        0xf0..=0xf4 => (4, 0x10000, 7),
        _ => return None,
    };
    let mut value = u32::from(lead & mask);
    for &b in bytes.get(1..size)? {
        if b & 0xc0 != 0x80 {
            return None;
        }
        value = (value << 6) | u32::from(b & 0x3f);
    }
    if value < minimum || (0xd800..=0xdfff).contains(&value) || value > 0x10ffff {
        return None;
    }
    Some((value, size))
}

/// Protect possible combining marks with their base. Above U+02FF allow
/// only selected ranges without marks or format characters (Unicode 16).
/// This is a conservative editing rule, not full grapheme segmentation.
fn known(value: u32) -> bool {
    matches!(value,
        0x80..=0x02ff | 0x0370..=0x0482 | 0x048a..=0x052f | 0x1e00..=0x1fff |
        0x2010..=0x2027 | 0x2030..=0x205e | 0x20a0..=0x20cf | 0x2100..=0x2bff |
        0x3041..=0x3096 | 0x30a1..=0x30fa | 0x4e00..=0x9fff | 0xac00..=0xd7a3 |
        0x1f300..=0x1f3fa | 0x1f400..=0x1faff
    )
}

/// Check at most four bytes. A valid scalar followed by an extra continuation
/// byte is not a valid suffix.
fn ends_known(left: &[u8]) -> bool {
    let mut at = left.len();
    while at > left.len().saturating_sub(4) {
        at -= 1;
        if left[at] & 0xc0 != 0x80 {
            return match scalar(&left[at..]) {
                Some((value, size)) => at + size == left.len() && known(value),
                None => false,
            };
        }
    }
    false
}

/// Would these neighbours form one unit? Never create a new join at a splice.
/// In particular, removing X in "\rX\n" would silently remove a second line too.
pub fn joins(left: &[u8], right: &[u8]) -> bool {
    match (left.last(), right.first()) {
        (Some(b'\r'), Some(b'\n')) => true,
        (Some(&a), Some(&b)) if b >= 128 => {
            let Some((value, _)) = scalar(right) else { return a >= 128 };
            if a >= 128 {
                // Checking both sides keeps joined emoji intact. A mark also
                // keeps the next non-ASCII character in the same protected cell.
                !known(value) || !ends_known(left)
            } else {
                printable(a) && !known(value)
            }
        }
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

/// Line endings are handled by the caller. A single known scalar that the font has is a letter
/// like any other. Each protected unit gets one marker.
/// Tabs have their own visible symbol, distinct from both a space and padding.
pub fn cell(bytes: &[u8], at: usize, end: usize) -> Cell {
    match bytes[at] {
        b'\t' => Cell::Tab,
        b if printable(b) && end == at + 1 => Cell::Letter(b as char),
        _ => match scalar(&bytes[at..end]) {
            Some((value, size)) if size == end - at && known(value) => {
                char::from_u32(value).filter(|c| font::has(*c)).map_or(Cell::Protected, Cell::Letter)
            }
            _ => Cell::Protected,
        },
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
    distance(bytes, start(bytes, at), at)
}

/// Both offsets are stops on the same line. ASCII then costs one cell per
/// byte, including tabs and protected controls.
pub fn distance(bytes: &[u8], mut i: usize, at: usize) -> usize {
    if bytes[i..at].is_ascii() {
        return at - i;
    }
    let mut count = 0;
    while i < at {
        i = next(bytes, i);
        count += 1;
    }
    count
}

pub fn advance(bytes: &[u8], mut at: usize, mut count: usize) -> usize {
    // Check the far boundary too. The last ASCII letter in this prefix
    // could still be part of a protected unit with the next byte.
    let limit = at + count.min(bytes.len() - at);
    if bytes[at..limit].is_ascii() && !joins(&bytes[..limit], &bytes[limit..]) {
        return end(&bytes[..limit], at);
    }
    while count > 0 && at < bytes.len() && !ending(bytes[at]) {
        at = next(bytes, at);
        count -= 1;
    }
    at
}
