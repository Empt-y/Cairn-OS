//! Files: what apps and a file service say to each other, and who gets what.
//!
//! An open file or folder is a line to the service. Whoever holds the line may do what its
//! rights say, and nothing here takes a path, so there is no way up and no way around.
//! The crate `permits` has the rules, and `Desk` keeps to them. It knows nothing of lines, disks
//! or the kernel: it gets the number that a question came through, and says what to do. Where the files are is up to a `Tree`,
//! which is in another container and never hears who asks.
#![no_std]
extern crate alloc;

mod desk;
mod messages;
mod names;
mod plain;
mod state;
pub mod tree;

pub use desk::{Desk, Reply};
pub use messages::{About, Answer, Entry, Listing, Question, LONGEST, MOST_ENTRIES, ROOM};
pub use names::{clean, is_certain, labels, near, shown, Finder, Found, LONGEST_SHOWN};
pub use permits::{FOR_APPS, IN_ALL, PER_ACCOUNT};
pub use plain::{date, size};
pub use state::State;

use alloc::string::String;

/// What the holder of a line may do with what it leads to. ABOUT needs no right.
pub mod rights {
    /// Read what is in files.
    pub const READ: u8 = 1;
    /// See which names a folder has, with sizes and dates.
    pub const LIST: u8 = 2;
    /// Open what is in a folder. It has the same rights.
    pub const OPEN: u8 = 4;
    pub const ALL: u8 = READ | LIST | OPEN;
    pub(crate) fn parse(rights: u8) -> Option<permits::Rights> {
        let has = |right| rights & right != 0;
        (rights & !ALL == 0).then(|| permits::Rights { read: has(READ), list: has(LIST), open: has(OPEN) })
    }
}

/// What an app takes: something that you name when you start it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Takes { File, Folder, Names, About }
impl Takes {
    pub const ALL: [Takes; 4] = [Takes::File, Takes::Folder, Takes::Names, Takes::About];
    /// How the app's listing calls it, and the name that the app gets its line by.
    pub fn name(self) -> &'static str {
        match self {
            Takes::File => "file",
            Takes::Folder => "folder",
            Takes::Names => "names",
            Takes::About => "about",
        }
    }
    pub fn from_name(name: &str) -> Option<Takes> {
        Takes::ALL.into_iter().find(|t| t.name() == name)
    }
    pub fn rights(self) -> u8 {
        match self {
            Takes::File => rights::READ,
            Takes::Folder => rights::ALL,
            Takes::Names => rights::LIST,
            Takes::About => 0,
        }
    }
    /// What that means, for people.
    pub fn meaning(self) -> &'static str {
        match self {
            Takes::File => "read the file that you name",
            Takes::Folder => "read everything in the folder that you name",
            Takes::Names => "see what is in the folder that you name, but not open it",
            Takes::About => "see the size and date of what you name, and where a link leads",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind { File = 1, Folder = 2, Link = 3, Other = 4 }
impl Kind {
    pub fn from_code(code: u8) -> Kind {
        match code {
            1 => Kind::File,
            2 => Kind::Folder,
            3 => Kind::Link,
            _ => Kind::Other,
        }
    }
}

/// Why something didn't work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Problem {
    NotFound = 1,
    NotAllowed = 2,
    NotAFile = 3,
    NotAFolder = 4,
    Damaged = 5,
    /// Nothing is wrong with it, but it is more than this version can handle.
    TooLarge = 6,
    /// Too many files are open.
    TooMany = 7,
    /// The drive gave an error.
    Drive = 8,
    /// The question made no sense.
    BadQuestion = 9,
    /// Finding it takes long, and others get their turn in between. Whoever asks the same
    /// again gets further. `rt::files::Place` does that by itself.
    NotYet = 10,
}
impl Problem {
    pub fn from_code(code: u8) -> Problem {
        match code {
            1 => Problem::NotFound,
            2 => Problem::NotAllowed,
            3 => Problem::NotAFile,
            4 => Problem::NotAFolder,
            5 => Problem::Damaged,
            6 => Problem::TooLarge,
            7 => Problem::TooMany,
            8 => Problem::Drive,
            10 => Problem::NotYet,
            _ => Problem::BadQuestion,
        }
    }
    /// For people, as the end of "I can't open it: ".
    pub fn meaning(self) -> &'static str {
        match self {
            Problem::NotFound => "there is no such thing",
            Problem::NotAllowed => "I wasn't given permission for that",
            Problem::NotAFile => "it isn't a file",
            Problem::NotAFolder => "it isn't a folder",
            Problem::Damaged => "it is damaged on the disk",
            Problem::TooLarge => "it is larger than this version of Cairn can handle. Nothing is wrong with it",
            Problem::TooMany => "too many files are open. Stopping an app closes its files",
            Problem::Drive => "the disk drive reported an error",
            Problem::BadQuestion => "the question made no sense",
            Problem::NotYet => "it isn't found yet",
        }
    }
}

/// Which of two reasons to tell, if there is only room for one. An error of the drive may be
/// for a moment only, so nobody should read that something is damaged instead.
pub fn reason(one: Option<Problem>, other: Option<Problem>) -> Option<Problem> {
    if other == Some(Problem::Drive) { other } else { one.or(other) }
}

/// What is at a place in a folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seen<'a> {
    Entry(&'a str, Kind),
    /// Something with a name that can't be used here.
    Unusable,
    /// Names that can't be read, and nobody knows how many.
    Lost(Problem),
}

/// Where the files are. A `u64` stands for one file, folder or link. The names that
/// go in were checked. Of what comes back, `Desk` checks the form, not whether it is true.
pub trait Tree {
    /// The folder that everything is in.
    fn top(&self) -> u64;
    fn about(&mut self, id: u64) -> Result<About, Problem>;
    /// Where a link leads.
    fn target(&mut self, link: u64) -> Result<String, Problem>;
    /// What is in a folder, behind the place `after`, for as long as `each` says so. Each
    /// thing comes with its place. Those are above 0 and rise, and one that is still there keeps
    /// its place when others come and go. Nobody may rely on any other order.
    fn list(&mut self, folder: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem>;
    fn find(&mut self, folder: u64, name: &str) -> Result<u64, Problem>;
    /// Reads from `offset` on, and says how much. That can be less than asked for, but
    /// nothing only at the end.
    fn read(&mut self, file: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem>;
    /// Somebody new wants to use the files. Whoever can't serve them any more ends here.
    fn still_there(&mut self) {}
    /// A question begins. What it may cost is counted from here.
    fn begin(&mut self) {}
    /// It has cost so much that others have waited long enough.
    fn spent(&self) -> bool {
        false
    }
}
