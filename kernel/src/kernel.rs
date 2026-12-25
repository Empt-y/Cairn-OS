//! The main loop, and every request an app can make.
use crate::{apps::{App, APPS, SHELL}, console::Console, input::Input, turns::Turns, NAME};
use crate::container::{kind, one, Container, State};
use abi::{call, text, Ending, Error, Gift, Kind, EDITION, MAX_MESSAGE};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use hal::{Device, Fault, Power, Space, Trap, Wrong, TICKS_PER_SECOND};
use lines::{Entry, Lines, Refusal, Seat, Thing, Wait, LINES, PLACES, SLOTS};

/// The longest text a request may carry at once.
const MAX_TEXT: u64 = 4096;
/// How many places an app can take, together with all that it started.
const FAMILY: usize = 16;

pub struct Kernel {
    console: Console,
    input: Input,
    containers: Vec<Option<Container>>,
    /// What `lines()` looks at: who holds what, and who asks whom.
    seats: Box<[Seat; PLACES]>,
    slots: Box<[[Thing; SLOTS]; PLACES]>,
    entries: Box<[[Entry; LINES]; PLACES]>,
    next_id: u64,
    next_order: u64,
    disks: Vec<Device>,
    turns: Turns,
    /// Ctrl+C was pressed, and nobody was there to be told yet.
    interrupted: bool,
}

type Answer = Result<[u64; 4], Error>;
enum Reply {
    Now(Answer),
    /// It waits.
    Later(State),
    End(Ending),
    /// It is someone else's turn.
    Pass,
}
impl From<Answer> for Reply {
    fn from(a: Answer) -> Self {
        Reply::Now(a)
    }
}
fn refused(why: Refusal) -> Error {
    match why {
        Refusal::NotAllowed => Error::NotAllowed,
        Refusal::Closed => Error::Closed,
        Refusal::Full => Error::LimitReached,
        Refusal::Circle => Error::Circle,
        Refusal::NotWaiting => Error::NotFound,
    }
}
/// How apps name a question: who asked, and which one of theirs it is.
fn token(asker: usize, serial: u64) -> u64 {
    serial << 8 | asker as u64
}
/// One for each place. Made on the heap, because the kernel's stack is small.
fn places<T: Clone>(one: T) -> Box<[T; PLACES]> {
    vec![one; PLACES].try_into().unwrap_or_else(|_| unreachable!())
}
/// For requests: 0 is nothing, and otherwise it is a slot + 1.
fn slot_or_none(value: u64) -> Option<usize> {
    value.checked_sub(1).map(|slot| usize::try_from(slot).unwrap_or(usize::MAX))
}

