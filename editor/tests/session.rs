//! Exercise the real practice app with no runtime, files or devices.
extern crate self as rt;
use abi::row;
use editor::{QUIT, REDO, UNDO};
use std::cell::RefCell;
use std::collections::VecDeque;

#[rustfmt::skip]
#[path="../../apps/edit/src/session.rs"]
mod session;

#[derive(Default)]
struct Device {
    keys: VecDeque<u8>,
    calls: usize,
    row_count: usize,
    screen: Vec<String>,
    messages: Vec<String>,
    output: String,
}
pub struct Screen(std::rc::Rc<RefCell<Device>>);
pub struct Keyboard;
pub struct App {
    pub screen: Option<Screen>,
    pub keyboard: Option<Keyboard>,
    pub argument: String,
}
thread_local! {
    static INPUT: RefCell<VecDeque<u8>> = RefCell::new(VecDeque::new());
}

impl Keyboard {
    fn key(&self) -> Result<u8, ()> {
        INPUT.with(|queue| queue.borrow_mut().pop_front().ok_or(()))
    }
}
impl Screen {
    fn size(&self) -> Result<(usize, usize), ()> {
        let mut d = self.0.borrow_mut();
        d.calls += 1;
        if d.screen.is_empty() {
            Err(())
        } else {
            Ok((80, 16))
        }
    }
    fn row(&self, y: usize, r: &[u32], _: Option<(usize, usize)>) -> Result<(usize, usize), ()> {
        let mut d = self.0.borrow_mut();
        assert!(d.output.is_empty());
        d.row_count += 1;
        let line: String = r.iter().map(|&c| char::from_u32(row::code(c)).unwrap()).collect();
        if y == 14 {
            d.messages.push(line.clone());
        }
        d.screen[y] = line;
        Ok((80, 16))
    }
}
pub fn show(s: &Screen, text: &str) {
    s.0.borrow_mut().output.push_str(text);
}

fn run(visible: bool, arg: &str, keys: &[u8]) -> Device {
    let s = std::rc::Rc::new(RefCell::new(Device {
        keys: VecDeque::new(),
        calls: 0,
        row_count: 0,
        screen: vec![String::new(); if visible { 16 } else { 0 }],
        messages: Vec::new(),
        output: String::new(),
    }));
    INPUT.with(|queue| *queue.borrow_mut() = keys.iter().copied().collect());
    session::run(App { screen: Some(Screen(s.clone())), keyboard: Some(Keyboard), argument: arg.into() });
    let mut d = s.take();
    d.keys = INPUT.with(|q| q.take());
    d
}

#[test]
fn practice_session() {
    let keys = [b'X', UNDO, REDO, QUIT, b'n', QUIT, b'y', b'!'];
    let d = run(true, "", &keys);
    assert_eq!(d.calls, 7);
    assert_eq!(d.keys, VecDeque::from([b'!']));
    assert!(d.screen[0].starts_with("XThis is a practice text."));
    assert!(d.screen[1].starts_with("Nothing you change here is kept."));
    assert!(d.screen[15].starts_with("Line 1 Col 2  changed"));
    assert_eq!(
        d.messages.iter().filter(|s| s.starts_with("Leave? Your changes are not kept. y/n")).count(),
        2
    );
    assert_eq!(d.output, "Practice ended. Nothing was kept.\n");
    assert_eq!(run(true, "", &[QUIT]).calls, 1);
}

#[test]
fn no_screen_or_file_argument() {
    let headless = run(false, "", &[]);
    assert_eq!(headless.output, "Edit needs a screen.\n");
    assert_eq!(headless.row_count, 0);
    let arg = run(true, "hello", &[]);
    assert_eq!(arg.output, "Edit cannot open files yet.\n");
    assert_eq!(arg.row_count, 0);
}
