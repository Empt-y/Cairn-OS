//! The side that has the files: it answers what the desk asks, about things by their number.
use crate::{messages::{is_name, LISTING}, reason, About, Answer, Entry, Kind, Listing, Problem, Question, Seen, State, Tree, MOST_ENTRIES, ROOM};
use alloc::{vec, vec::Vec};

/// So many names that can't be used are gone through for one answer.
const MOST_LEFT_OUT: u32 = 1024;
/// And so many places that can't be read. Each may take the drive a while.
const MOST_GAPS: u32 = 64;

/// How long the version and the size are, before what was read.
pub(crate) const VERSION: usize = 16;

/// What the desk asks: how it stands with the files as a whole, or something about one thing.
/// Such a question is the thing's number and then the same as an app would send, apart from
/// `Hand`, which is the desk's own business.
pub fn about(id: u64, question: &Question) -> Vec<u8> {
    [&id.to_le_bytes()[..], &question.write()].concat()
}
/// The answer to an empty question: the number of the top, and the state.
pub fn beginning(top: u64, state: &State) -> Vec<u8> {
    [&top.to_le_bytes()[..], &state.write()].concat()
}
pub fn parse_beginning(answer: &[u8]) -> Option<(u64, State)> {
    let (top, state) = answer.split_first_chunk()?;
    Some((u64::from_le_bytes(*top), State::parse(state)))
}

/// Answer such a question about one thing. An answer to `Open` is the number of what was found,
/// and what it is.
pub fn answer(tree: &mut impl Tree, question: &[u8]) -> Vec<u8> {
    tree.begin();
    try_to(tree, question).unwrap_or_else(Answer::problem)
}
fn try_to(tree: &mut impl Tree, question: &[u8]) -> Result<Vec<u8>, Problem> {
    let (id, question) = question.split_first_chunk().ok_or(Problem::BadQuestion)?;
    let (id, mut out) = (u64::from_le_bytes(*id), vec![0]);
    match Question::parse(question).ok_or(Problem::BadQuestion)? {
        Question::About => {
            let about = tree.about(id)?;
            about.write(&mut out);
            if about.kind == Kind::Link {
                out.extend(tree.target(id)?.bytes().take(ROOM / 2));
            }
        }
        Question::List { after, sizes } => list(tree, id, after, sizes)?.write(&mut out),
        Question::Open(name) => {
            let id = tree.find(id, name)?;
            out.extend(id.to_le_bytes());
            tree.about(id)?.write(&mut out);
        }
        Question::Read { offset, length } => {
            let length = length.min(ROOM - 1);
            out.resize(1 + length, 0);
            let got = tree.read(id, offset, &mut out[1..])?;
            out.truncate(1 + got.min(length));
        }
        Question::ReadVersion { offset, length } => {
            let length = length.min(ROOM - VERSION - 1);
            out.extend(tree.revision(id)?.to_le_bytes());
            out.extend(tree.about(id)?.size.to_le_bytes());
            out.resize(1 + VERSION + length, 0);
            let got = tree.read(id, offset, &mut out[1 + VERSION..])?;
            out.truncate(1 + VERSION + got.min(length));
        }
        // These are the desk's business, and what it then wants has questions of its own.
        Question::Hand { .. } | Question::Begin { .. } | Question::Piece { .. } | Question::Finish { .. } | Question::New(_)
        | Question::Name { .. } | Question::MakeFolder | Question::Rename(_) | Question::Remove => return Err(Problem::BadQuestion),
    }
    Ok(out)
}

/// One answer's worth of what is in a folder.
fn list(tree: &mut impl Tree, folder: u64, after: u64, sizes: bool) -> Result<Listing, Problem> {
    let mut list = Listing { entries: Vec::new(), next: 0, left_out: 0, lost: None };
    // How far it was after each entry: its place, how many were left out, and what was lost.
    let (mut marks, mut last, mut length, mut gaps, mut full) = (Vec::new(), after, 1 + LISTING, 0, false);
    let result = tree.list(folder, after, &mut |place, seen| {
        match seen {
            Seen::Entry(name, kind) if is_name(name) => {
                let entry = Entry { name: name.into(), kind, about: None, problem: None };
                length += entry.length();
                full = list.entries.len() == MOST_ENTRIES || length > ROOM;
                if full {
                    return false;
                }
                list.entries.push(entry);
                marks.push((place, list.left_out, list.lost));
            }
            Seen::Entry(..) | Seen::Unusable => list.left_out += 1,
            Seen::Lost(problem) => {
                list.lost = reason(list.lost, Some(problem));
                gaps += 1;
            }
        }
        last = place;
        // A folder can have very many names that nobody can use or read.
        full = list.left_out == MOST_LEFT_OUT || gaps == MOST_GAPS;
        !full
    });
    match result {
        Err(problem) if last == after => return Err(problem),
        // What came before it is an answer. The next question gets to the problem.
        Err(_) => full = true,
        Ok(()) => {}
    }
    if sizes {
        // Finding the names may have cost all there was. If only one of them were given then,
        // the same would be done again for each.
        tree.begin();
        for i in 0..list.entries.len() {
            let entry = &mut list.entries[i];
            // By its name, since only then the tree makes sure that the two belong together.
            // Whatever is wrong with one of them, the others can be seen.
            match tree.find(folder, &entry.name).and_then(|id| tree.about(id)) {
                Ok(about) => entry.about = Some(About { kind: entry.kind, ..about }),
                Err(Problem::NotYet) if i == 0 => return Err(Problem::NotYet),
                Err(Problem::NotYet) => {
                    full = true;
                    list.entries.truncate(i);
                }
                Err(problem) => entry.problem = Some(problem),
            }
            // The rest comes with the next answer, so that others get theirs in between.
            if tree.spent() && i + 1 < list.entries.len() {
                full = true;
                list.entries.truncate(i + 1);
            }
            if list.entries.len() < marks.len() {
                (last, list.left_out, list.lost) = marks[list.entries.len() - 1];
                break;
            }
        }
    }
    list.next = if full { last } else { 0 };
    Ok(list)
}
