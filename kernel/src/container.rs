//! A container: one running app, and everything it can reach.
use crate::elf::{self, LoadError};
use abi::{Ending, Error, Kind, SLOTS};
use alloc::{boxed::Box, string::String, vec::Vec};
use hal::{Access, AttachError, Device, Context, Frame, MapError, Space, PAGE, USER_START};

/// 4 MiB each, for now.
pub const MEMORY_LIMIT: usize = 1024;
const STACK_PAGES: u64 = 16;

pub type Id = u64;

/// Something a container may use. An app has no other way to name anything
/// outside itself, so what isn't in its slots doesn't exist for it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Thing { Console { keyboard: bool }, Clock, Launcher, Monitor, Power, Container(Id), Channel(End), Disk(Device) }
/// One end of a channel. A channel is nothing but its number: it holds no
/// messages, and is gone when no slot names it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct End { pub channel: u64, pub second: bool }
impl End {
    pub fn other(self) -> End {
        End { second: !self.second, ..self }
    }
}
impl Thing {
    pub fn kind(self) -> Kind {
        match self {
            Thing::Console { keyboard: false } => Kind::Screen,
            Thing::Console { keyboard: true } => Kind::Keyboard,
            Thing::Clock => Kind::Clock,
            Thing::Launcher => Kind::Launcher,
            Thing::Monitor => Kind::Monitor,
            Thing::Power => Kind::Power,
            Thing::Container(_) => Kind::Container,
            Thing::Channel(_) => Kind::Channel,
            Thing::Disk(_) => Kind::Disk,
        }
    }
}

pub enum State {
    Ready,
    /// Waiting for keys, to put at this address.
    Reading { at: u64, length: usize },
    Sleeping { since: u64, ticks: u64 },
    Waiting { slot: usize, id: Id },
    Sending(Message),
    /// Waiting for a message on any of these slots (a bit for each).
    Receiving { slots: u64, at: u64, room: usize },
    /// Over. It keeps no memory; only the ending is left for its parent.
    Ended(Ending),
}

/// A message that waits in its sender's memory until someone takes it.
#[derive(Clone, Copy)]
pub struct Message {
    pub through: End,
    pub at: u64,
    pub length: usize,
    pub lend: Option<End>,
    /// Give up if nobody takes it at once.
    pub now: bool,
    /// For a CALL: where to receive the answer.
    pub answer: Option<(usize, usize)>,
    /// Lower was sent earlier.
    pub order: u64,
}

pub struct Container {
    pub id: Id,
    pub parent: Id,
    pub name: &'static str,
    pub argument: String,
    pub state: State,
    pub slots: Vec<Option<Thing>>,
    pub turns: u64,
    /// None once it has ended.
    pub body: Option<Body>,
}
pub struct Body { pub context: Box<Context>, pub space: Space, next_page: u64 }

impl Container {
    pub fn new(id: Id, parent: Id, name: &'static str, file: &[u8], argument: String,
               things: Vec<Thing>) -> Result<Container, Error> {
        let mut space = Space::new().ok_or(Error::LimitReached)?;
        // Three areas far apart, each at a random place. Whatever lies between
        // them is unmapped, so running off either end of the stack faults.
        let place = |area: u64| USER_START + (area << 40) + (hal::random() & 0xFF_FFFF) * PAGE as u64;
        let start = elf::load(file, place(0), MEMORY_LIMIT / 2, &mut space).map_err(|e| match e {
            LoadError::NotAnApp => Error::BadRequest,
            LoadError::NoMemory => Error::LimitReached,
        })?;
        let stack = place(2);
        for i in 0..STACK_PAGES {
            let frame = Frame::new().ok_or(Error::LimitReached)?;
            space.map(stack + i * PAGE as u64, frame, Access::Write).map_err(|_| Error::LimitReached)?;
        }
        let context = Box::new(Context::new(start, stack + STACK_PAGES * PAGE as u64));
        Ok(Container {
            id, parent, name, argument, state: State::Ready, turns: 0,
            slots: things.into_iter().map(Some).collect(),
            body: Some(Body { context, space, next_page: place(1) }),
        })
    }
    pub fn thing(&self, slot: u64) -> Option<Thing> {
        self.slots.get(usize::try_from(slot).ok()?).copied().flatten()
    }
    /// A slot for a new thing, if there is room for one more.
    pub fn free_slot(&mut self) -> Option<usize> {
        if let Some(i) = self.slots.iter().position(Option::is_none) {
            return Some(i);
        }
        (self.slots.len() < SLOTS).then(|| {
            self.slots.push(None);
            self.slots.len() - 1
        })
    }
    pub fn has_free_slot(&self) -> bool {
        self.slots.len() < SLOTS || self.slots.contains(&None)
    }
    pub fn pages(&self) -> usize {
        self.body.as_ref().map_or(0, |b| b.space.size())
    }
    /// Finish the request it is waiting for.
    pub fn answer(&mut self, result: Result<u64, Error>) {
        self.state = State::Ready;
        if let Some(body) = &mut self.body {
            body.context.set_result(match result {
                Ok(value) => value,
                Err(error) => error as i64 as u64,
            });
        }
    }
}

impl Body {
    /// The DEVICE requests.
    pub fn device(&mut self, device: Device, what: u64, value: u64) -> Result<u64, Error> {
        let refuse = |e| match e {
            AttachError::NoMemory => Error::LimitReached,
            AttachError::InUse => Error::Busy,
            AttachError::NoProtection => Error::Unprotected,
        };
        if what == abi::device::OPEN {
            return self.space.attach(device).map(|_| 0).map_err(refuse);
        }
        if self.space.device() != Some(device) {
            return Err(Error::NotAllowed);
        }
        match what {
            abi::device::CONFIG => u8::try_from(value).map(|v| device.config(v) as u64).map_err(|_| Error::BadRequest),
            abi::device::REGISTERS => {
                let number = u8::try_from(value).map_err(|_| Error::BadRequest)?;
                let at = self.next_page;
                let pages = self.space.map_registers(at, number, self.room()).map_err(|e| match e {
                    MapError::NoMemory => Error::LimitReached,
                    MapError::BadAddress => Error::BadRequest,
                })? / PAGE as u64;
                self.next_page += pages * PAGE as u64;
                Ok(pages << 48 | at - USER_START)
            }
            abi::device::SHARE => self.space.share(value).map_err(refuse),
            _ => Err(Error::BadRequest),
        }
    }
    /// How many more pages it may have.
    fn room(&self) -> usize {
        MEMORY_LIMIT.saturating_sub(self.space.size())
    }
    pub fn grow(&mut self, pages: u64) -> Result<u64, Error> {
        if pages == 0 || pages > self.room() as u64 {
            return Err(Error::LimitReached);
        }
        let start = self.next_page;
        for i in 0..pages {
            let frame = Frame::new().ok_or(Error::LimitReached)?;
            self.space.map(start + i * PAGE as u64, frame, Access::Write).map_err(|e| match e {
                MapError::NoMemory | MapError::BadAddress => Error::LimitReached,
            })?;
            self.next_page += PAGE as u64;
        }
        Ok(start)
    }
}
