//! Who may do what with which file.
//!
//! `desk` gives apps lines to files and folders. This is its memory of where each line leads
//! and what its holder may do there, and nothing else: it knows no names, no contents and no
//! messages. Like `lines`, it is plainer than usual Rust, so that Rattle can prove things about
//! the same source: no traits, no closures, no indexing, and loops that count for themselves.
//!
//! A permit comes into being in five ways only: `start` gives one to everything, for whoever
//! started the desk; `open` gives one to something in a folder, with the folder's rights;
//! `hand` gives another one to the same thing, with the same rights or fewer; `make` gives
//! one to a file that isn't there yet, to whoever may make files in a folder; and `name` gives
//! one to a single name in a folder, for making a folder of that name, renaming or removing what has it.
//!
//! No folder of an app gives it the right to change what is in it, or to make files there. Both
//! are handed over by name: the first for one file, the second for one folder and with nothing else.
//! The rights to make a folder, to rename and to remove are for one name only, and can't be handed on.
#![cfg_attr(not(test), no_std)]

/// How many lines there can be. The kernel has no room for more either.
pub const ROWS: usize = 256;
/// How many an account may have at once. With many apps it is less: an account that has more
/// than is left of `FOR_APPS` gets no more.
pub const PER_ACCOUNT: usize = 40;
pub const FOR_APPS: usize = 160;
/// How many apps may have in all before you can't start another one with a file. The shell
/// needs some for finding what you name.
pub const IN_ALL: usize = 210;
/// The account of whoever started the desk.
pub const FIRST: u64 = 0;

/// What the holder of a line may do. Seeing size and date needs no right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights {
    /// Read what is in files.
    pub read: bool,
    /// See which names a folder has.
    pub list: bool,
    /// Open what is in a folder.
    pub open: bool,
    /// Replace what is in a file.
    pub change: bool,
    /// Make new files in a folder.
    pub make: bool,
    /// Make a folder of one name.
    pub folder: bool,
    /// Give what has one name another one in the same folder.
    pub rename: bool,
    /// Remove what has one name.
    pub remove: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Other,
    /// A file that isn't there yet. Its `id` is that of the folder where it is to be.
    New,
    /// One name in a folder, whatever has it. Its `id` is that of the folder.
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permit {
    /// The file or folder, as whoever reads the disk calls it.
    pub id: u64,
    pub kind: Kind,
    pub rights: Rights,
    /// Whoever has a line can get more, and pass them on. All of them are in one account, so
    /// that there is a limit to them, and that they can be taken back together.
    pub account: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Free,
    /// The line with this number.
    Line { number: u64, permit: Permit },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    About,
    List,
    Open,
    Read,
    /// Save a file, which also makes one that isn't there yet.
    Change,
    /// Get a line to a file that isn't there yet.
    Make,
    /// Make a folder of the name that the line is for.
    Folder,
    /// Give what has that name another one.
    Rename,
    /// Remove what has that name.
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotAllowed,
    NotAFolder,
    NotAFile,
    /// There are too many lines.
    Full,
}

/// A line that was made for somebody else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handed {
    pub line: u64,
    pub account: u64,
}

pub struct Permits<'a> {
    pub rows: &'a mut [Row; ROWS],
    /// The number of the next account. None is used twice.
    pub next: &'a mut u64,
    /// The number of the last line. None is used twice, so that nothing old can be taken for
    /// something new.
    pub last: &'a mut u64,
}

