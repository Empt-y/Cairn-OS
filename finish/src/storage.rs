use super::*;

/// The kernel's mark, retained independently of the storage container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Clean,
    Outstanding,
    Doubt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Ready,
    Checked,
    Publishing,
    Restart,
    Barrier,
    Doubt,
}

/// State that the caller must carry through service loss. Only the latest
/// ordered response survives while this stream lives. No persistent receipt.
#[cfg_attr(test, derive(Clone))]
pub struct Storage {
    stream: u64,
    highest: u64,
    stage: Stage,
    base: u64,
    last: Option<Answer>,
    outstanding: bool,
    birth: u64,
}

impl Storage {
    /// Cold, healthy start only. A replacement must pass through the barrier.
    pub fn new(stream: u64) -> Result<Self, Error>
        //@ ensures { (s : types.storage-Storage) → result ≡ Ok s → (s.stream ≡ stream) × (s.highest ≡ 0) × (s.stage ≡ types.storage-Stage.Ready) × (s.last ≡ None) × (s.outstanding ≡ false) × (s.birth ≡ stream) × (stream ≢ 0) }
        //@ ensures knows { (s : types.storage-Storage) → result ≡ Ok s → (p r : specs.Past) → specs.Earlier p stream → specs.Earlier r stream → specs.Apart p r → specs.Knows s p r }
    {
        if stream == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            stream,
            highest: 0,
            stage: Stage::Ready,
            base: 0,
            last: None,
            outstanding: false,
            birth: stream,
        })
    }

    /// Include the birth of any interrupted recovery. If desk ended too,
    /// use the identical last_birth for Desk::replacement.
    pub fn replacement(last_birth: u64, mark: Mark) -> Result<Self, Error>
        //@ ensures knows { (s : types.storage-Storage) → result ≡ Ok s → (p r : specs.Past) → specs.Before p last_birth → specs.Before r last_birth → specs.Apart p r → specs.Knows s p r }
        //@ ensures shut { (s : types.storage-Storage) → result ≡ Ok s → (s.stage ≡ types.storage-Stage.Restart) ⊎ (s.stage ≡ types.storage-Stage.Doubt) }
        //@ ensures doubt { (s : types.storage-Storage) → result ≡ Ok s → mark ≡ types.storage-Mark.Doubt → s.stage ≡ types.storage-Stage.Doubt }
        //@ ensures mark { (s : types.storage-Storage) → result ≡ Ok s → mark ≡ types.storage-Mark.Outstanding → s.outstanding ≡ true }
    {
        let mut storage = Self::new(last_birth)?;
        storage.stage = Stage::Restart;
        match mark {
            Mark::Clean => {}
            Mark::Outstanding => storage.outstanding = true,
            Mark::Doubt => storage.doubt(),
        }
        Ok(storage)
    }

    pub fn stage(&self) -> Stage
        //@ ensures { result ≡ self.now.stage }
    {
        self.stage
    }
    pub fn stream(&self) -> u64
        //@ ensures { result ≡ self.now.stream }
    {
        self.stream
    }
    pub fn highest(&self) -> u64
        //@ ensures { result ≡ self.now.highest }
    {
        self.highest
    }
    pub fn outstanding(&self) -> bool
        //@ ensures { result ≡ self.now.outstanding }
    {
        self.outstanding
    }

    fn admit(&mut self, ticket: Ticket) -> Result<(), Error>
        //@ ensures yes { result ≡ Ok tt → (self.old.stage ≡ types.storage-Stage.Ready) × (ticket.stream ≡ self.old.stream) × (ticket.serial ≡ self.old.highest + 1) × (self.new ≡ record self.old { highest = ticket.serial; last = None }) }
        //@ ensures no { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Ready = self.stage else { return Err(Error::Blocked) };
        if ticket.stream != self.stream || ticket.serial <= self.highest {
            return Err(Error::Stale);
        }
        // Dispatch is serialized. Even a missing order must be fenced before
        // a later serial could be sent. Subtract only after the strict check.
        if ticket.serial - self.highest != 1 {
            return Err(Error::Stale);
        }
        self.highest = ticket.serial;
        self.last = None;
        Ok(())
    }

    fn current(&self, ticket: Ticket) -> bool
        //@ ensures { result ≡ true → specs.IsAt ticket self.now }
        //@ ensures no { result ≡ false → specs.IsAt ticket self.now → ⊥ }
    {
        ticket.stream == self.stream && ticket.serial == self.highest
    }

    fn settle(&mut self, ticket: Ticket, evidence: Evidence) -> Answer
        //@ ensures is { result ≡ record { ticket = ticket; evidence = evidence } }
        //@ ensures now { self.new ≡ record self.old { last = Some result; stage = types.storage-Stage.Ready; outstanding = false } }
    {
        let answer = Answer { ticket, evidence };
        self.last = Some(answer);
        self.stage = Stage::Ready;
        self.outstanding = false;
        answer
    }

    /// The actual revision of this file, read in the serialized stream.
    /// Keep it exclusive through publication. None means ready to publish.
    pub fn accept(&mut self, order: Order, current: u64) -> Result<Option<Answer>, Error>
        //@ ensures next { result ≡ Ok None → (self.old.stage ≡ types.storage-Stage.Ready) × (current ≡ order.save.base) × specs.IsAt order.ticket self.new × (self.new.stage ≡ types.storage-Stage.Checked) × (self.new.base ≡ order.save.base) × ((p r : specs.Past) → specs.Knows self.old p r → (specs.Among order.ticket p → ⊥) × (specs.Among order.ticket r → ⊥) × specs.Knows self.new p r) }
        //@ ensures changed { (a : types.Answer) → result ≡ Ok (Some a) → (a.ticket ≡ order.ticket) × (a.evidence ≡ types.Evidence.Refused types.Reason.Changed) × (current ≢ order.save.base) × (self.new.last ≡ Some a) × ((p r : specs.Past) → specs.Knows self.old p r → specs.Honest a.evidence a.ticket p × specs.Knows self.new p (specs.told a r)) }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { (p r : specs.Past) → specs.Knows self.old p r → self.old.outstanding ≡ true → self.new.outstanding ≡ true }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        self.admit(order.ticket)?;
        if current != order.save.base {
            return Ok(Some(self.settle(order.ticket, Evidence::Refused(Reason::Changed))));
        }
        self.base = current;
        self.stage = Stage::Checked;
        Ok(None)
    }

    /// A shortage discovered before any write or flush for this Finish.
    pub fn refuse(&mut self, ticket: Ticket) -> Result<Answer, Error>
        //@ ensures honest { (a : types.Answer) → result ≡ Ok a → (p r : specs.Past) → specs.Knows self.old p r → specs.Honest a.evidence a.ticket p × specs.Knows self.new p (specs.told a r) }
        //@ ensures is { (a : types.Answer) → result ≡ Ok a → (a.ticket ≡ ticket) × (a.evidence ≡ types.Evidence.Refused types.Reason.NoSpace) × (self.new.last ≡ Some a) }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { (p r : specs.Past) → specs.Knows self.old p r → self.old.outstanding ≡ true → self.new.outstanding ≡ true }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Checked = self.stage else { return Err(Error::Blocked) };
        if !self.current(ticket) {
            return Err(Error::Stale);
        }
        Ok(self.settle(ticket, Evidence::Refused(Reason::NoSpace)))
    }

    /// Call BEFORE the very first write or flush, including a content flush.
    pub fn publish(&mut self, ticket: Ticket) -> Result<(), Error>
        //@ ensures once { result ≡ Ok tt → (p r : specs.Past) → specs.Knows self.old p r → (specs.Among ticket p → ⊥) × (specs.Among ticket r → ⊥) × specs.Knows self.new (specs.more ticket p) r }
        //@ ensures marked { result ≡ Ok tt → (self.old.stage ≡ types.storage-Stage.Checked) × specs.IsAt ticket self.old × (self.new ≡ record self.old { outstanding = true; stage = types.storage-Stage.Publishing }) }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { (p r : specs.Past) → specs.Knows self.old p r → self.old.outstanding ≡ true → self.new.outstanding ≡ true }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Checked = self.stage else { return Err(Error::Blocked) };
        if !self.current(ticket) {
            return Err(Error::Stale);
        }
        self.outstanding = true;
        self.stage = Stage::Publishing;
        Ok(())
    }

    /// Report both flushes and whole publication confirmed for this attempt.
    /// Revisions are opaque, nonzero, and never reused for a different version.
    pub fn confirm(&mut self, ticket: Ticket, revision: u64) -> Result<Answer, Error>
        //@ ensures honest { (a : types.Answer) → result ≡ Ok a → (p r : specs.Past) → specs.Knows self.old p r → specs.Honest a.evidence a.ticket p × specs.Knows self.new p (specs.told a r) }
        //@ ensures is { (a : types.Answer) → result ≡ Ok a → (self.old.stage ≡ types.storage-Stage.Publishing) × (a.ticket ≡ ticket) × (a.evidence ≡ types.Evidence.Confirmed revision) × (revision ≢ 0) × (revision ≢ self.old.base) × (self.new.last ≡ Some a) }
        //@ ensures wrong { (e : types.Error) → result ≡ Err e → (p r : specs.Past) → specs.Knows self.old p r → specs.Knows self.new p r }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures same { (e : types.Error) → result ≡ Err e → (self.new ≡ self.old) ⊎ (self.new ≡ record self.old { stage = types.storage-Stage.Doubt; last = None }) }
        //@ ensures bad { self.old.stage ≡ types.storage-Stage.Publishing → specs.IsAt ticket self.old → (revision ≡ 0) ⊎ (revision ≡ self.old.base) → self.new.stage ≡ types.storage-Stage.Doubt }
    {
        let Stage::Publishing = self.stage else { return Err(Error::Blocked) };
        if !self.current(ticket) {
            return Err(Error::Stale);
        }
        if revision == 0 || revision == self.base {
            self.doubt();
            return Err(Error::Invalid);
        }
        Ok(self.settle(ticket, Evidence::Confirmed(revision)))
    }

    /// A probe is processed in the same order as Finish, never on a local
    /// status path. A lost order's serial is consumed before replying.
    pub fn probe(&mut self, ticket: Ticket) -> Result<Answer, Error>
        //@ ensures honest { (a : types.Answer) → result ≡ Ok a → (p r : specs.Past) → specs.Knows self.old p r → specs.Honest a.evidence a.ticket p × specs.Knows self.new p (specs.told a r) }
        //@ ensures is { (a : types.Answer) → result ≡ Ok a → (self.new.last ≡ Some a) × ((p r : specs.Past) → specs.Knows self.old p r → (a.ticket ≡ ticket) × ((self.old.last ≡ Some a) ⊎ (a.evidence ≡ types.Evidence.Refused types.Reason.NeverBegan))) }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { (p r : specs.Past) → specs.Knows self.old p r → self.old.outstanding ≡ true → self.new.outstanding ≡ true }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Ready = self.stage else { return Err(Error::Blocked) };
        if self.current(ticket) {
            return match self.last {
                Some(a) => Ok(a),
                None => Err(Error::Stale),
            };
        }
        self.admit(ticket)?;
        Ok(self.settle(ticket, Evidence::Refused(Reason::NeverBegan)))
    }

    /// Failed write, flush, mandatory reset or external drive doubt. No
    /// ordinary operation, including recovery, can leave this state.
    pub fn doubt(&mut self)
        //@ ensures now { self.new ≡ record self.old { stage = types.storage-Stage.Doubt; last = None } }
        //@ ensures mark { self.new.outstanding ≡ self.old.outstanding }
        //@ ensures knows { (p r : specs.Past) → specs.Knows self.old p r → specs.Knows self.new p r }
    {
        self.stage = Stage::Doubt;
        self.last = None;
    }

    /// Desk or storage death requires recovery. Driver loss during an
    /// outstanding operation requires the stronger, boot-long interlock.
    /// Carry the outstanding bit even across an interrupted recovery.
    pub fn end(&mut self, driver_lost: bool)
        //@ ensures knows { (p r : specs.Past) → specs.Knows self.old p r → specs.Knows self.new p r }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { self.new.outstanding ≡ self.old.outstanding }
        //@ ensures lost { driver_lost ≡ true → self.old.outstanding ≡ true → self.new.stage ≡ types.storage-Stage.Doubt }
        //@ ensures shut { (self.new.stage ≡ types.storage-Stage.Restart) ⊎ (self.new.stage ≡ types.storage-Stage.Doubt) }
    {
        if let Stage::Doubt = self.stage {
            return;
        }
        if driver_lost && self.outstanding {
            self.doubt();
            return;
        }
        self.last = None;
        self.stage = Stage::Restart;
    }

    /// Mark outstanding before the startup reset/flush, even if clean.
    /// A new birth is required on every try, including failed restarts.
    pub fn barrier(&mut self, birth: u64) -> Result<(), Error>
        //@ ensures knows { (p r : specs.Past) → specs.Knows self.old p r → specs.Knows self.new p r }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures mark { (p r : specs.Past) → specs.Knows self.old p r → self.old.outstanding ≡ true → self.new.outstanding ≡ true }
        //@ ensures marked { result ≡ Ok tt → (self.old.stage ≡ types.storage-Stage.Restart) × (self.old.birth < birth) × (self.new ≡ record self.old { birth = birth; outstanding = true; stage = types.storage-Stage.Barrier }) }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Restart = self.stage else { return Err(Error::Blocked) };
        if birth <= self.birth {
            return Err(Error::Stale);
        }
        self.birth = birth;
        self.outstanding = true;
        self.stage = Stage::Barrier;
        Ok(())
    }

    /// Caller has excluded prior work, confirmed reset and flush, validated
    /// the recovered state and established continuity for this disk.
    pub fn recovered(&mut self, birth: u64) -> Result<Recovery, Error>
        //@ ensures knows { (p r : specs.Past) → specs.Knows self.old p r → specs.Knows self.new p r }
        //@ ensures doubt { specs.StaysInDoubt self.old self.new }
        //@ ensures is { (it : types.Recovery) → result ≡ Ok it → (self.old.stage ≡ types.storage-Stage.Barrier) × (it.new ≡ birth) × (birth ≡ self.old.birth) × (it.old ≡ self.old.stream) × (self.new.stream ≡ birth) }
        //@ ensures no { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Stage::Barrier = self.stage else { return Err(Error::Blocked) };
        if birth != self.birth {
            return Err(Error::Stale);
        }
        let old = self.stream;
        self.stream = birth;
        self.highest = 0;
        self.outstanding = false;
        self.stage = Stage::Ready;
        Ok(Recovery { old, new: birth })
    }
}
