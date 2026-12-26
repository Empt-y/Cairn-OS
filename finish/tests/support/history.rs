//! Independent small world for section 5. A scheduler carries the messages.
//! A file is a revision number. A client has two one-byte pieces. A committed
//! version survives restart. A crash during publication can recover either
//! version. No state is imported from the implementation.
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
    Fence,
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
    Unanswered,
    Restart,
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
    Recover(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct History {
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

    fn discard(&mut self, i: usize) {
        self.clients[i] = Done;
        self.drafts[i] = 0;
        self.base[i] = 0;
    }

    fn free_disk(&mut self) {
        self.message = NoneYet;
        self.owner = None;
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
            Missing | Unanswered => events.push(OrderProbe),
            Compared => events.extend([Refuse, Publish]),
            Writing => events.extend([Confirm, WriteFailed]),
            ToDesk(_) => events.extend([Answer, LoseAnswer, LostToEdit]),
            Restart => {
                events.push(Recover(false));
                if self.may_have_written {
                    events.push(Recover(true));
                }
            }
        }
        if self.message != Doubt {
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
            LostPiece(i) | LostFinish(i) | Abandon(i) => self.discard(i),
            Exit(i) => {
                self.clients[i] = Gone;
            }
            Take(i) => {
                self.owner = Some(i);
                self.clients[i] = Done;
                self.message = AtDesk;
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
            Publish => self.message = Writing,
            Confirm => {
                self.revision += 1;
                self.message = ToDesk(Reply::Confirmed);
            }
            WriteFailed => self.message = Doubt,
            Answer | LostToEdit => self.free_disk(),
            LoseAnswer => self.message = Unanswered,
            OrderProbe => {
                self.seen = self.sent;
                self.message = ToDesk(Reply::Fence);
            }
            StorageEnds | DeskEnds | DriverEnds => {
                self.interruptions |= match event {
                    StorageEnds => 1,
                    DeskEnds => 2,
                    _ => 4,
                };
                self.may_have_written |= self.message == Writing;
                self.message = if event == DriverEnds && self.may_have_written { Doubt } else { Restart };
            }
            Recover(new) => {
                self.revision += u64::from(new);
                self.may_have_written = false;
                self.stream += 1;
                self.seen = 0;
                self.sent = 0;
                self.allocated = 0;
                self.free_disk();
            }
        }
        if matches!(self.message, Restart | Doubt) {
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
