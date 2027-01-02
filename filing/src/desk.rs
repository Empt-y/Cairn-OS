//! The desk: it gets the questions of apps, and asks for them what they may know. Who may do
//! what is up to the crate `permits`.
use crate::{messages::is_name, names::may_make, rights, storing::Work, tree, About, Answer, Kind, Listing, Problem, Question, MOST_ENTRIES, NOTHING, ROOM};
use alloc::{boxed::Box, vec, vec::Vec};
use crate::saving::{Saving, Target};
use finish::Mark;
use permits::{Act, Permits, Refusal, Row, FIRST, ROWS};

/// What to do about a question.
#[derive(PartialEq, Eq, Debug)]
pub enum Reply {
    /// Answer with this.
    Say(Vec<u8>),
    /// Make a line with this number, and answer with this and the line. If there is none to be
    /// had, the number has to be `dropped`.
    Line(Vec<u8>, u64),
}

/// Knows where each line leads.
pub struct Desk {
    rows: Box<[Row; ROWS]>,
    next_account: u64,
    last: u64,
    pub(crate) saving: Saving,
}

impl Default for Desk {
    fn default() -> Self {
        Desk::new()
    }
}
impl Desk {
    pub fn new() -> Desk {
        Desk { rows: Box::new([Row::Free; ROWS]), next_account: FIRST + 1, last: 0, saving: Saving::default() }
    }
    /// One that also lets files be changed. `birth` is above that of every desk before it, and
    /// above 1. `mark` says how the saves of those ended.
    pub fn with_saving(birth: u64, mark: Mark) -> Desk {
        Desk { saving: Saving::new(birth, mark), ..Desk::new() }
    }
    fn permits(&mut self) -> Permits<'_> {
        Permits { rows: &mut self.rows, next: &mut self.next_account, last: &mut self.last }
    }
    /// For whoever started the service: a line to everything.
    pub fn top(&mut self, id: u64) -> Result<u64, Problem> {
        Ok(self.permits().start(id)?)
    }
    /// Nobody holds this line any more.
    pub fn dropped(&mut self, number: u64) {
        if let Some(permit) = self.permits().permit(number) {
            self.saving.close(permit.account, number);
        }
        self.permits().close(number);
    }
    /// How many lines there are.
    pub fn open(&self) -> usize {
        self.rows.iter().filter(|row| **row != Row::Free).count()
    }
    /// Take back everything in an account: whoever started the service says that an app has
    /// ended. These are the lines to cut, which the desk has forgotten.
    pub fn end(&mut self, account: u64) -> Vec<u64> {
        let lines: Vec<u64> = core::iter::from_fn(|| self.permits().end(account)).collect();
        self.saving.end(account, &lines);
        lines
    }

    /// What to do about a question that came through the line with this number. `reader` is
    /// asked for what is on the disk, in the way that `tree::answer` answers.
    pub fn ask(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, number: u64, question: &[u8]) -> Reply {
        self.try_to(reader, number, question).unwrap_or_else(|problem| Reply::Say(Answer::problem(problem)))
    }
    /// What the holder of this line may save, and its account.
    fn target(&mut self, number: u64) -> Result<(u64, Target), Problem> {
        let permits = Permits { rows: &mut self.rows, next: &mut self.next_account, last: &mut self.last };
        self.saving.target(&permits, number)
    }
    /// A line to a new file. Nothing is made before it is saved.
    fn new_file(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, number: u64, name: &str) -> Result<permits::Handed, Problem> {
        let new = self.permits().make(number)?;
        let result = self.look(reader, new.line, name, true);
        self.allow(new, name, result)
    }
    /// A line to one name in a folder. Nothing is changed by that.
    fn name(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, number: u64, rights: u8, name: &str) -> Result<permits::Handed, Problem> {
        // What is there can't be made, and the others are for what is there.
        let is_new = rights & rights::FOLDER != 0;
        if is_new && rights != rights::FOLDER {
            return Err(Problem::BadQuestion);
        }
        let new = self.permits().name(number, rights::parse(rights))?;
        let result = self.look(reader, new.line, name, is_new);
        self.allow(new, name, result)
    }
    /// Keep the name that a new line is for, or forget the line.
    fn allow(&mut self, new: permits::Handed, name: &str, result: Result<u64, Problem>) -> Result<permits::Handed, Problem> {
        match result {
            Ok(id) => self.saving.allow(new.line, name, id),
            Err(_) => self.permits().close(new.line),
        }
        result.map(|_| new)
    }
    /// What has this name in the folder that a new line is for. If `is_new`, nothing may have it, and then
    /// this is 0.
    fn look(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, line: u64, name: &str, is_new: bool) -> Result<u64, Problem> {
        let folder = self.permits().permit(line).ok_or(Problem::NotAllowed)?.id;
        if self.saving.in_doubt() {
            return Err(Problem::Doubt);
        }
        if is_new && !may_make(name) {
            return Err(Problem::BadName);
        }
        if !is_name(name) {
            return Err(Problem::NotFound);
        }
        // This also says so if nothing can be changed here.
        match (Answer::split(&reader(&Work::Vacant { folder, name }.write()))?, is_new) {
            ([1], true) => return Ok(0),
            ([0], true) => return Err(Problem::Exists),
            ([1], false) => return Err(Problem::NotFound),
            ([0], false) => {}
            _ => return Err(Problem::Damaged),
        }
        let answer = reader(&tree::about(folder, &Question::Open(name)));
        let (id, about) = Answer::split(&answer)?.split_first_chunk().ok_or(Problem::Damaged)?;
        About::parse(about).ok_or(Problem::Damaged)?;
        Ok(u64::from_le_bytes(*id))
    }
    /// Saves that came to nothing may still have their text at the reader, which can forget it.
    /// To be called after each `dropped` and `end`.
    pub fn tidy(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>) {
        self.saving.tidy(reader);
    }
    fn try_to(&mut self, reader: &mut impl FnMut(&[u8]) -> Vec<u8>, number: u64, question: &[u8]) -> Result<Reply, Problem> {
        let what = Question::parse(question).ok_or(Problem::BadQuestion)?;
        let act = match what {
            Question::About => Act::About,
            Question::List { .. } => Act::List,
            Question::Open(_) => Act::Open,
            Question::Read { .. } | Question::ReadVersion { .. } => Act::Read,
            Question::Begin { .. } | Question::Piece { .. } | Question::Finish { .. } | Question::MakeFolder | Question::Rename(_) | Question::Remove => {
                let mut permits = Permits { rows: &mut self.rows, next: &mut self.next_account, last: &mut self.last };
                return self.saving.ask(reader, &mut permits, number, &what).map(Reply::Say);
            }
            Question::New(name) => return self.new_file(reader, number, name).map(handed),
            Question::Name { rights, name } => return self.name(reader, number, rights, name).map(handed),
            Question::Hand { rights } => return Ok(handed(self.permits().hand(number, rights::parse(rights))?)),
        };
        // A file that isn't there yet is empty. Once it is, this line is for saving it only.
        if matches!(what, Question::ReadVersion { .. }) && matches!(self.target(number), Ok((_, Target::New { .. }))) {
            return if self.saving.in_doubt() { Err(Problem::Doubt) } else { Ok(Reply::Say([&[0][..], &NOTHING.to_le_bytes(), &[0; 8]].concat())) };
        }
        let id = self.permits().may(number, act)?;
        // Only whoever wants to save asks for the version, and should know before typing.
        if matches!(what, Question::ReadVersion { .. }) && self.saving.in_doubt() {
            return Err(Problem::Doubt);
        }
        // Nothing has such a name, whatever the disk says.
        if matches!(what, Question::Open(name) if !is_name(name)) {
            return Err(Problem::NotFound);
        }
        let answer = reader(&tree::about(id, &what));
        let known = Answer::split(&answer)?;
        // What comes back is passed on only if it is what was asked for.
        let is_right = answer.len() <= ROOM && match what {
            Question::About => About::parse(known).is_some(),
            Question::List { after, .. } => Listing::parse(known).is_some_and(|list| is_sound(&list, after)),
            Question::Read { length, .. } => known.len() <= length,
            Question::ReadVersion { length, .. } => known.len() >= tree::VERSION && known.len() - tree::VERSION <= length,
            _ => true,
        };
        if !is_right {
            return Err(Problem::Damaged);
        }
        if act != Act::Open {
            return Ok(Reply::Say(answer));
        }
        let (id, known) = known.split_first_chunk().ok_or(Problem::Damaged)?;
        let (about, _) = About::parse(known).ok_or(Problem::Damaged)?;
        let kind = match about.kind {
            Kind::File => permits::Kind::File,
            Kind::Folder => permits::Kind::Folder,
            _ => permits::Kind::Other,
        };
        let new = self.permits().open(number, u64::from_le_bytes(*id), kind)?;
        let mut out = vec![0];
        about.write(&mut out);
        Ok(Reply::Line(out, new))
    }
}
fn handed(new: permits::Handed) -> Reply {
    Reply::Line([&[0], &new.account.to_le_bytes()[..]].concat(), new.line)
}
/// Whether an app can do something with this part of a list. Each part gets further and has
/// something in it, otherwise a list could go round, or go on without a word. And an app has to
/// have room for it.
fn is_sound(list: &Listing, after: u64) -> bool {
    let has_something = !list.entries.is_empty() || list.left_out > 0 || list.lost.is_some();
    (list.next == 0 || list.next > after && has_something)
        && list.entries.len() <= MOST_ENTRIES
        && list.entries.iter().all(|entry| is_name(&entry.name))
}
impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Problem {
        match refusal {
            Refusal::NotAllowed => Problem::NotAllowed,
            Refusal::NotAFolder => Problem::NotAFolder,
            Refusal::NotAFile => Problem::NotAFile,
            Refusal::Full => Problem::TooMany,
        }
    }
}
