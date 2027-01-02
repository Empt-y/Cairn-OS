//! What the desk does about saving and about changing names, and what it asks whoever has the files. Who may save what is up
//! to `permits`. The other rules are in the crate `finish`, whose header says what this has to see to.
//!
//! Its owner is the account of whoever saves, and its grant the number of the line. Neither comes
//! twice, and the kernel says through which line a question came. The one that has the files is
//! asked and answers at once, so a save is normally over when `Finish` is answered.
//!
//! An answer always reaches the editor, unless that has ended. So no report is kept for later.
use crate::{messages::number, names::may_make, storing::Work, Answer, Problem, Question, NOTHING};
use alloc::{string::String, vec, vec::Vec};
use permits::{Act, Kind, Permits};
use finish::{Draft, Error, Gate, Mark, Order, Recovery, Report, Row, Save};

/// What is to be saved. For `finish`, the last three are saves too: of nothing, over the version
/// `NOTHING`, which stands for a folder that still is as it has to be for that.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    File(u64),
    /// A file of this name in this folder, which has to be made.
    New { folder: u64, name: String },
    /// A folder of this name in this folder, which has to be made.
    Folder { folder: u64, name: String },
    /// What has this name in this folder is to be called `to`, if it still is the one with this number.
    Rename { folder: u64, name: String, id: u64, to: String },
    /// That is to be removed.
    Remove { folder: u64, name: String, id: u64 },
}
/// The name that a line is for, if it was made for a name: that of a new file, or one to be changed.
struct Named {
    line: u64,
    name: String,
    /// What had it when the line was made, or 0 if nothing did.
    id: u64,
}
/// A draft that the other side may have something of.
struct Begun {
    owner: u64,
    draft: Draft,
    /// The name that it gives to what the line is for.
    to: Option<String>,
}
/// What `finish` calls everything but a file that has a number. None has this one.
pub(crate) const NEW: u64 = u64::MAX;

#[derive(Default)]
pub(crate) struct Saving {
    /// None if nothing can be saved here.
    desk: Option<finish::Desk>,
    birth: u64,
    /// What whoever started us knows about earlier saves.
    mark: Option<Mark>,
    /// `finish` knows which birth the other side has to answer for.
    expects: bool,
    /// Whoever has the files has answered, so both can go on.
    begun: bool,
    names: Vec<Named>,
    drafts: Vec<Begun>,
    /// It was sent, and no answer that makes sense has come.
    unanswered: Option<Order>,
}

impl Saving {
    pub fn new(birth: u64, mark: Mark) -> Saving {
        // All births before this one are lower.
        let desk = finish::Desk::replacement(birth.saturating_sub(1), mark == Mark::Doubt).ok();
        Saving { desk, birth, mark: Some(mark), ..Saving::default() }
    }
    /// Something went wrong, and nothing is saved any more.
    pub fn in_doubt(&self) -> bool {
        self.desk.as_ref().is_some_and(|desk| desk.gate() == Gate::Doubt)
    }
    pub fn allow(&mut self, line: u64, name: &str, id: u64) {
        self.names.push(Named { line, name: name.into(), id });
    }
    /// What the holder of this line may save, and its account. `permits` decides whether it may, and
    /// only the name of a new file is kept here.
    pub fn target(&self, permits: &Permits, line: u64) -> Result<(u64, Target), Problem> {
        let id = permits.may(line, Act::Change)?;
        let permit = permits.permit(line).ok_or(Problem::NotAllowed)?;
        if permit.kind != Kind::New {
            return Ok((permit.account, Target::File(id)));
        }
        Ok((permit.account, Target::New { folder: id, name: self.named(line)?.name.clone() }))
    }
    fn named(&self, line: u64) -> Result<&Named, Problem> {
        self.names.iter().find(|n| n.line == line).ok_or(Problem::NotAllowed)
    }
    /// The same for a question that came through this line. None if it goes on with a draft, which
    /// belongs to the line that it was begun through.
    fn wanted(&self, permits: &Permits, line: u64, what: &Question) -> Result<(u64, Option<Target>), Problem> {
        let account = || permits.permit(line).map(|permit| permit.account).ok_or(Problem::NotAllowed);
        let target = match *what {
            Question::MakeFolder => Target::Folder { folder: permits.may(line, Act::Folder)?, name: self.named(line)?.name.clone() },
            Question::Rename(to) => {
                let (folder, Named { name, id, .. }) = (permits.may(line, Act::Rename)?, self.named(line)?);
                if !may_make(to) {
                    return Err(Problem::BadName);
                }
                Target::Rename { folder, name: name.clone(), id: *id, to: to.into() }
            }
            Question::Remove => {
                let (folder, Named { name, id, .. }) = (permits.may(line, Act::Remove)?, self.named(line)?);
                Target::Remove { folder, name: name.clone(), id: *id }
            }
            Question::Finish { .. } if [Act::Folder, Act::Rename, Act::Remove].into_iter().any(|act| permits.may(line, act).is_ok()) => return Ok((account()?, None)),
            _ => return self.target(permits, line).map(|(account, target)| (account, Some(target))),
        };
        Ok((account()?, Some(target)))
    }
    fn forget(&mut self, lines: &[u64]) {
        self.names.retain(|n| !lines.contains(&n.line));
    }
    pub fn close(&mut self, account: u64, line: u64) {
        self.forget(&[line]);
        if let Some(desk) = &mut self.desk {
            desk.abandon(account, line);
        }
    }
    pub fn end(&mut self, account: u64, lines: &[u64]) {
        self.forget(lines);
        if let Some(desk) = self.desk.as_mut().filter(|_| account != permits::FIRST) {
            desk.exit(account);
        }
    }

