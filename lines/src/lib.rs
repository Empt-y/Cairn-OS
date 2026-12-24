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
#![cfg_attr(not(test), no_std)]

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
}

/// A row in the table of the lines that lead to a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Free,
    /// Somebody holds a line with this number.
    Held { number: u64 },
    /// Nobody does any more, and the container hasn't been told yet.
    Dropped { number: u64 },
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
    pub wait: Wait,
    /// How many questions from here were taken. It goes on counting when another container
    /// moves in, so that an answer that comes late can't reach the wrong one.
    pub asked: u64,
}
impl Seat {
    pub const EMPTY: Seat = Seat { open: false, wait: Wait::Nothing, asked: 0 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The slot doesn't hold what this takes.
    NotAllowed,
    /// The line was cut, or nobody is there any more.
    Closed,
    /// No slot or no row is free.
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

/// All containers' slots and lines. Each slice has a row for each place.
pub struct Lines<'a> {
    pub seats: &'a mut [Seat],
    pub slots: &'a mut [[Thing; SLOTS]],
    pub entries: &'a mut [[Entry; LINES]],
}

impl Lines<'_> {
    /// What a container holds in a slot.
    pub fn thing(&self, who: usize, slot: usize) -> Thing {
        match self.slots.get(who) {
            Some(row) => match row.get(slot) {
                Some(thing) => *thing,
                None => Thing::Empty,
            },
            None => Thing::Empty,
        }
    }
    fn set(&mut self, who: usize, slot: usize, thing: Thing) {
        if let Some(row) = self.slots.get_mut(who) {
            if let Some(place) = row.get_mut(slot) {
                *place = thing;
            }
        }
    }
    pub fn wait(&self, who: usize) -> Wait {
        match self.seats.get(who) {
            Some(seat) => seat.wait,
            None => Wait::Nothing,
        }
    }
    fn set_wait(&mut self, who: usize, wait: Wait) {
        if let Some(seat) = self.seats.get_mut(who) {
            seat.wait = wait;
        }
    }
    fn is_open(&self, who: usize) -> bool {
        match self.seats.get(who) {
            Some(seat) => seat.open,
            None => false,
        }
    }
    fn entry(&self, who: usize, entry: usize) -> Entry {
        match self.entries.get(who) {
            Some(row) => match row.get(entry) {
                Some(entry) => *entry,
                None => Entry::Free,
            },
            None => Entry::Free,
        }
    }
    fn set_entry(&mut self, who: usize, entry: usize, value: Entry) {
        if let Some(row) = self.entries.get_mut(who) {
            if let Some(place) = row.get_mut(entry) {
                *place = value;
            }
        }
    }

    /// A container moves in. It holds nothing yet.
    pub fn enter(&mut self, who: usize) {
        if let Some(seat) = self.seats.get_mut(who) {
            seat.open = true;
            seat.wait = Wait::Nothing;
        }
    }

