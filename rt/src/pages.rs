//! Shows more than fits on the screen, a page at a time.
use crate::{ask, key, say, text::{DIM, PLAIN}, Keyboard, Screen};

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
        let letters = line.chars().filter(|c| !c.is_control()).count();
        let rows = letters.div_ceil(COLUMNS).max(1);
        if self.left < rows && self.left < ROWS {
            if let Some(keyboard) = self.keyboard {
                const MORE: &str = "Space for more, q to stop";
                ask!(self.screen, "{DIM}{MORE}{PLAIN}");
                let more = loop {
                    match keyboard.key() {
                        Err(_) | Ok(b'q' | b'Q' | key::ESCAPE | key::INTERRUPT) => break false,
                        Ok(b' '..=b'~' | key::ENTER | key::DOWN | key::PAGE_DOWN) => break true,
                        Ok(_) => continue,
                    }
                };
                ask!(self.screen, "{}", "\x08".repeat(MORE.len()));
                if !more {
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
