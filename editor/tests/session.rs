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
    reads: Vec<(usize, Vec<String>)>,
    calls: usize,
    row_count: usize,
    screen: Vec<String>,
    messages: Vec<String>,
    output: String,
    revision: u64,
    width: usize,
    change: Change,
    restarts: usize,
}

#[derive(Default)]
enum Change {
    #[default]
    None,
    WipeOnQuery(usize),
    ResizeOnQuery(usize),
    ResizeOnRow(usize),
    WipeOnRow(usize),
    Busy {
        resize: bool,
    },
    FailRows,
}

impl Device {
    fn replace(&mut self, resize: bool) {
        self.screen.fill("unrelated".into());
        if resize {
            self.width = 52;
        } else {
            self.revision += 1;
        }
    }
}
pub struct Screen(std::rc::Rc<RefCell<Device>>);
pub struct Keyboard(std::rc::Rc<RefCell<Device>>);
pub struct App {
    pub screen: Option<Screen>,
    pub keyboard: Option<Keyboard>,
    pub argument: String,
}
impl Keyboard {
    fn key(&self) -> Result<u8, ()> {
        let mut d = self.0.borrow_mut();
        let frame = (d.row_count, d.screen.clone());
        d.reads.push(frame);
        d.keys.pop_front().ok_or(())
    }
}
impl Screen {
    fn size(&self) -> Result<(usize, usize, u64), ()> {
        let mut d = self.0.borrow_mut();
        d.calls += 1;
        match d.change {
            Change::WipeOnQuery(n) if n == d.calls => d.replace(false),
            Change::ResizeOnQuery(n) if n == d.calls => d.replace(true),
            _ => {}
        }
        if d.screen.is_empty() {
            Err(())
        } else {
            Ok((d.width, 16, d.revision))
        }
    }
    fn row(&self, y: usize, r: &[u32], _: Option<(usize, usize)>) -> Result<(usize, usize, u64), ()> {
        let mut d = self.0.borrow_mut();
        assert!(d.output.is_empty());
        d.row_count += 1;
        if y == 0 {
            d.restarts += 1;
        }
        match d.change {
            Change::ResizeOnRow(n) if n == d.row_count => d.replace(true),
            Change::WipeOnRow(n) if n == d.row_count => d.replace(false),
            Change::FailRows => return Err(()),
            _ => {}
        }
        if r.len() != d.width {
            return Err(());
        }
        d.revision += 1;
        let line: String = r.iter().map(|&c| char::from_u32(row::code(c)).unwrap()).collect();
        if y == 14 {
            d.messages.push(line.clone());
        }
        d.screen[y] = line;
        if let Change::Busy { resize } = d.change {
            if (4..24).contains(&d.reads.len()) {
                d.screen.fill("unrelated".into());
                if resize {
                    d.width = if d.width == 80 { 52 } else { 80 };
                } else {
                    d.revision += 1;
                }
            }
        }
        Ok((d.width, 16, d.revision))
    }
}
pub fn show(s: &Screen, text: &str) {
    s.0.borrow_mut().output.push_str(text);
}

fn run(visible: bool, arg: &str, keys: &[u8]) -> Device {
    changed_screen(visible, arg, keys, Change::None)
}

fn changed_screen(visible: bool, arg: &str, keys: &[u8], change: Change) -> Device {
    let s = std::rc::Rc::new(RefCell::new(Device {
        keys: keys.iter().copied().collect(),
        screen: vec![String::new(); if visible { 16 } else { 0 }],
        change,
        width: 80,
        revision: 100,
        ..Device::default()
    }));
    session::run(App {
        screen: Some(Screen(s.clone())),
        keyboard: Some(Keyboard(s.clone())),
        argument: arg.into(),
    });
    s.take()
}

