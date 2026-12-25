//! Cursor overlay and the lab serial copy. Neither changes the grid.

use abi::row::{self, Cell};

// Valid palette indices are 0..=4. Bit 31 is private to the redraw cache.
const CURSOR: u32 = 1 << 31;

/// Prefer the old height-based scale, reducing it if 80 columns plus
/// margins would otherwise be lost on a narrow display.
pub fn scale(width: usize, height: usize, letter_width: usize) -> usize {
    let ideal = (height / 400).clamp(1, 6);
    let fit = (width / 84) / letter_width.max(1);
    ideal.min(fit.max(1))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shown(Cell);

impl Shown {
    pub fn new(cell: Cell, cursor: bool) -> Self {
        Self(if cursor { cell | CURSOR } else { cell })
    }

    pub fn code(self) -> u32 {
        row::code(self.0)
    }

    pub fn color(self) -> u8 {
        if self.0 & CURSOR != 0 && self.code() == 32 {
            row::ACCENT
        } else {
            row::color(self.0 & !CURSOR)
        }
    }

    /// Invert just the cursor block. Leave any dots outside it intact.
    pub fn dot(self, x: usize, y: usize, glyph: bool) -> bool {
        let inside = self.0 & CURSOR != 0 && x < 5 && (1..9).contains(&y);
        glyph != inside
    }
}

/// Mirror an already validated row. A slow port can cut the copy short.
/// Always finish a nonempty row with CR LF, even if its time ran out.
pub fn echo(cells: &[Cell], mut time_left: impl FnMut() -> bool, mut send: impl FnMut(u8)) {
    if cells.is_empty() {
        return;
    }
    for &cell in cells {
        if !time_left() {
            break;
        }
        let code = row::code(cell);
        send(if code < 128 { code as u8 } else { b'?' });
    }
    send(b'\r');
    send(b'\n');
}
