//! The bytes that go through a line. Numbers are little-endian.
use crate::{Kind, Problem};
use alloc::{string::String, vec::Vec};
use finish::Draft;

/// The longest answer, so the room that whoever asks should have.
pub const ROOM: usize = 56 << 10;
/// The most entries of a folder in one answer.
pub const MOST_ENTRIES: usize = 64;
/// The longest name that can be used here, in bytes, as on Linux. A disk may have longer ones.
pub const LONGEST: usize = 4095;

/// Whether something can be called that here. Others would lead elsewhere, or nowhere.
pub(crate) fn is_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0']) && name.len() <= LONGEST
}

/// What can be asked through a line to a file or folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Question<'a> {
    About,
    /// What is in this folder, behind the place `after`, or 0 for the start. Sizes and dates
    /// take longer.
    List { after: u64, sizes: bool },
    /// The file or folder of this name in this folder. The answer brings a line.
    Open(&'a str),
    /// At most this much from `offset` on. The answer may have less, but nothing only at the end.
    Read { offset: u64, length: usize },
    /// Another line to the same thing, with these rights. For whoever gives files to apps, it
    /// also begins an account, whose number is in the answer.
    Hand { rights: u8 },
    /// Like `Read`, and the answer begins with the version and the size of the file. So a text
    /// can be put together that was there as a whole at one moment.
    ReadVersion { offset: u64, length: usize },
    /// Save a text of this length over the version `base`. `edits` says which of the editor's texts
    /// it is. The answer is a draft, which the next two name.
    Begin { base: u64, edits: u64, length: usize },
    /// The next part of it. Until `Finish`, nothing has changed.
    Piece { draft: Draft, offset: usize, bytes: &'a [u8] },
    /// All of it is there. The answer is a `finish::Report`.
    Finish { draft: Draft, edits: u64 },
    /// A line to a file of this name that isn't there yet, in this folder. It is made by the first
    /// save over the version `NOTHING`, and only if nothing has the name by then. The answer is
    /// like that to `Hand`.
    New(&'a str),
    /// A line to this one name in this folder, good for what `rights` say, which can be `FOLDER`, or
    /// `RENAME` and `REMOVE`. The answer is like that to `Hand`.
    Name { rights: u8, name: &'a str },
    /// Through such a line: make a folder of that name. The answer to this and the next two is a draft
    /// like that of `Begin`, and nothing has changed before `Finish`, whose `edits` are 0.
    MakeFolder,
    /// Give what has the name this one, if nothing else has it.
    Rename(&'a str),
    /// Remove what has the name, if that is still the same thing as when the line was made.
    Remove,
}
/// The longest piece. The desk's room for a question is made for names.
pub const PIECE: usize = 4096;
impl<'a> Question<'a> {
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match *self {
            Question::About => out.push(1),
            Question::List { after, sizes } => {
                out.extend([2, sizes as u8]);
                out.extend(after.to_le_bytes());
            }
            Question::Open(name) => {
                out.push(3);
                out.extend(name.as_bytes());
            }
            Question::Read { offset, length } => {
                out.push(4);
                out.extend(offset.to_le_bytes());
                out.extend((length as u64).to_le_bytes());
            }
            Question::Hand { rights } => out.extend([5, rights]),
            Question::ReadVersion { offset, length } => {
                out.push(6);
                out.extend(offset.to_le_bytes());
                out.extend((length as u64).to_le_bytes());
            }
            Question::Begin { base, edits, length } => {
                out.push(7);
                [base, edits, length as u64].iter().for_each(|n| out.extend(n.to_le_bytes()));
            }
            Question::Piece { draft, offset, bytes } => {
                out.push(8);
                out.extend(draft_bytes(draft));
                out.extend((offset as u64).to_le_bytes());
                out.extend(bytes);
            }
            Question::Finish { draft, edits } => {
                out.push(9);
                out.extend(draft_bytes(draft));
                out.extend(edits.to_le_bytes());
            }
            Question::New(name) => {
                out.push(10);
                out.extend(name.as_bytes());
            }
            Question::Name { rights, name } => {
                out.extend([11, rights]);
                out.extend(name.as_bytes());
            }
            Question::MakeFolder => out.push(12),
            Question::Rename(name) => {
                out.push(13);
                out.extend(name.as_bytes());
            }
            Question::Remove => out.push(14),
        }
        out
    }
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let text = |bytes| core::str::from_utf8(bytes).ok().filter(|t| t.len() <= LONGEST);
        let (what, rest) = bytes.split_first()?;
        Some(match (what, rest) {
            (1, []) => Question::About,
            (2, [sizes @ 0..=1, after @ ..]) => Question::List { after: u64::from_le_bytes(after.try_into().ok()?), sizes: *sizes == 1 },
            (3, name) => Question::Open(text(name)?),
            (10, name) => Question::New(text(name)?),
            (11, [rights, name @ ..]) => Question::Name { rights: *rights, name: text(name)? },
            (12, []) => Question::MakeFolder,
            (13, name) => Question::Rename(text(name)?),
            (14, []) => Question::Remove,
            (4 | 6, _) => {
                let (offset, length) = (number(rest, 0)?, size(rest, 8)?);
                if rest.len() != 16 {
                    return None;
                }
                if *what == 4 { Question::Read { offset, length } } else { Question::ReadVersion { offset, length } }
            }
            (5, [rights]) => Question::Hand { rights: *rights },
            (7, _) if rest.len() == 24 => Question::Begin { base: number(rest, 0)?, edits: number(rest, 8)?, length: size(rest, 16)? },
            (8 | 9, _) => {
                let (draft, rest) = rest.split_at_checked(Draft::SIZE)?;
                let draft = Draft::decode(draft).ok()?;
                match (what, rest.split_at_checked(8)?.1) {
                    (8, bytes) => Question::Piece { draft, offset: size(rest, 0)?, bytes },
                    (_, []) => Question::Finish { draft, edits: number(rest, 0)? },
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}
pub(crate) fn draft_bytes(draft: Draft) -> [u8; Draft::SIZE] {
    let mut out = [0; Draft::SIZE];
    let _ = draft.encode(&mut out); // it has exactly this size
    out
}
/// More than can be is as good as the most there can be: nothing has so much.
pub(crate) fn size(bytes: &[u8], at: usize) -> Option<usize> {
    number(bytes, at).map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}
pub(crate) fn number(bytes: &[u8], at: usize) -> Option<u64> {
    let end = at.checked_add(8)?;
    Some(u64::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

/// A question is answered by a 0 and then this, or by the code of a `Problem`.
pub struct Answer;
impl Answer {
    pub fn problem(problem: Problem) -> Vec<u8> {
        [problem as u8].into()
    }
    pub fn split(answer: &[u8]) -> Result<&[u8], Problem> {
        match answer.split_first() {
            Some((0, rest)) => Ok(rest),
            Some((code, _)) => Err(Problem::from_code(*code)),
            None => Err(Problem::BadQuestion),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct About {
    pub kind: Kind,
    pub size: u64,
    /// When it was changed, in seconds since 1970.
    pub changed: i64,
}
const ABOUT: usize = 17;
impl About {
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.push(self.kind as u8);
        out.extend(self.size.to_le_bytes());
        out.extend(self.changed.to_le_bytes());
    }
    /// It, and what follows: for a link, where it leads.
    pub fn parse(bytes: &[u8]) -> Option<(About, &[u8])> {
        let about = About { kind: Kind::from_code(*bytes.first()?), size: number(bytes, 1)?, changed: number(bytes, 9)? as i64 };
        Some((about, bytes.get(ABOUT..)?))
    }
}

/// Something in a folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// None if it wasn't asked for, or can't be read.
    pub about: Option<About>,
    /// Why it can't be read.
    pub problem: Option<Problem>,
}
/// Part of what is in a folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Listing {
    /// In no order that means anything.
    pub entries: Vec<Entry>,
    /// There may be more behind this place. 0 if there isn't.
    pub next: u64,
    /// So many here have names that can't be used.
    pub left_out: u32,
    /// Something here can't be read, for this reason. It may be one name or many.
    pub lost: Option<Problem>,
}
/// How long a listing without entries is.
pub(crate) const LISTING: usize = 13;
impl Entry {
    pub(crate) fn length(&self) -> usize {
        5 + ABOUT + self.name.len()
    }
}
impl Listing {
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.next.to_le_bytes());
        out.extend(self.left_out.to_le_bytes());
        out.push(self.lost.map_or(0, |p| p as u8));
        for e in &self.entries {
            out.extend((e.name.len() as u16).to_le_bytes());
            out.extend([e.kind as u8, e.about.is_some() as u8, e.problem.map_or(0, |p| p as u8)]);
            e.about.unwrap_or(About { kind: e.kind, size: 0, changed: 0 }).write(out);
            out.extend(e.name.as_bytes());
        }
    }
    pub fn parse(bytes: &[u8]) -> Option<Listing> {
        let (next, rest) = bytes.split_first_chunk()?;
        let (left_out, rest) = rest.split_first_chunk()?;
        let (lost, mut rest) = rest.split_first()?;
        let mut entries = Vec::new();
        while let [low, high, kind, known, problem, after @ ..] = rest {
            let (about, after) = About::parse(after)?;
            let (name, after) = after.split_at_checked(u16::from_le_bytes([*low, *high]) as usize)?;
            entries.push(Entry {
                name: core::str::from_utf8(name).ok()?.into(), kind: Kind::from_code(*kind),
                about: (*known == 1).then_some(about), problem: (*problem != 0).then(|| Problem::from_code(*problem)),
            });
            rest = after;
        }
        rest.is_empty().then(|| Listing { entries, next: u64::from_le_bytes(*next), left_out: u32::from_le_bytes(*left_out), lost: (*lost != 0).then(|| Problem::from_code(*lost)) })
    }
}
