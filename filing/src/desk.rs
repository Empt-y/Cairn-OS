//! The rules of a file service.
use crate::{messages::LONGEST, rights, About, Answer, Entry, Kind, Listing, Problem, Question, Tree, MOST_ENTRIES, ROOM};
use alloc::{collections::BTreeMap, vec, vec::Vec};

/// How many lines an account may have at once. With many apps it is less: an account that has
/// more than is left of `FOR_APPS` gets no more.
pub const PER_ACCOUNT: usize = 40;
pub const FOR_APPS: usize = 160;
/// How many there may be in all before you can't start another app with a file. The kernel
/// allows a service 256, and the shell needs some of them for finding what you name.
pub const IN_ALL: usize = 210;
/// The account of whoever started the service.
const FIRST: u64 = 0;

/// Where a line leads, and what its holder may do there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    id: u64,
    kind: Kind,
    rights: u8,
    /// Whoever has a line can open more, and pass them on. All of them are in one account, so
    /// that there is a limit to them, and that they can be taken back together.
    account: u64,
}
/// What to do about a question.
#[derive(PartialEq, Eq, Debug)]
pub enum Reply {
    /// Answer with this.
    Say(Vec<u8>),
    /// Make a line, call `add` with its number, and answer with this and the line.
    Line(Vec<u8>, Row),
}

/// Knows where each line leads.
pub struct Desk { rows: BTreeMap<u64, Row>, next_account: u64 }

impl Default for Desk {
    fn default() -> Self {
        Desk::new()
    }
}
impl Desk {
    pub fn new() -> Desk {
        Desk { rows: BTreeMap::new(), next_account: FIRST + 1 }
    }
    /// For whoever started the service: a line to everything.
    pub fn top(&self, tree: &impl Tree) -> Row {
        Row { id: tree.top(), kind: Kind::Folder, rights: rights::ALL, account: FIRST }
    }
    /// A line was made. Its number must be new.
    pub fn add(&mut self, number: u64, row: Row) {
        self.rows.insert(number, row);
    }
    /// Nobody holds this line any more.
    pub fn dropped(&mut self, number: u64) {
        self.rows.remove(&number);
    }
    /// How many lines there are.
    pub fn open(&self) -> usize {
        self.rows.len()
    }

    /// Take back everything in an account: whoever started the service says that an app has
    /// ended. These are the lines to cut, which the desk has forgotten.
    pub fn end(&mut self, account: u64) -> Vec<u64> {
        if account == FIRST {
            return Vec::new();
        }
        let gone: Vec<u64> = self.rows.iter().filter(|(_, r)| r.account == account).map(|(number, _)| *number).collect();
        gone.iter().for_each(|number| self.dropped(*number));
        gone
    }

    /// Is there room for one more?
    fn room(&self, account: u64) -> Result<(), Problem> {
        let count = |which: &dyn Fn(u64) -> bool| self.rows.values().filter(|r| which(r.account)).count();
        let (own, apps) = (count(&|a| a == account), count(&|a| a != FIRST));
        // However many files apps have open, there is room for the one that you name next.
        let full = own >= PER_ACCOUNT || account != FIRST && if own == 0 { apps >= IN_ALL } else { apps + own >= FOR_APPS };
        if full { Err(Problem::TooMany) } else { Ok(()) }
    }

    /// What to do about a question that came through the line with this number.
    pub fn ask(&mut self, tree: &mut impl Tree, number: u64, question: &[u8]) -> Reply {
        tree.begin();
        self.try_to(tree, number, question).unwrap_or_else(|problem| Reply::Say(Answer::problem(problem)))
    }
    fn try_to(&mut self, tree: &mut impl Tree, number: u64, question: &[u8]) -> Result<Reply, Problem> {
        let row = *self.rows.get(&number).ok_or(Problem::NotAllowed)?;
        let may = |right: u8| if row.rights & right == right { Ok(()) } else { Err(Problem::NotAllowed) };
        let folder = || if row.kind == Kind::Folder { Ok(()) } else { Err(Problem::NotAFolder) };
        let mut out = vec![0];
        Ok(match Question::parse(question).ok_or(Problem::BadQuestion)? {
            Question::About => {
                tree.about(row.id)?.write(&mut out);
                if row.kind == Kind::Link {
                    out.extend(tree.target(row.id)?.bytes().take(ROOM / 2));
                }
                Reply::Say(out)
            }
            Question::List { after, sizes } => {
                may(rights::LIST)?;
                folder()?;
                list(tree, row.id, after, sizes)?.write(&mut out);
                Reply::Say(out)
            }
            Question::Open(name) => {
                may(rights::OPEN)?;
                folder()?;
                // Nothing has such a name, whatever the disk says.
                if matches!(name, "" | "." | "..") || name.contains(['/', '\0']) {
                    return Err(Problem::NotFound);
                }
                self.room(row.account)?;
                let id = tree.find(row.id, name)?;
                let about = tree.about(id)?;
                about.write(&mut out);
                Reply::Line(out, Row { id, kind: about.kind, ..row })
            }
            Question::Read { offset, length } => {
                may(rights::READ)?;
                if row.kind != Kind::File {
                    return Err(Problem::NotAFile);
                }
                let length = length.min(ROOM - 1);
                out.resize(1 + length, 0);
                let got = tree.read(row.id, offset, &mut out[1..])?;
                out.truncate(1 + got.min(length));
                Reply::Say(out)
            }
            Question::Hand { rights } => {
                if rights & !row.rights != 0 {
                    return Err(Problem::NotAllowed);
                }
                let account = if row.account == FIRST { self.next_account } else { row.account };
                self.room(account)?;
                self.next_account += (row.account == FIRST) as u64;
                out.extend(account.to_le_bytes());
                Reply::Line(out, Row { rights, account, ..row })
            }
        })
    }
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