    /// What to do about a question that came through this line, and that has to do with saving.
    pub fn ask(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permits: &mut Permits, line: u64, what: &Question) -> Result<Vec<u8>, Problem> {
        // Whoever may not save doesn't set anything in motion either.
        self.wanted(permits, line, what)?;
        self.start(reader)?;
        self.probe(reader, permits);
        // It may just have turned out that the file was made, or has another name.
        let (owner, target) = self.wanted(permits, line, what)?;
        let answer = self.try_to(reader, permits, owner, target, line, what);
        self.tidy(reader);
        answer
    }
    fn try_to(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permits: &mut Permits, owner: u64, target: Option<Target>, line: u64, what: &Question) -> Result<Vec<u8>, Problem> {
        let desk = self.desk.as_mut().ok_or(Problem::CantChange)?;
        match *what {
            Question::Begin { base, edits, length } => self.begin(reader, owner, line, target.ok_or(Problem::BadQuestion)?, (base, edits, length)),
            Question::MakeFolder | Question::Rename(_) | Question::Remove => self.begin(reader, owner, line, target.ok_or(Problem::BadQuestion)?, (NOTHING, 0, 0)),
            Question::Piece { draft, offset, bytes } => {
                // Nothing goes to the other side for a draft that isn't the asker's own.
                if desk.progress(owner, draft)? == offset && !bytes.is_empty() {
                    if let Err(problem) = done(&reader(&Work::Piece { draft, offset, bytes }.write())) {
                        let _ = desk.cancel(owner, draft);
                        return Err(problem);
                    }
                }
                desk.send(owner, draft, offset, bytes.len())?;
                Ok(vec![0])
            }
            Question::Finish { draft, edits } => {
                if let Err(error) = desk.take(owner, draft, line, edits) {
                    // Only a draft that was still here is sure never to be saved.
                    return match desk.cancel(owner, draft) {
                        Ok(report) => say(report),
                        Err(_) => Err(error.into()),
                    };
                }
                let order = desk.forward()?;
                self.unanswered = Some(order);
                let report = match self.exchange(reader, permits, Work::Finish(order)) {
                    Some(report) => Some(report),
                    None => self.probe(reader, permits),
                };
                say(report.or_else(|| self.desk.as_ref()?.status(owner, draft)).ok_or(Problem::Doubt)?)
            }
            _ => Err(Problem::BadQuestion),
        }
    }

    fn begin(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, owner: u64, line: u64, target: Target, (base, edits, length): (u64, u64, usize)) -> Result<Vec<u8>, Problem> {
        let desk = self.desk.as_mut().ok_or(Problem::CantChange)?;
        if length > finish::MAX_BYTES {
            return Err(Problem::TooLarge);
        }
        let answer = reader(&Work::Room { target: target.clone(), length }.write());
        let answer = Answer::split(&answer).inspect_err(|problem| {
            if *problem == Problem::Doubt {
                desk.doubt();
            }
        })?;
        let (revision, room) = match answer {
            [revision @ .., room @ 0..=1] => (u64::from_le_bytes(revision.try_into().map_err(|_| Problem::Damaged)?), *room == 1),
            _ => return Err(Problem::Damaged),
        };
        let file = if let Target::File(file) = target { file } else { NEW };
        let save = Save { owner, grant: line, file, base, edits, bytes: length };
        let draft = desk.begin(save, revision, room)?;
        let to = if let Target::Rename { to, .. } = &target { Some(to.clone()) } else { None };
        self.drafts.push(Begun { owner, draft, to });
        if let Err(problem) = done(&reader(&Work::Hold { draft, length, target }.write())) {
            let _ = desk.cancel(owner, draft);
            return Err(problem);
        }
        Ok([&[0][..], &crate::messages::draft_bytes(draft)].concat())
    }