impl Kernel {
    pub fn new(console: Console) -> Self {
        Kernel {
            console, input: Input::default(), containers: (0..PLACES).map(|_| None).collect(),
            seats: places(Seat::EMPTY), slots: places([Thing::Empty; SLOTS]), entries: places([Entry::Free; LINES]),
            next_id: 1, next_order: 0, disks: hal::find_disks(), turns: Turns::new(), interrupted: false,
        }
    }
    fn lines(&mut self) -> Lines<'_> {
        Lines { seats: &mut self.seats, slots: &mut self.slots, entries: &mut self.entries }
    }
    fn state(&self, i: usize) -> Option<State> {
        self.containers.get(i)?.as_ref().map(|c| c.state)
    }
    fn answer(&mut self, i: usize, answer: Answer) {
        if let Some(Some(c)) = self.containers.get_mut(i) {
            c.answer(answer);
        }
    }

    pub fn run(mut self) -> ! {
        let hello = format!("{}{NAME}{} is ready. Type help to see what you can do.\n{}", text::ACCENT, text::PLAIN, match (hal::has_keyboard(), hal::has_serial()) {
            // The chip for a keyboard can be there while the keyboard itself is on USB.
            (true, _) => "If typing does nothing, your keyboard is probably on USB, which doesn't work yet.\n",
            (false, true) => "I found no keyboard that I can use, so you can only type through the serial port.\n",
            (false, false) => "I found no keyboard that I can use. Keyboards on USB don't work yet.\n",
        });
        let mut rest = hello.as_bytes();
        while !rest.is_empty() {
            rest = &rest[self.console.write(rest)..];
        }
        let mut last_tick = hal::ticks();
        loop {
            // The shell is the one app that nobody else started. If it ever
            // ends, start it again, so that there is always a prompt.
            if !self.containers.iter().flatten().any(|c| c.parent.is_none()) {
                self.start_shell();
            }
            if hal::ticks() != last_tick {
                last_tick = hal::ticks();
                self.on_tick();
            }
            match self.next_ready() {
                Some(i) => self.let_run(i),
                None => {
                    hal::idle();
                    self.turns.idle();
                }
            }
        }
    }

    fn start_shell(&mut self) {
        let mut things = vec![Thing::Keyboard, Thing::Clock, Thing::Launcher, Thing::Monitor, Thing::Power];
        things.extend((!self.disks.is_empty()).then_some(Thing::Disk { number: 0 }));
        let things = things.into_iter().map(|t| (t, [0; abi::NAME])).collect();
        self.launch(None, &SHELL, String::new(), things).expect("the shell starts");
    }

    fn launch(&mut self, parent: Option<usize>, app: &App, argument: String, things: Vec<(Thing, [u8; abi::NAME])>) -> Result<usize, Error> {
        let place = self.containers.iter().position(Option::is_none).ok_or(Error::LimitReached)?;
        // The shell's own apps each start a family.
        let family = match parent.and_then(|p| self.containers[p].as_ref()) {
            Some(parent) if parent.parent.is_some() => parent.family,
            _ => place,
        };
        if self.containers.iter().flatten().filter(|c| c.family == family).count() >= FAMILY {
            return Err(Error::LimitReached);
        }
        let names = things.iter().map(|t| t.1).collect();
        self.containers[place] = Some(Container::new(self.next_id, parent, family, app.name, app.file, app.megabytes * 256, argument, names)?);
        self.next_id += 1;
        self.lines().enter(place);
        for (thing, _) in things {
            self.lines().put(place, thing);
        }
        Ok(place)
    }

    fn on_tick(&mut self) {
        // A driver whose device strayed is stopped, just like an app that did.
        for device in (0..16).map_while(|_| hal::device_fault()) {
            let driver = self.containers.iter().position(|c| {
                c.as_ref().and_then(|c| c.body.as_ref()).is_some_and(|b| b.space.device() == Some(device))
            });
            if let Some(driver) = driver {
                self.end(driver, Ending::DeviceOutside);
            }
        }
        self.interrupted |= self.input.poll();
        let interrupted = self.interrupted;
        for i in 0..PLACES {
            let Some(c) = &self.containers[i] else { continue };
            // Ctrl+C goes to whoever is waiting for the app in front, which
            // decides what to do about it, or else to the prompt.
            let told = interrupted && match c.state {
                State::Waiting { .. } | State::Asking { .. } | State::Receiving { .. } => self.slots[i].contains(&Thing::Keyboard),
                State::Reading { .. } => c.parent.is_none(),
                _ => false,
            };
            self.interrupted &= !told;
            let result = match c.state {
                _ if told => Err(Error::Interrupted),
                _ if c.until.is_none_or(|until| hal::ticks() < until) => continue,
                State::Sleeping => Ok([0; 4]),
                _ => Err(Error::TimedOut),
            };
            self.lines().stop_waiting(i);
            self.answer(i, result);
        }
        self.deliver_keys();
    }

    /// Give waiting keys to the newest container that asked for them.
    fn deliver_keys(&mut self) {
        while !self.input.keys.is_empty() {
            let reader = self.containers.iter_mut().flatten().filter_map(|c| match c.state {
                State::Reading { at, length } => Some((c, at, length)),
                _ => None,
            }).max_by_key(|(c, _, _)| c.id);
            let Some((c, at, length)) = reader else { return };
            let n = length.min(self.input.keys.len());
            let keys: Vec<u8> = self.input.keys.drain(..n).collect();
            let written = c.body.as_mut().map(|b| b.space.write(at, &keys));
            c.answer(if let Some(Ok(())) = written { Ok(one(n as u64)) } else { Err(Error::BadAddress) });
        }
    }

    // ---- Running -------------------------------------------------------------

    fn next_ready(&mut self) -> Option<usize> {
        let containers = &self.containers;
        self.turns.next(|i| containers[i].as_ref().filter(|c| matches!(c.state, State::Ready)).map(|c| c.family))
    }

    fn let_run(&mut self, i: usize) {
        let Some(c) = &mut self.containers[i] else { return };
        let Some(body) = &mut c.body else { return };
        let start = hal::cycles();
        let trap = hal::run(&mut body.context, &body.space);
        self.handle(i, trap);
        // What the kernel did for it counts too.
        if let Some(c) = &mut self.containers[i] {
            c.cycles += hal::cycles().saturating_sub(start);
        }
    }
    fn handle(&mut self, i: usize, trap: Trap) {
        let reply = match trap {
            Trap::Timer => return self.turns.tick(),
            Trap::Call { number, args } => self.request(i, number, args),
            Trap::Fault(fault) => Reply::End(match fault {
                Fault::Read(_) => Ending::ReadOutside,
                Fault::Write(_) => Ending::WroteOutside,
                Fault::Execute(_) => Ending::RanData,
                Fault::Privileged => Ending::Privileged,
                Fault::BadInstruction => Ending::BadInstruction,
                Fault::Other(_) => Ending::OtherFault,
            }),
        };
        match reply {
            Reply::Now(answer) => self.answer(i, answer),
            Reply::Later(state) => {
                if let Some(c) = &mut self.containers[i] {
                    c.state = state;
                }
                match state {
                    State::Reading { .. } => self.deliver_keys(),
                    State::Asking { .. } => if let Wait::Asking { to, .. } = self.lines().wait(i) { self.deliver(to) },
                    State::Receiving { .. } => self.deliver(i),
                    _ => {}
                }
            }
            Reply::End(ending) => self.end(i, ending),
            Reply::Pass => {
                self.answer(i, Ok([0; 4]));
                self.turns.stop();
            }
        }
        if self.turns.current().is_some_and(|i| !matches!(self.state(i), Some(State::Ready))) {
            self.turns.stop();
        }
    }

    // ---- Messages ----------------------------------------------------------

    /// If this container waits for a question, give it the oldest that there is. Nothing is
    /// ever stored here: a message goes straight from the asker's memory to the other's.
    fn deliver(&mut self, to: usize) {
        while let Some(State::Receiving { at, room }) = self.state(to) {
            if let Some(number) = self.lines().dropped(to) {
                return self.answer(to, Ok([0, number, 0, 0]));
            }
            let Some(asker) = self.lines().next(to) else { return };
            let Some(State::Asking { at: from, length, .. }) = self.state(asker) else { return self.lines().stop_waiting(asker) };
            let copied = if length > room { Err(Error::TooBig) } else {
                match self.copy(asker, from, to, at, length) {
                    Ok(()) => self.lines().take(to, asker).map_err(refused),
                    Err(Wrong::From) => Err(Error::BadAddress),
                    Err(Wrong::To) => return self.answer(to, Err(Error::BadAddress)),
                }
            };
            match copied {
                Ok(t) => return self.answer(to, Ok([length as u64, t.number, token(asker, t.serial), t.lent.map_or(0, |s| s as u64 + 1)])),
                // It was the asker's mistake. See who else asks.
                Err(why) => {
                    self.lines().stop_waiting(asker);
                    self.answer(asker, Err(why));
                }
            }
        }
    }

    /// ANSWER. Whatever is wrong with the answer, the asker's wait is over.
    fn answer_question(&mut self, i: usize, a: [u64; 6]) -> Answer {
        let (asker, serial) = ((a[0] & 0xFF) as usize, a[0] >> 8);
        if !self.lines().is_waiting(i, asker, serial) {
            return Err(Error::NotFound);
        }
        let Some(State::Asking { at, room, .. }) = self.state(asker) else { return Err(Error::NotFound) };
        let length = usize::try_from(a[2]).unwrap_or(usize::MAX);
        // What to tell the one who answers, and what to tell the asker.
        let result = if length > room { Err((Error::TooBig, Error::TooBig)) } else {
            match self.copy(i, a[1], asker, at, length) {
                Ok(()) => self.lines().answer(i, asker, serial, slot_or_none(a[3])).map_err(|e| (refused(e), if e == Refusal::Full { Error::LimitReached } else { Error::Closed })),
                Err(Wrong::From) => Err((Error::BadAddress, Error::Closed)),
                Err(Wrong::To) => Err((Error::Closed, Error::BadAddress)),
            }
        };
        self.lines().stop_waiting(asker);
        self.answer(asker, match result {
            Ok(lent) => Ok([length as u64, lent.map_or(0, |s| s as u64 + 1), 0, 0]),
            Err((_, theirs)) => Err(theirs),
        });
        // When this one waits for its next question, the asker gets its turn back.
        if let Some(c) = &mut self.containers[i] {
            c.answered = Some(asker);
        }
        result.map(|_| [0; 4]).map_err(|(ours, _)| ours)
    }

    /// Straight from one container's memory to another's.
    fn copy(&mut self, from: usize, at: u64, to: usize, put: u64, length: usize) -> Result<(), Wrong> {
        let Ok([Some(from), Some(to)]) = self.containers.get_disjoint_mut([from, to]) else { return Err(Wrong::From) };
        let from = from.body.as_ref().ok_or(Wrong::From)?;
        let to = to.body.as_mut().ok_or(Wrong::To)?;
        Space::copy(&from.space, at, &mut to.space, put, length)
    }

    /// Lines were cut or let go of: tell whoever waits in vain, and whoever wants to know.
    fn settle(&mut self) {
        for i in 0..PLACES {
            if self.lines().wait(i) == Wait::Closed {
                self.lines().stop_waiting(i);
                self.answer(i, Err(Error::Closed));
            }
            self.deliver(i);
        }
    }

    /// End a container and all that it started. Its memory is freed here.
    fn end(&mut self, i: usize, ending: Ending) {
        let Some(c) = &self.containers[i] else { return };
        if matches!(c.state, State::Ended(_)) {
            return;
        }
        for child in 0..PLACES {
            if self.containers[child].as_ref().is_some_and(|c| c.parent == Some(i)) {
                self.end(child, Ending::Stopped);
                self.containers[child] = None;
            }
        }
        self.lines().leave(i);
        let Some(c) = &mut self.containers[i] else { return };
        c.state = State::Ended(ending);
        c.until = None;
        c.body = None;
        // Whoever waits for it gets the answer now. Otherwise it stays, as a
        // name and an ending, until its parent asks.
        match c.parent {
            None => self.containers[i] = None,
            Some(parent) => if let Some(State::Waiting { slot, child }) = self.state(parent) {
                if child == i {
                    let ending = self.collect(parent, slot, i);
                    self.answer(parent, ending);
                }
            },
        }
        self.settle();
    }
    /// The parent learns of the ending, and the place is free again.
    fn collect(&mut self, parent: usize, slot: usize, child: usize) -> Answer {
        let Some(State::Ended(ending)) = self.state(child) else { return Err(Error::NotFound) };
        self.lines().close(parent, slot);
        self.containers[child] = None;
        Ok(one(ending.encode()))
    }

    // ---- Requests ----------------------------------------------------------

    fn request(&mut self, i: usize, number: u64, a: [u64; 6]) -> Reply {
        if number >> 16 != EDITION {
            return Reply::End(Ending::OtherEdition);
        }
        let slot = usize::try_from(a[0]).unwrap_or(usize::MAX);
        let thing = self.lines().thing(i, slot);
        let not_allowed = Reply::Now(Err(Error::NotAllowed));
        match (number & 0xFFFF, thing) {
            (call::EXIT, _) => Reply::End(Ending::Exited(a[0] as u32)),
            // Keep both forms of output behind the same authority and future focus gate.
            (op @ (call::WRITE | call::ROW), Thing::Screen | Thing::Keyboard) => {
                if op == call::ROW {
                    self.screen_row(i, a).into()
                } else {
                    self.read_bytes(i, a[1], a[2]).map(|bytes| one(self.console.write(&bytes) as u64)).into()
                }
            }
            (call::READ, Thing::Keyboard) if a[2] > 0 => Reply::Later(State::Reading { at: a[1], length: a[2].min(MAX_TEXT) as usize }),
            (call::READ, Thing::Keyboard) => Err(Error::BadRequest).into(),
            (call::SLEEP, _) if a[0] == 0 => Reply::Pass,
            (call::SLEEP, _) => {
                self.wait_at_most(i, a[0]);
                Reply::Later(State::Sleeping)
            }
            (call::DEVICE, Thing::Disk { number }) => match (self.disks.get(number), &mut self.containers[i]) {
                (Some(disk), Some(Container { body: Some(body), .. })) => body.device(*disk, a[1], a[2]).into(),
                _ => not_allowed,
            },
            (call::GROW, _) => match &mut self.containers[i] {
                Some(Container { body: Some(body), .. }) => body.grow(a[0]).map(one).into(),
                _ => not_allowed,
            },
            (call::TIME, Thing::Clock) => {
                let t = hal::clock();
                let [low, high] = t.year.to_le_bytes();
                self.write_bytes(i, a[1], 7, &[low, high, t.month, t.day, t.hour, t.minute, t.second]).into()
            }
            (call::LAUNCH, Thing::Launcher) => self.launch_request(i, a).into(),
            (call::WAIT, Thing::Child { place }) => match self.state(place) {
                Some(State::Ended(_)) => self.collect(i, slot, place).into(),
                Some(_) if a[1] == 1 => Err(Error::TimedOut).into(),
                Some(_) if self.waits_for(place, i) => Err(Error::Circle).into(),
                Some(_) => Reply::Later(State::Waiting { slot, child: place }),
                None => Err(Error::NotFound).into(),
            },
            (call::STOP, Thing::Child { place }) => {
                self.end(place, Ending::Stopped);
                Ok([0; 4]).into()
            }
            (call::DESCRIBE, _) => match kind(thing) {
                None => Err(Error::NotFound).into(),
                Some(kind) if a[1] == 0 => Ok(one(kind as u64)).into(),
                Some(kind) => {
                    let name = self.containers[i].as_ref().and_then(|c| c.names.get(slot)).copied().unwrap_or_default();
                    self.write_bytes(i, a[1], name.len() as u64, &name).map(|_| one(kind as u64)).into()
                }
            },
            (call::CONTAINER, Thing::Monitor) => {
                self.describe_container(a[1]).and_then(|line| self.write_bytes(i, a[2], a[3], line.as_bytes())).into()
            }
            (call::APP, Thing::Launcher) => match usize::try_from(a[1]).ok().and_then(|n| APPS.get(n)) {
                Some(app) => {
                    let wants: u64 = app.wants.iter().map(|w| *w as u64).sum();
                    self.write_bytes(i, a[2], a[3], format!("{}\n{wants}\n{}\n{}\n{}\n{}", app.name, app.about, app.offers, app.uses.join(","), app.takes).as_bytes()).into()
                }
                None => Err(Error::NotFound).into(),
            },
            (call::ARGUMENT, _) => {
                let argument = self.containers[i].as_ref().map_or(String::new(), |c| c.argument.clone());
                self.write_bytes(i, a[0], a[1], argument.as_bytes()).into()
            }
            (call::POWER, Thing::Power) => match a[1] {
                0 => Power::Off.go(),
                1 => Power::Restart.go(),
                _ => Err(Error::BadRequest).into(),
            },
            (call::MEMORY, Thing::Monitor) => match a[1] {
                0 => Ok(one(hal::free_frames() as u64 * 4)),
                1 => Ok(one(hal::total_frames() as u64 * 4)),
                2 => Ok(one(hal::heap_free() as u64)),
                _ => Err(Error::BadRequest),
            }.into(),
            (call::LINE, _) => self.lines().make(i, a[0]).map(|slot| one(slot as u64)).map_err(refused).into(),
            (call::CUT, _) => {
                let result = self.lines().cut(i, a[0]).map(|()| [0; 4]).map_err(refused);
                self.settle();
                result.into()
            }
            (call::ASK, _) => {
                if a[2].max(a[3]) > MAX_MESSAGE as u64 {
                    return Err(Error::TooBig).into();
                }
                // `Lines` knows who asks whom, but not who waits for a child to end.
                if let Thing::Line { to, .. } | Thing::Child { place: to } = thing {
                    if a[5] == 0 && self.waits_for(to, i) {
                        return Err(Error::Circle).into();
                    }
                }
                self.next_order += 1;
                // Whoever started it asks for the user, and comes before all others. That can be only
                // one question at a time.
                let order = if matches!(thing, Thing::Child { .. }) { 0 } else { self.next_order };
                match self.lines().ask(i, slot, slot_or_none(a[4]), order) {
                    Err(why) => Err(refused(why)).into(),
                    Ok(to) => {
                        self.wait_at_most(i, a[5]);
                        self.turns.give(i, to);
                        Reply::Later(State::Asking { at: a[1], length: a[2] as usize, room: a[3] as usize })
                    }
                }
            }
            (call::RECEIVE, _) => {
                self.wait_at_most(i, a[2]);
                if let Some(asker) = self.containers[i].as_mut().and_then(|c| c.answered.take()) {
                    self.turns.give_back(asker);
                }
                Reply::Later(State::Receiving { at: a[0], room: a[1].min(MAX_MESSAGE as u64) as usize })
            }
            (call::ANSWER, _) => self.answer_question(i, a).into(),
            // A running child has to be stopped and waited for instead.
            (call::CLOSE, Thing::Empty | Thing::Child { .. }) => not_allowed,
            (call::CLOSE, _) => {
                self.lines().close(i, slot);
                if let Thing::Line { to, .. } = thing {
                    self.deliver(to);
                }
                Reply::Now(Ok([0; 4]))
            }
            (call::WRITE | call::ROW | call::READ | call::DEVICE | call::TIME | call::LAUNCH | call::WAIT | call::STOP | call::CONTAINER
             | call::APP | call::POWER | call::MEMORY, _) => not_allowed,
            _ => Err(Error::BadRequest).into(),
        }
    }

    /// Is `i` waiting for `other`, or for someone who is, with no time limit to end it?
    fn waits_for(&mut self, mut i: usize, other: usize) -> bool {
        for _ in 0..PLACES {
            if i == other {
                return true;
            }
            let Some(c) = &self.containers[i] else { return false };
            if c.until.is_some() {
                return false;
            }
            i = match c.state {
                State::Waiting { child, .. } => child,
                State::Asking { .. } => match self.lines().wait(i) {
                    Wait::Asking { to, .. } => to,
                    Wait::Asked { by } => by,
                    _ => return false,
                },
                _ => return false,
            };
        }
        true
    }

    /// Set a time limit for what this container is about to wait for. 0 is none.
    fn wait_at_most(&mut self, i: usize, milliseconds: u64) {
        if let Some(c) = &mut self.containers[i] {
            let ticks = milliseconds.saturating_mul(TICKS_PER_SECOND).div_ceil(1000);
            c.until = (ticks > 0).then(|| hal::ticks().saturating_add(ticks));
        }
    }

    fn screen_row(&mut self, i: usize, a: [u64; 6]) -> Answer {
        use abi::row;
        let (cols, rows, revision) = self.console.size()?;
        let Some(request) = terminal::Row::request((cols, rows), a)? else {
            return Ok([cols as u64, rows as u64, revision, 0]);
        };
        let mut bytes = [0; 4 * row::MAX_COLUMNS];
        let data = &mut bytes[..4 * request.count];
        let body = self.containers[i].as_ref().and_then(|c| c.body.as_ref()).ok_or(Error::BadRequest)?;
        body.space.read(a[2], data).map_err(|_| Error::BadAddress)?;
        let mut cells = [row::BLANK; row::MAX_COLUMNS];
        for (cell, chunk) in cells.iter_mut().zip(data.as_chunks::<4>().0) {
            *cell = u32::from_le_bytes(*chunk);
        }
        self.console.row(request.y, &cells[..request.count], request.cursor)?;
        let (_, _, revision) = self.console.size()?;
        Ok([cols as u64, rows as u64, revision, 0])
    }

    fn read_bytes(&self, i: usize, at: u64, length: u64) -> Result<Vec<u8>, Error> {
        if length > MAX_TEXT {
            return Err(Error::BadRequest);
        }
        let mut bytes = vec![0; length as usize];
        let body = self.containers[i].as_ref().and_then(|c| c.body.as_ref()).ok_or(Error::BadRequest)?;
        body.space.read(at, &mut bytes).map_err(|_| Error::BadAddress)?;
        Ok(bytes)
    }
    /// Copy as much of `data` as fits, and answer with its whole length.
    fn write_bytes(&mut self, i: usize, at: u64, room: u64, data: &[u8]) -> Answer {
        let n = data.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        let body = self.containers[i].as_mut().and_then(|c| c.body.as_mut()).ok_or(Error::BadRequest)?;
        body.space.write(at, &data[..n]).map_err(|_| Error::BadAddress)?;
        Ok(one(data.len() as u64))
    }

    fn launch_request(&mut self, i: usize, a: [u64; 6]) -> Answer {
        let line = String::from_utf8(self.read_bytes(i, a[1], a[2])?).map_err(|_| Error::BadRequest)?;
        let (name, argument) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let app = APPS.iter().find(|app| app.name == name).ok_or(Error::NotFound)?;
        const GIFT: usize = size_of::<Gift>();
        if a[4] > SLOTS as u64 {
            return Err(Error::BadRequest);
        }
        // A container can only pass on what it holds itself, and the new one gets no more
        // than its app says it wants: of each kind one, and a line for each service by name.
        let mut things: Vec<(Thing, [u8; abi::NAME])> = Vec::new();
        for gift in self.read_bytes(i, a[3], a[4] * GIFT as u64)?.chunks_exact(GIFT) {
            let (slot, name) = gift.split_at(8);
            let slot = u64::from_le_bytes(slot.try_into().map_err(|_| Error::BadRequest)?);
            let mut name: [u8; abi::NAME] = name.try_into().map_err(|_| Error::BadRequest)?;
            // Nothing counts after the end of a name, or two could look the same and not be.
            let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
            name[end..].fill(0);
            let thing = match self.lines().thing(i, usize::try_from(slot).unwrap_or(usize::MAX)) {
                Thing::Empty | Thing::Child { .. } => return Err(Error::NotAllowed),
                Thing::Cut => return Err(Error::Closed),
                Thing::Keyboard if !app.wants.contains(&Kind::Keyboard) => Thing::Screen,
                thing => thing,
            };
            let wanted = match thing {
                Thing::Line { .. } => end > 0 && app.uses.iter().chain([&app.takes]).any(|wanted| wanted.as_bytes() == &name[..end]) && !things.iter().any(|t| t.1 == name),
                _ => {
                    name = [0; abi::NAME];
                    kind(thing).is_some_and(|k| app.wants.contains(&k)) && !things.iter().any(|t| t.0 == thing)
                }
            };
            if wanted {
                things.push((thing, name));
            }
        }
        let slot = self.lines().free_slot(i).ok_or(Error::LimitReached)?;
        let place = self.launch(Some(i), app, String::from(argument.trim()), things)?;
        self.lines().put(i, Thing::Child { place });
        Ok(one(slot as u64))
    }

    fn describe_container(&self, n: u64) -> Result<String, Error> {
        let mut all: Vec<&Container> = self.containers.iter().flatten().collect();
        all.sort_unstable_by_key(|c| c.id);
        let c = usize::try_from(n).ok().and_then(|n| all.get(n)).ok_or(Error::NotFound)?;
        let doing = match c.state {
            State::Ready => "running",
            State::Reading { .. } => "waiting for you",
            State::Sleeping => "sleeping",
            State::Waiting { .. } => "waiting for an app",
            State::Asking { .. } => "waiting for an answer",
            State::Receiving { .. } => "waiting for work",
            State::Ended(_) => "ended",
        };
        Ok(format!("{}\n{}\n{doing}\n{}\n{}", c.id, c.name, c.pages() * 4, c.cycles / hal::cycles_per_ms()))
    }
}
