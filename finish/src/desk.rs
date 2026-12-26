use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Ready,
    Taken,
    Sent,
    Recovering,
    Doubt,
}

#[derive(Clone, Copy, Debug)]
struct Partial {
    number: u64,
    save: Save,
    got: usize,
}

/// A sum that stays right in any state, also one that can't come about.
fn plus(a: usize, b: usize) -> usize
    //@ ensures { a ≤ result }
{
    if b > usize::MAX - a {
        return usize::MAX;
    }
    a + b
}

#[cfg_attr(test, derive(Clone))]
pub struct Desk {
    stream: u64,
    allocated: u64,
    issued: u64,
    drafts: [Option<Partial>; DRAFTS],
    gate: Gate,
    active: Option<Order>,
    // External doubt can race a confirmation already issued on this stream.
    // Ending the service invalidates that exception too.
    in_flight: bool,
    birth: u64,
    awaiting: bool,
}

impl Desk {
    /// Cold, healthy start only. Use end and reconnect for service loss.
    pub fn new(stream: u64) -> Result<Self, Error>
        //@ ensures { (it : types.desk-Desk) → result ≡ Ok it → (it.gate ≡ types.desk-Gate.Ready) × (it.stream ≡ stream) × (it.birth ≡ stream) × (it.active ≡ None) × (it.in_flight ≡ false) × (it.awaiting ≡ false) × (stream ≢ 0) × specs.IsEmpty it.drafts }
        //@ ensures runs { (it : types.desk-Desk) → result ≡ Ok it → (s : specs.Sent) (d : specs.Dropped) → specs.OldOnly s d stream → specs.Runs it s d }
    {
        if stream == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            stream,
            allocated: 0,
            issued: 0,
            drafts: [None; DRAFTS],
            gate: Gate::Ready,
            active: None,
            in_flight: false,
            birth: stream,
            awaiting: false,
        })
    }

    /// Desk loss also ends storage. Both sides use the same highest birth
    /// ever tried for the disk. Even a clean mark requires a new barrier.
    pub fn replacement(last_birth: u64, in_doubt: bool) -> Result<Self, Error>
        //@ ensures runs { (it : types.desk-Desk) → result ≡ Ok it → (s : specs.Sent) (d : specs.Dropped) → specs.UpToBirth s d last_birth → specs.Runs it s d }
        //@ ensures shut { (it : types.desk-Desk) → result ≡ Ok it → (it.gate ≡ types.desk-Gate.Recovering) ⊎ (it.gate ≡ types.desk-Gate.Doubt) }
        //@ ensures doubt { (it : types.desk-Desk) → result ≡ Ok it → in_doubt ≡ true → it.gate ≡ types.desk-Gate.Doubt }
    {
        let mut desk = Self::new(last_birth)?;
        desk.gate = if in_doubt { Gate::Doubt } else { Gate::Recovering };
        Ok(desk)
    }

    pub fn gate(&self) -> Gate
        //@ ensures { result ≡ self.now.gate }
    {
        self.gate
    }
    pub fn stream(&self) -> u64
        //@ ensures { result ≡ self.now.stream }
    {
        self.stream
    }

    fn ready(&self) -> Result<(), Error>
        //@ ensures { result ≡ Ok tt → self.now.gate ≡ types.desk-Gate.Ready }
    {
        match self.gate {
            Gate::Ready => Ok(()),
            Gate::Taken | Gate::Sent => Err(Error::Busy),
            _ => Err(Error::Blocked),
        }
    }

    fn find(&self, owner: u64, draft: Draft) -> Result<usize, Error>
        //@ ensures { (i : ℕ) → result ≡ Ok i → (draft.stream ≡ self.now.stream) × ((p : types.desk-Partial) × (specs.row_at self.now.drafts i ≡ Some p) × (p.save.owner ≡ owner) × (p.number ≡ draft.number)) }
    {
        if self.stream != draft.stream {
            return Err(Error::Stale);
        }
        let mut i = 0;
        while i < DRAFTS {
            if let Some(Some(p)) = self.drafts.get(i) {
                if p.save.owner == owner && p.number == draft.number {
                    return Ok(i);
                }
            }
            i += 1;
        }
        Err(Error::Stale)
    }

    pub fn progress(&self, owner: u64, draft: Draft) -> Result<usize, Error> {
        let i = self.find(owner, draft)?;
        match self.drafts.get(i) {
            Some(Some(p)) => Ok(p.got),
            _ => Err(Error::Stale),
        }
    }

    /// Logical bytes including any frozen save, which is now held by the
    /// service even if its client has gone. At most DRAFTS * MAX_BYTES.
    pub fn reserved(&self) -> usize {
        let mut total = match self.active {
            Some(o) => o.save.bytes,
            None => 0,
        };
        let mut i = 0;
        while i < DRAFTS {
            if let Some(Some(p)) = self.drafts.get(i) {
                total = plus(total, p.save.bytes);
            }
            i += 1;
        }
        total
    }

    /// Caller has authenticated this file grant and checked physical space,
    /// including the previous version. Failed replacement keeps the old draft.
    pub fn begin(&mut self, save: Save, current: u64, space: bool) -> Result<Draft, Error>
        //@ ensures yes { (draft : types.Draft) → result ≡ Ok draft → (self.old.gate ≡ types.desk-Gate.Ready) × (current ≡ save.base) × (space ≡ true) × ((s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → (specs.WasSent draft s → ⊥) × (specs.In draft d → ⊥) × specs.Runs self.new s d) }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
        //@ ensures row { (draft : types.Draft) → result ≡ Ok draft → (at : ℕ) × specs.MayTake self.old.drafts save.owner at × (draft ≡ record { stream = self.old.stream; number = self.old.allocated + 1 }) × (self.new ≡ record self.old { allocated = self.old.allocated + 1; drafts = specs.sets self.old.drafts at (Some (record { number = self.old.allocated + 1; save = save; got = 0 })) }) }
    {
        self.ready()?;
        if !valid(save) {
            return Err(Error::Invalid);
        }
        if current != save.base {
            return Err(Error::Changed);
        }
        if !space {
            return Err(Error::NoSpace);
        }
        if self.allocated == u64::MAX {
            return Err(Error::Full);
        }
        let mut free = DRAFTS;
        let mut used = 0;
        let mut i = 0;
        while i < DRAFTS {
            match self.drafts.get(i) {
                Some(Some(p)) if p.save.owner == save.owner => free = i,
                Some(Some(p)) => used = plus(used, p.save.bytes),
                Some(None) if free == DRAFTS => free = i,
                _ => {}
            }
            i += 1;
        }
        if used > RESERVED || save.bytes > RESERVED - used {
            return Err(Error::Full);
        }
        let Some(row) = self.drafts.get_mut(free) else { return Err(Error::Full) };
        self.allocated += 1;
        *row = Some(Partial { save, number: self.allocated, got: 0 });
        Ok(Draft { stream: self.stream, number: self.allocated })
    }

    /// Report a staged piece. A bad piece drops only the identified draft.
    pub fn send(&mut self, owner: u64, draft: Draft, offset: usize, size: usize) -> Result<(), Error>
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures counted { result ≡ Ok tt → (at : ℕ) × (p : types.desk-Partial) × (specs.row_at self.old.drafts at ≡ Some p) × (p.save.owner ≡ owner) × (p.number ≡ draft.number) × (draft.stream ≡ self.old.stream) × (offset ≡ p.got) × (size ≢ 0) × ((p.got + size) ≤ p.save.bytes) × (self.new ≡ record self.old { drafts = specs.sets self.old.drafts at (Some (record p { got = p.got + size })) }) }
        //@ ensures same { (e : types.Error) → result ≡ Err e → (self.new ≡ self.old) ⊎ ((at : ℕ) × (p : types.desk-Partial) × (specs.row_at self.old.drafts at ≡ Some p) × (p.save.owner ≡ owner) × (p.number ≡ draft.number) × (draft.stream ≡ self.old.stream) × (self.new ≡ record self.old { drafts = specs.sets self.old.drafts at None })) }
    {
        self.ready()?;
        let i = self.find(owner, draft)?;
        let Some(row) = self.drafts.get_mut(i) else { return Err(Error::Stale) };
        let Some(p) = row else { return Err(Error::Stale) };
        if !fits(p.got, p.save.bytes, offset, size) {
            *row = None;
            return Err(Error::WrongPiece);
        }
        p.got += size;
        Ok(())
    }

    /// Drop an unfinished save after lost pieces or a Finish never taken.
    /// Only actual removal proves NotTaken. A missing draft proves nothing.
    pub fn cancel(&mut self, owner: u64, draft: Draft) -> Result<Report, Error>
        //@ ensures yes { (r : types.Report) → result ≡ Ok r → (r.draft ≡ draft) × (r.save.owner ≡ owner) × (r.evidence ≡ types.Evidence.Refused types.Reason.NotTaken) × ((s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → (specs.WasSent draft s → ⊥) × specs.Runs self.new s (specs.also draft d)) }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
        //@ ensures row { (r : types.Report) → result ≡ Ok r → (at : ℕ) × (p : types.desk-Partial) × (specs.row_at self.old.drafts at ≡ Some p) × (p.save.owner ≡ owner) × (p.number ≡ draft.number) × (draft.stream ≡ self.old.stream) × (r.save ≡ p.save) × (self.new ≡ record self.old { drafts = specs.sets self.old.drafts at None }) }
    {
        let i = self.find(owner, draft)?;
        let Some(row) = self.drafts.get_mut(i) else { return Err(Error::Stale) };
        let Some(p) = *row else { return Err(Error::Stale) };
        *row = None;
        Ok(Report { draft, save: p.save, evidence: Evidence::Refused(Reason::NotTaken) })
    }

    pub fn exit(&mut self, owner: u64)
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures gone { specs.HasNone self.new.drafts owner 0 }
        //@ ensures only { specs.Clears self.old.drafts self.new.drafts owner 0 }
        //@ ensures rest { self.new ≡ record self.old { drafts = self.new.drafts } }
    {
        self.remove(owner, 0);
    }

    pub fn abandon(&mut self, owner: u64, grant: u64)
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures gone { grant ≢ 0 → specs.HasNone self.new.drafts owner grant }
        //@ ensures only { (grant ≡ 0 → self.new ≡ self.old) × specs.Clears self.old.drafts self.new.drafts owner grant }
        //@ ensures rest { self.new ≡ record self.old { drafts = self.new.drafts } }
    {
        if grant != 0 {
            self.remove(owner, grant);
        }
    }

    fn remove(&mut self, owner: u64, grant: u64)
        //@ ensures rest { self.new ≡ record self.old { drafts = self.new.drafts } }
        //@ ensures gone { specs.HasNone self.new.drafts owner grant }
        //@ ensures only { specs.Clears self.old.drafts self.new.drafts owner grant }
    {
        let mut i = 0;
        while i < DRAFTS {
            if let Some(row) = self.drafts.get_mut(i) {
                if let Some(p) = row {
                    if p.save.owner == owner && (grant == 0 || grant == p.save.grant) {
                        *row = None;
                    }
                }
            }
            i += 1;
        }
    }

    /// Take the question only with the current change right, the same text
    /// and all bytes staged. From this point cancellation cannot reach it.
    pub fn take(&mut self, owner: u64, draft: Draft, grant: u64, edits: u64) -> Result<(), Error>
        //@ ensures yes { result ≡ Ok tt → (self.old.gate ≡ types.desk-Gate.Ready) × ((at : ℕ) × (p : types.desk-Partial) × (specs.row_at self.old.drafts at ≡ Some p) × (p.save.owner ≡ owner) × (p.number ≡ draft.number) × (draft.stream ≡ self.old.stream) × (p.save.grant ≡ grant) × (p.save.edits ≡ edits) × (p.got ≡ p.save.bytes) × (self.new ≡ record self.old { issued = self.old.issued + 1; drafts = specs.sets self.old.drafts at None; gate = types.desk-Gate.Taken; active = Some (record { ticket = record { stream = self.old.stream; serial = self.old.issued + 1 }; draft = draft; save = p.save }) })) }
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        self.ready()?;
        let i = self.find(owner, draft)?;
        let Some(row) = self.drafts.get_mut(i) else { return Err(Error::Stale) };
        let Some(p) = *row else { return Err(Error::Stale) };
        if p.save.grant != grant {
            return Err(Error::NoRight);
        }
        if p.save.edits != edits {
            return Err(Error::Changed);
        }
        if p.got != p.save.bytes {
            return Err(Error::Incomplete);
        }
        if self.issued == u64::MAX {
            return Err(Error::Full);
        }
        self.issued += 1;
        let ticket = Ticket { stream: self.stream, serial: self.issued };
        *row = None;
        self.active = Some(Order { ticket, draft, save: p.save });
        self.gate = Gate::Taken;
        Ok(())
    }

    /// The caller retains the order for a probe, never to send it again.
    pub fn forward(&mut self) -> Result<Order, Error>
        //@ ensures yes { (o : types.Order) → result ≡ Ok o → (self.old.gate ≡ types.desk-Gate.Taken) × (self.old.active ≡ Some o) × (self.new ≡ record self.old { gate = types.desk-Gate.Sent; in_flight = true }) × ((s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.IsNew o s × (specs.In o.draft d → ⊥) × specs.Runs self.new (specs.sending o s) d) }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
    {
        let Gate::Taken = self.gate else { return Err(Error::Blocked) };
        let Some(order) = self.active else { return Err(Error::Stale) };
        self.gate = Gate::Sent;
        self.in_flight = true;
        Ok(order)
    }

    /// A timeout, local status, or missing answer changes no state.
    pub fn status(&self, owner: u64, draft: Draft) -> Option<Report>
        //@ ensures { (r : types.Report) → result ≡ Some r → (r.save.owner ≡ owner) × (r.draft ≡ draft) × ((r.evidence ≡ types.Evidence.Pending) ⊎ (r.evidence ≡ types.Evidence.Doubt)) × ((o : types.Order) × (self.now.active ≡ Some o) × (r.draft ≡ o.draft) × (r.save ≡ o.save)) }
        //@ ensures doubt { (r : types.Report) → result ≡ Some r → self.now.gate ≡ types.desk-Gate.Doubt → r.evidence ≡ types.Evidence.Doubt }
    {
        let o = self.active?;
        if owner != o.save.owner || draft.stream != o.draft.stream || draft.number != o.draft.number {
            return None;
        }
        let evidence = match self.gate {
            Gate::Doubt => Evidence::Doubt,
            _ => Evidence::Pending,
        };
        Some(Report { draft: o.draft, save: o.save, evidence })
    }

    /// After losing desk, for a save that the editor describes. It may invent
    /// all of it, so take owner, file and grant from the kernel and a present
    /// grant to read, as the header says. Verify continuity of the disk. A
    /// completed barrier excludes older work but cannot identify who wrote
    /// the bytes.
    pub fn settled(&self, owner: u64, draft: Draft, save: Save) -> Result<Report, Error>
        //@ ensures { (r : types.Report) → result ≡ Ok r → (self.now.gate ≡ types.desk-Gate.Ready) × (draft.stream < self.now.stream) × (r.draft ≡ draft) × (r.save ≡ save) × (save.owner ≡ owner) × (r.evidence ≡ types.Evidence.Settled) }
    {
        self.ready()?;
        if draft.stream >= self.stream {
            return Err(Error::Stale);
        }
        if !valid(save) {
            return Err(Error::Invalid);
        }
        if save.owner != owner {
            return Err(Error::NoRight);
        }
        Ok(Report { draft, save, evidence: Evidence::Settled })
    }

    pub fn receive(&mut self, answer: Answer) -> Result<Report, Error>
        //@ ensures yes { (r : types.Report) → result ≡ Ok r → (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → (o : types.Order) × specs.Amid o s × (answer.ticket ≡ o.ticket) × (r.draft ≡ o.draft) × (r.save ≡ o.save) × (r.evidence ≡ answer.evidence) }
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
        //@ ensures opens { (r : types.Report) → result ≡ Ok r → (self.old.in_flight ≡ true) × (self.new ≡ record self.old { gate = self.new.gate; active = None; in_flight = false }) × (((self.old.gate ≡ types.desk-Gate.Sent) × (self.new.gate ≡ types.desk-Gate.Ready)) ⊎ (self.new.gate ≡ self.old.gate)) }
    {
        if !self.in_flight {
            return Err(Error::Stale);
        }
        let Some(o) = self.active else { return Err(Error::Stale) };
        if answer.ticket.stream != self.stream || answer.ticket.serial != o.ticket.serial {
            return Err(Error::Stale);
        }
        self.active = None;
        self.in_flight = false;
        if let Gate::Sent = self.gate {
            self.gate = Gate::Ready;
        }
        Ok(Report { draft: o.draft, save: o.save, evidence: answer.evidence })
    }

    /// Losing either service invalidates all drafts, but is not settlement.
    pub fn end(&mut self)
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures shut { (self.new.gate ≡ types.desk-Gate.Recovering) ⊎ (self.new.gate ≡ types.desk-Gate.Doubt) }
        //@ ensures rest { (self.new ≡ record self.old { drafts = self.new.drafts; gate = self.new.gate; in_flight = false; awaiting = false }) × specs.IsEmpty self.new.drafts }
    {
        self.drafts = [None; DRAFTS];
        self.in_flight = false;
        self.awaiting = false;
        if let Gate::Doubt = self.gate {
            return;
        }
        self.gate = Gate::Recovering;
    }

    pub fn doubt(&mut self)
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures now { (self.new ≡ record self.old { drafts = self.new.drafts; gate = types.desk-Gate.Doubt }) × specs.IsEmpty self.new.drafts }
    {
        self.drafts = [None; DRAFTS];
        self.gate = Gate::Doubt;
    }

    /// Register the replacement birth before starting its storage barrier.
    /// An interrupted barrier, even one with a delayed success, cannot
    /// speak for the next replacement.
    pub fn expect(&mut self, birth: u64) -> Result<(), Error>
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
        //@ ensures yes { result ≡ Ok tt → (self.old.gate ≡ types.desk-Gate.Recovering) × (self.old.awaiting ≡ false) × (self.old.birth < birth) × (self.new ≡ record self.old { birth = birth; awaiting = true }) }
    {
        let Gate::Recovering = self.gate else { return Err(Error::Blocked) };
        if self.awaiting || birth <= self.birth {
            return Err(Error::Stale);
        }
        self.birth = birth;
        self.awaiting = true;
        Ok(())
    }

    pub fn reconnect(&mut self, proof: Recovery) -> Result<Option<Report>, Error>
        //@ ensures runs { (s : specs.Sent) (d : specs.Dropped) → specs.Runs self.old s d → specs.Runs self.new s d }
        //@ ensures doubt { self.old.gate ≡ types.desk-Gate.Doubt → self.new.gate ≡ types.desk-Gate.Doubt }
        //@ ensures yes { (it : Option types.Report) → result ≡ Ok it → (self.old.gate ≡ types.desk-Gate.Recovering) × (self.old.awaiting ≡ true) × (proof.new ≡ self.old.birth) × (self.old.stream ≤ proof.old) × (self.new.gate ≡ types.desk-Gate.Ready) × (self.new.stream ≡ proof.new) × (self.new.active ≡ None) }
        //@ ensures settled { (r : types.Report) → result ≡ Ok (Some r) → (r.evidence ≡ types.Evidence.Settled) × ((o : types.Order) × (self.old.active ≡ Some o) × (r.draft ≡ o.draft) × (r.save ≡ o.save)) }
        //@ ensures same { (e : types.Error) → result ≡ Err e → self.new ≡ self.old }
        //@ ensures none { result ≡ Ok None → self.old.active ≡ None }
    {
        let Gate::Recovering = self.gate else { return Err(Error::Blocked) };
        if !self.awaiting || proof.new != self.birth || proof.old < self.stream {
            return Err(Error::Stale);
        }
        let report = match self.active {
            Some(o) => Some(Report { draft: o.draft, save: o.save, evidence: Evidence::Settled }),
            None => None,
        };
        self.stream = proof.new;
        self.awaiting = false;
        self.allocated = 0;
        self.issued = 0;
        self.gate = Gate::Ready;
        self.active = None;
        Ok(report)
    }
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn last_draft_and_last_dispatch_never_wrap() {
        let mut d = Desk::new(u64::MAX).unwrap();
        let save = Save { owner: 1, grant: 2, file: 3, base: 4, edits: u64::MAX, bytes: 0 };
        d.allocated = u64::MAX - 1;
        let id = d.begin(save, 4, true).unwrap();
        assert_eq!(id.number(), u64::MAX);
        assert_eq!(d.begin(save, 4, true), Err(Error::Full));
        d.issued = u64::MAX;
        assert_eq!(d.take(1, id, 2, u64::MAX), Err(Error::Full));
        assert_eq!(d.progress(1, id), Ok(0));
        d.issued -= 1;
        d.take(1, id, 2, u64::MAX).unwrap();
        assert_eq!(d.forward().unwrap().ticket().serial(), u64::MAX);
        d.end();
        assert_eq!(d.expect(1), Err(Error::Stale));
    }
}
