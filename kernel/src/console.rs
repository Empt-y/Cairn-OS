//! Text on the screen, copied to the serial port.
use crate::font;
use abi::{row::{self, Cell, BLANK}, Error};
use terminal::{display::{echo, scale, Shown}, Grid};
use alloc::vec::Vec;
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

/// The rectangle available to apps. Reserve the trusted header here in G2.
fn app_area(width: usize, height: usize, w: usize, h: usize) -> (usize, usize, (usize, usize)) {
    let cols = (width / w).saturating_sub(4).clamp(1, row::MAX_COLUMNS);
    let rows = (height / h).saturating_sub(2).max(1);
    (cols, rows, (width.saturating_sub(cols * w) / 2, height.saturating_sub(rows * h) / 2))
}

struct Screen {
    pixels: Framebuffer,
    scale: usize,
    margin: (usize, usize),
    grid: Grid,
    shown: Vec<Shown>,
    revision: u64,
}
pub struct Console { screen: Option<Screen> }

fn time_left(start: u64) -> bool {
    hal::cycles().saturating_sub(start) < hal::cycles_per_ms()
}

impl Console {
    pub fn new(pixels: Option<Framebuffer>) -> Self {
        let screen = pixels.and_then(|mut pixels| {
            let scale = scale(pixels.width, pixels.height, font::WIDTH);
            let (w, h) = (font::WIDTH * scale, font::HEIGHT * scale);
            let (cols, rows, margin) = app_area(pixels.width, pixels.height, w, h);
            let grid = Grid::new(cols, rows).ok()?;
            let mut shown = Vec::new();
            shown.try_reserve_exact(grid.cells().len()).ok()?;
            shown.resize(grid.cells().len(), Shown::new(BLANK, false));
            pixels.fill(BACKGROUND);
            Some(Screen { pixels, scale, margin, grid, shown, revision: 0 })
        });
        Console { screen }
    }

    pub fn size(&self) -> Result<(usize, usize, u64), Error> {
        let screen = self.screen.as_ref().ok_or(Error::NotFound)?;
        // Never let a stale cached picture become current on wraparound.
        if screen.revision == u64::MAX { return Err(Error::LimitReached); }
        let (cols, rows) = screen.grid.size();
        Ok((cols, rows, screen.revision))
    }

    pub fn row(&mut self, y: usize, cells: &[Cell], cursor: Option<(usize, usize)>) -> Result<(), Error> {
        let screen = self.screen.as_mut().ok_or(Error::NotFound)?;
        if screen.revision >= u64::MAX - 1 { return Err(Error::LimitReached); }
        screen.grid.row(y, cells, cursor)?;
        if !cells.is_empty() {
            screen.show();
            // Only the lab serial copy can be cut short on a slow port.
            let start = hal::cycles();
            echo(cells, || time_left(start), hal::serial_send);
        }
        Ok(())
    }

    /// Show the first part of this, as much as one millisecond allows, and say how much that
    /// was. A serial port can be slow, and nobody else runs meanwhile.
    pub fn write(&mut self, bytes: &[u8]) -> usize {
        let (start, mut shown) = (hal::cycles(), 0);
        while let Some(&b) = bytes.get(shown).filter(|_| shown == 0 || time_left(start)) {
            serial(b);
            if let Some(s) = &mut self.screen { s.grid.put(b); }
            shown += 1;
        }
        if shown != 0 {
            if let Some(s) = &mut self.screen { s.show(); }
        }
        shown
    }
}
impl Screen {
    /// Redraw only the characters that changed.
    fn show(&mut self) {
        // Advance for each accepted nonempty ROW or WRITE, even if the
        // pixels compare equal. G2 must also invalidate after trusted UI.
        self.revision = self.revision.saturating_add(1);
        let (cols, _) = self.grid.size();
        let (w, h) = (font::WIDTH * self.scale, font::HEIGHT * self.scale);
        let mut line = [0u32; font::WIDTH * 6];
        for (i, &raw) in self.grid.cells().iter().enumerate() {
            let cell = Shown::new(raw, Some(i) == self.grid.cursor());
            if self.shown[i] == cell {
                continue;
            }
            self.shown[i] = cell;
            let (x, y) = (self.margin.0 + i % cols * w, self.margin.1 + i / cols * h);
            let code = cell.code();
            let color = cell.color();
            for row in 0..h {
                for (col, p) in line[..w].iter_mut().enumerate() {
                    let (fx, fy) = (col / self.scale, row / self.scale);
                    let glyph = if code < 128 {
                        font::dot(code as u8, fx, fy)
                    } else {
                        (2..=8).contains(&fy) && fx <= 4 && (fx == 0 || fx == 4 || fy == 2 || fy == 8)
                    };
                    *p = if cell.dot(fx, fy, glyph) { COLORS[color as usize] } else { BACKGROUND };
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
