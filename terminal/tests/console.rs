//! The actual console with a memory framebuffer and a deterministic clock.
extern crate alloc;
extern crate self as hal;
use abi::{row, Error};
use std::{cell::RefCell, rc::Rc};

#[allow(dead_code)]
#[rustfmt::skip]
#[path="../../kernel/src/console.rs"]
mod console;

thread_local!(static SENT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) });
pub fn serial_send(b: u8) {
    SENT.with_borrow_mut(|s| s.push(b));
}
thread_local!(static STEP: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
pub fn cycles() -> u64 {
    NOW.set(NOW.get() + STEP.get());
    NOW.get()
}
pub fn cycles_per_ms() -> u64 {
    1
}
pub fn screen_for_last_words() -> Option<Framebuffer> {
    None
}
pub struct Framebuffer {
    width: usize,
    height: usize,
    image: Rc<RefCell<Vec<u32>>>,
}
impl Framebuffer {
    fn fill(&mut self, color: u32) {
        self.image.borrow_mut().fill(color);
    }
    fn draw(&mut self, x: usize, y: usize, line: &[u32]) {
        let at = y * self.width + x;
        self.image.borrow_mut()[at..at + line.len()].copy_from_slice(line);
    }
    fn flush(&mut self) {}
}

#[test]
fn display_revision_tracks_only_accepted_output() {
    let mut absent = console::Console::new(None);
    assert_eq!(absent.size(), Err(Error::NotFound));
    assert_eq!(absent.write(b"x"), 1);
    let image = Rc::new(RefCell::new(vec![0; 768 * 1366]));
    let mut c = console::Console::new(Some(Framebuffer { width: 768, height: 1366, image: image.clone() }));
    let (cols, rows, start) = c.size().unwrap();
    assert!(cols >= 80);
    assert_eq!(c.size(), Ok((cols, rows, start)));
    assert_eq!(c.write(&[]), 0);
    c.row(0, &[], None).unwrap();
    assert!(c.row(0, &[u32::MAX], None).is_err());
    assert_eq!(c.size().unwrap().2, start);
    c.row(0, &[row::cell('?', row::BAD)], Some((0, 0))).unwrap();
    let at = (1366 - rows * 11) / 2 * 768 + (768 - cols * 6) / 2;
    let cursor = image.borrow()[at + 768];
    assert_ne!(cursor, image.borrow()[at]);
    c.row(0, &[row::cell('?', row::PLAIN)], Some((0, 0))).unwrap();
    assert_ne!(cursor, image.borrow()[at + 768]);
    assert_eq!(c.size().unwrap().2, start + 2);
    assert_eq!(c.write(b"other app"), 9);
    assert_eq!(c.size().unwrap().2, start + 3);
    assert_eq!(c.write(b"other app"), 9);
    assert_eq!(c.size().unwrap().2, start + 4);
}

struct Picture { console: console::Console, image: Rc<RefCell<Vec<u32>>>, cols: usize, rows: usize }
const SIZE: (usize, usize) = (768, 1366);
fn picture() -> Picture {
    let image = Rc::new(RefCell::new(vec![0; SIZE.0 * SIZE.1]));
    let console = console::Console::new(Some(Framebuffer { width: SIZE.0, height: SIZE.1, image: image.clone() }));
    let (cols, rows, _) = console.size().unwrap();
    Picture { console, image, cols, rows }
}
impl Picture {
    /// The dots of one cell, in the way that the font has them.
    fn dots(&self, at: usize) -> font::Dots {
        let (left, top) = ((SIZE.0 - self.cols * 6) / 2 + at % self.cols * 6, (SIZE.1 - self.rows * 11) / 2 + at / self.cols * 11);
        let image = self.image.borrow();
        core::array::from_fn(|x| (0..11).map(|y| ((image[(top + y) * SIZE.0 + left + x] != image[0]) as u16) << y).sum())
    }
}

#[test]
fn letters_are_drawn_dot_by_dot_both_ways() {
    let letters: Vec<char> = font::all().map(|(c, _)| c).chain("\u{65e5}\u{202e}\u{ad}\u{a0}\u{301}\u{200b}\u{1f512}".chars()).collect();
    let wanted = |c: char| *font::find(c).unwrap_or(&font::MISSING);
    let (mut stream, mut rows) = (picture(), picture());
    let text: String = letters.iter().collect();
    SENT.take();
    // In pieces of every length, so that letters are cut in two.
    let (mut rest, mut size) = (text.as_bytes(), 1);
    while !rest.is_empty() {
        let shown = stream.console.write(&rest[..rest.len().min(size)]);
        rest = &rest[shown..];
        size = size % 7 + 1;
    }
    let expected: Vec<u8> = letters.iter().map(|c| if c.is_ascii() { *c as u8 } else { b'?' }).collect();
    assert_eq!(SENT.take(), expected);
    for (y, line) in letters.chunks(rows.cols).enumerate() {
        let cells: Vec<_> = line.iter().map(|c| row::cell(*c, row::PLAIN)).collect();
        rows.console.row(y, &cells, None).unwrap();
    }
    for (i, c) in letters.iter().enumerate() {
        assert_eq!(stream.dots(i), wanted(*c), "{c:?} as text");
        assert_eq!(rows.dots(i), wanted(*c), "{c:?} in a row");
    }
}

#[test]
fn no_letter_can_command_the_screen() {
    let mut p = picture();
    SENT.take();
    p.console.write("ab\u{85}\u{9b}2J\u{8}\u{7f}c".as_bytes());
    // Broken pieces of what would be controls in longer forms.
    p.console.write(b"\xC0\x8C\xE0\x80\x8C");
    let shown: Vec<_> = (0..11).map(|i| p.dots(i)).collect();
    let mut wanted: Vec<_> = "ab2c".chars().map(|c| *font::find(c).unwrap()).collect();
    wanted.extend([font::MISSING; 5]);
    assert_eq!(shown[..9], wanted);
    assert_eq!(SENT.take(), b"ab2J\x08 \x08c?????");
    // A row in between ends a letter that was only begun.
    p.console.write(b"\xE2\x82");
    p.console.row(1, &[row::BLANK], None).unwrap();
    p.console.write(b"x");
    assert_eq!(p.dots(0), *font::find('x').unwrap());
}

#[test]
fn a_piece_never_ends_within_a_letter() {
    let mut p = picture();
    STEP.set(1); // the time is up after each look at the clock
    for (text, shown) in [("ab", 1), ("\u{e9}b", 2), ("\u{20ac}\u{20ac}", 3), ("\u{1f512}b", 4)] {
        assert_eq!(p.console.write(text.as_bytes()), shown, "{text}");
    }
    assert_eq!(p.console.write(b"\xE2\x82"), 2);
    assert_eq!(p.console.write(&[0xFF; 9]), 1, "but it goes on for nothing else");
}
