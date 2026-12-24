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
        let mut answer = self.0.question(&question.write()).room(room).send()?;
        Answer::split(&answer.message).map_err(Trouble::Problem)?;
        answer.message.remove(0);
        Ok((answer.message, answer.line))
    }
    /// What it is, and for a link, where it leads.
    pub fn about(&self) -> Result<(About, String), Trouble> {
        let (answer, _) = self.ask(Question::About, ROOM)?;
        let (about, target) = About::parse(&answer).ok_or(NONSENSE)?;
        Ok((about, String::from_utf8_lossy(target).into()))
    }
    /// Some of what is in a folder, behind the name `after`.
    pub fn part(&self, after: &str, sizes: bool) -> Result<Listing, Trouble> {
        let (answer, _) = self.ask(Question::List { after, sizes }, ROOM)?;
        Listing::parse(&answer).ok_or(NONSENSE)
    }
    /// Go through what is in a folder, for as long as `each` says so. Says how many it left
    /// out, because their names are too long to be used.
    pub fn list(&self, sizes: bool, mut each: impl FnMut(Entry) -> bool) -> Result<u64, Trouble> {
        let (mut after, mut left_out) = (String::new(), 0);
        loop {
            let listing = self.part(&after, sizes)?;
            left_out += listing.left_out as u64;
            if let Some(last) = listing.entries.last() {
                after.clone_from(&last.name);
            }
            if !listing.entries.into_iter().all(&mut each) || !listing.more {
                return Ok(left_out);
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
    /// Another line to the same, with these rights, and its account.
    pub fn hand(&self, rights: u8) -> Result<(Place, u64), Trouble> {
        let (answer, line) = self.ask(Question::Hand { rights }, 256)?;
        Ok((Place(line.ok_or(NONSENSE)?), u64::from_le_bytes(answer.try_into().map_err(|_| NONSENSE)?)))
    }
}

/// Run a file service. Whoever started us gets a line to the top, and ends accounts.
/// Without a tree, it only says why there is none.
pub fn serve<T: Tree>(mut tree: Option<T>, state: State) {
    let mut desk = Desk::new();
    let mut buffer = vec![0u8; LONGEST + 256];
    // Never used twice, so that nothing old can be taken for something new.
    let mut last = 0;
    loop {
        let (number, from, question) = match receive(&mut buffer, 0) {
            Ok(Event::Question { number, from, length, .. }) => (number, from, &buffer[..length]),
            Ok(Event::Dropped(number)) => {
                desk.dropped(number);
                continue;
            }
            Err(_) => return,
        };
        // Whether an answer arrives is up to whoever asked. If it doesn't, nobody holds the
        // line that came with it, and we are told so like for any other.
        let mut answer_with = |desk: &mut Desk, message: &[u8], row| {
            last += 1;
            match Line::new(last) {
                Ok(line) => {
                    desk.add(last, row);
                    let _ = from.answer_with(message, &line);
                }
                Err(_) => {
                    let _ = from.answer(if number == 0 { b"" } else { &[Problem::TooMany as u8] });
                }
            }
        };
        let Some(tree) = &mut tree else {
            let _ = from.answer(&state.write());
            continue;
        };
        if let (0, Some(account)) = (number, crate::to_end(question)) {
            for number in desk.end(account) {
                let _ = Line::cut(number);
            }
            let _ = from.answer(b"");
            continue;
        }
        if number == 0 {
            tree.still_there();
            let top = desk.top(tree);
            answer_with(&mut desk, &state.write(), top);
            continue;
        }
        match desk.ask(tree, number, question) {
            Reply::Say(message) => {
                let _ = from.answer(&message);
            }
            Reply::Line(message, row) => answer_with(&mut desk, &message, row),
        }
    }
}
