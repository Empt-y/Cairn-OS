//! The editor, for a practice text or for a file. Only construction allocates. A picture must reach the
//! screen before a key can be applied. A failed row invalidates the whole cache.
#![no_std]

extern crate alloc;

use abi::{
    key,
    row::{self, Cell, BLANK, MAX_COLUMNS},
};
use alloc::vec::Vec;
use core::fmt::{self, Write};
use text::{Cell as Unit, Document, Error, Loader, Motion};

/// Save under another name.
pub const NAME: u8 = 14;
pub const QUIT: u8 = 17;
pub const SAVE: u8 = 19;
pub const REDO: u8 = 25;
pub const UNDO: u8 = 26;
const HELP: &str = "Ctrl+Q leave  Ctrl+Z undo  Ctrl+Y redo";
const LEAVE: &str = "Leave? Your changes are not kept. y/n";
const FILE_HELP: &str = "Ctrl+S save  Ctrl+N save under a new name  Ctrl+Q leave  Ctrl+Z undo";
const SHORT_FILE_HELP: &str = "Ctrl+S save Ctrl+N new name Ctrl+Q leave";
const NEW_NAME: &str = "New name: ";
const NAME_HELP: &str = "Same folder. Enter saves. Esc goes back.";
/// The longest name that can be typed.
pub const LONGEST_NAME: usize = 60;
const FILE_LEAVE: &str = "Leave without saving your changes? y/n";
const INTERRUPTED: &str = "Screen changed. Key ignored.";
// The longest message fits 40 columns. Two text rows leave a one-line
// overlap when paging. Bound the work even if given a nonsensical size.
const MIN_WIDTH: usize = 40;
const MIN_HEIGHT: usize = 4;
const MAX_ROWS: usize = 2 + text::WINDOW_CELLS / MAX_COLUMNS;

pub fn reason(error: Error) -> &'static str {
    match error {
        Error::NoMemory => "Cannot open. Not enough memory.",
        Error::TooLarge => "Text would exceed the 1 MB limit.",
        Error::InsertTooLong => "Cannot insert that much at once.",
        Error::CannotDisplay => "Cannot insert an unseen character.",
        Error::Protected => "Cannot delete protected text.",
        Error::WouldJoin => "Edit would join letters or line ends.",
        Error::InsideUnit => "Cannot move inside a character.",
        Error::Outside => "Cannot move past the text.",
        Error::BadWindow => "Cannot draw. Invalid window size.",
        Error::CounterFull => "Edit refused. Change counter is full.",
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Text(Error),
    Output,
}

pub struct Editor {
    doc: Document,
    top: usize,
    left: usize,
    size: Option<(usize, usize)>,
    asking: bool,
    notice: Option<&'static str>,
    /// The notice is good news.
    good: bool,
    /// It can be saved, and the version that was saved last.
    is_file: bool,
    saved: u64,
    save: bool,
    /// It isn't there yet, so even an empty text can be saved.
    is_new: bool,
    /// A name is being typed. What was typed stays for the next time.
    naming: bool,
    name: [u8; LONGEST_NAME],
    name_length: usize,
    /// It is to be saved under that name.
    save_as: bool,
    window: Vec<Unit>,
    shown: Vec<Cell>,
}

impl Editor {
    pub fn new(loader: Loader) -> Result<Self, Error> {
        let mut window = Vec::new();
        let mut shown = Vec::new();
        let count = MAX_ROWS * MAX_COLUMNS;
        window.try_reserve_exact(text::WINDOW_CELLS).map_err(|_| Error::NoMemory)?;
        shown.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        window.resize(text::WINDOW_CELLS, Unit::Blank);
        shown.resize(count, BLANK);
        Ok(Self {
            doc: loader.finish(),
            top: 0,
            left: 0,
            size: None,
            asking: false,
            notice: None,
            good: false,
            is_file: false,
            saved: 0,
            save: false,
            is_new: false,
            naming: false,
            name: [0; LONGEST_NAME],
            name_length: 0,
            save_as: false,
            window,
            shown,
        })
    }

    /// For a text that can be saved.
    pub fn for_file(loader: Loader) -> Result<Self, Error> {
        Ok(Self { is_file: true, ..Self::new(loader)? })
    }

    /// For a file that isn't there before it is saved.
    pub fn for_new_file(loader: Loader) -> Result<Self, Error> {
        let notice = Some("This file is new. Ctrl+S makes it.");
        Ok(Self { is_new: true, good: true, notice, ..Self::for_file(loader)? })
    }

    /// The name that was typed, if it is to be saved under that. Only once for each time.
    pub fn take_name(&mut self) -> Option<&str> {
        let is_wanted = core::mem::take(&mut self.save_as);
        core::str::from_utf8(&self.name[..self.name_length]).ok().filter(|_| is_wanted)
    }

