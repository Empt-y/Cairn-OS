//! Exercise the real app with no runtime or devices. Its files go through the real desk and the
//! real side that stores them, without the lines between.
extern crate self as rt;
use abi::row;
use editor::{NAME, QUIT, REDO, SAVE, UNDO};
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
    pub file: Option<Line>,
    pub beside: Option<Line>,
}
impl App {
    fn line(&mut self, name: &str) -> Option<Line> {
        match name {
            "change" => self.file.take(),
            "beside" => self.beside.take(),
            _ => None,
        }
    }
}
pub struct Line(Service, u64);

/// What rt::files is to an app.
pub mod files {
    pub use filing::*;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Trouble {
        Problem(Problem),
        Gone,
    }
    impl From<Problem> for Trouble {
        fn from(problem: Problem) -> Self {
            Trouble::Problem(problem)
        }
    }
    impl Trouble {
        pub fn meaning(self) -> &'static str {
            match self {
                Trouble::Problem(p) => p.meaning(),
                Trouble::Gone => "gone",
            }
        }
    }
    pub struct Place(super::Line);
    impl From<super::Line> for Place {
        fn from(line: super::Line) -> Self {
            Place(line)
        }
    }
    impl Place {
        fn ask(&self, q: Question) -> Result<Vec<u8>, Trouble> {
            let Reply::Say(answer) = self.reply(q)? else { panic!("a line") };
            Ok(Answer::split(&answer).map_err(Trouble::Problem)?.to_vec())
        }
        fn reply(&self, q: Question) -> Result<Reply, Trouble> {
            let mut s = self.0 .0.borrow_mut();
            if s.gone {
                return Err(Trouble::Gone);
            }
            let reply = s.ask(self.0 .1, q);
            if s.gone { Err(Trouble::Gone) } else { Ok(reply) }
        }
        pub fn new_file(&self, name: &str) -> Result<(Place, u64), Trouble> {
            match self.reply(Question::New(name))? {
                Reply::Line(_, line) => Ok((Place(super::Line(self.0 .0.clone(), line)), 0)),
                Reply::Say(answer) => Err(Trouble::Problem(Answer::split(&answer).unwrap_err())),
            }
        }
        pub fn load(&self, each: impl FnMut(&[u8])) -> Result<u64, Trouble> {
            client::load(|q| self.ask(q), each)
        }
        pub fn save<'a>(
            &self,
            base: u64,
            edits: u64,
            length: usize,
            pieces: impl Iterator<Item = &'a [u8]>,
        ) -> client::Outcome<Trouble> {
            client::save(|q| self.ask(q), base, edits, length, pieces)
        }
    }
}