#[test]
fn practice_session() {
    let keys = [b'X', UNDO, REDO, QUIT, b'n', QUIT, b'y', b'!'];
    let d = run(true, "", &keys);
    assert_eq!(d.calls, 8);
    assert_eq!(d.keys, VecDeque::from([b'!']));
    assert!(d.screen[0].starts_with("XThis is a practice text."));
    assert!(d.screen[1].starts_with("Nothing you change here is kept."));
    assert!(d.screen[15].starts_with("Line 1 Col 2  changed"));
    assert_eq!(
        d.messages.iter().filter(|s| s.starts_with("Leave? Your changes are not kept. y/n")).count(),
        2
    );
    assert_eq!(d.output, "Practice ended. Nothing was kept.\n");
    assert_eq!(run(true, "", &[QUIT]).calls, 2);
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

#[test]
fn short_line_after_long_sample_line() {
    let mut keys = vec![abi::key::DOWN; 7];
    keys.extend([abi::key::END, abi::key::DOWN, QUIT]);
    let d = run(true, "", &keys);
    assert!(d.screen[8].starts_with("Press Ctrl+Q to leave."), "{:?}", d.screen[8]);
}

#[test]
fn enter_below_lone_cr() {
    let d = run(true, "", &[abi::key::DOWN, abi::key::DOWN, abi::key::DOWN, abi::key::ENTER, QUIT, b'y']);
    assert!(d.screen[3].trim().is_empty());
    assert!(d.screen[4].starts_with("A tab:"));
}

#[test]
fn never_edit_or_confirm_an_obscured_picture() {
    for change in [Change::WipeOnQuery(2), Change::ResizeOnQuery(2)] {
        let d = changed_screen(true, "", &[b'X', QUIT], change);
        assert_eq!(d.restarts, 2);
        assert!(d.screen[0].starts_with("This is a practice text."));
        assert!(d.screen[14].starts_with("Screen changed. Key ignored."));
        assert!(d.screen[15].starts_with("Line 1 Col 1  not changed"));
        assert!(d.screen.iter().all(|s| s.chars().count() == d.width));
    }
    let d = changed_screen(true, "", &[b'X', QUIT, b'y', QUIT, b'Y', b'!'], Change::WipeOnQuery(4));
    assert_eq!(d.keys, VecDeque::from([b'!']));
    assert!(d.screen[0].starts_with("XThis"));
    assert!(d.messages.iter().any(|s| s.starts_with("Screen changed.")));
}

#[test]
fn retry_incomplete_frames_before_reading_keys() {
    for change in [Change::ResizeOnRow(5), Change::WipeOnRow(9)] {
        let d = changed_screen(true, "", &[QUIT], change);
        assert_eq!(d.restarts, 2);
        assert!(d.screen.iter().all(|s| s.chars().count() == d.width));
        assert!(d.screen[0].starts_with("This is a practice text."));
        assert!(d.screen[15].starts_with("Line 1 Col 1"));
    }
    let d = changed_screen(true, "", &[b'x'], Change::FailRows);
    assert_eq!(d.keys, VecDeque::from([b'x']));
    assert_eq!(d.row_count, 3);
    assert_eq!(d.output, "Screen failed. Changes were not kept.\n");
}

#[test]
fn keep_text_and_history_across_twenty_spoiled_keys() {
    let mut keys = vec![b'X', b'Z', UNDO, QUIT];
    keys.extend([b'y'; 20]);
    keys.extend([REDO, UNDO, UNDO, REDO, REDO, QUIT, b'Y', b'!']);
    for resize in [false, true] {
        let d = changed_screen(true, "", &keys, Change::Busy { resize });
        assert_eq!(d.output, "Practice ended. Nothing was kept.\n");
        assert_eq!(d.keys, VecDeque::from([b'!']));
        for i in 4..24 {
            assert_eq!(d.reads[i].0 - d.reads[i - 1].0, 3);
            assert!(d.reads[i].1.iter().all(|s| s == "unrelated"));
        }
        let (count, recovered) = &d.reads[24];
        assert_eq!(count - d.reads[23].0, 16);
        let mut expected = d.reads[3].1.clone();
        expected[14] = format!("{:<80}", "Screen changed. Key ignored.");
        assert_eq!(recovered, &expected);
        assert!(recovered[0].starts_with("XThis"));
        assert!(recovered[15].starts_with("Line 1 Col 2  changed"));
        assert!(d.reads[25].1[0].starts_with("XZThis"));
        assert!(d.reads[27].1[0].starts_with("This"));
        assert!(d.reads[27].1[15].starts_with("Line 1 Col 1  not changed"));
        assert!(d.screen[0].starts_with("XZThis"));
    }
}
