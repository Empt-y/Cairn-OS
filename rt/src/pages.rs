//! Shows more than fits on the screen, a page at a time.
use crate::{ask, say, text::{DIM, PLAIN}, Keyboard, Screen};

/// Rows on a page, and letters in a row. Every screen has room for these.
const ROWS: usize = 20;
pub const COLUMNS: usize = 78;

pub struct Pages { screen: Screen, keyboard: Option<Keyboard>, left: usize }
impl Pages {
    pub fn new(screen: Screen, keyboard: Option<Keyboard>) -> Pages {
        Pages { screen, keyboard, left: ROWS }
    }
    /// Show a line. False if whoever reads has seen enough.
    pub fn line(&mut self, line: &str) -> bool {
        // Colours take no room.
        let letters = line.bytes().filter(|b| *b >= b' ').count();
        let rows = letters.div_ceil(COLUMNS).max(1);
        if self.left < rows && self.left < ROWS {
            if let Some(keyboard) = self.keyboard {
                const MORE: &str = "Space for more, q to stop";
                ask!(self.screen, "{DIM}{MORE}{PLAIN}");
                let key = keyboard.key();
                ask!(self.screen, "{}", "\x08".repeat(MORE.len()));
                if !matches!(key, Ok(k) if !matches!(k, b'q' | b'Q' | crate::key::ESCAPE | crate::key::INTERRUPT)) {
                    return false;
                }
            }
            self.left = ROWS;
        }
        self.left = self.left.saturating_sub(rows);
        say!(self.screen, "{line}");
        true
    }
}
