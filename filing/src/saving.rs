//! What the desk does about saving: who may, and what it asks whoever has the files. The rules are
//! in the crate `finish`, whose header says what this has to see to.
//!
//! Its owner is the account of whoever saves, and its grant the number of the line. Neither comes
//! twice, and the kernel says through which line a question came. The one that has the files is
//! asked and answers at once, so a save is normally over when `Finish` is answered.
//!
//! An answer always reaches the editor, unless that has ended. So no report is kept for later.
use crate::{storing::Work, Answer, Problem, Question};
use alloc::{vec, vec::Vec};
use finish::{Draft, Error, Gate, Mark, Order, Recovery, Report, Save};
use permits::Permit;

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
    /// The lines whose holders may change what they lead to.
    lines: Vec<u64>,
    /// Each draft that the other side may have something of, and whose it is.
    drafts: Vec<(u64, Draft)>,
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
    pub fn allow(&mut self, line: u64) {
        self.lines.push(line);
    }
    pub fn allows(&self, line: u64) -> bool {
        self.lines.contains(&line)
    }
    pub fn close(&mut self, account: u64, line: u64) {
        self.lines.retain(|l| *l != line);
        if let Some(desk) = &mut self.desk {
            desk.abandon(account, line);
        }
    }
    pub fn end(&mut self, account: u64, lines: &[u64]) {
        self.lines.retain(|l| !lines.contains(l));
        if let Some(desk) = self.desk.as_mut().filter(|_| account != permits::FIRST) {
            desk.exit(account);
        }
    }

    /// The caller has made sure that the line may change the file.
    pub fn ask(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permit: Permit, line: u64, what: &Question) -> Result<Vec<u8>, Problem> {
        self.start(reader)?;
        self.probe(reader);
        let answer = self.try_to(reader, permit, line, what);
        self.tidy(reader);
        answer
    }
    fn try_to(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, permit: Permit, line: u64, what: &Question) -> Result<Vec<u8>, Problem> {
        let desk = self.desk.as_mut().ok_or(Problem::CantChange)?;
        let owner = permit.account;
        match *what {
            Question::Begin { base, edits, length } => {
                if length > finish::MAX_BYTES {
                    return Err(Problem::TooLarge);
                }
                let answer = reader(&Work::Room { file: permit.id, length }.write());
                let answer = Answer::split(&answer).inspect_err(|problem| {
                    if *problem == Problem::Doubt {
                        desk.doubt();
                    }
                })?;
                let (revision, room) = match answer {
                    [revision @ .., room @ 0..=1] => (u64::from_le_bytes(revision.try_into().map_err(|_| Problem::Damaged)?), *room == 1),
                    _ => return Err(Problem::Damaged),
                };
                let save = Save { owner, grant: line, file: permit.id, base, edits, bytes: length };
                let draft = desk.begin(save, revision, room)?;
                self.drafts.push((owner, draft));
                if let Err(problem) = done(&reader(&Work::Hold { draft, length }.write())) {
                    let _ = desk.cancel(owner, draft);
                    return Err(problem);
                }
                Ok([&[0][..], &crate::messages::draft_bytes(draft)].concat())
            }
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
                let report = match self.exchange(reader, Work::Finish(order)) {
                    Some(report) => Some(report),
                    None => self.probe(reader),
                };
                say(report.or_else(|| self.desk.as_ref()?.status(owner, draft)).ok_or(Problem::Doubt)?)
            }
            _ => Err(Problem::BadQuestion),
        }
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
    fn probe(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>) -> Option<Report> {
        let order = self.unanswered?;
        self.exchange(reader, Work::Probe(order.ticket()))
    }
    fn exchange(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, work: Work) -> Option<Report> {
        let desk = self.desk.as_mut()?;
        let answer = reader(&work.write());
        let report = match Answer::split(&answer) {
            Ok(answer) => desk.receive(finish::Answer::decode(answer).ok()?).ok()?,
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
        self.drafts.retain(|(owner, draft)| {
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
