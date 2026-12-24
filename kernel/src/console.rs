//! Text on the screen, copied to the serial port.
use crate::font;
use alloc::{vec, vec::Vec};
use hal::Framebuffer;

pub struct Serial;
impl core::fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        s.bytes().for_each(|b| serial(b));
        Ok(())
    }
}
fn serial(byte: u8) {
    match byte {
        b'\n' => {
            hal::serial_send(b'\r');
            hal::serial_send(b'\n');
        }
        8 => [8, b' ', 8].into_iter().for_each(hal::serial_send),
        32..=126 => hal::serial_send(byte),
        _ => {} // colours mean nothing there
    }
}

const BACKGROUND: u32 = 0x1C1B22;
/// Plain, dim, good, bad, accent: the order of `abi::text`.
const COLORS: [u32; 5] = [0xE9E4DA, 0x928D9B, 0x8CCF9A, 0xF08A7B, 0xF2C46D];

type Cell = (u8, u8);
const BLANK: Cell = (b' ', 0);

struct Screen {
    pixels: Framebuffer,
    scale: usize,
    cols: usize,
    rows: usize,
    margin: (usize, usize),
    cells: Vec<Cell>,
    shown: Vec<Cell>,
}
pub struct Console { screen: Option<Screen>, row: usize, col: usize, color: u8 }

const CURSOR: u8 = 255;

impl Console {
    pub fn new(pixels: Option<Framebuffer>) -> Self {
        let screen = pixels.map(|mut pixels| {
            let scale = (pixels.height / 400).clamp(1, 6);
            let (w, h) = (font::WIDTH * scale, font::HEIGHT * scale);
            let cols = (pixels.width / w).saturating_sub(4).clamp(1, 120);
            let rows = (pixels.height / h).saturating_sub(2).max(1);
            let margin = ((pixels.width - cols * w) / 2, (pixels.height - rows * h) / 2);
            pixels.fill(BACKGROUND);
            Screen { pixels, scale, cols, rows, margin,
                     cells: vec![BLANK; cols * rows], shown: vec![BLANK; cols * rows] }
        });
        Console { screen, row: 0, col: 0, color: 0 }
    }
    /// Show the first part of this, as much as one millisecond allows, and say how much that
    /// was. A serial port can be slow, and nobody else runs meanwhile.
    pub fn write(&mut self, bytes: &[u8]) -> usize {
        let (start, mut shown) = (hal::cycles(), 0);
        while let Some(&b) = bytes.get(shown).filter(|_| shown == 0 || hal::cycles().saturating_sub(start) < hal::cycles_per_ms()) {
            serial(b);
            self.put(b);
            shown += 1;
        }
        if let Some(s) = &mut self.screen {
            s.show(self.row * s.cols + self.col);
        }
        shown
    }
    fn put(&mut self, byte: u8) {
        let Some(s) = &mut self.screen else { return };
        match byte {
            b'\n' => {
                self.col = 0;
                self.row += 1;
            }
            8 if self.col > 0 => {
                self.col -= 1;
                s.cells[self.row * s.cols + self.col] = BLANK;
            }
            8 if self.row > 0 => {
                self.row -= 1;
                self.col = s.cols - 1;
                s.cells[self.row * s.cols + self.col] = BLANK;
            }
            12 => {
                s.cells.fill(BLANK);
                (self.row, self.col) = (0, 0);
            }
            0x10..=0x14 => self.color = byte - 0x10,
            32..=126 => {
                s.cells[self.row * s.cols + self.col] = (byte, self.color);
                self.col += 1;
                if self.col == s.cols {
                    self.col = 0;
                    self.row += 1;
                }
            }
            _ => {}
        }
        if self.row == s.rows {
            s.cells.copy_within(s.cols.., 0);
            let last = s.cells.len() - s.cols;
            s.cells[last..].fill(BLANK);
            self.row -= 1;
        }
    }
}
impl Screen {
    /// Redraw only the characters that changed.
    fn show(&mut self, cursor: usize) {
        let (w, h) = (font::WIDTH * self.scale, font::HEIGHT * self.scale);
        let mut line = [0u32; font::WIDTH * 6];
        for i in 0..self.cells.len() {
            let mut cell = self.cells[i];
            if i == cursor {
                cell = (CURSOR, 4);
            }
            if self.shown[i] == cell {
                continue;
            }
            self.shown[i] = cell;
            let (x, y) = (self.margin.0 + i % self.cols * w, self.margin.1 + i / self.cols * h);
            for row in 0..h {
                for (col, p) in line[..w].iter_mut().enumerate() {
                    let (fx, fy) = (col / self.scale, row / self.scale);
                    let on = if cell.0 == CURSOR { (1..9).contains(&fy) && fx < 5 } else { font::dot(cell.0, fx, fy) };
                    *p = if on { COLORS[cell.1 as usize] } else { BACKGROUND };
                }
                self.pixels.draw(x, y + row, &line[..w]);
            }
        }
        self.pixels.flush();
    }
}

/// Writes on the screen when the kernel has failed. It uses nothing that could be broken by
/// then: no memory from the heap, and nothing of the `Console`.
pub struct LastWords { pixels: Framebuffer, scale: usize, x: usize, y: usize }
impl LastWords {
    pub fn new() -> Option<Self> {
        let mut pixels = hal::screen_for_last_words()?;
        pixels.fill(BACKGROUND);
        let scale = (pixels.height / 400).clamp(1, 6);
        Some(LastWords { x: 4 * font::WIDTH * scale, y: 4 * font::HEIGHT * scale, pixels, scale })
    }
    fn put(&mut self, letter: u8) {
        let (w, h, margin) = (font::WIDTH * self.scale, font::HEIGHT * self.scale, 4 * font::WIDTH * self.scale);
        let full = self.x + w + margin > self.pixels.width;
        if letter == b'\n' || full {
            self.x = margin;
            self.y += h;
        }
        if letter == b'\n' || full && letter == b' ' || self.y + h > self.pixels.height || self.x + w > self.pixels.width {
            return;
        }
        let colors = [BACKGROUND, COLORS[0]];
        for row in 0..h {
            let mut line = [0; font::WIDTH * 6];
            for (col, p) in line[..w].iter_mut().enumerate() {
                *p = colors[font::dot(letter, col / self.scale, row / self.scale) as usize];
            }
            self.pixels.draw(self.x, self.y + row, &line[..w]);
        }
        self.x += w;
    }
}
impl core::fmt::Write for LastWords {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        // Break lines between words, unless a word is longer than a line.
        for word in s.split_inclusive([' ', '\n']) {
            let (w, margin) = (font::WIDTH * self.scale, 4 * font::WIDTH * self.scale);
            let length = word.trim_end().len() * w;
            if self.x > margin && self.x + length + margin > self.pixels.width && length + 2 * margin <= self.pixels.width {
                self.put(b'\n');
            }
            word.bytes().for_each(|b| self.put(b));
        }
        Ok(())
    }
}
