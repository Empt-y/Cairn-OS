//! Files and folders for apps, and the loop of a service that has them.
use crate::{alloc::{string::String, vec, vec::Vec}, receive, Ask, Error, Event, Line, MAX_MESSAGE};
pub use filing::*;

/// Why something with a file didn't work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    Problem(Problem),
    /// The file service has ended, or the line was cut.
    Gone,
    /// Ctrl+C was pressed.
    Interrupted,
    /// This container has no room for more.
    NoRoom,
    /// There was no answer in time.
    Slow,
}
impl From<Problem> for Trouble {
    fn from(problem: Problem) -> Trouble {
        Trouble::Problem(problem)
    }
}
impl From<Error> for Trouble {
    fn from(error: Error) -> Trouble {
        match error {
            Error::Interrupted => Trouble::Interrupted,
            Error::LimitReached => Trouble::NoRoom,
            Error::TimedOut => Trouble::Slow,
            Error::Closed | Error::NotAllowed => Trouble::Gone,
            _ => NONSENSE,
        }
    }
}
impl Trouble {
    pub fn meaning(self) -> &'static str {
        match self {
            Trouble::Problem(p) => p.meaning(),
            Trouble::Gone => "the service that has your files has stopped",
            Trouble::Interrupted => "you stopped it",
            Trouble::NoRoom => "I have too many files open",
            Trouble::Slow => "it takes too long to answer. It may work later",
        }
    }
}
const NONSENSE: Trouble = Trouble::Problem(Problem::BadQuestion);
const _: () = assert!(ROOM <= MAX_MESSAGE);

/// What `Place::list` could not give.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Missing {
    /// So many have names that can't be used here.
    pub left_out: u64,
    /// Part of the folder can't be read, for this reason.
    pub lost: Option<Problem>,
}

/// An open file or folder. Dropping it closes it.
pub struct Place(Line);
impl From<Line> for Place {
    fn from(line: Line) -> Place {
        Place(line)
    }
}
impl Place {
    pub fn line(&self) -> &Line {
        &self.0
    }
    fn ask(&self, question: Question, room: usize) -> Result<(Vec<u8>, Option<Line>), Trouble> {
        let question = question.write();
        let mut answer = loop {
            let answer = self.0.question(&question).room(room).send()?;
            match Answer::split(&answer.message) {
                Ok(_) => break answer,
                // Now all others who wait come first.
                Err(Problem::NotYet) => {}
                Err(problem) => return Err(Trouble::Problem(problem)),
            }
        };
        answer.message.remove(0);
        Ok((answer.message, answer.line))
    }
    /// What it is, and for a link, where it leads.
    pub fn about(&self) -> Result<(About, String), Trouble> {
        let (answer, _) = self.ask(Question::About, ROOM)?;
        let (about, target) = About::parse(&answer).ok_or(NONSENSE)?;
        Ok((about, String::from_utf8_lossy(target).into()))
    }
    /// Some of what is in a folder, behind the place `after`, or 0 for the start.
    pub fn part(&self, after: u64, sizes: bool) -> Result<Listing, Trouble> {
        let (answer, _) = self.ask(Question::List { after, sizes }, ROOM)?;
        Listing::parse(&answer).ok_or(NONSENSE)
    }
    /// Go through what is in a folder, for as long as `each` says so. The order means nothing,
    /// but it stays the same.
    pub fn list(&self, sizes: bool, mut each: impl FnMut(Entry) -> bool) -> Result<Missing, Trouble> {
        let (mut after, mut missing) = (0, Missing::default());
        loop {
            let listing = self.part(after, sizes)?;
            missing.left_out = missing.left_out.saturating_add(listing.left_out as u64);
            missing.lost = reason(missing.lost, listing.lost);
            after = listing.next;
            if !listing.entries.into_iter().all(&mut each) || after == 0 {
                return Ok(missing);
            }
        }
    }
    /// Open something in this folder.
    pub fn open(&self, name: &str) -> Result<(Place, About), Trouble> {
        let (answer, line) = self.ask(Question::Open(name), 256)?;
        Ok((Place(line.ok_or(NONSENSE)?), About::parse(&answer).ok_or(NONSENSE)?.0))
    }
    /// At most `length` bytes from `offset` on. It can be less, but nothing only at the end.
    pub fn read(&self, offset: u64, length: usize) -> Result<Vec<u8>, Trouble> {
        let length = length.min(ROOM - 1);
        self.ask(Question::Read { offset, length }, length + 1).map(|a| a.0)
    }
    /// Read all of this file, a part at a time, and say which version it is.
    pub fn load(&self, each: impl FnMut(&[u8])) -> Result<u64, Trouble> {
        client::load(|question| self.ask(question, ROOM).map(|a| a.0), each)
    }
    /// Save this text, which has `length` bytes, over the version `base`. `edits` has to change with
    /// every change of the text.
    pub fn save<'a>(&self, base: u64, edits: u64, length: usize, pieces: impl Iterator<Item = &'a [u8]>) -> client::Outcome<Trouble> {
        client::save(|question| self.ask(question, 256).map(|a| a.0), base, edits, length, pieces)
    }
    /// A new file of this name in this folder, and the account of the line. It is empty, and isn't
    /// there before something is saved over its version, which is `NOTHING`.
    pub fn new_file(&self, name: &str) -> Result<(Place, u64), Trouble> {
        self.handed(Question::New(name))
    }
    /// A line to this one name in this folder, good for what `rights` say, and its account.
    pub fn name(&self, name: &str, rights: u8) -> Result<(Place, u64), Trouble> {
        self.handed(Question::Name { rights, name })
    }
    /// Through a line to a name: make a folder that is called that.
    pub fn make_folder(&self) -> client::Outcome<Trouble> {
        self.change(Question::MakeFolder)
    }
    /// Give what has the name another one in the same folder. The line then goes with the new one.
    pub fn rename(&self, to: &str) -> client::Outcome<Trouble> {
        self.change(Question::Rename(to))
    }
    /// Remove what has the name. A folder has to be empty.
    pub fn remove(&self) -> client::Outcome<Trouble> {
        self.change(Question::Remove)
    }
    fn change(&self, what: Question) -> client::Outcome<Trouble> {
        client::change(|question| self.ask(question, 256).map(|a| a.0), what)
    }
    /// Another line to the same, with these rights, and its account.
    pub fn hand(&self, rights: u8) -> Result<(Place, u64), Trouble> {
        self.handed(Question::Hand { rights })
    }
    fn handed(&self, question: Question) -> Result<(Place, u64), Trouble> {
        let (answer, line) = self.ask(question, 256)?;
        Ok((Place(line.ok_or(NONSENSE)?), u64::from_le_bytes(answer.try_into().map_err(|_| NONSENSE)?)))
    }
}

