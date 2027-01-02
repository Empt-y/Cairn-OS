//! Files: what apps and a file service say to each other, and who gets what.
//!
//! An open file or folder is a line to the service. Whoever holds the line may do what its
//! rights say, and nothing here takes a path, so there is no way up and no way around.
//! The crate `permits` has the rules, and `Desk` keeps to them. It knows nothing of lines, disks
//! or the kernel: it gets the number that a question came through, and says what to do. Where the files are is up to a `Tree`,
//! which is in another container and never hears who asks.
#![no_std]
extern crate alloc;

pub mod client;
mod desk;
mod messages;
mod names;
mod plain;
mod saving;
mod state;
mod storing;
pub mod tree;

pub use desk::{Desk, Reply};
pub use finish::{Draft, Mark, Reason, Row, MAX_BYTES};
pub use messages::{About, Answer, Entry, Listing, Question, LONGEST, MOST_ENTRIES, PIECE, ROOM};
pub use names::{clean, is_certain, labels, may_make, near, shown, Finder, Found, LONGEST_SHOWN};
pub use permits::{FOR_APPS, IN_ALL, PER_ACCOUNT};
pub use plain::{date, seconds, size};
pub use state::State;
pub use storing::{mark_code, mark_from_code, mark_of, Storing, MARK, UNSAVED};

use alloc::{string::String, vec::Vec};

/// What the holder of a line may do with what it leads to. ABOUT needs no right.
pub mod rights {
    /// Read what is in files.
    pub const READ: u8 = 1;
    /// See which names a folder has, with sizes and dates.
    pub const LIST: u8 = 2;
    /// Open what is in a folder. It has the same rights.
    pub const OPEN: u8 = 4;
    pub const ALL: u8 = READ | LIST | OPEN;
    /// Replace what is in a file. It goes with READ, is for one file only, and never comes from a
    /// folder. So it isn't in ALL.
    pub const CHANGE: u8 = 8;
    /// Make new files in a folder, and nothing else: whoever has only this can't see what is in it,
    /// and can't change or replace anything. Like CHANGE, no folder gives it by itself.
    pub const MAKE: u8 = 16;
    /// Make a folder of the one name that the line is for. This and the next two go with no others, and
    /// can't be handed on. A line with them comes from `Question::Name`.
    pub const FOLDER: u8 = 32;
    /// Give what has that name another one, in the same folder.
    pub const RENAME: u8 = 64;
    /// Remove what has that name. A folder has to be empty.
    pub const REMOVE: u8 = 128;
    pub(crate) fn parse(rights: u8) -> permits::Rights {
        let has = |right| rights & right != 0;
        permits::Rights {
            read: has(READ), list: has(LIST), open: has(OPEN), change: has(CHANGE), make: has(MAKE),
            folder: has(FOLDER), rename: has(RENAME), remove: has(REMOVE),
        }
    }
}

/// What an app lists among what it uses, and the name that it gets the line by, if it may also make
/// new files in the folder of the file that it changes. That line has the right `MAKE`.
pub const BESIDE: &str = "beside";

