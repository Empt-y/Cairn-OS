//! How an editor opens and saves a file, whatever its questions go through. `ask` sends one, and
//! gives the answer without the 0 at its start.
use crate::{tree::VERSION, Problem, Question, PIECE, ROOM};
use alloc::vec::Vec;
use finish::{Draft, Read, Report, Row, Target, MAX_BYTES};

/// What became of a save.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome<E> {
    /// It was asked for, and this is the answer.
    Told(Row),
    /// It didn't get so far that anything could change.
    NotSaved(E),
    /// It was asked for, and no answer came. So nobody knows.
    Unknown(E),
}

/// Read all of a file, and say which version it is. If it is changed meanwhile, that is an error,
/// and what `each` got is of no use.
pub fn load<E: From<Problem>>(mut ask: impl FnMut(Question) -> Result<Vec<u8>, E>, mut each: impl FnMut(&[u8])) -> Result<u64, E> {
    let mut read: Option<(Read, u64)> = None;
    let mut at = 0;
    loop {
        let answer = ask(Question::ReadVersion { offset: at as u64, length: ROOM / 2 })?;
        let (head, bytes) = answer.split_at_checked(VERSION).ok_or(Problem::BadQuestion)?;
        let word = |at| crate::messages::number(head, at).unwrap_or(0);
        let (revision, size) = (word(0), word(8));
        if size > MAX_BYTES as u64 {
            return Err(Problem::TooLarge.into());
        }
        if read.is_none() {
            read = Some((Read::new(revision, size as usize).map_err(Problem::from)?, revision));
        }
        let Some((read, first)) = &mut read else { return Err(Problem::BadQuestion.into()) };
        if revision != *first {
            return Err(Problem::Changed.into());
        }
        if read.complete() {
            return Ok(revision);
        }
        read.piece(revision, at, bytes.len()).map_err(Problem::from)?;
        each(bytes);
        at += bytes.len();
        if read.complete() {
            return Ok(revision);
        }
    }
}

/// Save a text over the version `base`. `edits` has to change with every change of the text.
pub fn save<'a, E: From<Problem>>(mut ask: impl FnMut(Question) -> Result<Vec<u8>, E>, base: u64, edits: u64, length: usize, pieces: impl Iterator<Item = &'a [u8]>) -> Outcome<E> {
    let draft = match send(&mut ask, base, edits, length, pieces) {
        Ok(draft) => draft,
        Err(why) => return Outcome::NotSaved(why),
    };
    finish(ask, draft, edits)
}
/// Make a folder, rename or remove. `what` is one of the questions for that.
pub fn change<E: From<Problem>>(mut ask: impl FnMut(Question) -> Result<Vec<u8>, E>, what: Question) -> Outcome<E> {
    match ask(what).and_then(|answer| Ok(Draft::decode(&answer).map_err(Problem::from)?)) {
        Ok(draft) => finish(ask, draft, 0),
        Err(why) => Outcome::NotSaved(why),
    }
}
fn finish<E: From<Problem>>(mut ask: impl FnMut(Question) -> Result<Vec<u8>, E>, draft: Draft, edits: u64) -> Outcome<E> {
    match ask(Question::Finish { draft, edits }) {
        // A report about something else would say nothing about this text.
        Ok(answer) => match Report::decode(&answer).ok().filter(|r| r.draft() == draft && r.save().edits == edits) {
            Some(report) => Outcome::Told(report.row(false, Target::Unknown)),
            None => Outcome::Unknown(Problem::BadQuestion.into()),
        },
        Err(why) => Outcome::Unknown(why),
    }
}
fn send<'a, E: From<Problem>>(ask: &mut impl FnMut(Question) -> Result<Vec<u8>, E>, base: u64, edits: u64, length: usize, pieces: impl Iterator<Item = &'a [u8]>) -> Result<Draft, E> {
    let draft = Draft::decode(&ask(Question::Begin { base, edits, length })?).map_err(Problem::from)?;
    let mut offset = 0;
    for bytes in pieces.flat_map(|piece| piece.chunks(PIECE)) {
        ask(Question::Piece { draft, offset, bytes })?;
        offset += bytes.len();
    }
    Ok(draft)
}
