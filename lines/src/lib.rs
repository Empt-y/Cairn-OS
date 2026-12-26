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
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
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

    /// A container moves in. It holds nothing yet.
    pub fn enter(&mut self, who: usize)
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Nothing }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.set_open(who, true);
    }
    fn set_open(&mut self, who: usize, open: bool)
        //@ ensures waits { specs.SetsWait self.old.seats.old self.new.seats.old who types.Wait.Nothing }
        //@ ensures there { who < 64 → specs.wait_of self.new.seats.old who ≡ types.Wait.Nothing }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
        if let Some(seat) = self.seats.get_mut(who) {
            seat.open = open;
            seat.wait = Wait::Nothing;
        }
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
    /// Put a thing in a container's first empty slot. For what the kernel itself hands out:
    /// what containers pass to each other goes through `ask` and `answer`.
    pub fn put(&mut self, who: usize, thing: Thing) -> Option<usize>
        //@ ensures sound { specs.IsReal self.old.entries.old thing → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
        //@ ensures full { result ≡ None → self.new.slots.old ≡ self.old.slots.old }
        //@ ensures one { (slot : ℕ) → result ≡ Some slot → specs.GivesOnly self.old.slots.old self.new.slots.old who thing × (specs.holds self.new.slots.old who slot ≡ thing) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
        let slot = self.free_slot(who)?;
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
    /// Empty a slot. If it held the last copy of a line, the other end will be told.
    pub fn close(&mut self, who: usize, slot: usize)
        //@ requires { specs.IsFree self.old.seats.old who }
        //@ ensures slots { specs.SetsSlot self.old.slots.old self.new.slots.old who slot types.Thing.Empty }
        //@ ensures there { specs.holds self.new.slots.old who slot ≡ types.Thing.Empty }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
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
    fn find(&self, who: usize, number: u64) -> Option<usize>
        //@ ensures { (e : ℕ) → result ≡ Some e → (e < 256) × specs.Names (specs.row_of self.now.entries.old who e) number }
        //@ ensures none { result ≡ None → (e : ℕ) → specs.Names (specs.row_of self.now.entries.old who e) number → ⊥ }
    {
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
    /// A line to `who` itself, with a number of its choosing. Asking again for the same
    /// number gives the same line. Number 0 is its parent's.
    pub fn make(&mut self, who: usize, number: u64) -> Result<usize, Refusal>
        //@ ensures made { (slot : ℕ) → result ≡ Ok slot → (e : ℕ) × (specs.holds self.new.slots.old who slot ≡ specs.line who e) × (specs.row_of self.new.entries.old who e ≡ types.Entry.Held number) × specs.GivesOnly self.old.slots.old self.new.slots.old who (specs.line who e) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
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
    pub fn cut(&mut self, who: usize, number: u64) -> Result<(), Refusal>
        //@ ensures only { (it : ⊤) → result ≡ Ok it → (e : ℕ) × specs.Names (specs.row_of self.old.entries.old who e) number × specs.CutsOnly self.old.slots.old self.new.slots.old who e × specs.NobodyHolds self.new.slots.old who e }
        //@ ensures gone { (it : ⊤) → result ≡ Ok it → specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → (e : ℕ) → specs.Names (specs.row_of self.new.entries.old who e) number → ⊥ }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        let Some(entry) = self.find(who, number) else { return Err(Refusal::NotAllowed) };
        let mut place = 0;
        while place < PLACES {
            self.cut_at(place, who, Some(entry));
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
        //@ ensures told { (n : ℕ) → result ≡ Some n → (e : ℕ) × (specs.row_of self.old.entries.old who e ≡ types.Entry.Dropped n) × specs.SetsRow self.old.entries.old self.new.entries.old who e types.Entry.Free }
        //@ ensures none { result ≡ None → self.new.entries.old ≡ self.old.entries.old }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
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
    /// Ask through the line in a slot, and lend the line in another. Returns who is asked.
    pub fn ask(&mut self, who: usize, slot: usize, lend: Option<usize>, order: u64) -> Result<usize, Refusal>
        //@ ensures asks { (to : ℕ) → result ≡ Ok to → specs.NowAsks self.old.slots.old self.new.seats.old who slot lend order to × specs.OthersWaitOn self.old.seats.old self.new.seats.old who }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures slots { self.new.slots.old ≡ self.old.slots.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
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
    /// `who` takes the question of `asker`, along with the line that was lent.
    pub fn take(&mut self, who: usize, asker: usize) -> Result<Taken, Refusal>
        //@ ensures taken { (it : types.Taken) → result ≡ Ok it → specs.WasTaken self.old.slots.old self.new.slots.old self.old.entries.old self.old.seats.old who asker it.number it.lent }
        //@ ensures serial { (it : types.Taken) → result ≡ Ok it → specs.WaitsFor self.new.seats.old asker who it.serial × specs.OthersWaitOn self.old.seats.old self.new.seats.old asker }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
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
    fn pass(&mut self, from: usize, slot: Option<usize>, to: usize) -> Result<Option<usize>, Refusal>
        //@ ensures lent { (lent : Option ℕ) → result ≡ Ok lent → specs.Lent self.old.slots.old self.new.slots.old «from» slot to lent }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures seats { self.new.seats.old ≡ self.old.seats.old }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
    {
        let Some(slot) = slot else { return Ok(None) };
        let thing = self.thing(from, slot);
        may_travel(thing)?;
        match self.put(to, thing) {
            Some(slot) => Ok(Some(slot)),
            None => Err(Refusal::Full),
        }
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
    /// `who` answers, and may lend a line with it. Returns the slot where the asker has it.
    pub fn answer(&mut self, who: usize, asker: usize, serial: u64, lend: Option<usize>) -> Result<Option<usize>, Refusal>
        //@ ensures answers { (lent : Option ℕ) → result ≡ Ok lent → specs.WaitsFor self.old.seats.old asker who serial × specs.Lent self.old.slots.old self.new.slots.old who lend asker lent × specs.OthersWaitOn self.old.seats.old self.new.seats.old asker }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.slots.old ≡ self.old.slots.old) × (self.new.entries.old ≡ self.old.entries.old) × (self.new.seats.old ≡ self.old.seats.old) }
        //@ ensures entries { self.new.entries.old ≡ self.old.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        if !self.is_waiting(who, asker, serial) {
            return Err(Refusal::NotWaiting);
        }
        let lent = self.pass(who, lend, asker)?;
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

    /// End a whole set without delivering anything between members. Each slot
    /// is visited once: departing rows first, surviving rows second. A line's
    /// own entry has room for its notice even when the table is full.
    pub fn leave_set(&mut self, gone: &[bool; PLACES])
        //@ ensures empty { (w s : ℕ) → specs.Goes gone.now w → specs.holds self.new.slots.old w s ≡ types.Thing.Empty }
        //@ ensures free { (w e : ℕ) → specs.Goes gone.now w → specs.row_of self.new.entries.old w e ≡ types.Entry.Free }
        //@ ensures gone { (w : ℕ) → specs.Goes gone.now w → specs.NobodyLeadsTo self.new.slots.old w }
        //@ ensures nobody_waits { (w to : ℕ) → specs.Goes gone.now to → specs.target (specs.wait_of self.new.seats.old w) ≢ Some to }
        //@ ensures gives { specs.GivesNothing self.old.slots.old self.new.slots.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.mark_departures(gone);
        // Sound is temporarily false: a marked entry can still have holders.
        // No delivery, dropped(), or operation assuming Sound in this gap.
        self.restore_survivors(gone);
    }

    /// On return all departing seats are shut with no waits, slots or entries.
    /// Surviving seats and slots are unchanged. An outside maker's entry is
    /// unchanged or was Held and is now Dropped with the same number because
    /// a departing slot held it. Every such departing copy has been marked.
    fn mark_departures(&mut self, gone: &[bool; PLACES])
        //@ ensures slots { specs.Departs gone.now self.old.slots.old self.new.slots.old }
        //@ ensures entries { specs.Marks gone.now self.old.entries.old self.new.entries.old }
        //@ ensures waits { specs.Quiets gone.now self.old.seats.old self.new.seats.old }
        //@ ensures done { (w : ℕ) → specs.Goes gone.now w → specs.IsOver self.new.slots.old self.new.entries.old self.new.seats.old w }
    {
        let mut who = 0;
        while who < PLACES {
            if leaves(gone, who) {
                // Closing the seat cancels both kinds of wait, but preserves
                // its serial so a late answer cannot reach the next occupant.
                self.set_open(who, false);
                let mut slot = 0;
                while slot < SLOTS {
                    if let Thing::Line { to, entry } = self.thing(who, slot) {
                        if !leaves(gone, to) {
                            if let Entry::Held { number } = self.entry(to, entry) {
                                self.set_entry(to, entry, Entry::Dropped { number });
                            }
                        }
                    }
                    self.set(who, slot, Thing::Empty);
                    slot += 1;
                }
                let mut entry = 0;
                while entry < LINES {
                    self.set_entry(who, entry, Entry::Free);
                    entry += 1;
                }
            }
            who += 1;
        }
    }

    /// Requires Sound before leave_set and mark_departures with the same set.
    /// On return Sound holds again. A mark on a still-held line is undone
    /// with its original number. Only prior notices and true last drops
    /// remain. Outside lines to the set are cut and waits for it are closed.
    fn restore_survivors(&mut self, gone: &[bool; PLACES])
        //@ ensures slots { specs.CutsTo gone.now self.old.slots.old self.new.slots.old }
        //@ ensures entries { specs.Revives gone.now self.old.entries.old self.new.entries.old }
        //@ ensures waits { specs.Closes gone.now self.old.seats.old self.new.seats.old }
        //@ ensures live { (w s : ℕ) → (specs.Goes gone.now w → ⊥) → specs.IsLive gone.now self.new.entries.old (specs.holds self.new.slots.old w s) }
        //@ ensures quiet { (w : ℕ) → (specs.Goes gone.now w → ⊥) → specs.IsQuiet gone.now (specs.wait_of self.new.seats.old w) }
    {
        let mut place = 0;
        while place < PLACES {
            if !leaves(gone, place) {
                match self.wait(place) {
                    Wait::Asking { to, .. } | Wait::Asked { by: to } if leaves(gone, to) => {
                        self.set_wait(place, Wait::Closed);
                    }
                    _ => {}
                }
                let mut slot = 0;
                while slot < SLOTS {
                    if let Thing::Line { to, entry } = self.thing(place, slot) {
                        if leaves(gone, to) {
                            self.set(place, slot, Thing::Cut);
                        } else {
                            // No slot refers to an already dropped entry on input.
                            if let Entry::Dropped { number } = self.entry(to, entry) {
                                self.set_entry(to, entry, Entry::Held { number });
                            }
                        }
                    }
                    // The outside parent's Child is still needed for WAIT.
                    // ASK checks the closed seat, and WAIT consumes the slot
                    // before the place can be reused.
                    slot += 1;
                }
            }
            place += 1;
        }
    }

    /// A container ends: it lets go of all that it held, every line to it is cut, and nobody
    /// waits for it any more.
    pub fn leave(&mut self, who: usize)
        //@ ensures empty { (s : ℕ) → specs.holds self.new.slots.old who s ≡ types.Thing.Empty }
        //@ ensures gone { specs.NobodyLeadsTo self.new.slots.old who }
        //@ ensures nobody_waits { (w : ℕ) → specs.target (specs.wait_of self.new.seats.old w) ≢ Some who }
        //@ ensures gives { specs.GivesNothing self.old.slots.old self.new.slots.old }
        //@ ensures numbers { specs.KeepsNumbers self.old.slots.old self.new.slots.old self.old.entries.old self.new.entries.old }
        //@ ensures sound { specs.Sound self.old.slots.old self.old.entries.old self.old.seats.old → specs.Sound self.new.slots.old self.new.entries.old self.new.seats.old }
    {
        self.stop_waiting(who);
        let mut slot = 0;
        while slot < SLOTS {
            self.close(who, slot);
            slot += 1;
        }
        let mut place = 0;
        while place < PLACES {
            self.cut_at(place, who, None);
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
        self.set_open(who, false);
    }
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

/// Only lines can be passed on. Everything else is given when an app starts, so that what
/// an app can do stays what its listing says.
fn may_travel(thing: Thing) -> Result<(), Refusal>
    //@ ensures { (it : ⊤) → result ≡ Ok it → specs.IsLine thing }
{
    match thing {
        Thing::Line { .. } => Ok(()),
        Thing::Cut => Err(Refusal::Closed),
        _ => Err(Refusal::NotAllowed),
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