/// What an app takes: something that you name when you start it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Takes { File, Change, Folder, Names, About, NewFolder, Rename, Delete }
impl Takes {
    pub const ALL: [Takes; 8] = [Takes::File, Takes::Change, Takes::Folder, Takes::Names, Takes::About, Takes::NewFolder, Takes::Rename, Takes::Delete];
    /// How the app's listing calls it, and the name that the app gets its line by.
    pub fn name(self) -> &'static str {
        match self {
            Takes::File => "file",
            Takes::Change => "change",
            Takes::Folder => "folder",
            Takes::Names => "names",
            Takes::About => "about",
            Takes::NewFolder => "newfolder",
            Takes::Rename => "rename",
            Takes::Delete => "delete",
        }
    }
    pub fn from_name(name: &str) -> Option<Takes> {
        Takes::ALL.into_iter().find(|t| t.name() == name)
    }
    pub fn rights(self) -> u8 {
        match self {
            Takes::File => rights::READ,
            Takes::Change => rights::READ | rights::CHANGE,
            Takes::Folder => rights::ALL,
            Takes::Names => rights::LIST,
            Takes::About => 0,
            Takes::NewFolder => rights::FOLDER,
            Takes::Rename => rights::RENAME,
            Takes::Delete => rights::REMOVE,
        }
    }
    /// Whether it gets a line to the name, and not to what has it.
    pub fn is_name(self) -> bool {
        matches!(self, Takes::NewFolder | Takes::Rename | Takes::Delete)
    }
    /// Whether it may change something on the disk.
    pub fn changes(self) -> bool {
        self == Takes::Change || self.is_name()
    }
    /// What that means, for people.
    pub fn meaning(self) -> &'static str {
        match self {
            Takes::File => "read the file that you name",
            Takes::Change => "read and change the file that you name",
            Takes::Folder => "read everything in the folder that you name",
            Takes::Names => "see what is in the folder that you name, but not open it",
            Takes::About => "see the size and date of what you name, and where a link leads",
            Takes::NewFolder => "make the folder that you name",
            Takes::Rename => "give what you name another name in the same folder",
            Takes::Delete => "delete the file or the empty folder that you name, once you have said yes",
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
    /// Whoever has the files can't change them.
    CantChange = 11,
    /// It isn't the version any more that was asked about.
    Changed = 12,
    /// There is no room for a new version beside the old one.
    NoRoom = 13,
    /// Another save isn't over yet.
    Busy = 14,
    /// A save went wrong, and nobody knows how far it got. Nothing is saved after that.
    Doubt = 15,
    /// The disk isn't sound, so nothing is written to it.
    Unsound = 16,
    /// A new file can't be made, since something has that name.
    Exists = 17,
    /// No new file gets such a name. See `may_make`.
    BadName = 18,
    /// Only an empty folder can be removed.
    NotEmpty = 19,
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
            11 => Problem::CantChange,
            12 => Problem::Changed,
            13 => Problem::NoRoom,
            14 => Problem::Busy,
            15 => Problem::Doubt,
            16 => Problem::Unsound,
            17 => Problem::Exists,
            18 => Problem::BadName,
            19 => Problem::NotEmpty,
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
            Problem::CantChange => "files here can't be changed yet",
            Problem::Changed => "it was changed meanwhile",
            Problem::NoRoom => "there isn't enough room",
            Problem::Busy => "another file is being saved",
            Problem::Doubt => "saving went wrong earlier, so nothing more is saved",
            Problem::Unsound => "part of your disk is damaged or couldn't be read, so nothing on it is changed",
            Problem::Exists => "something has that name already",
            Problem::BadName => "nothing new can have that name",
            Problem::NotEmpty => "there is something in it",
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

/// The version of a file that isn't there yet. So whoever saves over this makes a new file, or
/// nothing if there is something by then. What is there never counts as this version.
pub const NOTHING: u64 = u64::MAX;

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
    /// Which version of a file this is. It is never 0, and no two versions ever have the same.
    fn revision(&mut self, _file: u64) -> Result<u64, Problem> {
        Err(Problem::CantChange)
    }
    /// Whether what is saved here is still there when this service starts again. The error says
    /// why nothing can be saved here at all.
    fn lasts(&self) -> Result<bool, Problem> {
        Ok(false)
    }
    /// Comes once before all that follows, if it lasts. Whoever was here before may have been
    /// stopped while it was saving. So make safe what it has written, and look at the files anew.
    /// The error is `Doubt` if something couldn't be written. Until now, nothing may be.
    fn recover(&mut self) -> Result<(), Problem> {
        Ok(())
    }
    /// Is there room for so many new bytes in this file, beside the old ones? This is the time to
    /// make some. `Doubt` is as above.
    fn room(&mut self, _file: u64, _length: usize) -> Result<bool, Problem> {
        Ok(true)
    }
    /// Get ready to put this in the place of all that is in a file. Nothing is written yet, and
    /// after an error all is as it was.
    fn prepare(&mut self, _file: u64, _bytes: Vec<u8>) -> Result<(), Problem> {
        Err(Problem::CantChange)
    }
    /// Save what was prepared, and say which version the file is now. Whoever says so has made it
    /// safe. An error means that nobody knows what is there, and then nothing more is saved.
    fn publish(&mut self, _file: u64) -> Result<u64, Problem> {
        Err(Problem::CantChange)
    }
    /// Whether nothing at all has this name in this folder, so that something new can get it. The
    /// error is for whoever can't change anything here, or can't be sure, or if the folder is gone.
    fn vacant(&mut self, _folder: u64, _name: &str) -> Result<bool, Problem> {
        Err(Problem::CantChange)
    }
    /// The same as `room`, for a new file in this folder.
    fn room_for_new(&mut self, _folder: u64, _length: usize) -> Result<bool, Problem> {
        Ok(true)
    }
    /// The same as `prepare`, for a new file, which has to get its name and all of its contents in
    /// one step. This is the number that it will have, and `publish` gets that.
    fn prepare_new(&mut self, _folder: u64, _name: &str, _bytes: Vec<u8>) -> Result<u64, Problem> {
        Err(Problem::CantChange)
    }
    /// The same as `prepare_new`, for an empty folder. `publish_names` gets it done.
    fn prepare_folder(&mut self, _folder: u64, _name: &str) -> Result<u64, Problem> {
        Err(Problem::CantChange)
    }
    /// Get ready to give what has this name in this folder another one there. Nothing has that
    /// yet. What is renamed keeps its number. An error is as for `prepare`.
    fn prepare_rename(&mut self, _folder: u64, _name: &str, _to: &str) -> Result<(), Problem> {
        Err(Problem::CantChange)
    }
    /// Get ready to remove this name from this folder, and what has it, if that has no other. If it
    /// is a folder, it is empty. Whoever still has its number gets `NotFound`, and nothing else ever
    /// gets that number.
    fn prepare_remove(&mut self, _folder: u64, _name: &str) -> Result<(), Problem> {
        Err(Problem::CantChange)
    }
    /// Save what one of these three has prepared. All else is as for `publish`.
    fn publish_names(&mut self) -> Result<(), Problem> {
        Err(Problem::CantChange)
    }
    /// Somebody new wants to use the files. Whoever can't serve them any more ends here.
    fn still_there(&mut self) {}
    /// A question begins. What it may cost is counted from here.
    fn begin(&mut self) {}
    /// It has cost so much that others have waited long enough.
    fn spent(&self) -> bool {
        false
    }
}
