//! Independent small world for section 5. A scheduler carries the messages.
//! A file is a revision number. A client has two one-byte pieces. A committed
//! version survives restart. A crash during publication can recover either
//! version. No state is imported from the implementation.
//! The graph leaves out multiple files, more than two owners, independent
//! delivery delays between the two end notifications and byte-level media
//! faults. It orders ends before replacement. Only the long runs allow
//! repeated starts per editor. Overlaps, sizes and malformed wire inputs
//! are covered by named tests outside this graph.
use Client::*;
use Event::*;
use Message::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Client {
    New,
    Sending(u8),
    Done,
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reply {
    Changed,
    Refused,
    Confirmed,
    NeverBegan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Message {
    NoneYet,
    AtDesk,
    ToStore,
    Missing,
    Compared,
    Writing,
    ToDesk(Reply),
    Unanswered(Reply),
    Restart,
    Barrier,
    IssuedBeforeDoubt(Reply),
    Doubt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Begin(usize),
    Piece(usize),
    LostBegin(usize),
    LostPiece(usize),
    LostFinish(usize),
    Abandon(usize),
    Exit(usize),
    Take(usize),
    Forward,
    LoseOrder,
    Compare,
    Refuse,
    Publish,
    Confirm,
    WriteFailed,
    LoseAnswer,
    Answer,
    LostToEdit,
    OrderProbe,
    StorageEnds,
    DeskEnds,
    DriverEnds,
    StartBarrier,
    FlushFailed,
    ExternalDoubt,
    Recover(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Told {
    Pending,
    Doubt,
    Saved(u64),
    Refused,
    Equal(u64),
    Earlier,
    Changed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Notice {
    pub row: Told,
    pub stamp: u64,
    pub typed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct History {
    pub notices: [Option<Notice>; 2],
    pub last_birth: u64,
    pub desk_birth: u64,
    pub store_birth: u64,
    pub desk_lost: bool,
    pub outstanding: bool,
    pub published: bool,
    pub clients: [Client; 2],
    pub message: Message,
    pub owner: Option<usize>,
    pub revision: u64,
    pub base: [u64; 2],
    pub sent: u64,
    pub seen: u64,
    pub stream: u64,
    pub may_have_written: bool,
    pub allocated: u64,
    pub drafts: [u64; 2],
    pub interruptions: u8,
}

impl History {
    pub fn new() -> Self {
        Self {
            clients: [New; 2],
            notices: [None; 2],
            last_birth: 1,
            desk_birth: 1,
            store_birth: 1,
            desk_lost: false,
            outstanding: false,
            published: false,
            message: NoneYet,
            owner: None,
            revision: 1,
            base: [0; 2],
            sent: 0,
            seen: 0,
            stream: 1,
            may_have_written: false,
            allocated: 0,
            drafts: [0; 2],
            interruptions: 0,
        }
    }

    pub fn stamp(&self, i: usize) -> u64 {
        // Distinct per draft, even for two clients saving identical bytes.
        self.stream * 1_000_000 + self.drafts[i] * 10 + i as u64
    }

    fn tell(&mut self, i: usize, row: Told) {
        if self.clients[i] != Gone {
            let stamp = match self.notices[i] {
                Some(n) => n.stamp,
                None => self.stamp(i),
            };
            self.notices[i] = Some(Notice { stamp, row, typed: false });
        }
    }

    // Typing once after delivery covers any number of further edits. It
    // changes only the display, so check this branch at every delivery
    // rather than multiplying the service graph by two independent flags.
    pub fn type_more(&mut self, i: usize) {
        if let Some(n) = &mut self.notices[i] {
            if !matches!(n.row, Told::Pending) {
                n.typed = true;
            }
        }
    }

    fn discard(&mut self, i: usize) {
        self.clients[i] = Done;
        self.drafts[i] = 0;
        self.base[i] = 0;
    }

    fn free_disk(&mut self) {
        self.message = NoneYet;
        self.owner = None;
        self.published = false;
    }

    // In the finite graph each editor begins at most once and each service
    // can end once, including during recovery. Probe answers can be lost
    // indefinitely. Deduplicate states, never cap the search by step count.
    pub fn events(&self, small: bool) -> Vec<Event> {
        let mut events = Vec::new();
        for (i, &client) in self.clients.iter().enumerate() {
            if client != Gone {
                events.push(Exit(i));
            }
            if let Sending(pieces) = client {
                events.push(Abandon(i));
                if self.message == NoneYet {
                    if pieces == 2 {
                        events.extend([Take(i), LostFinish(i)]);
                    } else {
                        events.extend([Piece(i), LostPiece(i)]);
                    }
                }
            }
            if self.message == NoneYet && (client == New || (!small && client != Gone)) {
                events.extend([Begin(i), LostBegin(i)]);
            }
        }
        match self.message {
            NoneYet | Doubt => {}
            AtDesk => events.push(Forward),
            ToStore => events.extend([LoseOrder, Compare]),
            Missing | Unanswered(_) => events.push(OrderProbe),
            Compared => events.extend([Refuse, Publish]),
            Writing => events.extend([Confirm, WriteFailed]),
            ToDesk(_) => events.extend([Answer, LoseAnswer, LostToEdit]),
            IssuedBeforeDoubt(_) => events.extend([Answer, LoseAnswer, LostToEdit, StorageEnds]),
            Restart => events.push(StartBarrier),
            Barrier => {
                events.push(FlushFailed);
                events.push(Recover(false));
                if self.may_have_written {
                    events.push(Recover(true));
                }
            }
        }
        if !matches!(self.message, Doubt | IssuedBeforeDoubt(_)) {
            events.push(ExternalDoubt);
            for (bit, event) in [(1, StorageEnds), (2, DeskEnds), (4, DriverEnds)] {
                if !small || self.interruptions & bit == 0 {
                    events.push(event);
                }
            }
        }
        events
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Begin(i) | LostBegin(i) => {
                self.allocated += 1;
                self.notices[i] = None;
                self.base[i] = self.revision;
                self.drafts[i] = self.allocated;
                self.clients[i] = Sending(0);
                if event == LostBegin(i) {
                    self.discard(i);
                }
            }
            Piece(i) => {
                let Sending(n) = self.clients[i] else { unreachable!() };
                self.clients[i] = Sending(n + 1);
            }
            LostFinish(i) => {
                self.tell(i, Told::Refused);
                self.discard(i);
            }
            LostPiece(i) | Abandon(i) => self.discard(i),
            Exit(i) => {
                self.clients[i] = Gone;
                self.notices[i] = None;
            }
            Take(i) => {
                self.owner = Some(i);
                self.clients[i] = Done;
                self.message = AtDesk;
                self.tell(i, Told::Pending);
            }
            Forward => {
                self.sent += 1;
                self.message = ToStore;
            }
            LoseOrder => self.message = Missing,
            Compare => {
                self.seen = self.sent;
                let i = self.owner.unwrap();
                self.message = if self.base[i] == self.revision { Compared } else { ToDesk(Reply::Changed) };
            }
            Refuse => self.message = ToDesk(Reply::Refused),
            Publish => {
                self.message = Writing;
                self.outstanding = true;
            }
            Confirm => {
                self.revision += 1;
                self.outstanding = false;
                self.published = true;
                self.message = ToDesk(Reply::Confirmed);
            }
            ExternalDoubt | WriteFailed | FlushFailed => {
                self.message = match self.message {
                    ToDesk(r) => IssuedBeforeDoubt(r),
                    _ => Doubt,
                };
            }
            Answer | LostToEdit => {
                let i = self.owner.unwrap();
                let (r, blocked) = match self.message {
                    ToDesk(r) => (r, false),
                    IssuedBeforeDoubt(r) => (r, true),
                    _ => unreachable!(),
                };
                let row = match (event, r) {
                    (LostToEdit, _) if blocked => Told::Doubt,
                    (LostToEdit, Reply::Confirmed) => Told::Equal(self.revision),
                    (LostToEdit, _) if self.base[i] == self.revision => Told::Earlier,
                    (LostToEdit, _) => Told::Changed,
                    (_, Reply::Confirmed) => Told::Saved(self.revision),
                    _ => Told::Refused,
                };
                self.tell(i, row);
                self.free_disk();
                if blocked {
                    self.message = Doubt;
                }
            }
            LoseAnswer => {
                self.message = match self.message {
                    ToDesk(r) => Unanswered(r),
                    IssuedBeforeDoubt(_) => Doubt,
                    _ => unreachable!(),
                }
            }
            OrderProbe => {
                self.seen = self.sent;
                self.message = match self.message {
                    Unanswered(r) => ToDesk(r),
                    Missing => ToDesk(Reply::NeverBegan),
                    _ => unreachable!(),
                };
            }
            StorageEnds | DeskEnds | DriverEnds => {
                self.interruptions |= match event {
                    StorageEnds => 1,
                    DeskEnds => 2,
                    _ => 4,
                };
                self.may_have_written |= self.message == Writing;
                // The editor still has the original stream and snapshot.
                // New services begin at the highest birth attempted so far.
                self.store_birth = self.last_birth;
                self.seen = 0;
                self.sent = 0;
                if event != StorageEnds {
                    self.desk_birth = self.last_birth;
                    self.desk_lost = true;
                }
                self.message = if (event == DriverEnds && self.outstanding)
                    || matches!(self.message, IssuedBeforeDoubt(_))
                {
                    Doubt
                } else {
                    Restart
                };
                if self.message == Doubt {
                    self.outstanding = false;
                }
            }
            StartBarrier => {
                self.last_birth += 1;
                self.message = Barrier;
                self.outstanding = true;
            }
            Recover(new) => {
                self.revision += u64::from(new);
                self.may_have_written = false;
                self.outstanding = false;
                if let Some(i) = self.owner {
                    let row = if new || self.revision != self.base[i] && self.published {
                        Told::Equal(self.revision)
                    } else if self.revision == self.base[i] {
                        Told::Earlier
                    } else {
                        Told::Changed
                    };
                    self.tell(i, row);
                }
                self.stream = self.last_birth;
                self.desk_birth = self.stream;
                self.store_birth = self.stream;
                self.desk_lost = false;
                self.seen = 0;
                self.sent = 0;
                self.allocated = 0;
                self.free_disk();
            }
        }
        if matches!(self.message, Doubt | IssuedBeforeDoubt(_)) {
            if let Some(i) = self.owner {
                self.tell(i, Told::Doubt);
            }
        }
        if matches!(self.message, Restart | Barrier | Doubt | IssuedBeforeDoubt(_)) {
            for i in 0..2 {
                if matches!(self.clients[i], Sending(_)) {
                    self.discard(i);
                }
            }
        }
        for i in 0..2 {
            if self.owner != Some(i) && !matches!(self.clients[i], Sending(_)) {
                self.drafts[i] = 0;
                self.base[i] = 0;
            }
        }
    }
}
