//! How it stands with the files as a whole.
use alloc::{format, string::String, vec::Vec};

/// What a file service says when it is asked for a line to the top. In plain words, and
/// always with what became of the disk, since that is what people worry about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum State {
    Fine,
    /// These files are built in.
    Samples,
    /// Something is damaged. What can be read is right.
    Damaged,
    /// As above, and the newest changes may be among what is missing.
    MayBeOld,
    /// The drive couldn't read all of it. What can be read is right.
    Unread,
    // From here on, there is no line.
    /// The disk service says why.
    NoDrive(String),
    OtherDisk,
    Encrypted,
    Several,
    OtherVersion,
    Unreadable,
    TooLarge,
}
impl State {
    /// Are there files at all?
    pub fn usable(&self) -> bool {
        matches!(self, State::Fine | State::Samples | State::Damaged | State::MayBeOld | State::Unread)
    }
    pub fn write(&self) -> Vec<u8> {
        let code = match self {
            State::Fine => 0,
            State::Samples => 1,
            State::Damaged => 2,
            State::MayBeOld => 3,
            State::NoDrive(why) => return [&[4], why.as_bytes()].concat(),
            State::OtherDisk => 5,
            State::Encrypted => 6,
            State::Several => 7,
            State::OtherVersion => 8,
            State::Unreadable => 9,
            State::TooLarge => 10,
            State::Unread => 11,
        };
        [code].into()
    }
    pub fn parse(bytes: &[u8]) -> State {
        match bytes {
            [0] => State::Fine,
            [1] => State::Samples,
            [2] => State::Damaged,
            [3] => State::MayBeOld,
            [4, why @ ..] => State::NoDrive(crate::clean(&String::from_utf8_lossy(why))),
            [5] => State::OtherDisk,
            [6] => State::Encrypted,
            [7] => State::Several,
            [8] => State::OtherVersion,
            [10] => State::TooLarge,
            [11] => State::Unread,
            _ => State::Unreadable,
        }
    }
    /// For people. Empty if there is nothing to say.
    pub fn meaning(&self) -> String {
        match self {
            State::Fine => String::new(),
            State::Samples => "These are examples that are built into Cairn, not your disk.".into(),
            State::Damaged => "Part of your disk is damaged. What can still be read is right, and nothing was changed.".into(),
            State::MayBeOld => "Part of your disk is damaged, and the newest changes may be missing. What can still be read is right, and nothing was changed.".into(),
            State::Unread => "Your drive reported an error, so part of the disk couldn't be read, and the newest changes may be missing. What can be read is right.".into(),
            State::NoDrive(why) => format!("I can't get at your files: {why}."),
            State::OtherDisk => "I can't read this kind of disk. It may hold files that Cairn doesn't understand, or be empty. Nothing on it was changed.".into(),
            State::Encrypted => "This disk is encrypted, and Cairn can't unlock it yet. Nothing on it was changed.".into(),
            State::Several => "This disk is one of several that belong together, and Cairn can only read single ones so far. Nothing on it was changed.".into(),
            State::OtherVersion => "This disk was made by another version, which Cairn can't read. Nothing on it was changed.".into(),
            State::Unreadable => "This disk is too damaged to be read here. Nothing on it was changed.".into(),
            State::TooLarge => "Nothing is wrong with your disk, but it has more on it than this version of Cairn can handle.".into(),
        }
    }
}
