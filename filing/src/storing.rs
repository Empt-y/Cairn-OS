//! What whoever has the files does about saving. It is asked by the desk only, with questions that
//! no app can send: the desk takes none of them from a line to a file.
//!
//! The new text is kept in memory until all of it is there, and then the `Tree` gets it. Nothing
//! is written before the barrier of `finish`, unless nothing here lasts anyway.
use crate::{messages::{draft_bytes, number, size}, saving::{Target, NEW}, tree, Answer, Kind, Problem, Tree, NOTHING};
use alloc::{string::String, vec, vec::Vec};
use finish::{Draft, Error, Mark, Order, Recovery, Stage, Storage, Ticket};

/// What the desk asks for. The place of a file's number comes first, as in all its questions.
pub(crate) enum Work<'a> {
    /// The desk begins, with this birth and what is known about earlier saves. That happens once.
    Start { birth: u64, mark: Mark },
    /// Which version is there, and is there room for a new one of this length?
    Room { target: Target, length: usize },
    /// Is this name free in this folder?
    Vacant { folder: u64, name: &'a str },
    /// Keep room for this draft, and what it is for.
    Hold { draft: Draft, length: usize, target: Target },
    Piece { draft: Draft, offset: usize, bytes: &'a [u8] },
    Forget { draft: Draft },
    Finish(Order),
    /// What became of it?
    Probe(Ticket),
}

/// Whoever has the files ends with this if the drive is gone and something that was written isn't safe.
pub const UNSAVED: u32 = 2;
/// The question, for whoever started the service that has the files, whether it has written
/// something that isn't safe yet. Whoever asks keeps the answer for when the service is gone.
pub const MARK: &[u8] = &[0, 0, 0, 0, 0, 0, 0, 0, 0x28];
/// What the answer to `MARK` says. None if nothing was to be written, so what was known stays.
pub fn mark_of(answer: &[u8]) -> Option<Mark> {
    match answer {
        [0, code] => mark_from_code(*code),
        _ => None,
    }
}
pub fn mark_code(mark: Mark) -> u8 {
    match mark {
        Mark::Clean => 0,
        Mark::Outstanding => 1,
        Mark::Doubt => 2,
    }
}
pub fn mark_from_code(code: u8) -> Option<Mark> {
    [Mark::Clean, Mark::Outstanding, Mark::Doubt].into_iter().find(|m| mark_code(*m) == code)
}

impl<'a> Work<'a> {
    pub fn write(&self) -> Vec<u8> {
        let (first, code, rest) = match self {
            Work::Start { birth, mark } => (*birth, 0x21, vec![mark_code(*mark)]),
            Work::Room { target, length } => (*length as u64, 0x22, target.write()),
            Work::Hold { draft, length, target } => (*length as u64, 0x23, [&draft_bytes(*draft)[..], &target.write()].concat()),
            Work::Vacant { folder, name } => (*folder, 0x2B, name.as_bytes().into()),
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
            (0x21, [mark]) => Work::Start { birth: first, mark: mark_from_code(*mark)? },
            (0x22, _) => Work::Room { target: Target::parse(rest)?, length: size(bytes, 0)? },
            (0x23, _) => {
                let (draft, target) = rest.split_at_checked(Draft::SIZE)?;
                Work::Hold { draft: Draft::decode(draft).ok()?, length: size(bytes, 0)?, target: Target::parse(target)? }
            }
            (0x2B, _) => Work::Vacant { folder: first, name: text(rest)? },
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

fn text(bytes: &[u8]) -> Option<&str> {
    core::str::from_utf8(bytes).ok()
}

impl Target {
    /// What it is, the file or folder, the number of what has the name, the length of the name, and then
    /// the name and the new one.
    fn write(&self) -> Vec<u8> {
        let (code, place, id, name, to) = match self {
            Target::File(file) => (0, file, 0, "", ""),
            Target::New { folder, name } => (1, folder, 0, name.as_str(), ""),
            Target::Folder { folder, name } => (2, folder, 0, name.as_str(), ""),
            Target::Rename { folder, name, id, to } => (3, folder, *id, name.as_str(), to.as_str()),
            Target::Remove { folder, name, id } => (4, folder, *id, name.as_str(), ""),
        };
        [&[code][..], &place.to_le_bytes(), &id.to_le_bytes(), &(name.len() as u64).to_le_bytes(), name.as_bytes(), to.as_bytes()].concat()
    }
    fn parse(bytes: &[u8]) -> Option<Target> {
        let (code, rest) = bytes.split_first()?;
        let (folder, id, length) = (number(rest, 0)?, number(rest, 8)?, size(rest, 16)?);
        let (name, to) = rest.get(24..)?.split_at_checked(length)?;
        let (name, to) = (String::from(text(name)?), String::from(text(to)?));
        Some(match code {
            0 => Target::File(folder),
            1 => Target::New { folder, name },
            2 => Target::Folder { folder, name },
            3 => Target::Rename { folder, name, id, to },
            4 => Target::Remove { folder, name, id },
            _ => return None,
        })
    }
    /// What `finish` calls it.
    fn file(&self) -> u64 {
        if let Target::File(file) = self { *file } else { NEW }
    }
    /// The version of a file. For all others `NOTHING`, if the folder still is as it has to be, or
    /// `TAKEN`. The error is for what can't be done at all.
    fn version(&self, tree: &mut impl Tree) -> Result<u64, Problem> {
        let is_free = match self {
            Target::File(file) => return tree.revision(*file),
            Target::New { folder, name } | Target::Folder { folder, name } => tree.vacant(*folder, name)?,
            Target::Rename { folder, name, id, to } => {
                is_still(tree, *folder, name, *id)?;
                tree.vacant(*folder, to)?
            }
            Target::Remove { folder, name, id } => {
                is_still(tree, *folder, name, *id)?;
                if tree.about(*id)?.kind == Kind::Folder {
                    let mut is_empty = true;
                    tree.list(*id, 0, &mut |_, _| {
                        is_empty = false;
                        false
                    })?;
                    if !is_empty {
                        return Err(Problem::NotEmpty);
                    }
                }
                true
            }
        };
        Ok(if is_free { NOTHING } else { TAKEN })
    }
}
/// Nothing else may have got this name since somebody named it.
fn is_still(tree: &mut impl Tree, folder: u64, name: &str, id: u64) -> Result<(), Problem> {
    // This one also says so if nothing can be changed here.
    if tree.vacant(folder, name)? {
        return Err(Problem::NotFound);
    }
    if tree.find(folder, name)? != id {
        return Err(Problem::Changed);
    }
    Ok(())
}

struct Held { draft: Draft, length: usize, bytes: Vec<u8>, target: Target }
/// As the version of something new: something has its name.
const TAKEN: u64 = 1;
/// The version of a folder after a change of names. `finish` needs one that isn't `NOTHING`, and nobody
/// else looks at it.
const DONE: u64 = 1;

/// The texts that aren't saved yet, and what became of the last one that was.
#[derive(Default)]
pub struct Storing {
    /// None until the desk begins.
    storage: Option<Storage>,
    held: Vec<Held>,
    /// The number of what was made last, and by which save.
    made: Option<(Ticket, u64)>,
}
impl Storing {
    /// So many bytes are kept for texts that aren't saved yet.
    pub fn held(&self) -> usize {
        self.held.iter().map(|h| h.length).sum()
    }
    /// Answer the desk, also the questions that have nothing to do with saving.
    pub fn answer(&mut self, tree: &mut impl Tree, question: &[u8]) -> Vec<u8> {
        if question == MARK {
            return vec![0, self.mark().map_or(u8::MAX, mark_code)];
        }
        match Work::parse(question) {
            Some(work) => self.try_to(tree, work).unwrap_or_else(Answer::problem),
            None => tree::answer(tree, question),
        }
    }
    fn mark(&self) -> Option<Mark> {
        let storage = self.storage.as_ref()?;
        Some(match (storage.stage(), storage.outstanding()) {
            (Stage::Doubt, _) => Mark::Doubt,
            (_, true) => Mark::Outstanding,
            _ => Mark::Clean,
        })
    }
    /// The disk couldn't be written. Nothing is saved after that.
    fn doubt(&mut self) -> Problem {
        if let Some(storage) = &mut self.storage {
            storage.doubt();
        }
        Problem::Doubt
    }
    /// `finish` asks for the barrier after every service before this one. Nobody knows here
    /// whether there was one, so it comes always.
    fn start(&mut self, tree: &mut impl Tree, birth: u64, mark: Mark) -> Result<Option<Recovery>, Problem> {
        // Another desk doesn't know what this one has under way.
        if self.storage.is_some() {
            return Err(Problem::Doubt);
        }
        if !tree.lasts()? {
            self.storage = Some(Storage::new(birth)?);
            return Ok(None);
        }
        let storage = self.storage.insert(Storage::replacement(birth.saturating_sub(1), mark)?);
        storage.barrier(birth)?;
        match tree.recover() {
            Ok(()) => Ok(Some(storage.recovered(birth)?)),
            Err(Problem::Doubt) => Err(self.doubt()),
            // The barrier isn't passed, so this one saves nothing. The next one may.
            Err(problem) => Err(problem),
        }
    }
    fn try_to(&mut self, tree: &mut impl Tree, work: Work) -> Result<Vec<u8>, Problem> {
        match work {
            Work::Start { birth, mark } => {
                let Some(recovery) = self.start(tree, birth, mark)? else { return Ok(vec![0]) };
                let mut out = vec![0; 1 + Recovery::SIZE];
                recovery.encode(&mut out[1..])?;
                return Ok(out);
            }
            Work::Room { target, length } => {
                // Making room can mean writing, so the barrier comes first.
                if self.storage.as_ref().is_none_or(|s| s.stage() != Stage::Ready) {
                    return Err(Problem::Doubt);
                }
                let revision = target.version(tree)?;
                // Nothing is done for what can't be saved anyway.
                if revision == TAKEN && target.file() == NEW {
                    return Err(Problem::Exists);
                }
                let mut room = length <= finish::MAX_BYTES && Vec::<u8>::new().try_reserve_exact(length).is_ok();
                if room {
                    let answer = match target {
                        Target::File(file) => tree.room(file, length),
                        Target::New { folder, .. } | Target::Folder { folder, .. } => tree.room_for_new(folder, length),
                        // These need next to nothing, and a full disk is where people have to delete.
                        Target::Rename { folder, .. } | Target::Remove { folder, .. } => tree.room_for_new(folder, 0).map(|_| true),
                    };
                    room = answer.map_err(|problem| if problem == Problem::Doubt { self.doubt() } else { problem })?;
                }
                return Ok([&[0][..], &revision.to_le_bytes(), &[room as u8]].concat());
            }
            Work::Vacant { folder, name } => return Ok(vec![0, tree.vacant(folder, name)? as u8]),
            Work::Hold { draft, length, target } => {
                let mut bytes = Vec::new();
                if length > finish::MAX_BYTES || self.held.len() >= 2 * finish::DRAFTS || bytes.try_reserve_exact(length).is_err() {
                    return Err(Problem::NoRoom);
                }
                self.held.retain(|h| h.draft != draft);
                self.held.push(Held { draft, length, bytes, target });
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
        let Some(at) = whole.filter(|at| self.held[*at].target.file() == save.file) else { return self.probe(ticket) };
        let Ok(revision) = self.held[at].target.version(tree) else { return self.probe(ticket) };
        let storage = self.storage.as_mut().ok_or(Problem::BadQuestion)?;
        if let Some(answer) = storage.accept(order, revision)? {
            return say(answer, 0);
        }
        let Held { bytes, target, .. } = self.held.swap_remove(at);
        // The number of the file or folder, if there is one to tell.
        let prepared = match &target {
            Target::File(file) => tree.prepare(*file, bytes).map(|()| *file),
            Target::New { folder, name } => tree.prepare_new(*folder, name, bytes),
            Target::Folder { folder, name } => tree.prepare_folder(*folder, name),
            Target::Rename { folder, name, to, .. } => tree.prepare_rename(*folder, name, to).map(|()| 0),
            Target::Remove { folder, name, .. } => tree.prepare_remove(*folder, name).map(|()| 0),
        };
        let file = match prepared {
            Ok(file) => file,
            Err(Problem::Doubt) => return Err(self.doubt()),
            // All is as it was, and the only reason that there is for that is the room.
            Err(_) => return say(storage.refuse(ticket)?, 0),
        };
        storage.publish(ticket)?;
        let published = match target {
            Target::File(_) | Target::New { .. } => tree.publish(file),
            _ => tree.publish_names().map(|()| DONE),
        };
        match published.ok().and_then(|revision| storage.confirm(ticket, revision).ok()) {
            Some(answer) => {
                let made = if save.file == NEW { file } else { 0 };
                self.made = Some((ticket, made));
                say(answer, made)
            }
            None => {
                storage.doubt();
                Err(Problem::Doubt)
            }
        }
    }
    fn probe(&mut self, ticket: Ticket) -> Result<Vec<u8>, Problem> {
        let storage = self.storage.as_mut().ok_or(Problem::BadQuestion)?;
        match storage.probe(ticket) {
            Ok(answer) => say(answer, self.made.filter(|made| made.0 == ticket).map_or(0, |made| made.1)),
            Err(_) if storage.stage() == Stage::Doubt => Err(Problem::Doubt),
            Err(error) => Err(error.into()),
        }
    }
}
/// `made` is the number of the file or folder, if one was made.
fn say(answer: finish::Answer, made: u64) -> Result<Vec<u8>, Problem> {
    let mut out = vec![0; 1 + finish::Answer::SIZE];
    answer.encode(&mut out[1..]).map_err(|_: Error| Problem::Doubt)?;
    out.extend(made.to_le_bytes());
    Ok(out)
}
