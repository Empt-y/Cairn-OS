//! Who holds what, who asks whom, and who gets the answer.
//!
//! This is the kernel's memory of containers' slots and lines, and nothing else: it
//! doesn't know what a message says or where it lies. So it needs no computer to test, and
//! Rattle can prove things about the same source. That is why it is plainer than usual Rust:
//! no traits, no closures, no indexing, and loops that count for themselves.
//!
//! A **line** leads to one container, which gave it a number. Whoever holds the line can
//! ask, and the container is told the number with each question. The answer goes to the one
//! who asked. A parent's `Child` works as a line too, with the number 0.
//!
//! `make` keeps a new line private until it is dedicated to a child or
//! sent with a scoped reply. Only `make_shared` opts into unrestricted
//! copies. A maker's number is unavailable until its drop is read, except
//! that a shared endpoint can be reopened as shared. `ask_for` names the
//! intended child of a selection before the service accepts the work.
//! A queued question closes if its asker gives up a copy of the line it
//! asked through, or loses the particular slot it offered as a loan.
//! Once taken, the question no longer depends on either slot.
//!
//! Reserve before selecting for a new app. A reservation can occupy a place
//! and a family member indefinitely, but cannot run or reserve children.
//! A refused transfer changes nothing. Cancel abandoned launches through
//! `cancel`, including when loading the app fails. Deliver any notices only
//! after the operation returns, and wake everybody whose question is closed.
//! `rattle/README.md` says what of all this is proved, and what isn't.
#![cfg_attr(not(test), no_std)]

#[cfg(test)]
mod limits;

/// How many containers there can be.
pub const PLACES: usize = 64;
/// How many things a container can hold.
pub const SLOTS: usize = 64;
/// How many lines can lead to one container. Each has its own table, so that nobody can use
/// up another's.
pub const LINES: usize = 256;

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    Empty,
    /// It was a line, until the other end cut it or went away. It stays, so that its slot
    /// doesn't come to mean something else behind the holder's back.
    Cut,
    /// Leads to the container at `to`; `entry` is its row in that container's table.
    Line { to: usize, entry: usize },
    /// A container that this one started.
    Child { place: usize },
    Screen,
    /// Typing, and the screen with it.
    Keyboard,
    Clock,
    Launcher,
    Monitor,
    Power,
    Disk { number: usize },
    Usb { number: usize },
}

/// Nonzero birth number. The low six bits name the seat so expiry needs
/// just one lookup. The high 58 never repeat, even on a cancelled launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id(u64);
const NONE: Id = Id(0);
const FAMILY: usize = 16;
const LAST_SERIAL: u64 = u64::MAX >> 8;
impl Id {
    pub fn place(self) -> usize
        //@ ensures { result ≡ specs.place_of self }
    {
        (self.0 % 64) as usize
    }
}

/// All copies refer to the state in the maker's entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Fresh,
    Shared,
    For(Id),
    Pending(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Free,
    Held { number: u64, scope: Scope },
    /// Private to the middle of leave_set. No delivery while these exist.
    Marked { number: u64, scope: Scope },
    Dropped { number: u64, shared: bool },
}

/// What a container waits for, as far as lines go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Nothing,
    /// It has a question for `to`, which hasn't taken it yet. `entry` is None for a parent
    /// that asks its child. A lower `order` was asked earlier.
    Asking { to: usize, entry: Option<usize>, lend: Option<usize>, order: u64 },
    /// `by` took the question, and owes the answer.
    Asked { by: usize },
    /// There will be no answer: the line was cut, or the other container has ended.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// A container lives here.
    pub open: bool,
    id: Id,
    parent: Id,
    family: Id,
    reserved: bool,
    /// Target of a queued selection or scope saved at take. None means
    /// that a surviving answer can no longer carry any authority.
    reply: Option<Scope>,
    pub wait: Wait,
    /// How many questions from here were taken. It goes on counting when another container
    /// moves in, so that an answer that comes late can't reach the wrong one.
    pub asked: u64,
}
impl Seat {
    pub const EMPTY: Seat = Seat { open: false, id: NONE, parent: NONE, family: NONE, reserved: false, reply: None, wait: Wait::Nothing, asked: 0 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Wrong kind, owner or beneficiary, forbidden export, or number
    /// reserved by a private line or a waiting notice.
    NotAllowed,
    /// The line was cut, or nobody is there any more.
    Closed,
    /// No slot, entry, place, family member, birth number or serial left.
    Full,
    /// The one asked is waiting for the asker, so both would wait for ever.
    Circle,
    /// Nobody waits for this answer.
    NotWaiting,
}

/// A question that was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The number of the line that it came through.
    pub number: u64,
    /// Which question of the asker's it is. The answer has to name it.
    pub serial: u64,
    /// Where the line that came with it is now.
    pub lent: Option<usize>,
}

/// All containers' slots and lines, with a row for each place.
pub struct Lines<'a> {
    pub seats: &'a mut [Seat; PLACES],
    pub slots: &'a mut [[Thing; SLOTS]; PLACES],
    pub entries: &'a mut [[Entry; LINES]; PLACES],
}

