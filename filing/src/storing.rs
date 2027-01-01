//! What whoever has the files does about saving. It is asked by the desk only, with questions that
//! no app can send: the desk takes none of them from a line to a file.
//!
//! The new text is kept in memory until all of it is there, and then `Tree::replace` gets it.
use crate::{messages::{draft_bytes, number, size}, tree, Answer, Problem, Tree};
use alloc::{vec, vec::Vec};
use finish::{Draft, Error, Order, Stage, Storage, Ticket};

/// What the desk asks for. The place of a file's number comes first, as in all its questions.
pub(crate) enum Work<'a> {
    /// The desk begins, with this birth. That happens once.
    Start { birth: u64 },
    /// Which version is there, and is there room for a new one of this length?
    Room { file: u64, length: usize },
    /// Keep room for this draft.
    Hold { draft: Draft, length: usize },
    Piece { draft: Draft, offset: usize, bytes: &'a [u8] },
    Forget { draft: Draft },
    Finish(Order),
    /// What became of it?
    Probe(Ticket),
}
impl<'a> Work<'a> {
    pub fn write(&self) -> Vec<u8> {
        let (first, code, rest) = match self {
            Work::Start { birth } => (*birth, 0x21, Vec::new()),
            Work::Room { file, length } => (*file, 0x22, (*length as u64).to_le_bytes().into()),
            Work::Hold { draft, length } => (*length as u64, 0x23, draft_bytes(*draft).into()),
            Work::Piece { draft, offset, bytes } => (*offset as u64, 0x24, [&draft_bytes(*draft)[..], bytes].concat()),
            Work::Forget { draft } => (0, 0x25, draft_bytes(*draft).into()),
            Work::Finish(order) => {
                let mut out = vec![0; Order::SIZE];
                let _ = order.encode(&mut out); // it has exactly this size
                (0, 0x26, out)
            }
            Work::Probe(ticket) => {
                let mut out = vec![0; Ticket::SIZE];
                let _ = ticket.encode(&mut out);
                (0, 0x27, out)
            }
        };
        [&first.to_le_bytes()[..], &[code], &rest].concat()
    }
    /// None if it is an ordinary question.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let first = number(bytes, 0)?;
        let (code, rest) = bytes.get(8..)?.split_first()?;
        Some(match (code, rest) {
            (0x21, []) => Work::Start { birth: first },
            (0x22, _) if rest.len() == 8 => Work::Room { file: first, length: size(rest, 0)? },
            (0x23, _) => Work::Hold { draft: Draft::decode(rest).ok()?, length: size(bytes, 0)? },
            (0x24, _) => {
                let (draft, bytes_) = rest.split_at_checked(Draft::SIZE)?;
                Work::Piece { draft: Draft::decode(draft).ok()?, offset: size(bytes, 0)?, bytes: bytes_ }
            }
            (0x25, _) => Work::Forget { draft: Draft::decode(rest).ok()? },
            (0x26, _) => Work::Finish(Order::decode(rest).ok()?),
            (0x27, _) => Work::Probe(Ticket::decode(rest).ok()?),
            _ => return None,
        })
    }
}

struct Held { draft: Draft, length: usize, bytes: Vec<u8> }

/// The texts that aren't saved yet, and what became of the last one that was.
#[derive(Default)]
pub struct Storing {
    /// None until the desk begins.
    storage: Option<Storage>,
    held: Vec<Held>,
}
impl Storing {
    /// So many bytes are kept for texts that aren't saved yet.
    pub fn held(&self) -> usize {
        self.held.iter().map(|h| h.length).sum()
    }
    /// Answer the desk, also the questions that have nothing to do with saving.
    pub fn answer(&mut self, tree: &mut impl Tree, question: &[u8]) -> Vec<u8> {
        match Work::parse(question) {
            Some(work) => self.try_to(tree, work).unwrap_or_else(Answer::problem),
            None => tree::answer(tree, question),
        }
    }
    fn try_to(&mut self, tree: &mut impl Tree, work: Work) -> Result<Vec<u8>, Problem> {
        match work {
            Work::Start { birth } => {
                // Another desk doesn't know what this one has under way.
                if self.storage.is_some() {
                    return Err(Problem::Doubt);
                }
                self.storage = Some(Storage::new(birth)?);
            }
            Work::Room { file, length } => {
                let revision = tree.revision(file)?;
                let room = length <= finish::MAX_BYTES && Vec::<u8>::new().try_reserve_exact(length).is_ok();
                return Ok([&[0][..], &revision.to_le_bytes(), &[room as u8]].concat());
            }
            Work::Hold { draft, length } => {
                let mut bytes = Vec::new();
                if length > finish::MAX_BYTES || self.held.len() >= 2 * finish::DRAFTS || bytes.try_reserve_exact(length).is_err() {
                    return Err(Problem::NoRoom);
                }
                self.held.retain(|h| h.draft != draft);
                self.held.push(Held { draft, length, bytes });
            }
            Work::Piece { draft, offset, bytes } => {
                let held = self.held.iter_mut().find(|h| h.draft == draft).ok_or(Problem::BadQuestion)?;
                if held.bytes.len() != offset || bytes.len() > held.length - offset {
                    return Err(Problem::BadQuestion);
                }
                held.bytes.extend_from_slice(bytes);
            }
            Work::Forget { draft } => self.held.retain(|h| h.draft != draft),
            Work::Finish(order) => return self.finish(tree, order),
            Work::Probe(ticket) => return self.probe(ticket),
        }
        Ok(vec![0])
    }

    fn finish(&mut self, tree: &mut impl Tree, order: Order) -> Result<Vec<u8>, Problem> {
        let (ticket, save) = (order.ticket(), order.save());
        let whole = self.held.iter().position(|h| h.draft == order.draft() && h.bytes.len() == save.bytes);
        // Without all of it, or without the file, nothing may begin.
        let (Some(at), Ok(revision)) = (whole, tree.revision(save.file)) else { return self.probe(ticket) };
        let storage = self.storage.as_mut().ok_or(Problem::BadQuestion)?;
        if let Some(answer) = storage.accept(order, revision)? {
            return say(answer);
        }
        let bytes = self.held.swap_remove(at).bytes;
        storage.publish(ticket)?;
        let confirmed = tree.replace(save.file, bytes).ok().and_then(|revision| storage.confirm(ticket, revision).ok());
        match confirmed {
            Some(answer) => say(answer),
            None => {
                storage.doubt();
                Err(Problem::Doubt)
            }
        }
    }
    fn probe(&mut self, ticket: Ticket) -> Result<Vec<u8>, Problem> {
        let storage = self.storage.as_mut().ok_or(Problem::BadQuestion)?;
        match storage.probe(ticket) {
            Ok(answer) => say(answer),
            Err(_) if storage.stage() == Stage::Doubt => Err(Problem::Doubt),
            Err(error) => Err(error.into()),
        }
    }
}
fn say(answer: finish::Answer) -> Result<Vec<u8>, Problem> {
    let mut out = vec![0; 1 + finish::Answer::SIZE];
    answer.encode(&mut out[1..]).map_err(|_: Error| Problem::Doubt)?;
    Ok(out)
}