    /// Whether Ctrl+S was pressed since the last call, with something to save.
    pub fn take_save(&mut self) -> bool {
        core::mem::take(&mut self.save)
    }

    /// The text as it is now was saved.
    pub fn saved(&mut self) {
        self.saved = self.doc.version();
        self.is_new = false;
        self.good = true;
        self.notice = Some("Saved.");
    }

    /// The same, and the text belongs to the file with the new name from now on.
    pub fn saved_as(&mut self) {
        self.saved();
        self.notice = Some("Saved under the new name.");
    }

    /// Something to know, until the next key. It has to fit 40 columns.
    pub fn tell(&mut self, notice: &'static str) {
        self.good = false;
        self.notice = Some(notice);
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Whether it differs from what was saved or opened. The loader always finishes at version
    /// zero. Undo can return to either.
    pub fn changed(&self) -> bool {
        self.doc.version() != self.saved
    }

    /// Bytes reserved on the heap. The editor itself lives on the stack.
    pub fn allocated(&self) -> usize {
        self.doc.allocated()
            + self.window.capacity() * size_of::<Unit>()
            + self.shown.capacity() * size_of::<Cell>()
    }

    /// Force a fresh picture. An interrupted question is cancelled. Only
    /// a new quit request can ask it again.
    pub fn interrupted(&mut self) {
        self.size = None;
        self.asking = false;
        self.naming = false;
        self.tell(INTERRUPTED);
    }

    /// Return true only when leaving. Consume all keys during confirmation.
    pub fn key(&mut self, k: u8) -> bool {
        let Some((width, height)) = self.size else { return false };
        if self.asking {
            match k {
                b'y' | b'Y' => return true,
                b'n' | b'N' | key::ESCAPE => self.asking = false,
                _ => {}
            }
            return false;
        }
        if self.naming {
            self.name_key(k);
            return false;
        }
        if k == NAME && self.is_file && width >= MIN_WIDTH && height >= MIN_HEIGHT {
            self.naming = true;
            self.notice = None;
            return false;
        }
        if k == SAVE && self.is_file {
            self.save = self.changed() || self.is_new;
            self.good = false;
            self.notice = (!self.save).then_some("There are no changes to save.");
            return false;
        }
        if k == QUIT {
            self.asking = self.changed();
            self.notice = None;
            return !self.asking;
        }
        if width < MIN_WIDTH || height < MIN_HEIGHT {
            return false;
        }
        let result = match k {
            key::LEFT => self.move_by(Motion::Left, 1),
            key::RIGHT => self.move_by(Motion::Right, 1),
            key::UP => self.move_by(Motion::Up, 1),
            key::DOWN => self.move_by(Motion::Down, 1),
            key::HOME => self.move_by(Motion::Home, 1),
            key::END => self.move_by(Motion::End, 1),
            key::PAGE_UP => self.move_by(Motion::Up, height - 3),
            key::PAGE_DOWN => self.move_by(Motion::Down, height - 3),
            key::DELETE => self.doc.delete(),
            key::BACKSPACE => self.doc.backspace(),
            UNDO => self.doc.undo(),
            REDO => self.doc.redo(),
            key::ENTER => self.doc.newline().map(|_| true),
            key::TAB | 32..=126 => self.doc.insert(&[k]).map(|_| true),
            _ => return false,
        };
        self.good = false;
        self.notice = match result {
            Err(error) => Some(reason(error)),
            Ok(false) if k == UNDO => Some("Nothing more to undo."),
            Ok(false) if k == REDO => Some("Nothing more to redo."),
            _ => None,
        };
        false
    }

    /// While a name is typed, no key reaches the text.
    fn name_key(&mut self, k: u8) {
        match k {
            key::ESCAPE => self.naming = false,
            key::ENTER if self.name_length > 0 => (self.naming, self.save_as) = (false, true),
            key::BACKSPACE => self.name_length = self.name_length.saturating_sub(1),
            b' '..=b'~' if self.name_length < LONGEST_NAME => {
                self.name[self.name_length] = k;
                self.name_length += 1;
            }
            _ => {}
        }
    }

    fn move_by(&mut self, motion: Motion, count: usize) -> Result<bool, Error> {
        for _ in 0..count {
            let was = self.doc.cursor();
            self.doc.move_cursor(motion);
            if was == self.doc.cursor() {
                break;
            }
        }
        Ok(true)
    }

    /// As much of the name's end as there is room for, with a cell for the cursor.
    fn name_end(&self, width: usize) -> &str {
        let room = width.saturating_sub(NEW_NAME.len() + 1);
        let from = self.name_length.saturating_sub(room);
        core::str::from_utf8(&self.name[from..self.name_length]).unwrap_or("")
    }

    /// Offer complete changed rows, in order, with a (column, row) cursor.
    /// The sink returns false if a row did not reach the requested screen.
    pub fn picture(
        &mut self,
        size: (usize, usize),
        mut send: impl FnMut(usize, &[Cell], Option<(usize, usize)>) -> bool,
    ) -> Result<(), Failure> {
        let repaint = self.size.take() != Some(size);
        let (width, height) = size;
        if width == 0 || height == 0 || width > MAX_COLUMNS || height > MAX_ROWS {
            return Err(Failure::Text(Error::BadWindow));
        }
        let small = width < MIN_WIDTH || height < MIN_HEIGHT;
        // There is no room to show it.
        self.naming &= !small;
        let mut cursor = None;
        let mut position = (0, 0);
        let mut edges = [(false, false); MAX_ROWS];
        if !small {
            position = self.doc.position();
            let (line, col) = position;
            self.top = follow(self.top, line, height - 2);
            // Reserve one cell for each continuation sign when scrolled.
            // The previous eight characters stay visible when moving left.
            self.left = if col < width { 0 } else { self.left.clamp(col + 2 - width, col - 9) };
            loop {
                self.doc
                    .window_with_edges(self.top, self.left, width, height - 2, &mut self.window, &mut edges)
                    .map_err(Failure::Text)?;
                // The column just fits, but its letter would be covered by
                // the right marker. Shift once to leave room for both.
                if col - self.left == width - 1 && edges[line - self.top].1 {
                    self.left += 1;
                } else {
                    break;
                }
            }
            if self.naming {
                cursor = Some((NEW_NAME.len() + self.name_end(width).len(), height - 2));
            } else if !self.asking {
                cursor = Some((col - self.left, line - self.top));
            }
        }
        for y in 0..height {
            let mut line = Line::blank();
            let start = width * y;
            if small {
                if y == 0 {
                    if self.asking {
                        line.label("y/n? Leave without keeping changes?", row::BAD);
                    } else if self.notice == Some(INTERRUPTED) {
                        line.label("40x4 needed. Key ignored. Ctrl+Q leaves.", row::BAD);
                    } else {
                        line.label("40x4 needed. Ctrl+Q leaves.", row::ACCENT);
                    }
                }
            } else if y == height - 1 {
                let (r, c) = position;
                let state = match (self.changed(), self.is_new) {
                    (true, _) => "changed",
                    (false, true) => "new file",
                    _ => "not changed",
                };
                if self.naming {
                    line.label(NAME_HELP, row::DIM);
                } else {
                    let _ = write!(line, "Line {} Col {}  {}", r + 1, c + 1, state);
                }
            } else if y == height - 2 {
                if self.asking {
                    line.label(if self.is_file { FILE_LEAVE } else { LEAVE }, row::BAD);
                } else if self.naming {
                    line.label(NEW_NAME, row::ACCENT);
                    line.label(self.name_end(width), row::PLAIN);
                } else if let Some(text) = self.notice {
                    line.label(text, if self.good { row::GOOD } else { row::BAD });
                } else {
                    let help = match self.is_file {
                        false => HELP,
                        true if width < FILE_HELP.len() => SHORT_FILE_HELP,
                        true => FILE_HELP,
                    };
                    line.label(help, row::DIM);
                }
            } else {
                for (out, unit) in line.cells.iter_mut().zip(&self.window[start..start + width]) {
                    *out = match unit {
                        Unit::Letter(c) => row::cell(*c, row::PLAIN),
                        Unit::Protected => row::cell('?', row::BAD),
                        Unit::Tab => row::cell('>', row::ACCENT),
                        Unit::Blank => BLANK,
                    };
                }
                if edges[y].0 {
                    line.cells[0] = row::cell('<', row::GOOD);
                }
                if edges[y].1 {
                    line.cells[width - 1] = row::cell('+', row::GOOD);
                }
            }
            let next = &line.cells[..width];
            let last = &mut self.shown[start..start + width];
            // Movement changes the status. Showing or hiding the cursor
            // for a question changes the message row.
            if repaint || next != last {
                if !send(y, next, cursor) {
                    return Err(Failure::Output);
                }
                last.copy_from_slice(next);
            }
        }
        self.size = Some(size);
        Ok(())
    }
}

fn follow(first: usize, at: usize, span: usize) -> usize {
    if at < first {
        at
    } else if at - first >= span {
        at + 1 - span
    } else {
        first
    }
}

struct Line {
    cells: [Cell; MAX_COLUMNS],
    used: usize,
}

impl Line {
    fn blank() -> Self {
        Self { cells: [BLANK; MAX_COLUMNS], used: 0 }
    }

    fn label(&mut self, text: &str, color: u8) {
        for (out, b) in self.cells[self.used..].iter_mut().zip(text.bytes()) {
            *out = row::cell(b as char, color);
            self.used += 1;
        }
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.label(text, row::PLAIN);
        Ok(())
    }
}
