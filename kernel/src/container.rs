//! A container: one running app, and everything it can reach.
use crate::elf::load;
use abi::{Ending, Error, Kind, NAME};
use ::elf::LoadError;
use alloc::{boxed::Box, string::String, vec::Vec};
use hal::{Access, AttachError, Device, Context, Frame, MapError, Space, PAGE, USER_START};
use lines::Thing;

const STACK_PAGES: u64 = 16;

/// Which Kind of thing a slot holds, as apps know it.
pub fn kind(thing: Thing) -> Option<Kind> {
    Some(match thing {
        Thing::Empty => return None,
        Thing::Cut | Thing::Line { .. } => Kind::Line,
        Thing::Child { .. } => Kind::Container,
        Thing::Screen => Kind::Screen,
        Thing::Keyboard => Kind::Keyboard,
        Thing::Clock => Kind::Clock,
        Thing::Launcher => Kind::Launcher,
        Thing::Monitor => Kind::Monitor,
        Thing::Power => Kind::Power,
        Thing::Disk { .. } => Kind::Disk,
        Thing::Usb { .. } => Kind::Usb,
    })
}

#[derive(Clone, Copy)]
pub enum State {
    Ready,
    /// Waiting for keys, to put at this address.
    Reading { at: u64, length: usize },
    Sleeping,
    /// Waiting for the child in this slot to end.
    Waiting { slot: usize, child: usize },
    /// Its question waits in its own memory until it is taken, and the answer goes to the
    /// same place. Who it asks is in `Lines`.
    Asking { at: u64, length: usize, room: usize },
    /// Waiting for a question, to put at this address.
    Receiving { at: u64, room: usize },
    /// Over. It keeps no memory; only the ending is left for its parent.
    Ended(Ending),
}

/// A container is known by its place in the kernel's list, which is also its place in
/// `Lines`, where all that it holds is.
pub struct Container {
    /// Never used twice, so it also says who came first.
    pub id: u64,
    /// The place of whoever started it. The shell has none.
    pub parent: Option<usize>,
    /// The place of the app that the shell started, for it and all below it.
    pub family: usize,
    pub name: &'static str,
    pub argument: String,
    /// The names of what it was given at the start, by slot.
    pub names: Vec<[u8; NAME]>,
    pub state: State,
    /// When to stop waiting, in ticks.
    pub until: Option<u64>,
    /// How long it has run, with what the kernel did for it.
    pub cycles: u64,
    /// Whose question it answered last.
    pub answered: Option<usize>,
    /// None once it has ended.
    pub body: Option<Body>,
}
pub struct Body { pub context: Box<Context>, pub space: Space, next_page: u64 }

impl Container {
    pub fn new(id: u64, parent: Option<usize>, family: usize, name: &'static str, file: &[u8], limit: usize, argument: String,
               names: Vec<[u8; NAME]>) -> Result<Container, Error> {
        let mut space = Space::new(limit).ok_or(Error::LimitReached)?;
        // Three areas far apart, each at a random place. Whatever lies between
        // them is unmapped, so running off either end of the stack faults.
        let place = |area: u64| USER_START + (area << 40) + (hal::random() & 0xFF_FFFF) * PAGE as u64;
        let start = load(file, place(0), &mut space).map_err(|e| match e {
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
            id, parent, family, name, argument, names, state: State::Ready, until: None, cycles: 0, answered: None,
            body: Some(Body { context, space, next_page: place(1) }),
        })
    }
    pub fn pages(&self) -> usize {
        self.body.as_ref().map_or(0, |b| b.space.size())
    }
    /// Finish the request it is waiting for.
    pub fn answer(&mut self, result: Result<[u64; 4], Error>) {
        self.state = State::Ready;
        self.until = None;
        if let Some(body) = &mut self.body {
            body.context.set_answer(result.unwrap_or_else(|error| [error as i64 as u64, 0, 0, 0]));
        }
    }
}

/// An answer with a single part.
pub fn one(value: u64) -> [u64; 4] {
    [value, 0, 0, 0]
}

impl Body {
    /// The DEVICE requests.
    pub fn device(&mut self, device: Device, what: u64, value: u64) -> Result<[u64; 4], Error> {
        let refuse = |e| match e {
            AttachError::NoMemory => Error::LimitReached,
            AttachError::InUse => Error::Busy,
            AttachError::NoProtection => Error::Unprotected,
        };
        if what == abi::device::OPEN {
            return self.space.attach(device).map(|_| [0; 4]).map_err(refuse);
        }
        if self.space.device() != Some(device) {
            return Err(Error::NotAllowed);
        }
        Ok(match what {
            abi::device::CONFIG => one(device.config(u8::try_from(value).map_err(|_| Error::BadRequest)?) as u64),
            abi::device::REGISTERS => {
                let number = u8::try_from(value).map_err(|_| Error::BadRequest)?;
                let at = self.next_page;
                let length = self.space.map_registers(at, number).map_err(|e| match e {
                    MapError::NoMemory => Error::LimitReached,
                    MapError::BadAddress => Error::BadRequest,
                })?;
                self.next_page += length;
                [at, length, 0, 0]
            }
            abi::device::START => {
                self.space.start_device().map_err(refuse)?;
                [0; 4]
            }
            abi::device::SHARE => one(self.space.share(value).map_err(refuse)?),
            _ => return Err(Error::BadRequest),
        })
    }
    pub fn grow(&mut self, pages: u64) -> Result<u64, Error> {
        if pages == 0 || pages > self.space.room() as u64 {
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
