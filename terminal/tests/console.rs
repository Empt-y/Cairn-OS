//! The actual console with a memory framebuffer and a deterministic clock.
extern crate alloc;
extern crate self as hal;
use abi::{row, Error};
use std::{cell::RefCell, rc::Rc};

#[allow(dead_code)]
#[rustfmt::skip]
#[path="../../kernel/src/console.rs"]
mod console;

mod font {
    pub const WIDTH: usize = 6;
    pub const HEIGHT: usize = 11;
    pub fn dot(b: u8, x: usize, y: usize) -> bool {
        b != b' ' && x == 1 && y == 4
    }
}

pub fn serial_send(_: u8) {}
pub fn cycles() -> u64 {
    0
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