type Service = std::rc::Rc<RefCell<Files>>;
/// One folder with one file, "a", and perhaps another that was made.
pub struct Files {
    desk: filing::Desk,
    storing: filing::Storing,
    tree: OneFile,
    top: u64,
    gone: bool,
    /// The service ends while it is asked to finish a save.
    ends_at_finish: bool,
    /// Somebody else saves just before the next save begins.
    changes_at_begin: bool,
}
struct OneFile {
    bytes: Vec<u8>,
    revision: u64,
    fails: bool,
    next: Vec<u8>,
    made: Option<(String, Vec<u8>, u64)>,
    new: Option<String>,
}
use filing::{About, Kind, Problem, Question, Reply, Seen, Tree};
impl Tree for OneFile {
    fn top(&self) -> u64 {
        0
    }
    fn about(&mut self, id: u64) -> Result<About, Problem> {
        let kind = if id == 0 { Kind::Folder } else { Kind::File };
        Ok(About { kind, size: self.bytes.len() as u64, changed: 0 })
    }
    fn target(&mut self, _: u64) -> Result<String, Problem> {
        Err(Problem::NotFound)
    }
    fn list(&mut self, _: u64, _: u64, _: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
        Ok(())
    }
    fn find(&mut self, _: u64, name: &str) -> Result<u64, Problem> {
        match &self.made {
            _ if name == "a" => Ok(1),
            Some((made, ..)) if made == name => Ok(2),
            _ => Err(Problem::NotFound),
        }
    }
    fn vacant(&mut self, folder: u64, name: &str) -> Result<bool, Problem> {
        Ok(self.find(folder, name).is_err())
    }
    fn prepare_new(&mut self, _: u64, name: &str, bytes: Vec<u8>) -> Result<u64, Problem> {
        (self.new, self.next) = (Some(name.into()), bytes);
        Ok(2)
    }
    fn read(&mut self, _: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> {
        let rest = &self.bytes[self.bytes.len().min(offset as usize)..];
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
    fn revision(&mut self, id: u64) -> Result<u64, Problem> {
        Ok(if id == 2 { self.made.as_ref().unwrap().2 } else { self.revision })
    }
    fn prepare(&mut self, _: u64, bytes: Vec<u8>) -> Result<(), Problem> {
        self.next = bytes;
        Ok(())
    }
    fn publish(&mut self, id: u64) -> Result<u64, Problem> {
        if self.fails {
            return Err(Problem::Drive);
        }
        if let Some(name) = self.new.take() {
            self.made = Some((name, Vec::new(), 30));
        }
        if let Some((_, bytes, revision)) = self.made.as_mut().filter(|_| id == 2) {
            (*bytes, *revision) = (std::mem::take(&mut self.next), *revision + 1);
            return Ok(*revision);
        }
        self.revision += 1;
        self.bytes = std::mem::take(&mut self.next);
        Ok(self.revision)
    }
}
impl Files {
    fn new(bytes: &[u8]) -> Service {
        let mut desk = filing::Desk::with_saving(2, filing::Mark::Clean);
        let top = desk.top(0).unwrap();
        let tree = OneFile { bytes: bytes.to_vec(), revision: 5, fails: false, next: Vec::new(), made: None, new: None };
        std::rc::Rc::new(RefCell::new(Files {
            desk,
            storing: filing::Storing::default(),
            tree,
            top,
            gone: false,
            ends_at_finish: false,
            changes_at_begin: false,
        }))
    }
    fn ask(&mut self, line: u64, q: Question) -> Reply {
        if matches!(q, Question::Begin { .. }) && std::mem::take(&mut self.changes_at_begin) {
            (self.tree.bytes, self.tree.revision) = (b"theirs".to_vec(), self.tree.revision + 1);
        }
        self.gone |= self.ends_at_finish && matches!(q, Question::Finish { .. });
        self.desk.ask(&mut |q| self.storing.answer(&mut self.tree, q), line, &q.write())
    }
    /// What the shell does when a file is named.
    fn hand(&mut self) -> u64 {
        let Reply::Line(_, file) = self.ask(self.top, Question::Open("a")) else { panic!() };
        let rights = filing::Takes::Change.rights();
        let Reply::Line(_, line) = self.ask(file, Question::Hand { rights }) else { panic!() };
        line
    }
}
/// What came last of a name and the text, if there is a second file.
fn made(files: &Service) -> Option<(String, Vec<u8>)> {
    files.borrow().tree.made.clone().map(|(name, bytes, _)| (name, bytes))
}
fn typed(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}
/// Start edit with the file, as the shell does, and end it again.
fn edit(files: &Service, keys: &[u8]) -> Device {
    let line = files.borrow_mut().hand();
    edit_line(files, line, keys)
}
/// The same with a file that isn't there yet.
fn edit_new(files: &Service, name: &str, keys: &[u8]) -> Device {
    let top = files.borrow().top;
    let Reply::Line(_, line) = files.borrow_mut().ask(top, Question::New(name)) else { panic!() };
    edit_line(files, line, keys)
}
fn edit_line(files: &Service, line: u64, keys: &[u8]) -> Device {
    let top = files.borrow().top;
    let Reply::Line(_, beside) = files.borrow_mut().ask(top, Question::Hand { rights: filing::rights::MAKE }) else { panic!() };
    let s = device(keys, Change::None, 16);
    begin(&s, "a", Some(Line(files.clone(), line)), Some(Line(files.clone(), beside)));
    for line in [line, beside] {
        files.borrow_mut().desk.dropped(line);
    }
    s.take()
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
    let s = device(keys, change, if visible { 16 } else { 0 });
    begin(&s, arg, None, None);
    s.take()
}

fn device(keys: &[u8], change: Change, rows: usize) -> std::rc::Rc<RefCell<Device>> {
    std::rc::Rc::new(RefCell::new(Device {
        keys: keys.iter().copied().collect(),
        screen: vec![String::new(); rows],
        change,
        width: 80,
        revision: 100,
        ..Device::default()
    }))
}

fn begin(s: &std::rc::Rc<RefCell<Device>>, arg: &str, file: Option<Line>, beside: Option<Line>) {
    session::run(App {
        screen: Some(Screen(s.clone())),
        keyboard: Some(Keyboard(s.clone())),
        argument: arg.into(),
        file,
        beside,
    });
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
    assert_eq!(arg.output, "Edit was not given a file.\n");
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

#[test]
fn a_saved_text_is_there_when_the_file_is_opened_again() {
    let files = Files::new(b"one\r\n\xff two");
    let d = edit(&files, &[b'X', SAVE, b'Y', SAVE, SAVE, QUIT, b'!']);
    assert_eq!(d.keys, VecDeque::from([b'!']));
    assert_eq!(d.output, "Your changes are saved.\n");
    assert_eq!(files.borrow().tree.bytes, b"XYone\r\n\xff two");
    assert_eq!(files.borrow().tree.revision, 7, "nothing is saved twice");
    assert_eq!(d.messages.iter().filter(|m| m.starts_with("Saved.")).count(), 2);
    assert!(d.messages.iter().any(|m| m.starts_with("There are no changes to save.")));
    assert!(d.screen[15].starts_with("Line 1 Col 3  not changed"));
    let d = edit(&files, &[QUIT]);
    assert!(d.screen[0].starts_with("XYone"));
    assert!(d.screen[14].starts_with("Ctrl+S save  Ctrl+N save under a new name  Ctrl+Q leave  Ctrl+Z undo"));
    assert_eq!(d.output, "Nothing was changed.\n");
}

#[test]
fn only_what_was_saved_counts_as_saved() {
    let files = Files::new(b"one");
    // Undo leads back to what is in the file, and past it.
    let d = edit(&files, &[b'X', SAVE, b'Y', UNDO, QUIT]);
    assert_eq!(d.output, "Your changes are saved.\n");
    let d = edit(&files, &[b'Z', SAVE, UNDO, QUIT, b'n', QUIT, b'y']);
    assert!(d.messages.iter().any(|m| m.starts_with("Leave without saving your changes? y/n")));
    assert_eq!(d.output, "Your last changes were not saved.\n");
    assert_eq!(files.borrow().tree.bytes, b"ZXone");
    // Without Ctrl+S, nothing changes, also when the keyboard is gone.
    assert_eq!(edit(&files, &[b'Q']).output, "Edit stopped. Unsaved changes are lost.\n");
    assert_eq!(files.borrow().tree.bytes, b"ZXone");
}

#[test]
fn empty_and_largest_files() {
    let files = Files::new(b"");
    edit(&files, &[b'a', SAVE, abi::key::BACKSPACE, SAVE, QUIT]);
    assert_eq!((files.borrow().tree.bytes.len(), files.borrow().tree.revision), (0, 7));
    let files = Files::new(&vec![b'x'; text::LIMIT]);
    let d = edit(&files, &[abi::key::DELETE, b'y', SAVE, QUIT]);
    assert_eq!(d.output, "Your changes are saved.\n");
    assert!(files.borrow().tree.bytes.len() == text::LIMIT && files.borrow().tree.bytes.starts_with(b"yx"));
    files.borrow_mut().tree.bytes.push(b'x');
    let d = edit(&files, &[]);
    assert!(d.output.starts_with("I can't open it: it is larger than"), "{}", d.output);
}

#[test]
fn a_save_that_fails_says_so_and_keeps_the_text() {
    let after = |files: &Service, notice: &str| {
        let d = edit(files, &[b'X', SAVE, QUIT, b'y']);
        assert!(d.messages.iter().any(|m| m.trim_end() == notice), "{:?}", d.messages);
        assert!(notice.len() <= 40);
        assert!(!d.messages.iter().any(|m| m.starts_with("Saved.")));
        assert!(d.screen[0].starts_with("Xone") && d.screen[15].contains("  changed"));
        assert_eq!(d.output, "Your last changes were not saved.\n");
    };
    let files = Files::new(b"one");
    files.borrow_mut().tree.fails = true;
    after(&files, "It is not certain that this was saved.");
    files.borrow_mut().tree.fails = false;
    // Whoever comes later learns it before typing.
    let d = edit(&files, &[]);
    assert_eq!(d.output, "I can't open it: saving went wrong earlier, so nothing more is saved.\n");
    let files = Files::new(b"one");
    files.borrow_mut().tree.fails = true;
    let d = edit(&files, &[b'X', SAVE, SAVE, QUIT, b'y']);
    assert!(d.messages.iter().any(|m| m.trim_end() == "Not saved. An earlier save went wrong."), "{:?}", d.messages);
    assert_eq!(files.borrow().tree.bytes, b"one");
    let files = Files::new(b"one");
    files.borrow_mut().ends_at_finish = true;
    after(&files, "Your files stopped. It may not be saved.");
}

#[test]
fn a_new_file_is_made_by_the_first_save() {
    let files = Files::new(b"one");
    let d = edit_new(&files, "b", &[QUIT]);
    assert!(d.messages[0].starts_with("This file is new. Ctrl+S makes it."));
    assert!(d.screen[15].starts_with("Line 1 Col 1  new file"));
    assert_eq!((d.output.as_str(), made(&files)), ("Nothing was saved, so there is no new file.\n", None));
    let d = edit_new(&files, "b", &[b'x', QUIT, b'y']);
    assert_eq!((d.output.as_str(), made(&files)), ("Nothing was saved, so there is no new file.\n", None));
    // An empty one can be saved too, and it goes on like any other file.
    let d = edit_new(&files, "b", &[SAVE, SAVE, b'x', SAVE, QUIT]);
    assert_eq!(d.output, "Your changes are saved.\n");
    assert!(d.messages.iter().any(|m| m.starts_with("There are no changes to save.")));
    assert_eq!(made(&files), Some(("b".into(), b"x".to_vec())));
    assert_eq!(files.borrow().tree.bytes, b"one");
}

#[test]
fn a_text_can_be_saved_under_another_name() {
    use abi::key::{BACKSPACE, ENTER, ESCAPE};
    let files = Files::new(b"one");
    // The keys of the name don't reach the text, and Ctrl+S then saves to the new file.
    let d = edit(&files, &typed(&[b"X", &[NAME], b"nev", &[BACKSPACE], b"w", &[UNDO, SAVE, QUIT, ENTER], b"Y", &[SAVE, QUIT]]));
    assert!(d.reads.iter().any(|(_, s)| s[14].starts_with("New name: nev ") && s[15].starts_with("Same folder. Enter saves. Esc goes back.")));
    assert!(d.messages.iter().any(|m| m.starts_with("Saved under the new name.")));
    assert_eq!((d.output.as_str(), made(&files)), ("Your changes are saved.\n", Some(("new".into(), b"XYone".to_vec()))));
    assert_eq!((files.borrow().tree.bytes.as_slice(), files.borrow().tree.revision), (&b"one"[..], 5));
    // Names that are taken, or can't be had. What was typed is there the next time, and the text belongs to the old file.
    let d = edit(&files, &typed(&[b"Z", &[NAME], b"new", &[ENTER, NAME, BACKSPACE, BACKSPACE, BACKSPACE, ENTER], b"a/b", &[ENTER, NAME, ESCAPE, SAVE, QUIT]]));
    assert!(d.messages.iter().any(|m| m.starts_with("Not saved. That name is taken.")));
    assert!(d.messages.iter().any(|m| m.starts_with("A new file can't have that name.")));
    assert_eq!((made(&files).unwrap().1, files.borrow().tree.bytes.clone()), (b"XYone".to_vec(), b"Zone".to_vec()));
    assert_eq!(d.screen[0].trim_end(), "Zone");
    // No longer than what can be shown.
    let d = edit(&files, &typed(&[&[NAME], &[b'n'; 70], &[ENTER, QUIT]]));
    assert_eq!((d.output.as_str(), made(&files)), ("Your changes are saved.\n", Some(("n".repeat(60), b"Zone".to_vec()))));
}

#[test]
fn what_was_typed_is_not_lost_if_the_file_changes_meanwhile() {
    let files = Files::new(b"one");
    let line = files.borrow_mut().hand();
    // Somebody else saves while the text is open: the version that edit knows is an old one.
    let s = device(&typed(&[b"X", &[SAVE, NAME], b"mine", &[abi::key::ENTER, QUIT]]), Change::None, 16);
    let top = files.borrow().top;
    let Reply::Line(_, beside) = files.borrow_mut().ask(top, Question::Hand { rights: filing::rights::MAKE }) else { panic!() };
    files.borrow_mut().changes_at_begin = true;
    begin(&s, "a", Some(Line(files.clone(), line)), Some(Line(files.clone(), beside)));
    let d = s.take();
    assert!(d.messages.iter().any(|m| m.trim_end() == "Not saved: it was changed. Try Ctrl+N."), "{:?}", d.messages);
    assert_eq!((files.borrow().tree.bytes.as_slice(), made(&files)), (&b"theirs"[..], Some(("mine".into(), b"Xone".to_vec()))));
    assert_eq!(d.output, "Your changes are saved.\n");
}