/// Run a file service for apps. `tree` leads to whoever has the files, and only this service
/// uses it. Whoever started us gets a line to the top, and ends accounts. `birth` has to be above
/// that of every desk before this one, and whoever has the files has to be as new as we are.
/// `mark` says how the saves before us ended.
pub fn serve(tree: &Line, birth: u64, mark: Mark) {
    let mut desk = Desk::with_saving(birth, mark);
    let mut buffer = vec![0u8; LONGEST + 256];
    // Without files there is nothing to do here. The next desk gets another line to them.
    let mut reader = |question: &[u8]| match tree.question(question).room(ROOM).send() {
        Ok(answer) => answer.message,
        Err(Error::Closed) => crate::exit(0),
        // It is there, but what it says is more than anybody asked for.
        Err(_) => Answer::problem(Problem::Damaged),
    };
    loop {
        let (number, from, question) = match receive(&mut buffer, 0) {
            Ok(Event::Question { number, from, length, .. }) => (number, from, &buffer[..length]),
            Ok(Event::Dropped(number)) => {
                desk.dropped(number);
                desk.tidy(&mut reader);
                continue;
            }
            Err(_) => return,
        };
        let (reply, no_room) = if number != 0 {
            (desk.ask(&mut reader, number, question), &[Problem::TooMany as u8][..])
        } else if let Some(account) = crate::to_end(question) {
            for number in desk.end(account) {
                let _ = Line::cut(number);
            }
            desk.tidy(&mut reader);
            (Reply::Say(Vec::new()), &[][..])
        } else {
            let (top, state) = tree::parse_beginning(&reader(b"")).unwrap_or((0, State::Unreadable));
            let reply = match state.usable().then(|| desk.top(top)) {
                None => Reply::Say(state.write()),
                Some(Ok(line)) => Reply::Line(state.write(), line),
                Some(Err(_)) => Reply::Say(Vec::new()),
            };
            (reply, &[][..])
        };
        // Whether an answer arrives is up to whoever asked. If it doesn't, nobody holds the
        // line that came with it, and we are told so like for any other.
        let _ = match reply {
            Reply::Say(message) => from.answer(&message),
            Reply::Line(message, number) => match Line::new(number) {
                Ok(line) => from.answer_with(&message, &line),
                Err(_) => {
                    desk.dropped(number);
                    from.answer(no_room)
                }
            },
        };
    }
}

/// Have the files, and answer the desk. `open` finds them, at the first question: that can take
/// long, and until then whoever started us has got a line. Without a tree, there is only the
/// reason.
pub fn serve_tree<T: Tree>(open: impl FnOnce() -> (Option<T>, State)) {
    let mut open = Some(open);
    let mut have = (None, State::Unreadable);
    let mut storing = Storing::default();
    crate::serve(|question| {
        if let Some(open) = open.take() {
            have = open();
        }
        match (&mut have.0, question) {
            (Some(tree), []) => {
                tree.still_there();
                tree::beginning(tree.top(), &have.1)
            }
            (None, []) => tree::beginning(0, &have.1),
            (Some(tree), question) => storing.answer(tree, question),
            (None, _) => Answer::problem(Problem::NotFound),
        }
    });
}
