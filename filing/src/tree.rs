//! The side that has the files: it answers what the desk asks, about things by their number.
use crate::{messages::LONGEST, About, Answer, Entry, Kind, Listing, Problem, Question, State, Tree, MOST_ENTRIES, ROOM};
use alloc::{vec, vec::Vec};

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
        Question::Hand { .. } => return Err(Problem::BadQuestion),
    }
    Ok(out)
}

/// One answer's worth of what is in a folder.
fn list(tree: &mut impl Tree, folder: u64, after: &str, sizes: bool) -> Result<Listing, Problem> {
    let (mut entries, mut ids, mut more, mut length) = (Vec::new(), Vec::new(), false, 6);
    // How many were left out before each entry, and since the last one.
    let (mut before, mut since) = (Vec::new(), 0);
    tree.list(folder, after, &mut |name, kind, id| {
        if name.len() > LONGEST {
            since += 1;
            return true;
        }
        let entry = Entry { name: name.into(), kind, about: None, problem: None };
        length += entry.length();
        more = entries.len() == MOST_ENTRIES || length > ROOM;
        if !more {
            entries.push(entry);
            ids.push(id);
            before.push(core::mem::take(&mut since));
        }
        !more
    })?;
    if sizes {
        for i in 0..entries.len() {
            // Whatever is wrong with one of them, the others can be seen.
            match tree.about(ids[i]) {
                Ok(about) => entries[i].about = Some(About { kind: entries[i].kind, ..about }),
                // Those before it are an answer, and the next question gets further with it.
                Err(Problem::NotYet) if i == 0 => return Err(Problem::NotYet),
                Err(Problem::NotYet) => {
                    entries.truncate(i);
                    more = true;
                    break;
                }
                Err(problem) => entries[i].problem = Some(problem),
            }
            // The rest comes with the next answer, so that others get theirs in between.
            if tree.spent() && i + 1 < entries.len() {
                entries.truncate(i + 1);
                more = true;
                break;
            }
        }
    }
    // The next answer counts those behind the last entry.
    let left_out = before[..entries.len()].iter().sum::<u32>() + if more { 0 } else { since };
    Ok(Listing { entries, more, left_out })
}
