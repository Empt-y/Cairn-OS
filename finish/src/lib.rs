//! Section 5. One Desk and one Storage per disk. They exchange values, never
//! references. The caller serializes events, authenticates owners and grants,
//! supplies unique nonzero births and reports facts about actual bytes,
//! revisions, reservation of physical space and durability. The tables hold
//! metadata only. Never fork or reset the state of a live disk. Stream births
//! must be distinct across disks and increase across service replacements.
//!
//! Decoding checks form only. Authenticate origin separately. Accept Answer
//! and Recovery only on the storage line, Order and Ticket (probe) only on
//! the desk line, Report only from desk. Always pair a Draft from an editor
//! with the owner named by the kernel. Route it to the same disk, including
//! after a restart. A stream number alone cannot establish disk identity.
//!
//! After losing desk, an editor may ask about an older save. Take the owner
//! from the kernel, and file and grant from a present grant that includes
//! reading. Only draft, base, edits and bytes come from the editor. Read and
//! compare no other file, or it learns what is in files it has no right to.
//!
//! Before accept, storage must hold exactly order.save().bytes bytes of
//! order.draft(). If it doesn't, never accept. Answer with probe(ticket),
//! which says that nothing began. After accept the only refusal is NoSpace.
//!
//! A storage that forgets its contents, such as the samples, is another disk
//! after a restart. Start both sides with new() and a fresh, higher birth,
//! cut the old grants, and never call settled for drafts from before.
//!
//! Keep all draft pieces in memory until publish(). If G3 writes them
//! earlier, it needs a separate outstanding mark that settle() cannot clear.
//!
//! Pass one Order from Desk::forward to Storage::accept. A missing answer
//! leaves the gate closed. Carry the ticket to Storage::probe in the same
//! ordered stream. Give only an actual Answer to Desk::receive. If delivery
//! to edit fails, retain the resulting Report for status, without attribution,
//! until edit confirms it, begins again or exits. None from status and Blocked
//! from settled don't mean "not saved". Tell edit what gate() says: Doubt is
//! the doubt row, Recovering is the pending row, and edit asks again later.
//!
//! Desk death ends storage too. Both replacements get the same last_birth,
//! the greatest birth tried for this disk, including interrupted barriers.
//! Only storage may be replaced alone. Preserve the kernel's drive mark.
//! Deliver each driver loss once, and every old end before expect and barrier.
//! A driver can outlive storage. After barrier, driver_lost means the current
//! driver, so repeating an old loss can latch doubt on a healthy disk.
//! On drive doubt call doubt on both sides, including when Storage::end
//! or confirm enters Doubt.
//! Otherwise call Desk::expect and Storage::barrier with the same new birth.
//! Only a completed Storage::recovered can supply proof to Desk::reconnect.
//! G2 and G3 supply the transport, editor, grants and device operations.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod desk;
mod storage;
mod wire;
pub use desk::{Desk, Gate};
pub use storage::{Mark, Stage, Storage};

pub const DRAFTS: usize = 16;
pub const MAX_BYTES: usize = 1024 * 1024;
pub const RESERVED: usize = 4 * MAX_BYTES;
pub const PIECE: usize = 56 * 1024;

/// Protocol errors are local. In particular Busy, Stale and Blocked are
/// never evidence that a Finish did not change anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    Stale,
    Blocked,
    Full,
    Invalid,
    Incomplete,
    WrongPiece,
    NoRight,
    Changed,
    NoSpace,
}

/// Owner and grant are births, not slot numbers. Edits identifies the exact
/// text being sent. It must change on every subsequent edit, including undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub struct Save {
    pub owner: u64,
    pub grant: u64,
    pub file: u64,
    pub base: u64,
    pub edits: u64,
    pub bytes: usize,
}

fn valid(save: Save) -> bool {
    save.owner != 0 && save.grant != 0 && save.file != 0 && save.base != 0 && save.bytes <= MAX_BYTES
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub struct Draft {
    stream: u64,
    number: u64,
}
impl Draft {
    pub fn stream(self) -> u64
        //@ ensures { result ≡ self.stream }
    {
        self.stream
    }
    pub fn number(self) -> u64
        //@ ensures { result ≡ self.number }
    {
        self.number
    }
}

/// Finish serials are in dispatch order. Drafts can finish in a different
/// order from Begin, so a draft number is not a Finish serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub struct Ticket {
    stream: u64,
    serial: u64,
}
impl Ticket {
    pub fn stream(self) -> u64
        //@ ensures { result ≡ self.stream }
    {
        self.stream
    }
    pub fn serial(self) -> u64
        //@ ensures { result ≡ self.serial }
    {
        self.serial
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub struct Order {
    ticket: Ticket,
    draft: Draft,
    save: Save,
}
impl Order {
    pub fn ticket(self) -> Ticket
        //@ ensures { result ≡ self.ticket }
    {
        self.ticket
    }
    pub fn draft(self) -> Draft
        //@ ensures { result ≡ self.draft }
    {
        self.draft
    }
    pub fn save(self) -> Save
        //@ ensures { result ≡ self.save }
    {
        self.save
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub enum Reason {
    NotTaken,
    NeverBegan,
    Changed,
    NoSpace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
enum Evidence {
    Confirmed(u64),
    Refused(Reason),
    Pending,
    Doubt,
    Settled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Hash))]
pub struct Answer {
    ticket: Ticket,
    evidence: Evidence,
}
impl Answer {
    pub fn ticket(self) -> Ticket
        //@ ensures { result ≡ self.ticket }
    {
        self.ticket
    }
}

/// Issued only by storage after the recovery barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recovery {
    old: u64,
    new: u64,
}

/// Verified means the same target, a durable revision, no rollback or later
/// work possible, and a comparison of all bytes against this frozen text.
/// Use Unknown if identity, durability or the drive's state isn't known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Unknown,
    Verified { draft: Draft, file: u64, revision: u64, equal: bool },
    Deleted { draft: Draft, file: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Saved(u64),
    NotSaved(Reason),
    Doubt,
    Pending,
    OnDisk(u64),
    Earlier,
    Changed,
    Deleted,
}

/// A report is for one draft, never for a newer draft or another editor.
/// Deliver it only to the matching live owner. An editor must match the draft
/// too. Unconfirmed status is a snapshot, not permission to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    draft: Draft,
    save: Save,
    evidence: Evidence,
}
impl Report {
    pub fn draft(self) -> Draft
        //@ ensures { result ≡ self.draft }
    {
        self.draft
    }
    pub fn save(self) -> Save
        //@ ensures { result ≡ self.save }
    {
        self.save
    }