impl Lines<'_> {
    /// What a container holds in a slot.
    pub fn thing(&self, who: usize, slot: usize) -> Thing
        //@ ensures { result ≡ specs.holds self.now.slots.old who slot }
    {
        match self.slots.get(who) {
            Some(row) => match row.get(slot) {
                Some(thing) => *thing,
                None => Thing::Empty,
            },
            None => Thing::Empty,
        }
    }
    fn set(&mut self, who: usize, slot: usize, thing: Thing)
        //@ ensures slots { specs.SetsSlot self.old.slots.old self.new.slots.old who slot thing }
        //@ ensures there { who < 64 → slot < 64 → specs.holds self.new.slots.old who slot ≡ thing }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
        if let Some(row) = self.slots.get_mut(who) {
            if let Some(place) = row.get_mut(slot) {
                *place = thing;
            }
        }
    }
    pub fn wait(&self, who: usize) -> Wait
        //@ ensures { result ≡ specs.wait_of self.now.seats.old who }
    {
        match self.seats.get(who) {
            Some(seat) => seat.wait,
            None => Wait::Nothing,
        }
    }
    fn set_wait(&mut self, who: usize, wait: Wait)
        //@ ensures seats { specs.SetsWait self.old.seats.old self.new.seats.old who wait }
        //@ ensures there { who < 64 → specs.wait_of self.new.seats.old who ≡ wait }
        //@ ensures forgotten { specs.reply_of self.new.seats.old who ≡ None }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
    {
        if let Some(seat) = self.seats.get_mut(who) {
            seat.wait = wait;
            seat.reply = None;
        }
    }
    fn is_open(&self, who: usize) -> bool
        //@ ensures yes { result ≡ true → specs.IsOpen self.now.seats.old who }
        //@ ensures no { result ≡ false → specs.IsOpen self.now.seats.old who → ⊥ }
    {
        match self.seats.get(who) {
            Some(seat) => seat.open,
            None => false,
        }
    }
    fn entry(&self, who: usize, entry: usize) -> Entry
        //@ ensures { result ≡ specs.row_of self.now.entries.old who entry }
    {
        match self.entries.get(who) {
            Some(row) => match row.get(entry) {
                Some(entry) => *entry,
                None => Entry::Free,
            },
            None => Entry::Free,
        }
    }
    fn set_entry(&mut self, who: usize, entry: usize, value: Entry)
        //@ ensures entries { specs.SetsRow self.old.entries.old self.new.entries.old who entry value }
        //@ ensures there { who < 64 → entry < 256 → specs.row_of self.new.entries.old who entry ≡ value }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
    {
        if let Some(row) = self.entries.get_mut(who) {
            if let Some(place) = row.get_mut(entry) {
                *place = value;
            }
        }
    }

    /// Legacy startup or the shell. New child launches use reserve and start.
    /// Never overwrite an uncollected Child or a reservation.
    pub fn enter(&mut self, who: usize)
        //@ ensures waits { (w : ℕ) → (specs.wait_of self.new.seats.old w ≡ specs.wait_of self.old.seats.old w) × (specs.asked_of self.new.seats.old w ≡ specs.asked_of self.old.seats.old w) }
        //@ ensures replies { (w : ℕ) → specs.reply_of self.new.seats.old w ≡ specs.reply_of self.old.seats.old w }
        //@ ensures lives { specs.KeepsLives self.old.seats.old self.new.seats.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures collected { (to : ℕ) → specs.IsChildOf self.old.seats.old who to → self.new.seats.old ≡ self.old.seats.old }
    {
        if let Ok(id) = self.vacant(who) {
            if let Some(seat) = self.seats.get_mut(who) {
                seat.id = id;
                seat.family = id;
                seat.open = true;
            }
        }
    }

    fn vacant(&self, who: usize) -> Result<Id, Refusal>
        //@ ensures fresh { (id : types.Id) → result ≡ Ok id → specs.IsNew self.now.seats.old who id }
    {
        let Some(seat) = self.seats.get(who) else { return Err(Refusal::Full) };
        if seat.open || seat.reserved || seat.parent.0 != 0 {
            return Err(Refusal::Full);
        }
        let previous = if seat.id.0 == 0 { who as u64 } else { seat.id.0 };
        if previous > u64::MAX - 64 {
            return Err(Refusal::Full);
        }
        Ok(Id(previous + 64))
    }

    pub fn identity(&self, who: usize) -> Option<Id>
        //@ ensures { result ≡ specs.life_of self.now.seats.old who }
    {
        let seat = self.seats.get(who)?;
        if seat.open || seat.reserved { Some(seat.id) } else { None }
    }

    /// Pending needs only the target: its owner is its unique parent.
    /// This depends on reservations ending with their owner, no reparenting,
    /// and no reuse before collection. See the three lifetime tests.
    fn child(&self, parent: usize, target: Id) -> bool
        //@ ensures { result ≡ true → specs.Alive self.now.seats.old target }
        //@ ensures owner { result ≡ true → specs.IsOpen self.now.seats.old parent }
    {
        let Some(p) = self.seats.get(parent) else { return false };
        let Some(c) = self.seats.get(target.place()) else { return false };
        p.open && (c.open || c.reserved) && c.id.0 == target.0 && c.parent.0 == p.id.0
    }

    fn live(&self, scope: Scope) -> bool
        //@ ensures yes { result ≡ true → specs.IsAlive self.now.seats.old scope }
        //@ ensures no { result ≡ false → specs.IsAlive self.now.seats.old scope → ⊥ }
    {
        match scope {
            Scope::For(id) | Scope::Pending(id) => match self.identity(id.place()) {
                Some(now) => now.0 == id.0,
                None => false,
            },
            _ => true,
        }
    }

    /// A held reservation occupies one place and one family member, just
    /// like a running child. The shell's direct children start new families.
    pub fn reserve(&mut self, parent: usize, place: usize) -> Result<Id, Refusal>
        //@ ensures waits { (w : ℕ) → (specs.wait_of self.new.seats.old w ≡ specs.wait_of self.old.seats.old w) × (specs.asked_of self.new.seats.old w ≡ specs.asked_of self.old.seats.old w) }
        //@ ensures replies { (w : ℕ) → specs.reply_of self.new.seats.old w ≡ specs.reply_of self.old.seats.old w }
        //@ ensures lives { specs.KeepsLives self.old.seats.old self.new.seats.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures vacant { (id : types.Id) → result ≡ Ok id → (to : ℕ) → specs.IsChildOf self.old.seats.old place to → ⊥ }
    {
        let Some(p) = self.seats.get(parent) else { return Err(Refusal::Closed) };
        if !p.open { return Err(Refusal::Closed); }
        let owner = p.id;
        let id = self.vacant(place)?;
        let family = if p.parent.0 == 0 { id } else { p.family };
        let mut count = 0;
        let mut i = 0;
        while i < PLACES {
            if let Some(other) = self.seats.get(i) {
                if other.family.0 == family.0 { count += 1; }
            }
            i += 1;
        }
        if count >= FAMILY { return Err(Refusal::Full); }
        let Some(seat) = self.seats.get_mut(place) else { return Err(Refusal::Full) };
        seat.id = id;
        seat.family = family;
        seat.reserved = true;
        seat.parent = owner;
        Ok(id)
    }

    /// Failed startup and explicit cancellation both use the exit transition.
    pub fn cancel(&mut self, parent: usize, id: Id) -> Result<(), Refusal>
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        if !self.child(parent, id) || self.is_open(id.place()) { return Err(Refusal::NotAllowed); }
        self.leave(id.place());
        Ok(())
    }

    /// Start without a grant. On abandoned launches the caller uses cancel
    /// before freeing the reserved place, including on allocation failure.
    pub fn start(&mut self, parent: usize, id: Id) -> Result<usize, Refusal>
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        let (handle, _) = self.activate(parent, id, None)?;
        Ok(handle)
    }

    /// Launch with a grant and the sole Child handle in one step. A refusal
    /// leaves the reservation and the source untouched for retry or cancel.
    pub fn start_with(&mut self, parent: usize, id: Id, slot: usize) -> Result<(usize, usize), Refusal>
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        self.activate(parent, id, Some(slot))
    }

    fn activate(&mut self, parent: usize, id: Id, gift: Option<usize>) -> Result<(usize, usize), Refusal>
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        if !self.child(parent, id) || self.is_open(id.place()) { return Err(Refusal::NotAllowed); }
        let Some(slot) = self.free_slot(parent) else { return Err(Refusal::Full) };
        let out = match gift {
            Some(source) => self.give_child(parent, source, id)?,
            None => 0,
        };
        // child() checked this seat before the transfer. Nothing can fail now.
        if let Some(seat) = self.seats.get_mut(id.place()) {
            seat.reserved = false;
            seat.open = true;
        }
        self.set(parent, slot, Thing::Child { place: id.place() });
        Ok((slot, out))
    }

    /// The first empty slot.
    pub fn free_slot(&self, who: usize) -> Option<usize>
        //@ ensures { (slot : ℕ) → result ≡ Some slot → (who < 64) × (slot < 64) × (specs.holds self.now.slots.old who slot ≡ types.Thing.Empty) }
    {
        let row = self.slots.get(who)?;
        let mut slot = 0;
        while slot < SLOTS {
            if let Some(Thing::Empty) = row.get(slot) {
                return Some(slot);
            }
            slot += 1;
        }
        None
    }
    /// Bootstrap installation. Only explicit shared lines may be copied
    /// without a transfer from a named holder. Legacy launch enters a new
    /// seat before installing Child. A seat cannot acquire a second parent.
    pub fn put(&mut self, who: usize, thing: Thing) -> Option<usize>
        //@ ensures full { result ≡ None → self.new.slots.old ≡ self.old.slots.old }
        //@ ensures one { (slot : ℕ) → result ≡ Some slot → specs.GivesOnly self.old.slots.old self.new.slots.old who thing × (specs.holds self.new.slots.old who slot ≡ thing) }
        //@ ensures waits { (w : ℕ) → (specs.wait_of self.new.seats.old w ≡ specs.wait_of self.old.seats.old w) × (specs.asked_of self.new.seats.old w ≡ specs.asked_of self.old.seats.old w) }
        //@ ensures replies { (w : ℕ) → specs.reply_of self.new.seats.old w ≡ specs.reply_of self.old.seats.old w }
        //@ ensures lives { specs.KeepsLives self.old.seats.old self.new.seats.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        if !self.is_open(who) { return None; }
        let slot = self.free_slot(who)?;
        match thing {
            Thing::Line { to, entry } => match self.entry(to, entry) {
                Entry::Held { scope: Scope::Shared, .. } => {}
                _ => return None,
            },
            Thing::Child { place } => {
                let p = self.seats.get(who)?;
                let owner = p.id;
                let family = if p.parent.0 == 0 { self.identity(place)? } else { p.family };
                // This is only the old launch path, never adoption of a
                // running subtree. A parent or reservation cannot be moved.
                let mut count = 0;
                let mut i = 0;
                while i < PLACES {
                    let other = self.seats.get(i)?;
                    if other.parent.0 != 0 && other.parent.place() == place { return None; }
                    if other.family.0 == family.0 && i != place { count += 1; }
                    i += 1;
                }
                if count >= FAMILY { return None; }
                let child = self.seats.get_mut(place)?;
                if who == place || !child.open || child.parent.0 != 0 { return None; }
                child.parent = owner;
                child.family = family;
            }
            _ => {}
        }
        self.set(who, slot, thing);
        Some(slot)
    }

    /// Does anyone hold this line?
    fn is_held(&self, to: usize, entry: usize) -> bool
        //@ ensures { result ≡ false → specs.NobodyHolds self.now.slots.old to entry }
    {
        let mut who = 0;
        while who < PLACES {
            if let Some(row) = self.slots.get(who) {
                if row_holds(row, to, entry) {
                    return true;
                }
            }
            who += 1;
        }
        false
    }
    /// Empty a slot and record the last drop. A Child handle stays until
    /// its child is over. Collecting it releases the seat for reuse.
    pub fn close(&mut self, who: usize, slot: usize)
        //@ ensures slots { specs.SetsSlot self.old.slots.old self.new.slots.old who slot types.Thing.Empty }
        //@ ensures there { specs.IsLine (specs.holds self.old.slots.old who slot) → specs.holds self.new.slots.old who slot ≡ types.Thing.Empty }
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Closed }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.KeepsLives self.old.seats.old self.new.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        let thing = self.thing(who, slot);
        if let Thing::Child { place } = thing {
            if let Some(child) = self.seats.get_mut(place) {
                if child.open || child.reserved { return; }
                child.parent = NONE;
                child.family = NONE;
            }
        }
        self.release(who, slot);
        if let Thing::Line { to, entry } = thing {
            if let Entry::Held { number, scope } = self.entry(to, entry) {
                if !self.is_held(to, entry) {
                    self.set_entry(to, entry, notice(number, scope));
                }
            }
        }
    }

    // Asking names a maker and entry, not a particular copy. Cancel before
    // the entry can be reused or change scope. Asked already has its reply.
    fn release(&mut self, who: usize, slot: usize)
        //@ ensures slots { specs.SetsSlot self.old.slots.old self.new.slots.old who slot types.Thing.Empty }
        //@ ensures there { specs.holds self.new.slots.old who slot ≡ types.Thing.Empty }
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Closed }
        //@ ensures through { specs.AsksNoMore self.new.seats.old who (specs.holds self.old.slots.old who slot) }
        //@ ensures loan { specs.OffersALine self.new.slots.old self.new.seats.old who }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
        if let Wait::Asking { to, entry: Some(e), .. } = self.wait(who) {
            if let Thing::Line { to: maker, entry } = self.thing(who, slot) {
                if maker == to && entry == e {
                    self.set_wait(who, Wait::Closed);
                }
            }
        }
        self.set(who, slot, Thing::Empty);
        self.check_loan(who);
    }

    // New slots are filled only from Empty. Check after every removal or
    // cut, before another operation can replace the offered line.
    fn check_loan(&mut self, who: usize)
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Closed }
        //@ ensures loan { specs.OffersALine self.new.slots.old self.new.seats.old who }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures back { specs.CallsBack self.old.seats.old self.new.seats.old }
    {
        if let Wait::Asking { lend: Some(slot), .. } = self.wait(who) {
            match self.thing(who, slot) {
                Thing::Line { .. } => {}
                _ => self.set_wait(who, Wait::Closed),
            }
        }
    }

    /// The row of the line with this number that leads to `who`.
    fn find(&self, who: usize, number: u64) -> Option<usize>
        //@ ensures { (e : ℕ) → result ≡ Some e → (e < 256) × specs.Names (specs.row_of self.now.entries.old who e) number }
        //@ ensures none { result ≡ None → (e : ℕ) → specs.Names (specs.row_of self.now.entries.old who e) number → ⊥ }
    {
        let mut entry = 0;
        while entry < LINES {
            match self.entry(who, entry) {
                Entry::Held { number: n, .. } | Entry::Dropped { number: n, .. } if n == number => return Some(entry),
                _ => {}
            }
            entry += 1;
        }
        None
    }
    fn free_entry(&self, who: usize) -> Option<usize>
        //@ ensures { (e : ℕ) → result ≡ Some e → (e < 256) × (specs.row_of self.now.entries.old who e ≡ types.Entry.Free) }
    {
        let mut entry = 0;
        while entry < LINES {
            if let Entry::Free = self.entry(who, entry) {
                return Some(entry);
            }
            entry += 1;
        }
        None
    }
    /// Only a shared line can be made twice, including before its notice
    /// is read. Fresh lines have one source. A private notice reserves the
    /// number until collected, even against make_shared and cut.
    pub fn make(&mut self, who: usize, number: u64) -> Result<usize, Refusal>
        //@ ensures made { (slot : ℕ) → result ≡ Ok slot → (e : ℕ) × (specs.holds self.new.slots.old who slot ≡ specs.line who e) × (specs.row_of self.new.entries.old who e ≡ specs.held number types.Scope.Fresh) × specs.GivesOnly self.old.slots.old self.new.slots.old who (specs.line who e) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.create(who, number, Scope::Fresh)
    }

    pub fn make_shared(&mut self, who: usize, number: u64) -> Result<usize, Refusal>
        //@ ensures made { (slot : ℕ) → result ≡ Ok slot → (e : ℕ) × (specs.holds self.new.slots.old who slot ≡ specs.line who e) × (specs.row_of self.new.entries.old who e ≡ specs.held number types.Scope.Shared) × specs.GivesOnly self.old.slots.old self.new.slots.old who (specs.line who e) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.create(who, number, Scope::Shared)
    }

    fn create(&mut self, who: usize, number: u64, scope: Scope) -> Result<usize, Refusal>
        //@ ensures made { (slot : ℕ) → result ≡ Ok slot → (e : ℕ) × (specs.holds self.new.slots.old who slot ≡ specs.line who e) × (specs.row_of self.new.entries.old who e ≡ specs.held number scope) × specs.GivesOnly self.old.slots.old self.new.slots.old who (specs.line who e) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.IsAlive self.old.seats.old scope → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.IsAlive self.old.seats.old scope → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        if !self.is_open(who) { return Err(Refusal::Closed); }
        if number == 0 { return Err(Refusal::NotAllowed); }
        let entry = match self.find(who, number) {
            Some(entry) => {
                match (scope, self.entry(who, entry)) {
                    (Scope::Shared, Entry::Held { scope: Scope::Shared, .. }) |
                    (Scope::Shared, Entry::Dropped { shared: true, .. }) => {}
                    _ => return Err(Refusal::NotAllowed),
                }
                entry
            }
            None => match self.free_entry(who) {
                Some(free) => free,
                None => return Err(Refusal::Full),
            },
        };
        let Some(slot) = self.free_slot(who) else { return Err(Refusal::Full) };
        self.set_entry(who, entry, Entry::Held { number, scope });
        self.set(who, slot, Thing::Line { to: who, entry });
        Ok(slot)
    }

    fn line(&self, who: usize, slot: usize) -> Result<(usize, usize, u64, Scope), Refusal>
        //@ ensures { (it : ℕ × ℕ × ℕ × types.Scope) → result ≡ Ok it → specs.HasLine self.now.slots.old self.now.entries.old self.now.seats.old who slot it.0 it.1 it.2 it.3 }
    {
        let (to, entry) = match self.thing(who, slot) {
            Thing::Line { to, entry } => (to, entry),
            Thing::Cut => return Err(Refusal::Closed),
            _ => return Err(Refusal::NotAllowed),
        };
        let Entry::Held { number, scope } = self.entry(to, entry) else { return Err(Refusal::Closed) };
        if !self.live(scope) { return Err(Refusal::Closed); }
        Ok((to, entry, number, scope))
    }

    pub fn scope(&self, who: usize, slot: usize) -> Result<Scope, Refusal>
        //@ ensures { (scope : types.Scope) → result ≡ Ok scope → specs.Bound self.now.slots.old self.now.entries.old self.now.seats.old who slot scope }
    {
        let (_, _, _, scope) = self.line(who, slot)?;
        Ok(scope)
    }

    /// An ordinary loan never creates a binding or delegates a pending grant.
    fn loan(&self, from: usize, slot: usize) -> Result<(), Refusal>
        //@ ensures { (it : ⊤) → result ≡ Ok it → (scope : types.Scope) × specs.Bound self.now.slots.old self.now.entries.old self.now.seats.old «from» slot scope × (specs.IsPrivate scope → ⊥) }
    {
        match self.scope(from, slot)? {
            Scope::For(_) | Scope::Shared => Ok(()),
            _ => Err(Refusal::NotAllowed),
        }
    }

    /// A parent either dedicates a fresh line or hands over a grant selected
    /// for this child. Bound and shared loans keep both their original scope
    /// and the source slot. No place numbers from an earlier launch suffice.
    pub fn hand(&mut self, parent: usize, slot: usize, target: Id) -> Result<usize, Refusal>
        //@ ensures given { (out : ℕ) → result ≡ Ok out → (scope : types.Scope) × specs.Bound self.new.slots.old self.new.entries.old self.new.seats.old (specs.place_of target) out scope × (specs.IsPrivate scope → ⊥) × ((scope ≡ types.Scope.For target) ⊎ specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old parent slot scope) }
        //@ ensures moved { (out : ℕ) → result ≡ Ok out → (change : Option types.Scope) × specs.Hands self.old.slots.old self.new.slots.old parent slot (specs.place_of target) out change }
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old parent types.Wait.Closed }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures ready { (out : ℕ) → result ≡ Ok out → specs.IsOpen self.old.seats.old (specs.place_of target) }
    {
        if !self.live(Scope::For(target)) { return Err(Refusal::Closed); }
        if !self.child(parent, target) || !self.is_open(target.place()) { return Err(Refusal::NotAllowed); }
        self.give_child(parent, slot, target)
    }

    fn give_child(&mut self, parent: usize, slot: usize, target: Id) -> Result<usize, Refusal>
        //@ ensures given { specs.Alive self.old.seats.old target → (out : ℕ) → result ≡ Ok out → (scope : types.Scope) × specs.Bound self.new.slots.old self.new.entries.old self.new.seats.old (specs.place_of target) out scope × (specs.IsPrivate scope → ⊥) × ((scope ≡ types.Scope.For target) ⊎ specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old parent slot scope) }
        //@ ensures moved { (out : ℕ) → result ≡ Ok out → (change : Option types.Scope) × specs.Hands self.old.slots.old self.new.slots.old parent slot (specs.place_of target) out change }
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old parent types.Wait.Closed }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { specs.Alive self.old.seats.old target → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Alive self.old.seats.old target → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Alive self.old.seats.old target → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        let (_, _, _, scope) = self.line(parent, slot)?;
        let change = match scope {
            Scope::Pending(id) if id.0 != target.0 => return Err(Refusal::NotAllowed),
            Scope::Pending(_) | Scope::Fresh => Some(Scope::For(target)),
            _ => None,
        };
        self.transfer(parent, slot, target.place(), change)
    }

    /// All checks, including destination capacity, precede either write.
    /// A changed scope always moves the only source. It is never copied.
    fn transfer(&mut self, from: usize, slot: usize, dest: usize, change: Option<Scope>) -> Result<usize, Refusal>
        //@ ensures moved { (out : ℕ) → result ≡ Ok out → specs.Hands self.old.slots.old self.new.slots.old «from» slot dest out change }
        //@ ensures rows { (out : ℕ) → result ≡ Ok out → specs.Rebinds self.old.entries.old self.new.entries.old (specs.holds self.old.slots.old «from» slot) change }
        //@ ensures has { (out : ℕ) → result ≡ Ok out → (was : types.Scope) → specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old «from» slot was → specs.IsAlive self.old.seats.old (specs.or_else change was) → specs.Bound self.new.slots.old self.new.entries.old self.new.seats.old dest out (specs.or_else change was) }
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old «from» types.Wait.Closed }
        //@ ensures stays { change ≡ None → self.new.seats.old ≡ self.old.seats.old }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { (was : types.Scope) → specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old «from» slot was → specs.Fits self.old.seats.old was change → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { (was : types.Scope) → specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old «from» slot was → specs.Fits self.old.seats.old was change → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { (was : types.Scope) → specs.Bound self.old.slots.old self.old.entries.old self.old.seats.old «from» slot was → specs.Fits self.old.seats.old was change → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        let (to, entry, number, _) = self.line(from, slot)?;
        let Some(out) = self.free_slot(dest) else { return Err(Refusal::Full) };
        if let Some(scope) = change {
            self.set_entry(to, entry, Entry::Held { number, scope });
            self.release(from, slot);
        }
        self.set(dest, out, Thing::Line { to, entry });
        Ok(out)
    }

    /// Cut the line with this number, for everyone who holds it. Questions that wait in it
    /// come back; one that was taken already can still be answered.
    pub fn cut(&mut self, who: usize, number: u64) -> Result<(), Refusal>
        //@ ensures only { (it : ⊤) → result ≡ Ok it → (e : ℕ) × specs.Names (specs.row_of self.old.entries.old who e) number × specs.CutsOnly self.old.slots.old self.new.slots.old who e × specs.NobodyHolds self.new.slots.old who e }
        //@ ensures gone { (it : ⊤) → result ≡ Ok it → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → (e : ℕ) → specs.Names (specs.row_of self.new.entries.old who e) number → ⊥ }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
        //@ ensures back { specs.CallsBack self.old.seats.old self.new.seats.old }
    {
        let Some(entry) = self.find(who, number) else { return Err(Refusal::NotAllowed) };
        if let Entry::Dropped { shared: false, .. } = self.entry(who, entry) {
            return Err(Refusal::NotAllowed);
        }
        let mut place = 0;
        while place < PLACES {
            self.cut_at(place, who, Some(entry));
            self.check_loan(place);
            if let Wait::Asking { to, entry: Some(e), .. } = self.wait(place) {
                if to == who && e == entry {
                    self.set_wait(place, Wait::Closed);
                }
            }
            place += 1;
        }
        self.set_entry(who, entry, Entry::Free);
        Ok(())
    }
    /// Cut what the container at `place` has of the lines to `to`: one of them, or all.
    fn cut_at(&mut self, place: usize, to: usize, line: Option<usize>)
        //@ ensures slots { specs.CutsAt self.old.slots.old self.new.slots.old place to line }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
    {
        if let Some(row) = self.slots.get_mut(place) {
            cut_in_row(row, to, line);
        }
    }
    /// Tell `who` of a line that nobody holds any more. Its number is free again.
    pub fn dropped(&mut self, who: usize) -> Option<u64>
        //@ ensures told { (n : ℕ) → result ≡ Some n → (e : ℕ) × specs.IsNotice (specs.row_of self.old.entries.old who e) n × specs.SetsRow self.old.entries.old self.new.entries.old who e types.Entry.Free }
        //@ ensures none { result ≡ None → self.new.entries.old ≡ self.old.entries.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
    {
        let mut entry = 0;
        while entry < LINES {
            if let Entry::Dropped { number, .. } = self.entry(who, entry) {
                self.set_entry(who, entry, Entry::Free);
                return Some(number);
            }
            entry += 1;
        }
        None
    }

    /// Would `who` wait for itself if it waited for `to`?
    fn makes_circle(&self, who: usize, to: usize) -> bool
        //@ ensures { result ≡ false → (n : ℕ) × specs.Avoids self.now.seats.old who n to }
    {
        let (mut at, mut steps) = (to, 0);
        while steps < PLACES {
            if at == who {
                return true;
            }
            match self.wait(at) {
                Wait::Asking { to, .. } | Wait::Asked { by: to } => at = to,
                _ => return false,
            }
            steps += 1;
        }
        true
    }
    /// Direct selection through a Child. The target is the asker's own
    /// running or reserved child. A plain Child question lacks a target.
    pub fn ask_for(&mut self, who: usize, slot: usize, target: Id, order: u64) -> Result<usize, Refusal>
        //@ ensures asks { (to : ℕ) → result ≡ Ok to → specs.NowAsks self.old.slots.old self.new.seats.old who slot None order to × specs.OthersWaitOn self.old.seats.old self.new.seats.old who }
        //@ ensures reply { (to : ℕ) → result ≡ Ok to → (specs.reply_of self.new.seats.old who ≡ Some (types.Scope.Pending target)) × specs.Alive self.new.seats.old target }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        if !self.child(who, target) { return Err(Refusal::NotAllowed); }
        let Thing::Child { .. } = self.thing(who, slot) else { return Err(Refusal::NotAllowed) };
        let to = self.ask(who, slot, None, order)?;
        if let Some(seat) = self.seats.get_mut(who) {
            seat.reply = Some(Scope::Pending(target));
        }
        Ok(to)
    }

    pub fn ask(&mut self, who: usize, slot: usize, lend: Option<usize>, order: u64) -> Result<usize, Refusal>
        //@ ensures asks { (to : ℕ) → result ≡ Ok to → specs.NowAsks self.old.slots.old self.new.seats.old who slot lend order to × specs.OthersWaitOn self.old.seats.old self.new.seats.old who }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
        //@ ensures given { (to : ℕ) → result ≡ Ok to → specs.WasGiven self.old.slots.old self.old.entries.old who slot }
    {
        if !self.is_open(who) { return Err(Refusal::Closed); }
        let (to, entry) = match self.thing(who, slot) {
            Thing::Line { to, entry } => {
                match self.scope(who, slot)? {
                    Scope::Fresh => return Err(Refusal::NotAllowed),
                    Scope::Pending(id) if !self.child(who, id) => return Err(Refusal::NotAllowed),
                    _ => {}
                }
                (to, Some(entry))
            }
            Thing::Child { place } => (place, None),
            Thing::Cut => return Err(Refusal::Closed),
            _ => return Err(Refusal::NotAllowed),
        };
        if let Some(lent) = lend { self.loan(who, lent)?; }
        if !self.is_open(to) { return Err(Refusal::Closed); }
        if self.makes_circle(who, to) { return Err(Refusal::Circle); }
        self.set_wait(who, Wait::Asking { to, entry, lend, order });
        if let Some(seat) = self.seats.get_mut(who) {
            seat.reply = Some(Scope::Shared);
        }
        Ok(to)
    }

    /// Whose question `who` should take next: the oldest, so that a busy asker can't keep
    /// the others waiting.
    pub fn next(&self, who: usize) -> Option<usize>
        //@ ensures oldest { (asker : ℕ) → result ≡ Some asker → (order : ℕ) × specs.Asks self.now.seats.old asker who order × ((w later : ℕ) → specs.Asks self.now.seats.old w who later → order ≤ later) }
        //@ ensures none { result ≡ None → (w order : ℕ) → specs.Asks self.now.seats.old w who order → ⊥ }
    {
        let mut best: Option<(usize, u64)> = None;
        let mut place = 0;
        while place < PLACES {
            if let Wait::Asking { to, order, .. } = self.wait(place) {
                if to == who {
                    match best {
                        Some((_, earliest)) if earliest <= order => {}
                        _ => best = Some((place, order)),
                    }
                }
            }
            place += 1;
        }
        match best {
            Some((place, _)) => Some(place),
            None => None,
        }
    }
    /// Snapshot the question's lifetime independently of the line's later
    /// use. A serial must fit in the high 56 bits of the kernel reply token.
    pub fn take(&mut self, who: usize, asker: usize) -> Result<Taken, Refusal>
        //@ ensures taken { (it : types.Taken) → result ≡ Ok it → specs.WasTaken self.old.slots.old self.new.slots.old self.old.entries.old self.old.seats.old who asker it.number it.lent }
        //@ ensures serial { (it : types.Taken) → result ≡ Ok it → specs.WaitsFor self.new.seats.old asker who it.serial × (it.serial ≡ specs.asked_of self.old.seats.old asker + 1) × specs.OthersWaitOn self.old.seats.old self.new.seats.old asker }
        //@ ensures scope { (it : types.Taken) → result ≡ Ok it → specs.KeepsScope self.old.entries.old self.old.seats.old self.new.seats.old who asker }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        let Wait::Asking { to, entry, lend, .. } = self.wait(asker) else { return Err(Refusal::NotWaiting) };
        if to != who { return Err(Refusal::NotWaiting); }
        let Some(seat) = self.seats.get(asker) else { return Err(Refusal::NotWaiting) };
        if seat.asked >= LAST_SERIAL { return Err(Refusal::Full); }
        let (number, reply) = match entry {
            None => (0, seat.reply),
            Some(entry) => match self.entry(who, entry) {
                Entry::Held { number, scope } => (number, Some(scope)),
                _ => return Err(Refusal::Closed),
            },
        };
        let lent = match lend {
            None => None,
            Some(slot) => {
                self.loan(asker, slot)?;
                Some(self.transfer(asker, slot, who, None)?)
            }
        };
        let Some(seat) = self.seats.get_mut(asker) else { return Err(Refusal::NotWaiting) };
        seat.asked += 1;
        seat.wait = Wait::Asked { by: who };
        seat.reply = reply;
        Ok(Taken { number, serial: seat.asked, lent })
    }

    /// Is this the question that `asker` waits for `who` to answer?
    pub fn is_waiting(&self, who: usize, asker: usize, serial: u64) -> bool
        //@ ensures { result ≡ true → specs.WaitsFor self.now.seats.old asker who serial }
    {
        match self.seats.get(asker) {
            Some(seat) => match seat.wait {
                Wait::Asked { by } => by == who && seat.asked == serial,
                _ => false,
            },
            None => false,
        }
    }
    /// No refusal moves a line or consumes a reply here. At the syscall
    /// boundary the kernel ends a valid wait on error: Full becomes
    /// LimitReached on both sides. The answerer gets NotAllowed for a
    /// mismatch, Closed for expiry, and the asker gets Closed for either.
    /// NotWaiting means a stale answer (NotFound) and wakes nobody.
    pub fn answer(&mut self, who: usize, asker: usize, serial: u64, lend: Option<usize>) -> Result<Option<usize>, Refusal>
        //@ ensures answers { (lent : Option ℕ) → result ≡ Ok lent → specs.WaitsFor self.old.seats.old asker who serial × (specs.wait_of self.new.seats.old asker ≡ types.Wait.Nothing) × specs.HandsAny self.old.slots.old self.new.slots.old who lend asker lent }
        //@ ensures carries { (lent : Option ℕ) → result ≡ Ok lent → specs.Carries self.new.slots.old self.new.entries.old self.new.seats.old (specs.reply_of self.old.seats.old asker) asker lend lent }
        //@ ensures others { (w : ℕ) → w ≢ asker → (specs.asked_of self.new.seats.old w ≡ specs.asked_of self.old.seats.old w) × ((specs.wait_of self.new.seats.old w ≡ specs.wait_of self.old.seats.old w) ⊎ ((w ≡ who) × (specs.wait_of self.new.seats.old w ≡ types.Wait.Closed))) }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
    {
        if !self.is_waiting(who, asker, serial) { return Err(Refusal::NotWaiting); }
        let lent = match lend {
            None => None,
            Some(slot) => {
                let Some(seat) = self.seats.get(asker) else { return Err(Refusal::NotWaiting) };
                let Some(reply) = seat.reply else { return Err(Refusal::Closed) };
                if !self.live(reply) { return Err(Refusal::Closed); }
                let change = match (self.scope(who, slot)?, reply) {
                    (Scope::Shared, _) => None,
                    (Scope::Fresh, Scope::For(_)) => Some(reply),
                    (Scope::Fresh, Scope::Pending(id)) if self.child(asker, id) => Some(reply),
                    (Scope::For(x), Scope::For(y)) if x.0 == y.0 => None,
                    (Scope::Pending(x), Scope::For(y)) if x.0 == y.0 && x.place() == asker && self.child(who, x) => Some(reply),
                    _ => return Err(Refusal::NotAllowed),
                };
                Some(self.transfer(who, slot, asker, change)?)
            }
        };
        self.set_wait(asker, Wait::Nothing);
        Ok(lent)
    }
    /// It gives up, or was told that there will be no answer.
    pub fn stop_waiting(&mut self, who: usize)
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Nothing }
        //@ ensures free { specs.IsFree self.new.seats.old who }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.set_wait(who, Wait::Nothing);
    }

    /// Include reservations, which have no kernel Container yet. Also
    /// close descendants on a single leave. At most PLACES parent links
    /// per seat, independent of the order of places.
    fn family_set(&self, roots: &[bool; PLACES]) -> [bool; PLACES]
        //@ ensures roots { (w : ℕ) → specs.Goes roots.now w → specs.Goes result w }
        //@ ensures only { specs.OnlyUnder roots.now self.now.seats.old result }
        //@ ensures all { specs.AllUnder roots.now self.now.seats.old result }
    {
        let mut gone = *roots;
        let mut i = 0;
        while i < PLACES {
            let mut at = i;
            let mut steps = 0;
            while steps < PLACES {
                let Some(seat) = self.seats.get(at) else { break };
                if seat.parent.0 == 0 { break; }
                at = seat.parent.place();
                if leaves(roots, at) {
                    if let Some(bit) = gone.get_mut(i) { *bit = true; }
                    break;
                }
                steps += 1;
            }
            i += 1;
        }
        gone
    }

    /// The complete set goes away before any notice, answer or reuse. One
    /// scan over disjoint slot rows, then one over all maker entries.
    pub fn leave_set(&mut self, roots: &[bool; PLACES])
        //@ ensures empty { (w s : ℕ) → specs.Goes roots.now w → specs.holds self.new.slots.old w s ≡ types.Thing.Empty }
        //@ ensures free { (w e : ℕ) → specs.Goes roots.now w → specs.row_of self.new.entries.old w e ≡ types.Entry.Free }
        //@ ensures gone { (w : ℕ) → specs.Goes roots.now w → specs.NobodyLeadsTo self.new.slots.old w }
        //@ ensures nobody_waits { (w to : ℕ) → specs.Goes roots.now to → specs.target (specs.wait_of self.new.seats.old w) ≢ Some to }
        //@ ensures gives { specs.GivesNothing self.old.slots.old self.new.slots.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures quiet { (w : ℕ) → specs.Goes roots.now w → specs.wait_of self.new.seats.old w ≡ types.Wait.Nothing }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
        //@ ensures ended { (w : ℕ) → specs.Goes roots.now w → specs.life_of self.new.seats.old w ≡ None }
        //@ ensures only { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.EndsOnly roots.now self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures all { (w n at : ℕ) → n ≤ 64 → specs.IsUnder self.old.seats.old n w at → specs.Goes roots.now at → specs.life_of self.new.seats.old w ≡ None }
    {
        let gone = self.family_set(roots);
        let mut i = 0;
        while i < PLACES {
            if leaves(&gone, i) {
                if let Some(s) = self.seats.get_mut(i) {
                    // Only an outside parent's uncollected Child keeps a seat.
                    if s.reserved || s.parent.0 == 0 || leaves(&gone, s.parent.place()) {
                        s.parent = NONE;
                        s.family = NONE;
                    }
                    s.open = false;
                    s.reserved = false;
                    s.wait = Wait::Nothing;
                    s.reply = None;
                }
            }
            i += 1;
        }
        self.mark_departures(&gone);
        // No delivery or operation assuming Sound until finalization.
        self.restore_survivors(&gone);
        self.finish_entries(&gone);
    }

    /// After this pass departing rows are empty. Every outside entry is
    /// unchanged or marked with its old number and scope by a departing copy.
    fn mark_departures(&mut self, gone: &[bool; PLACES])
        //@ ensures slots { specs.Departs gone.now self.old.slots.old self.new.slots.old }
        //@ ensures rows { specs.Marks self.old.entries.old self.new.entries.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures done { (w s : ℕ) → specs.Goes gone.now w → specs.holds self.new.slots.old w s ≡ types.Thing.Empty }
    {
        let mut who = 0;
        while who < PLACES {
            if leaves(gone, who) {
                let mut slot = 0;
                while slot < SLOTS {
                    if let Thing::Line { to, entry } = self.thing(who, slot) {
                        if let Entry::Held { number, scope } = self.entry(to, entry) {
                            self.set_entry(to, entry, Entry::Marked { number, scope });
                        }
                    }
                    self.set(who, slot, Thing::Empty);
                    slot += 1;
                }
            }
            who += 1;
        }
    }

    /// Requires Sound on entry to leave_set and marking with the same set.
    /// Only a surviving copy of a still-live scope can restore a mark.
    /// Revoked copies are Cut even when held by an unrelated container.
    fn restore_survivors(&mut self, gone: &[bool; PLACES])
        //@ ensures slots { specs.CutsBad gone.now self.old.entries.old self.old.seats.old self.old.slots.old self.new.slots.old }
        //@ ensures rows { specs.Revives self.old.entries.old self.new.entries.old }
        //@ ensures waits { specs.Closes gone.now self.old.seats.old self.new.seats.old }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures live { (w s : ℕ) → (specs.Goes gone.now w → ⊥) → specs.IsLive gone.now self.new.entries.old self.old.seats.old (specs.holds self.new.slots.old w s) }
        //@ ensures quiet { (w : ℕ) → (specs.Goes gone.now w → ⊥) → specs.IsQuiet gone.now self.old.entries.old self.old.seats.old (specs.wait_of self.new.seats.old w) }
        //@ ensures settled { (w : ℕ) → (specs.Goes gone.now w → ⊥) → specs.IsSettled self.new.slots.old self.new.seats.old w }
    {
        let mut who = 0;
        while who < PLACES {
            if !leaves(gone, who) {
                self.expire_wait(who, gone);
                let mut slot = 0;
                while slot < SLOTS {
                    if let Thing::Line { to, entry } = self.thing(who, slot) {
                        match self.entry(to, entry) {
                            Entry::Held { scope, .. } => {
                                if leaves(gone, to) || !self.live(scope) {
                                    self.set(who, slot, Thing::Cut);
                                }
                            }
                            Entry::Marked { number, scope } => {
                                if leaves(gone, to) || !self.live(scope) {
                                    self.set(who, slot, Thing::Cut);
                                } else {
                                    self.set_entry(to, entry, Entry::Held { number, scope });
                                }
                            }
                            _ => self.set(who, slot, Thing::Cut),
                        }
                    }
                    slot += 1;
                }
                self.check_loan(who);
            }
            who += 1;
        }
    }

    fn expire_wait(&mut self, who: usize, gone: &[bool; PLACES])
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Closed }
        //@ ensures replies { specs.KeepsReplies self.old.seats.old self.new.seats.old }
        //@ ensures lives { specs.SameLives self.old.seats.old self.new.seats.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures quiet { specs.IsQuiet gone.now self.old.entries.old self.old.seats.old (specs.wait_of self.new.seats.old who) }
        //@ ensures reply { (scope : types.Scope) → specs.reply_of self.new.seats.old who ≡ Some scope → specs.IsAlive self.new.seats.old scope }
    {
        match self.wait(who) {
            Wait::Asking { to, .. } | Wait::Asked { by: to } if leaves(gone, to) => {
                self.set_wait(who, Wait::Closed);
                return;
            }
            Wait::Asking { to, entry: Some(e), .. } => {
                match self.entry(to, e) {
                    Entry::Held { scope, .. } | Entry::Marked { scope, .. } if self.live(scope) => {}
                    _ => self.set_wait(who, Wait::Closed),
                }
            }
            _ => {}
        }
        let Some(s) = self.seats.get(who) else { return };
        if let Some(scope) = s.reply {
            if !self.live(scope) {
                if let Some(seat) = self.seats.get_mut(who) {
                    // A taken operation may complete, but only with data.
                    seat.reply = None;
                    if let Wait::Asking { .. } = seat.wait { seat.wait = Wait::Closed; }
                }
            }
        }
    }

    /// Restore Sound. A line lost by all holders or expired by lifetime
    /// has exactly one notice, even if the maker's table has no free entry.
    fn finish_entries(&mut self, gone: &[bool; PLACES])
        //@ ensures rows { specs.SettlesAll gone.now self.old.seats.old self.old.entries.old self.new.entries.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
    {
        let mut who = 0;
        while who < PLACES {
            let mut e = 0;
            while e < LINES {
                if leaves(gone, who) {
                    self.set_entry(who, e, Entry::Free);
                } else {
                    match self.entry(who, e) {
                        Entry::Held { scope, .. } if self.live(scope) => {}
                        Entry::Held { number, scope } | Entry::Marked { number, scope } => {
                            self.set_entry(who, e, notice(number, scope));
                        }
                        _ => {}
                    }
                }
                e += 1;
            }
            who += 1;
        }
    }

    pub fn leave(&mut self, who: usize)
        //@ ensures empty { (s : ℕ) → who < 64 → specs.holds self.new.slots.old who s ≡ types.Thing.Empty }
        //@ ensures gone { who < 64 → specs.NobodyLeadsTo self.new.slots.old who }
        //@ ensures nobody_waits { (w : ℕ) → who < 64 → specs.target (specs.wait_of self.new.seats.old w) ≢ Some who }
        //@ ensures gives { specs.GivesNothing self.old.slots.old self.new.slots.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures queued { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.KeepsQuestions self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old self.old.seats.old self.new.seats.old }
        //@ ensures counts { specs.SameCounts self.old.seats.old self.new.seats.old }
        //@ ensures ended { who < 64 → specs.life_of self.new.seats.old who ≡ None }
    {
        let mut gone = [false; PLACES];
        if let Some(bit) = gone.get_mut(who) {
            *bit = true;
            self.leave_set(&gone);
        }
    }
}