impl Permits<'_> {
    fn row(&self, at: usize) -> Row
        //@ ensures { result ≡ specs.row_at self.now.rows.old at }
    {
        match self.rows.get(at) {
            Some(row) => *row,
            None => Row::Free,
        }
    }
    fn set(&mut self, at: usize, row: Row)
        //@ ensures rows { (i : ℕ) → (specs.row_at self.new.rows.old i ≡ specs.row_at self.old.rows.old i) ⊎ ((i ≡ at) × (specs.row_at self.new.rows.old i ≡ row)) }
        //@ ensures there { at < 256 → specs.row_at self.new.rows.old at ≡ row }
        //@ ensures next { (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
    {
        if let Some(place) = self.rows.get_mut(at) {
            *place = row;
        }
    }
    /// The row of the line with this number.
    fn find(&self, number: u64) -> Option<usize>
        //@ ensures { (at : ℕ) → result ≡ Some at → (at < 256) × ((permit : types.Permit) × (specs.row_at self.now.rows.old at ≡ types.Row.Line number permit)) }
        //@ ensures none { result ≡ None → specs.Unknown self.now.rows.old number }
    {
        let mut at = 0;
        while at < ROWS {
            if let Row::Line { number: n, .. } = self.row(at) {
                if n == number {
                    return Some(at);
                }
            }
            at += 1;
        }
        None
    }
    fn free(&self) -> Option<usize>
        //@ ensures { (at : ℕ) → result ≡ Some at → (at < 256) × (specs.row_at self.now.rows.old at ≡ types.Row.Free) }
    {
        let mut at = 0;
        while at < ROWS {
            if let Row::Free = self.row(at) {
                return Some(at);
            }
            at += 1;
        }
        None
    }
    /// What the line with this number is good for.
    pub fn permit(&self, number: u64) -> Option<Permit>
        //@ ensures { (permit : types.Permit) → result ≡ Some permit → specs.Has self.now.rows.old number permit }
        //@ ensures none { result ≡ None → specs.Unknown self.now.rows.old number }
    {
        match self.row(self.find(number)?) {
            Row::Line { permit, .. } => Some(permit),
            Row::Free => None,
        }
    }

    /// May the holder of this line do this? If so, this is the thing to do it with.
    pub fn may(&self, number: u64, act: Act) -> Result<u64, Refusal>
        //@ ensures { (id : ℕ) → result ≡ Ok id → (permit : types.Permit) × specs.Has self.now.rows.old number permit × specs.Allows act permit × (permit.id ≡ id) }
    {
        let Some(permit) = self.permit(number) else { return Err(Refusal::NotAllowed) };
        may_do(permit, act)
    }

    /// How many lines an account has, and how many all apps have together.
    fn count(&self, account: u64) -> (usize, usize) {
        let mut own = 0;
        let mut apps = 0;
        let mut at = 0;
        while at < ROWS {
            if let Row::Line { permit, .. } = self.row(at) {
                if permit.account == account && own < ROWS {
                    own += 1;
                }
                if permit.account != FIRST && apps < ROWS {
                    apps += 1;
                }
            }
            at += 1;
        }
        (own, apps)
    }
    /// Is there room for one more? However many files apps have open, there is for the one
    /// that you name next.
    fn has_room(&self, account: u64) -> bool {
        let (own, apps) = self.count(account);
        if own >= PER_ACCOUNT {
            return false;
        }
        if account == FIRST {
            return true;
        }
        if own == 0 {
            apps < IN_ALL
        } else {
            match apps.checked_add(own) {
                Some(both) => both < FOR_APPS,
                None => false,
            }
        }
    }
    /// Give a new line this permit. This is its number, which no line had before. It isn't 0,
    /// which stands for whoever started the desk.
    fn add(&mut self, permit: Permit) -> Result<u64, Refusal>
        //@ ensures added { (new : ℕ) → result ≡ Ok new → specs.Adds self.old.rows.old self.new.rows.old new permit × (self.old.last.old < new) × (self.new.last.old ≡ new) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { self.old.last.old ≤ self.new.last.old }
        //@ ensures next { self.new.next.old ≡ self.old.next.old }
    {
        let Some(new) = self.last.checked_add(1) else { return Err(Refusal::Full) };
        if self.find(new).is_some() {
            return Err(Refusal::NotAllowed);
        }
        if !self.has_room(permit.account) {
            return Err(Refusal::Full);
        }
        let Some(at) = self.free() else { return Err(Refusal::Full) };
        self.set(at, Row::Line { number: new, permit });
        *self.last = new;
        Ok(new)
    }

    /// For whoever started the desk: a line to everything.
    pub fn start(&mut self, top: u64) -> Result<u64, Refusal>
        //@ ensures added { (new : ℕ) → result ≡ Ok new → (self.old.last.old < new) × (new ≤ self.new.last.old) × ((permit : types.Permit) × specs.Adds self.old.rows.old self.new.rows.old new permit × (permit.id ≡ top) × (permit.account ≡ 0)) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let rights = Rights { read: true, list: true, open: true, change: true, make: true, folder: true, rename: true, remove: true };
        self.add(Permit { id: top, kind: Kind::Folder, rights, account: FIRST })
    }
    /// A line to `id`, which is in the folder that `number` leads to.
    pub fn open(&mut self, number: u64, id: u64, kind: Kind) -> Result<u64, Refusal>
        //@ ensures added { (new : ℕ) → result ≡ Ok new → (self.old.last.old < new) × (new ≤ self.new.last.old) × ((folder permit : types.Permit) × specs.Has self.old.rows.old number folder × specs.Allows types.Act.Open folder × specs.Adds self.old.rows.old self.new.rows.old new permit × (permit.id ≡ id) × (permit.kind ≡ kind) × (permit.rights ≡ folder.rights) × (permit.account ≡ folder.account)) × (kind ≢ types.Kind.Name) }
        //@ ensures less { (new : ℕ) → result ≡ Ok new → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → (permit : types.Permit) → specs.Has self.new.rows.old new permit → permit.account ≢ 0 → (permit.rights.change ≡ false) × (permit.rights.make ≡ false) × specs.NoNames permit.rights }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let Some(folder) = self.permit(number) else { return Err(Refusal::NotAllowed) };
        may_do(folder, Act::Open)?;
        // Only `name` gives a line to a name.
        if let Kind::Name = kind {
            return Err(Refusal::NotAllowed);
        }
        self.add(Permit { id, kind, rights: folder.rights, account: folder.account })
    }
    /// A line to the same thing for whoever has `from`, as this kind and with these rights. If that is
    /// whoever started the desk, it is the first one of a new account.
    fn give(&mut self, from: Permit, kind: Kind, rights: Rights) -> Result<Handed, Refusal>
        //@ ensures added { (new : types.Handed) → result ≡ Ok new → (self.old.last.old < new.line) × (new.line ≤ self.new.last.old) × ((permit : types.Permit) × specs.Adds self.old.rows.old self.new.rows.old new.line permit × (permit.id ≡ from.id) × (permit.kind ≡ kind) × (permit.rights ≡ rights) × (permit.account ≡ new.account)) }
        //@ ensures same { (new : types.Handed) → result ≡ Ok new → from.account ≢ 0 → new.account ≡ from.account }
        //@ ensures fresh { (new : types.Handed) → result ≡ Ok new → from.account ≡ 0 → (new.account ≢ 0) × (self.old.next.old ≤ new.account) × (new.account < self.new.next.old) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { from.account < self.old.next.old → specs.Fits kind rights → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let account = if from.account == FIRST { *self.next } else { from.account };
        if account == FIRST {
            return Err(Refusal::Full);
        }
        let after = if from.account == FIRST { self.next.checked_add(1) } else { Some(*self.next) };
        let Some(after) = after else { return Err(Refusal::Full) };
        let line = self.add(Permit { id: from.id, kind, rights, account })?;
        *self.next = after;
        Ok(Handed { line, account })
    }
    /// A line to the same as `number`, with these rights, and its account. If whoever started the
    /// desk asks, it is the first one of a new account.
    pub fn hand(&mut self, number: u64, rights: Rights) -> Result<Handed, Refusal>
        //@ ensures added { (new : types.Handed) → result ≡ Ok new → (self.old.last.old < new.line) × (new.line ≤ self.new.last.old) × ((from permit : types.Permit) × specs.Has self.old.rows.old number from × specs.Adds self.old.rows.old self.new.rows.old new.line permit × (permit.id ≡ from.id) × (permit.kind ≡ from.kind) × (permit.rights ≡ rights) × specs.Within rights from.rights × (permit.account ≡ new.account)) }
        //@ ensures fits { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) × specs.Has self.old.rows.old number from × specs.Fits from.kind rights × (rights.change ≡ true → rights.read ≡ true) × specs.NoNames rights × (from.kind ≢ types.Kind.Name) }
        //@ ensures same { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≢ 0 → new.account ≡ from.account }
        //@ ensures fresh { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≡ 0 → (new.account ≢ 0) × (self.old.next.old ≤ new.account) × (new.account < self.new.next.old) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let Some(from) = self.permit(number) else { return Err(Refusal::NotAllowed) };
        if !within(rights, from.rights) {
            return Err(Refusal::NotAllowed);
        }
        fits(rights, from.kind)?;
        self.give(from, from.kind, rights)
    }
    /// A line to a file that isn't there yet, in the folder that `number` leads to, and its account.
    /// It is good for saving that file and for nothing else, also once it is there.
    pub fn make(&mut self, number: u64) -> Result<Handed, Refusal>
        //@ ensures added { (new : types.Handed) → result ≡ Ok new → (self.old.last.old < new.line) × (new.line ≤ self.new.last.old) × ((from permit : types.Permit) × specs.Has self.old.rows.old number from × specs.Allows types.Act.Make from × specs.Adds self.old.rows.old self.new.rows.old new.line permit × (permit.id ≡ from.id) × (permit.kind ≡ types.Kind.New) × specs.OnlyChange permit.rights × (permit.account ≡ new.account)) }
        //@ ensures same { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≢ 0 → new.account ≡ from.account }
        //@ ensures fresh { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≡ 0 → (new.account ≢ 0) × (self.old.next.old ≤ new.account) × (new.account < self.new.next.old) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let Some(folder) = self.permit(number) else { return Err(Refusal::NotAllowed) };
        may_do(folder, Act::Make)?;
        self.give(folder, Kind::New, Rights { read: false, list: false, open: false, change: true, make: false, folder: false, rename: false, remove: false })
    }
    /// A line to one name in the folder that `number` leads to, and its account. It is good for what
    /// `rights` say about that name, which can only be to make a folder, to rename or to remove.
    pub fn name(&mut self, number: u64, rights: Rights) -> Result<Handed, Refusal>
        //@ ensures added { (new : types.Handed) → result ≡ Ok new → (self.old.last.old < new.line) × (new.line ≤ self.new.last.old) × ((from permit : types.Permit) × specs.Has self.old.rows.old number from × (from.kind ≡ types.Kind.Folder) × specs.Adds self.old.rows.old self.new.rows.old new.line permit × (permit.id ≡ from.id) × (permit.kind ≡ types.Kind.Name) × (permit.rights ≡ rights) × specs.Within rights from.rights × specs.OnlyNames rights × (permit.account ≡ new.account)) }
        //@ ensures same { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≢ 0 → new.account ≡ from.account }
        //@ ensures fresh { (new : types.Handed) → result ≡ Ok new → (from : types.Permit) → specs.Has self.old.rows.old number from → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → from.account ≡ 0 → (new.account ≢ 0) × (self.old.next.old ≤ new.account) × (new.account < self.new.next.old) }
        //@ ensures refused { (why : types.Refusal) → result ≡ Err why → (self.new.rows.old ≡ self.old.rows.old) × (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let Some(folder) = self.permit(number) else { return Err(Refusal::NotAllowed) };
        let Kind::Folder = folder.kind else { return Err(Refusal::NotAFolder) };
        if !within(rights, folder.rights) || !only_names(rights) {
            return Err(Refusal::NotAllowed);
        }
        self.give(folder, Kind::Name, rights)
    }
    /// The file that `number` was to make is there now, and this is what it is called. From now on,
    /// the line leads to it. All other lines stay what they are.
    pub fn made(&mut self, number: u64, id: u64)
        //@ ensures only { specs.Makes self.old.rows.old self.new.rows.old number id }
        //@ ensures next { (self.new.next.old ≡ self.old.next.old) × (self.new.last.old ≡ self.old.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        let Some(at) = self.find(number) else { return };
        if let Row::Line { permit, .. } = self.row(at) {
            if let Kind::New = permit.kind {
                self.set(at, Row::Line { number, permit: Permit { id, kind: Kind::File, rights: permit.rights, account: permit.account } });
            }
        }
    }

    /// Nobody holds this line any more.
    pub fn close(&mut self, number: u64)
        //@ ensures only { specs.Removes self.old.rows.old self.new.rows.old number }
        //@ ensures gone { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Unknown self.new.rows.old number }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        if let Some(at) = self.find(number) {
            self.set(at, Row::Free);
        }
    }
    /// Take back one line of an account, which is to be cut. None if it has no more. The first
    /// account can't be ended.
    pub fn end(&mut self, account: u64) -> Option<u64>
        //@ ensures only { (number : ℕ) → result ≡ Some number → specs.Removes self.old.rows.old self.new.rows.old number × ((permit : types.Permit) × specs.Has self.old.rows.old number permit × (permit.account ≡ account)) }
        //@ ensures gone { (number : ℕ) → result ≡ Some number → specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Unknown self.new.rows.old number }
        //@ ensures over { result ≡ None → account ≢ 0 → specs.IsOver self.new.rows.old account × (self.new.rows.old ≡ self.old.rows.old) }
        //@ ensures first { account ≡ 0 → self.new.rows.old ≡ self.old.rows.old }
        //@ ensures later { (self.old.next.old ≤ self.new.next.old) × (self.old.last.old ≤ self.new.last.old) }
        //@ ensures sound { specs.Sound self.old.rows.old self.old.next.old self.old.last.old → specs.Sound self.new.rows.old self.new.next.old self.new.last.old }
    {
        if account == FIRST {
            return None;
        }
        let mut at = 0;
        while at < ROWS {
            if let Row::Line { number, permit } = self.row(at) {
                if permit.account == account {
                    self.set(at, Row::Free);
                    return Some(number);
                }
            }
            at += 1;
        }
        None
    }
}