    /// Both sides begin with the same birth, and if files last, only after the barrier.
    fn start(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>) -> Result<(), Problem> {
        let (Some(desk), Some(mark)) = (self.desk.as_mut(), self.mark) else { return Err(Problem::CantChange) };
        if self.begun {
            return Ok(());
        }
        if !self.expects {
            desk.expect(self.birth)?;
            self.expects = true;
        }
        let answer = reader(&Work::Start { birth: self.birth, mark }.write());
        match Answer::split(&answer) {
            // Nothing there lasts, so there is nothing to go on from.
            Ok([]) => *desk = finish::Desk::new(self.birth)?,
            Ok(answer) => drop(desk.reconnect(Recovery::decode(answer)?)?),
            Err(problem) => {
                if problem == Problem::Doubt {
                    desk.doubt();
                }
                return Err(problem);
            }
        }
        self.begun = true;
        Ok(())
    }
    /// Ask what became of an order that wasn't answered. Until that is known, nothing else is saved.
    fn probe(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permits: &mut Permits) -> Option<Report> {
        let order = self.unanswered?;
        self.exchange(reader, permits, Work::Probe(order.ticket()))
    }
    fn exchange(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permits: &mut Permits, work: Work) -> Option<Report> {
        let desk = self.desk.as_mut()?;
        let answer = reader(&work.write());
        let report = match Answer::split(&answer) {
            Ok(answer) => {
                // The number of a file or folder that was made comes behind it, and is 0 for all others.
                let (answer, made) = answer.split_at_checked(finish::Answer::SIZE)?;
                let made = number(made, 0).filter(|_| made.len() == 8)?;
                let report = desk.receive(finish::Answer::decode(answer).ok()?).ok()?;
                if report.save().file == NEW && matches!(report.row(false, finish::Target::Unknown), Row::Saved(_)) {
                    let line = report.save().grant;
                    if made != 0 {
                        // This is for files only, and leaves a line to a name as it is.
                        permits.made(line, made);
                    }
                    let to = self.drafts.iter_mut().find(|begun| begun.draft == report.draft()).and_then(|begun| begun.to.take());
                    if let (Some(named), Some(to)) = (self.names.iter_mut().find(|n| n.line == line), to) {
                        named.name = to;
                    }
                }
                report
            }
            Err(problem) => {
                if problem == Problem::Doubt && desk.gate() != Gate::Doubt {
                    desk.doubt();
                }
                return None;
            }
        };
        self.unanswered = None;
        Some(report)
    }

    /// The other side forgets each draft that is no use any more, whatever ended it.
    pub fn tidy(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>) {
        let (Some(desk), unanswered) = (&self.desk, self.unanswered.map(|o| o.draft())) else { return };
        self.drafts.retain(|Begun { owner, draft, .. }| {
            let in_use = desk.progress(*owner, *draft).is_ok() || unanswered == Some(*draft);
            if !in_use {
                reader(&Work::Forget { draft: *draft }.write());
            }
            in_use
        });
    }
}

fn done(answer: &[u8]) -> Result<(), Problem> {
    Answer::split(answer).map(|_| ())
}
fn say(report: Report) -> Result<Vec<u8>, Problem> {
    let mut out = vec![0; 1 + Report::SIZE];
    report.encode(&mut out[1..])?;
    Ok(out)
}
impl From<Error> for Problem {
    fn from(error: Error) -> Problem {
        match error {
            Error::Busy => Problem::Busy,
            Error::Blocked => Problem::Doubt,
            Error::Full | Error::NoSpace => Problem::NoRoom,
            Error::Changed => Problem::Changed,
            Error::NoRight => Problem::NotAllowed,
            Error::Stale | Error::Invalid | Error::Incomplete | Error::WrongPiece => Problem::BadQuestion,
        }
    }
}