    /// The first empty slot.
    pub fn free_slot(&self, who: usize) -> Option<usize> {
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
    /// Put a thing in a container's first empty slot. For what the kernel itself hands out:
    /// what containers pass to each other goes through `ask` and `answer`.
    pub fn put(&mut self, who: usize, thing: Thing) -> Option<usize> {
        let slot = self.free_slot(who)?;
        self.set(who, slot, thing);
        Some(slot)
    }

    /// Does anyone hold this line?
    fn is_held(&self, to: usize, entry: usize) -> bool {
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
    /// Empty a slot. If it held the last copy of a line, the other end will be told.
    pub fn close(&mut self, who: usize, slot: usize) {
        let thing = self.thing(who, slot);
        self.set(who, slot, Thing::Empty);
        if let Thing::Line { to, entry } = thing {
            if let Entry::Held { number } = self.entry(to, entry) {
                if !self.is_held(to, entry) {
                    self.set_entry(to, entry, Entry::Dropped { number });
                }
            }
        }
    }

    /// The row of the line with this number that leads to `who`.
    fn find(&self, who: usize, number: u64) -> Option<usize> {
        let mut entry = 0;
        while entry < LINES {
            match self.entry(who, entry) {
                Entry::Held { number: n } | Entry::Dropped { number: n } if n == number => return Some(entry),
                _ => {}
            }
            entry += 1;
        }
        None
    }
    fn free_entry(&self, who: usize) -> Option<usize> {
        let mut entry = 0;
        while entry < LINES {
            if let Entry::Free = self.entry(who, entry) {
                return Some(entry);
            }
            entry += 1;
        }
        None
    }
    /// A line to `who` itself, with a number of its choosing. Asking again for the same
    /// number gives the same line. Number 0 is its parent's.
    pub fn make(&mut self, who: usize, number: u64) -> Result<usize, Refusal> {
        if number == 0 {
            return Err(Refusal::NotAllowed);
        }
        let found = match self.find(who, number) {
            Some(entry) => Some(entry),
            None => self.free_entry(who),
        };
        let Some(entry) = found else { return Err(Refusal::Full) };
        let Some(slot) = self.put(who, Thing::Line { to: who, entry }) else { return Err(Refusal::Full) };
        self.set_entry(who, entry, Entry::Held { number });
        Ok(slot)
    }
    /// Cut the line with this number, for everyone who holds it. Questions that wait in it
    /// come back; one that was taken already can still be answered.
    pub fn cut(&mut self, who: usize, number: u64) -> Result<(), Refusal> {
        let Some(entry) = self.find(who, number) else { return Err(Refusal::NotAllowed) };
        let mut place = 0;
        while place < PLACES {
            if let Some(row) = self.slots.get_mut(place) {
                cut_in_row(row, who, Some(entry));
            }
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
    /// Tell `who` of a line that nobody holds any more. Its number is free again.
    pub fn dropped(&mut self, who: usize) -> Option<u64> {
        let mut entry = 0;
        while entry < LINES {
            if let Entry::Dropped { number } = self.entry(who, entry) {
                self.set_entry(who, entry, Entry::Free);
                return Some(number);
            }
            entry += 1;
        }
        None
    }

    /// Would `who` wait for itself if it waited for `to`?
    fn makes_circle(&self, who: usize, to: usize) -> bool {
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
    /// Ask through the line in a slot, and lend the line in another. Returns who is asked.
    pub fn ask(&mut self, who: usize, slot: usize, lend: Option<usize>, order: u64) -> Result<usize, Refusal> {
        let (to, entry) = match self.thing(who, slot) {
            Thing::Line { to, entry } => (to, Some(entry)),
            Thing::Child { place } => (place, None),
            Thing::Cut => return Err(Refusal::Closed),
            _ => return Err(Refusal::NotAllowed),
        };
        if let Some(lent) = lend {
            may_travel(self.thing(who, lent))?;
        }
        if !self.is_open(to) {
            return Err(Refusal::Closed);
        }
        if self.makes_circle(who, to) {
            return Err(Refusal::Circle);
        }
        self.set_wait(who, Wait::Asking { to, entry, lend, order });
        Ok(to)
    }
    /// Whose question `who` should take next: the oldest, so that a busy asker can't keep
    /// the others waiting.
    pub fn next(&self, who: usize) -> Option<usize> {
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
    /// `who` takes the question of `asker`, along with the line that was lent.
    pub fn take(&mut self, who: usize, asker: usize) -> Result<Taken, Refusal> {
        let Wait::Asking { to, entry, lend, .. } = self.wait(asker) else { return Err(Refusal::NotWaiting) };
        if to != who {
            return Err(Refusal::NotWaiting);
        }
        let number = match entry {
            None => 0,
            Some(entry) => match self.entry(who, entry) {
                Entry::Held { number } => number,
                _ => return Err(Refusal::Closed),
            },
        };
        let lent = self.pass(asker, lend, who)?;
        let Some(seat) = self.seats.get_mut(asker) else { return Err(Refusal::NotWaiting) };
        seat.asked = seat.asked.wrapping_add(1);
        seat.wait = Wait::Asked { by: who };
        Ok(Taken { number, serial: seat.asked, lent })
    }
    /// Copy a line from a slot of one container to a slot of another.
    fn pass(&mut self, from: usize, slot: Option<usize>, to: usize) -> Result<Option<usize>, Refusal> {
        let Some(slot) = slot else { return Ok(None) };
        let thing = self.thing(from, slot);
        may_travel(thing)?;
        match self.put(to, thing) {
            Some(slot) => Ok(Some(slot)),
            None => Err(Refusal::Full),
        }
    }
    /// Is this the question that `asker` waits for `who` to answer?
    pub fn is_waiting(&self, who: usize, asker: usize, serial: u64) -> bool {
        match self.seats.get(asker) {
            Some(seat) => match seat.wait {
                Wait::Asked { by } => by == who && seat.asked == serial,
                _ => false,
            },
            None => false,
        }
    }
    /// `who` answers, and may lend a line with it. Returns the slot where the asker has it.
    pub fn answer(&mut self, who: usize, asker: usize, serial: u64, lend: Option<usize>) -> Result<Option<usize>, Refusal> {
        if !self.is_waiting(who, asker, serial) {
            return Err(Refusal::NotWaiting);
        }
        let lent = self.pass(who, lend, asker)?;
        self.set_wait(asker, Wait::Nothing);
        Ok(lent)
    }
    /// It gives up, or was told that there will be no answer.
    pub fn stop_waiting(&mut self, who: usize) {
        self.set_wait(who, Wait::Nothing);
    }

    /// A container ends: it lets go of all that it held, every line to it is cut, and nobody
    /// waits for it any more.
    pub fn leave(&mut self, who: usize) {
        let mut slot = 0;
        while slot < SLOTS {
            self.close(who, slot);
            slot += 1;
        }
        let mut place = 0;
        while place < PLACES {
            if let Some(row) = self.slots.get_mut(place) {
                cut_in_row(row, who, None);
            }
            match self.wait(place) {
                Wait::Asking { to, .. } | Wait::Asked { by: to } if to == who => self.set_wait(place, Wait::Closed),
                _ => {}
            }
            place += 1;
        }
        let mut entry = 0;
        while entry < LINES {
            self.set_entry(who, entry, Entry::Free);
            entry += 1;
        }
        if let Some(seat) = self.seats.get_mut(who) {
            seat.open = false;
            seat.wait = Wait::Nothing;
        }
    }
}

/// Only lines can be passed on. Everything else is given when an app starts, so that what
/// an app can do stays what its listing says.
fn may_travel(thing: Thing) -> Result<(), Refusal> {
    match thing {
        Thing::Line { .. } => Ok(()),
        Thing::Cut => Err(Refusal::Closed),
        _ => Err(Refusal::NotAllowed),
    }
}
fn row_holds(row: &[Thing; SLOTS], place: usize, line: usize) -> bool {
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
fn cut_in_row(row: &mut [Thing; SLOTS], place: usize, line: Option<usize>) {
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