fn may_do(permit: Permit, act: Act) -> Result<u64, Refusal>
    //@ ensures { (id : ℕ) → result ≡ Ok id → specs.Allows act permit × (permit.id ≡ id) }
{
    let right = match act {
        Act::About => true,
        Act::List => permit.rights.list,
        Act::Open => permit.rights.open,
        Act::Read => permit.rights.read,
        Act::Make => permit.rights.make,
        // Whoever started the desk can give these rights to an app, and changes nothing itself.
        Act::Change => permit.rights.change && permit.account != FIRST,
        Act::Folder => permit.rights.folder && permit.account != FIRST,
        Act::Rename => permit.rights.rename && permit.account != FIRST,
        Act::Remove => permit.rights.remove && permit.account != FIRST,
    };
    if !right {
        return Err(Refusal::NotAllowed);
    }
    match (act, permit.kind) {
        (Act::About, _)
        | (Act::List | Act::Open | Act::Make, Kind::Folder)
        | (Act::Read, Kind::File)
        | (Act::Change, Kind::File | Kind::New)
        | (Act::Folder | Act::Rename | Act::Remove, Kind::Name) => Ok(permit.id),
        (Act::Read | Act::Change, _) => Err(Refusal::NotAFile),
        // Such a right is for a name, and nothing else ever leads to one.
        (Act::Folder | Act::Rename | Act::Remove, _) => Err(Refusal::NotAllowed),
        _ => Err(Refusal::NotAFolder),
    }
}