fn notice(number: u64, scope: Scope) -> Entry
    //@ ensures { specs.IsNotice result number }
{
    let shared = match scope { Scope::Shared => true, _ => false };
    Entry::Dropped { number, shared }
}

fn leaves(gone: &[bool; PLACES], who: usize) -> bool
    //@ ensures yes { result ≡ true → specs.Goes gone.now who }
    //@ ensures no { result ≡ false → specs.Goes gone.now who → ⊥ }
{
    match gone.get(who) {
        Some(value) => *value,
        None => false,
    }
}

fn row_holds(row: &[Thing; SLOTS], place: usize, line: usize) -> bool
    //@ ensures { result ≡ false → specs.RowLacks row.now place line }
{
    let mut slot = 0;
    while slot < SLOTS {
        if let Some(Thing::Line { to, entry }) = row.get(slot) {
            if *to == place && *entry == line {
                return true;
            }
        }
        slot += 1;
    }
    false
}
/// Cut one line to `place`, or all of them.
fn cut_in_row(row: &mut [Thing; SLOTS], place: usize, line: Option<usize>)
    //@ ensures { specs.RowCuts row.old row.new place line }
    //@ ensures all { (s : ℕ) → specs.IsRid row.new place line s }
{
    let mut slot = 0;
    while slot < SLOTS {
        if let Some(thing) = row.get_mut(slot) {
            if let Thing::Line { to, entry } = *thing {
                let all = match line {
                    Some(line) => line == entry,
                    None => true,
                };
                if to == place && all {
                    *thing = Thing::Cut;
                }
            }
        }
        slot += 1;
    }
}
