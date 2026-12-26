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
    pub fn new(stream: u64) -> Result<Self, Error> {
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
    pub fn replacement(last_birth: u64, mark: Mark) -> Result<Self, Error> {
        let mut storage = Self::new(last_birth)?;
        storage.stage = Stage::Restart;
        match mark {
            Mark::Clean => {}
            Mark::Outstanding => storage.outstanding = true,
            Mark::Doubt => storage.doubt(),
        }
        Ok(storage)
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }
    pub fn stream(&self) -> u64 {
        self.stream
    }
    pub fn highest(&self) -> u64 {
        self.highest
    }
    pub fn outstanding(&self) -> bool {
        self.outstanding
    }

    fn admit(&mut self, ticket: Ticket) -> Result<(), Error> {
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

    fn current(&self, ticket: Ticket) -> bool {
        ticket.stream == self.stream && ticket.serial == self.highest
    }

    fn settle(&mut self, ticket: Ticket, evidence: Evidence) -> Answer {
        let answer = Answer { ticket, evidence };
        self.last = Some(answer);
        self.stage = Stage::Ready;
        self.outstanding = false;
        answer
    }

    /// The actual revision of this file, read in the serialized stream.
    /// Keep it exclusive through publication. None means ready to publish.
    pub fn accept(&mut self, order: Order, current: u64) -> Result<Option<Answer>, Error> {
        self.admit(order.ticket)?;
        if current != order.save.base {
            return Ok(Some(self.settle(order.ticket, Evidence::Refused(Reason::Changed))));
        }
        self.base = current;
        self.stage = Stage::Checked;
        Ok(None)
    }

    /// A shortage discovered before any write or flush for this Finish.
    pub fn refuse(&mut self, ticket: Ticket) -> Result<Answer, Error> {
        let Stage::Checked = self.stage else { return Err(Error::Blocked) };
        if !self.current(ticket) {
            return Err(Error::Stale);
        }
        Ok(self.settle(ticket, Evidence::Refused(Reason::NoSpace)))
    }

    /// Call BEFORE the very first write or flush, including a content flush.
    pub fn publish(&mut self, ticket: Ticket) -> Result<(), Error> {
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
    pub fn confirm(&mut self, ticket: Ticket, revision: u64) -> Result<Answer, Error> {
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
    pub fn probe(&mut self, ticket: Ticket) -> Result<Answer, Error> {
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
    pub fn doubt(&mut self) {
        self.stage = Stage::Doubt;
        self.last = None;
    }

    /// Desk or storage death requires recovery. Driver loss during an
    /// outstanding operation requires the stronger, boot-long interlock.
    /// Carry the outstanding bit even across an interrupted recovery.
    pub fn end(&mut self, driver_lost: bool) {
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
    pub fn barrier(&mut self, birth: u64) -> Result<(), Error> {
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
    pub fn recovered(&mut self, birth: u64) -> Result<Recovery, Error> {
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