/// Is there nothing in `rights` that isn't in `all`?
fn within(rights: Rights, all: Rights) -> bool
    //@ ensures { result ≡ true → specs.Within rights all }
{
    (!rights.read || all.read)
        && (!rights.list || all.list)
        && (!rights.open || all.open)
        && (!rights.change || all.change)
        && (!rights.make || all.make)
        && (!rights.folder || all.folder)
        && (!rights.rename || all.rename)
        && (!rights.remove || all.remove)
}

/// Are these only rights that a line to one name can have?
fn only_names(rights: Rights) -> bool
    //@ ensures { result ≡ true → specs.OnlyNames rights }
{
    !rights.read && !rights.list && !rights.open && !rights.change && !rights.make
}

/// Can these rights be handed over for a thing of this kind? The right to change goes with the right
/// to read and is for a file only. The right to make files goes with no other, and is for a folder only.
/// A line to one name can't be handed on, nor can what it is good for. Only `name` gives one.
fn fits(rights: Rights, kind: Kind) -> Result<(), Refusal>
    //@ ensures { result ≡ Ok tt → specs.Fits kind rights × (rights.change ≡ true → rights.read ≡ true) × specs.NoNames rights × (kind ≢ types.Kind.Name) }
{
    if rights.folder || rights.rename || rights.remove {
        return Err(Refusal::NotAllowed);
    }
    if let Kind::Name = kind {
        return Err(Refusal::NotAllowed);
    }
    if rights.change {
        if !rights.read {
            return Err(Refusal::NotAllowed);
        }
        let Kind::File = kind else { return Err(Refusal::NotAFile) };
    }
    if rights.make {
        if rights.read || rights.list || rights.open || rights.change {
            return Err(Refusal::NotAllowed);
        }
        let Kind::Folder = kind else { return Err(Refusal::NotAFolder) };
    }
    Ok(())
}
