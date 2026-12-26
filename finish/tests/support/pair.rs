//! Test transport. Hold real opaque messages and delay, lose or replay them.
//! The independent history supplies external facts, never internal transitions.
use super::history::{Client, Event, History, Message, Reply, Told};
use crate::*;

// Use the public wire boundary in both directions, even in the host model.
macro_rules! across {
    ($kind:ident, $value:expr) => {{
        let value = $value;
        let mut bytes = [0u8; crate::$kind::SIZE];
        value.encode(&mut bytes).unwrap();
        let delivered = crate::$kind::decode(&bytes).unwrap();
        assert_eq!(value, delivered);
        delivered
    }};
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Transit {
    drafts: [Option<Draft>; 2],
    order: Option<Order>,
    answer: Option<Answer>,
    late: Option<(Order, Answer)>,
}

#[derive(Clone)]
pub struct Pair {
    desk: Desk,
    store: Storage,
    drafts: [Option<Draft>; 2],
    order: Option<Order>,
    answer: Option<Answer>,
    late: Option<(Order, Answer)>,
    shown: [Option<(Report, Target, bool)>; 2],
}

fn owner(i: usize) -> u64 {
    i as u64 + 1
}
fn grant(i: usize) -> u64 {
    i as u64 + 31
}

fn save(i: usize, base: u64, edits: u64) -> Save {
    Save { owner: owner(i), grant: grant(i), file: 11, base, edits, bytes: 2 }
}

impl Pair {
    pub fn transit(&self) -> Transit {
        Transit { drafts: self.drafts, order: self.order, answer: self.answer, late: self.late }
    }

    pub fn new() -> Self {
        Self {
            desk: Desk::new(1).unwrap(),
            store: Storage::new(1).unwrap(),
            drafts: [None; 2],
            order: None,
            answer: None,
            late: None,
            shown: [None; 2],
        }
    }

    fn display(&mut self, h: &History, i: usize, report: Report, equal: bool) {
        if h.clients[i] != Client::Gone {
            let report = across!(Report, report);
            assert_eq!(report.draft(), self.drafts[i].unwrap());
            let target = Target::Verified { draft: report.draft(), file: 11, revision: h.revision, equal };
            self.shown[i] = Some((report, target, self.desk.gate() == Gate::Doubt));
        }
    }

    pub fn step(&mut self, before: &History, event: Event, after: &History) {
        use Event::*;
        match event {
            Begin(i) | LostBegin(i) => {
                self.shown[i] = None;
                let stamp = before.stream * 1_000_000 + (before.allocated + 1) * 10 + i as u64;
                let d = self.desk.begin(save(i, before.revision, stamp), before.revision, true).unwrap();
                let d = across!(Draft, d);
                if let Some(old) = self.drafts[i] {
                    assert!(self.desk.cancel(owner(i), old).is_err());
                }
                self.drafts[i] = Some(d);
                if event == LostBegin(i) {
                    self.desk.cancel(owner(i), d).unwrap();
                }
            }
            Piece(i) | LostPiece(i) => {
                let Client::Sending(n) = before.clients[i] else { unreachable!() };
                let d = self.drafts[i].unwrap();
                self.desk.send(owner(i), d, n as usize, 1).unwrap();
                if event == LostPiece(i) {
                    self.desk.cancel(owner(i), d).unwrap();
                }
            }
            LostFinish(i) => {
                let d = self.drafts[i].unwrap();
                let report = self.desk.cancel(owner(i), d).unwrap();
                self.display(after, i, report, false);
                assert!(self.desk.take(owner(i), d, grant(i), before.stamp(i)).is_err());
            }
            Abandon(i) => self.desk.abandon(owner(i), grant(i)),
            Exit(i) => {
                self.desk.exit(owner(i));
                self.shown[i] = None;
            }
            Take(i) => {
                self.desk.take(owner(i), self.drafts[i].unwrap(), grant(i), before.stamp(i)).unwrap();
                self.order = None;
                self.answer = None;
            }
            Forward => {
                let order = self.desk.forward().unwrap();
                let i = before.owner.unwrap();
                assert_eq!(order.save(), save(i, before.base[i], before.stamp(i)));
                assert_eq!(order.ticket().serial(), after.sent);
                assert_eq!(order.ticket().stream(), before.stream);
                self.order = Some(across!(Order, order));
            }
            LoseOrder => {} // The transport drops it. Desk still waits.
            Compare => {
                self.answer = self.store.accept(self.order.unwrap(), before.revision).unwrap();
                assert_eq!(self.answer.is_some(), matches!(after.message, Message::ToDesk(_)));
            }
            Refuse => self.answer = Some(self.store.refuse(self.order.unwrap().ticket()).unwrap()),
            Publish => self.store.publish(self.order.unwrap().ticket()).unwrap(),
            Confirm => {
                self.answer = Some(self.store.confirm(self.order.unwrap().ticket(), after.revision).unwrap())
            }
            WriteFailed | FlushFailed | ExternalDoubt => {
                self.store.doubt();
                self.desk.doubt();
            }
            Answer | LostToEdit => {
                let answer = self.answer.take().unwrap();
                let report = self.desk.receive(answer).unwrap();
                self.late = Some((self.order.unwrap(), answer));
                let report = if event == LostToEdit { report.without_attribution() } else { report };
                self.display(after, before.owner.unwrap(), report, before.published);
            }
            LoseAnswer => self.answer = None,
            OrderProbe => {
                self.answer = Some(self.store.probe(across!(Ticket, self.order.unwrap().ticket())).unwrap())
            }
            StorageEnds | DeskEnds | DriverEnds => {
                if let (Some(o), Some(a)) = (self.order, self.answer.take()) {
                    self.late = Some((o, a));
                }
                self.store.end(event == DriverEnds);
                self.desk.end();
                let mark = match self.store.stage() {
                    Stage::Doubt => Mark::Doubt,
                    _ if self.store.outstanding() => Mark::Outstanding,
                    _ => Mark::Clean,
                };
                self.store = Storage::replacement(before.last_birth, mark).unwrap();
                if event != StorageEnds {
                    self.desk = Desk::replacement(before.last_birth, mark == Mark::Doubt).unwrap();
                } else if mark == Mark::Doubt {
                    self.desk.doubt();
                }
            }
            StartBarrier => {
                self.desk.expect(after.last_birth).unwrap();
                self.store.barrier(after.last_birth).unwrap();
            }
            Recover(new) => {
                let proof = self.store.recovered(before.last_birth).unwrap();
                let mut report = self.desk.reconnect(across!(Recovery, proof)).unwrap();
                assert_eq!(report.is_some(), before.owner.is_some() && !before.desk_lost);
                if let Some(i) = before.owner {
                    if before.desk_lost && before.clients[i] != Client::Gone {
                        let d = across!(Draft, self.drafts[i].unwrap());
                        let saved = save(i, before.base[i], before.stamp(i));
                        report = Some(self.desk.settled(owner(i), d, saved).unwrap());
                    }
                }
                if let Some(report) = report {
                    self.display(after, before.owner.unwrap(), report, before.published || new);
                }
            }
        }
        if let Some(a) = self.answer {
            self.answer = Some(across!(Answer, a));
        }
        if let Some(i) = after.owner {
            let draft = self.drafts[i].unwrap();
            let report = self.desk.status(owner(i), draft);
            assert_eq!(self.desk.status(owner(1 - i), draft), None);
            if after.desk_lost {
                assert!(report.is_none());
                if let Some((_, _, doubt)) = &mut self.shown[i] {
                    *doubt = self.desk.gate() == Gate::Doubt;
                }
            } else {
                let report = report.unwrap();
                assert_eq!(report.save(), save(i, after.base[i], after.stamp(i)));
                self.display(after, i, report, false);
            }
        }
        self.check(after);
    }

    fn check(&self, h: &History) {
        use Message::*;
        let (gate, stage) = match h.message {
            NoneYet => (Gate::Ready, Stage::Ready),
            AtDesk => (Gate::Taken, Stage::Ready),
            ToStore | Missing | ToDesk(_) | Unanswered(_) => (Gate::Sent, Stage::Ready),
            Compared => (Gate::Sent, Stage::Checked),
            Writing => (Gate::Sent, Stage::Publishing),
            Restart => (Gate::Recovering, Stage::Restart),
            Barrier => (Gate::Recovering, Stage::Barrier),
            Doubt | IssuedBeforeDoubt(_) => (Gate::Doubt, Stage::Doubt),
        };
        assert_eq!((self.desk.gate(), self.store.stage()), (gate, stage), "{h:?}");
        assert_eq!(self.desk.stream(), h.desk_birth);
        assert_eq!(self.store.stream(), h.store_birth);
        assert_eq!(self.store.highest(), h.seen);
        assert_eq!(self.store.outstanding(), h.outstanding);
        let mut bytes = if h.owner.is_some() && !h.desk_lost { 2 } else { 0 };
        for i in 0..2 {
            if let Some(d) = self.drafts[i] {
                assert_eq!(self.desk.status(owner(i), d).is_some(), h.owner == Some(i) && !h.desk_lost);
            }
            if let Client::Sending(n) = h.clients[i] {
                let d = self.drafts[i].unwrap();
                assert_eq!((d.stream(), d.number()), (h.stream, h.drafts[i]));
                assert_eq!(self.desk.progress(owner(i), d), Ok(n as usize));
                bytes += 2;
            } else if let Some(d) = self.drafts[i] {
                assert!(self.desk.progress(owner(i), d).is_err());
            }
            assert_eq!(self.shown[i].is_some(), h.notices[i].is_some());
            if let Some((report, target, doubt)) = self.shown[i] {
                let notice = h.notices[i].unwrap();
                assert_eq!(report.save().edits, notice.stamp);
                assert_eq!(report.save().owner, owner(i));
                let row = match report.row(doubt, target) {
                    Row::Saved(r) => Told::Saved(r),
                    Row::NotSaved(_) => Told::Refused,
                    Row::OnDisk(r) => Told::Equal(r),
                    Row::Earlier => Told::Earlier,
                    Row::Changed => Told::Changed,
                    Row::Pending => Told::Pending,
                    Row::Doubt => Told::Doubt,
                    Row::Deleted => unreachable!(),
                };
                assert_eq!(row, notice.row, "{h:?}");
                let clean = matches!(notice.row, Told::Saved(_) | Told::Equal(_));
                assert_eq!(report.dirty(notice.stamp, doubt, target), !clean);
                let mut typed = *h;
                typed.type_more(i);
                if typed.notices[i].unwrap().typed {
                    assert!(report.dirty(notice.stamp + 1, doubt, target));
                }
            }
        }
        assert_eq!(self.desk.reserved(), bytes);
        if let ToDesk(expected) | IssuedBeforeDoubt(expected) = h.message {
            let evidence = match expected {
                Reply::Confirmed => Evidence::Confirmed(h.revision),
                Reply::Refused => Evidence::Refused(Reason::NoSpace),
                Reply::NeverBegan => Evidence::Refused(Reason::NeverBegan),
                Reply::Changed => Evidence::Refused(Reason::Changed),
            };
            assert_eq!(self.answer.unwrap().evidence, evidence);
        }
    }

    // Refused operations and replay are self-loops. Check them at each
    // reachable state without expanding the graph with duplicate nodes.
    pub fn challenge(&self, h: &History) -> [usize; 2] {
        let mut p = self.clone();
        let mut replay = [0; 2];
        if let Some((order, answer)) = p.late {
            replay[usize::from(order.ticket().stream() != h.stream)] = 1;
            assert!(p.store.accept(order, h.revision).is_err());
            assert!(p.desk.receive(answer).is_err());
        }
        if let Some(o) = p.order {
            if o.ticket().stream() != h.stream || o.ticket().serial() <= h.seen {
                assert!(p.store.accept(o, h.revision).is_err());
            }
            if matches!(h.message, Message::Writing | Message::Compared) {
                assert!(p.store.probe(o.ticket()).is_err());
            }
            if h.message == Message::Writing {
                assert!(p.store.refuse(o.ticket()).is_err());
            }
        }
        if h.message != Message::AtDesk {
            assert!(p.desk.forward().is_err());
        }
        if h.message != Message::NoneYet {
            assert!(p.desk.begin(save(0, h.revision, 1), h.revision, true).is_err());
            for i in 0..2 {
                if let Some(d) = p.drafts[i] {
                    let at = p.desk.progress(owner(i), d).unwrap_or(0);
                    assert!(p.desk.send(owner(i), d, at, 1).is_err());
                    assert!(p.desk.take(owner(i), d, grant(i), h.stamp(i)).is_err());
                }
            }
        }
        if matches!(h.message, Message::Doubt | Message::IssuedBeforeDoubt(_)) {
            p.desk.end();
            p.store.end(false);
            assert!(p.store.barrier(h.last_birth + 1).is_err());
            assert!(p.store.recovered(h.last_birth).is_err());
        }
        p.check(h);
        replay
    }
}