    /// Desk knows the work ended but the original answer never reached edit.
    /// Use only after an ordered status or recovery, never after a timeout.
    pub fn without_attribution(self) -> Self
        //@ ensures { (result.draft ≡ self.draft) × (result.save ≡ self.save) × specs.Weaker self.evidence result.evidence }
    {
        let evidence = match self.evidence {
            Evidence::Confirmed(_) | Evidence::Refused(_) => Evidence::Settled,
            other => other,
        };
        Self { draft: self.draft, save: self.save, evidence }
    }

    /// First matching row. Established outcomes survive a later drive fault.
    pub fn row(self, drive_in_doubt: bool, target: Target) -> Row
        //@ ensures { specs.Means result self drive_in_doubt target }
    {
        match self.evidence {
            Evidence::Confirmed(rev) => return Row::Saved(rev),
            Evidence::Refused(reason) => return Row::NotSaved(reason),
            Evidence::Doubt => return Row::Doubt,
            _ => {}
        }
        if drive_in_doubt {
            return Row::Doubt;
        }
        if let Evidence::Pending = self.evidence {
            return Row::Pending;
        }
        match target {
            Target::Verified { draft, file, revision, equal }
                if self.matches(draft, file) && revision != 0 =>
            {
                if equal {
                    return Row::OnDisk(revision);
                }
                if revision == self.save.base {
                    return Row::Earlier;
                }
                Row::Changed
            }
            Target::Deleted { draft, file } if self.matches(draft, file) => Row::Deleted,
            _ => Row::Doubt,
        }
    }

    fn matches(self, draft: Draft, file: u64) -> bool
        //@ ensures { result ≡ true → (file ≡ self.save.file) × (draft ≡ self.draft) }
    {
        file == self.save.file && draft.stream == self.draft.stream && draft.number == self.draft.number
    }

    pub fn dirty(self, edits: u64, drive_in_doubt: bool, target: Target) -> bool
        //@ ensures { result ≡ false → (edits ≡ self.save.edits) × ((n : ℕ) × (specs.Means (types.Row.Saved n) self drive_in_doubt target ⊎ specs.Means (types.Row.OnDisk n) self drive_in_doubt target)) }
    {
        if edits != self.save.edits {
            return true;
        }
        match self.row(drive_in_doubt, target) {
            Row::Saved(_) | Row::OnDisk(_) => false,
            _ => true,
        }
    }
}

/// A failed piece invalidates the whole read. Discard buffered bytes and
/// restart at zero. The caller supplies the length from the initial revision.
pub struct Read {
    revision: u64,
    length: usize,
    got: usize,
    failed: bool,
}
impl Read {
    pub fn new(revision: u64, length: usize) -> Result<Self, Error> {
        if revision == 0 || length > MAX_BYTES {
            return Err(Error::Invalid);
        }
        Ok(Self { revision, length, got: 0, failed: false })
    }

    pub fn piece(&mut self, revision: u64, offset: usize, size: usize) -> Result<(), Error> {
        if self.failed || revision != self.revision {
            self.failed = true;
            return Err(Error::Changed);
        }
        if !fits(self.got, self.length, offset, size) {
            self.failed = true;
            return Err(Error::WrongPiece);
        }
        self.got += size;
        Ok(())
    }

    pub fn complete(&self) -> bool {
        !self.failed && self.got == self.length
    }
}

fn fits(got: usize, length: usize, offset: usize, size: usize) -> bool
    //@ ensures { result ≡ true → (offset ≡ got) × (size ≢ 0) × (size ≤ 57344) × ((got + size) ≤ length) }
{
    offset == got && size != 0 && size <= PIECE && got <= length && size <= length - got
}

#[cfg(test)]
#[path = "../tests/support/check.rs"]
mod check;
