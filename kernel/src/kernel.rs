//! The main loop, and every request an app can make.
use crate::{apps::{App, APPS, SHELL}, console::Console, input::Input, NAME};
use crate::container::{Container, End, Id, Message, State, Thing};
use abi::{call, text, Ending, Error, Kind, Received, MAX_MESSAGE, NOW};
use alloc::{format, string::String, vec, vec::Vec};
use hal::{Device, Fault, Power, Trap, TICKS_PER_SECOND};

const MAX_CONTAINERS: usize = 64;
/// The longest text a request may carry at once.
const MAX_TEXT: u64 = 4096;

pub struct Kernel { console: Console, input: Input, containers: Vec<Container>, turn: usize, next_id: Id, next_channel: u64, next_message: u64, disks: Vec<Device> }

type Answer = Result<u64, Error>;
enum Reply {
    Now(Answer),
    Later(State),
    End(Ending),
    /// Answer with the ending of this child, and forget the child.
    Collect(Id, u64),
}
impl From<Answer> for Reply {
    fn from(a: Answer) -> Self {
        Reply::Now(a)
    }
}

impl Kernel {
    pub fn new(console: Console) -> Self {
        Kernel { console, input: Input::default(), containers: Vec::new(), turn: 0, next_id: 1, next_channel: 1, next_message: 0, disks: hal::find_disks() }
    }

    pub fn run(mut self) -> ! {
        self.console.write(format!("{}{NAME}{} is ready. Type help to see what you can do.\n", text::ACCENT, text::PLAIN).as_bytes());
        let mut last_tick = hal::ticks();
        loop {
            // The shell is the one app that nobody else started. If it ever
            // ends, start it again, so that there is always a prompt.
            if !self.containers.iter().any(|c| c.parent == 0) {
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
                }
            }
        }
    }

    fn start_shell(&mut self) {
        let mut things = vec![Thing::Console { keyboard: true }, Thing::Clock, Thing::Launcher, Thing::Monitor, Thing::Power];
        things.extend(self.disks.first().map(|d| Thing::Disk(*d)));
        self.launch(0, &SHELL, String::new(), things).expect("the shell starts");
    }

    fn launch(&mut self, parent: Id, app: &App, argument: String, things: Vec<Thing>) -> Result<Id, Error> {
        if self.containers.len() >= MAX_CONTAINERS {
            return Err(Error::LimitReached);
        }
        let id = self.next_id;
        self.containers.push(Container::new(id, parent, app.name, app.file, argument, things)?);
        self.next_id += 1;
        Ok(id)
    }

    fn on_tick(&mut self) {
        // A driver whose device strayed is stopped, just like an app that did.
        for device in (0..16).map_while(|_| hal::device_fault()) {
            let driver = self.containers.iter().find(|c| c.body.as_ref().is_some_and(|b| b.space.device() == Some(device)));
            if let Some(id) = driver.map(|c| c.id) {
                self.end(id, Ending::DeviceOutside);
                self.settle();
            }
        }
        let interrupted = self.input.poll();
        for c in &mut self.containers {
            let holds_keyboard = c.slots.contains(&Some(Thing::Console { keyboard: true }));
            match c.state {
                State::Sleeping { since, ticks } if hal::ticks().wrapping_sub(since) >= ticks => c.answer(Ok(0)),
                // Ctrl+C goes to whoever is waiting for the app in front, which
                // decides what to do about it, or else to the prompt.
                State::Waiting { .. } | State::Sending(_) | State::Receiving { .. } if interrupted && holds_keyboard => c.answer(Err(Error::Interrupted)),
                State::Reading { .. } if interrupted && c.parent == 0 => c.answer(Err(Error::Interrupted)),
                _ => {}
            }
        }
        self.deliver_keys();
    }

    /// Give waiting keys to the newest container that asked for them.
    fn deliver_keys(&mut self) {
        while !self.input.keys.is_empty() {
            let reader = self.containers.iter_mut().rev().find_map(|c| match c.state {
                State::Reading { at, length } => Some((c, at, length)),
                _ => None,
            });
            let Some((c, at, length)) = reader else { return };
            let n = length.min(self.input.keys.len());
            let keys: Vec<u8> = self.input.keys.drain(..n).collect();
            let written = c.body.as_mut().map(|b| b.space.write(at, &keys));
            c.answer(if let Some(Ok(())) = written { Ok(n as u64) } else { Err(Error::BadAddress) });
        }
    }

    fn next_ready(&mut self) -> Option<usize> {
        let n = self.containers.len();
        let i = (1..=n).map(|step| (self.turn + step) % n).find(|&i| matches!(self.containers[i].state, State::Ready))?;
        self.turn = i;
        Some(i)
    }

    fn let_run(&mut self, i: usize) {
        let id = self.containers[i].id;
        let Some(body) = &mut self.containers[i].body else { return };
        let reply = match hal::run(&mut body.context, &body.space) {
            Trap::Timer => {
                self.containers[i].turns += 1;
                return;
            }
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
        // Requests can remove containers from the list, so find this one again.
        let Some(c) = self.containers.iter_mut().find(|c| c.id == id) else { return };
        match reply {
            Reply::Now(answer) => c.answer(answer),
            Reply::Later(state) => {
                c.state = state;
                self.deliver_keys();
            }
            Reply::End(ending) => self.end(id, ending),
            Reply::Collect(child, ending) => {
                c.answer(Ok(ending));
                self.containers.retain(|c| c.id != child);
            }
        }
        self.settle();
    }

    // ---- Messages ----------------------------------------------------------

    /// Deliver every message that can be, and answer whoever waits in vain.
    /// Nothing is ever stored here: a message goes straight from the sender's
    /// memory to the receiver's once both are waiting.
    fn settle(&mut self) {
        while (0..self.containers.len()).any(|i| match self.containers[i].state {
            State::Receiving { slots, at, room } => self.settle_receiver(i, slots, at, room),
            State::Sending(m) if !self.is_held(m.through.other(), i) => {
                self.containers[i].answer(Err(Error::Closed));
                true
            }
            _ => false,
        }) {}
        for c in &mut self.containers {
            if matches!(c.state, State::Sending(m) if m.now) {
                c.answer(Err(Error::Busy));
            }
        }
    }
    /// Does anyone but container `i` hold this end?
    fn is_held(&self, end: End, i: usize) -> bool {
        self.containers.iter().enumerate().any(|(n, c)| n != i && c.slots.contains(&Some(Thing::Channel(end))))
    }
    /// True if anything changed.
    fn settle_receiver(&mut self, to: usize, slots: u64, at: u64, room: usize) -> bool {
        let ends: Vec<(usize, End)> = self.containers[to].slots.iter().enumerate()
            .filter(|(slot, _)| slots >> slot & 1 == 1)
            .filter_map(|(slot, thing)| if let Some(Thing::Channel(end)) = thing { Some((slot, *end)) } else { None })
            .collect();
        // Take the oldest message, so that nobody is kept waiting by a busier app.
        let next = self.containers.iter().enumerate().filter(|(from, _)| *from != to).filter_map(|(from, c)| {
            let State::Sending(m) = c.state else { return None };
            let slot = ends.iter().find(|(_, end)| end.other() == m.through)?.0;
            Some((m.order, from, slot, m))
        }).min_by_key(|m| m.0);
        let Some((_, from, slot, m)) = next else {
            let gone = ends.iter().find(|(_, end)| !self.is_held(end.other(), to));
            if let Some(&(slot, _)) = gone {
                let nothing = Received { from: slot, length: 0, channel: None, closed: true };
                self.containers[to].answer(Ok(nothing.encode()));
            }
            return gone.is_some();
        };

        let bytes = self.read_bytes(from, m.at, m.length as u64);
        let has_room = m.length <= room && (m.lend.is_none() || self.containers[to].has_free_slot());
        match bytes {
            Err(e) => self.containers[from].answer(Err(e)),
            Ok(_) if !has_room => self.containers[from].answer(Err(Error::LimitReached)),
            Ok(bytes) => {
                if let Err(e) = self.write_bytes(to, at, room as u64, &bytes) {
                    self.containers[to].answer(Err(e));
                    return true;
                }
                let channel = m.lend.and_then(|end| {
                    let slot = self.containers[to].free_slot()?;
                    self.containers[to].slots[slot] = Some(Thing::Channel(end));
                    Some(slot)
                });
                let received = Received { from: slot, length: m.length, channel, closed: false };
                self.containers[to].answer(Ok(received.encode()));
                match m.answer {
                    Some((slot, room)) => self.containers[from].state = State::Receiving { slots: 1 << slot, at: m.at, room },
                    None => self.containers[from].answer(Ok(0)),
                }
            }
        }
        true
    }

    /// SEND and CALL.
    fn send(&mut self, i: usize, a: [u64; 4], lend: Option<u64>, now: bool, room: Option<u64>) -> Reply {
        let c = &self.containers[i];
        let Some(Thing::Channel(through)) = c.thing(a[0]) else { return Err(Error::NotAllowed).into() };
        let lend = match lend.map(|slot| c.thing(slot)) {
            None => None,
            // Only channels can travel. Everything else is given when an app starts,
            // so that what an app can do stays what its listing says.
            Some(Some(Thing::Channel(end))) => Some(end),
            Some(_) => return Err(Error::NotAllowed).into(),
        };
        if a[2] > MAX_MESSAGE as u64 || room.is_some_and(|r| r > MAX_MESSAGE as u64) {
            return Err(Error::BadRequest).into();
        }
        self.next_message += 1;
        Reply::Later(State::Sending(Message {
            through, at: a[1], length: a[2] as usize, lend, now, order: self.next_message,
            answer: room.map(|r| (a[0] as usize, r as usize)),
        }))
    }

    /// End a container and all that it started. Its memory is freed here.
    fn end(&mut self, id: Id, ending: Ending) {
        let children: Vec<Id> = self.containers.iter().filter(|c| c.parent == id).map(|c| c.id).collect();
        for child in children {
            self.end(child, Ending::Stopped);
            self.containers.retain(|c| c.id != child);
        }
        let Some(c) = self.containers.iter_mut().find(|c| c.id == id) else { return };
        if matches!(c.state, State::Ended(_)) {
            return;
        }
        c.state = State::Ended(ending);
        c.body = None;
        c.slots = Vec::new();
        if c.parent == 0 {
            self.containers.retain(|c| c.id != id);
            return;
        }
        // Whoever waits for it gets the answer now. Otherwise it stays, as a
        // name and an ending, until its parent asks.
        let waiting = self.containers.iter_mut().find_map(|c| match c.state {
            State::Waiting { slot, id: wanted } if wanted == id => Some((c, slot)),
            _ => None,
        });
        if let Some((parent, slot)) = waiting {
            parent.slots[slot] = None;
            parent.answer(Ok(ending.encode()));
            self.containers.retain(|c| c.id != id);
        }
    }

    // ---- Requests ----------------------------------------------------------

    fn request(&mut self, i: usize, number: u64, a: [u64; 4]) -> Reply {
        let thing = |k: &Self| k.containers[i].thing(a[0]);
        match number {
            call::EXIT => Reply::End(Ending::Exited(a[0] as u32)),
            call::WRITE => match thing(self) {
                Some(Thing::Console { .. }) => self.read_bytes(i, a[1], a[2]).map(|bytes| {
                    self.console.write(&bytes);
                    a[2]
                }),
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::READ => match thing(self) {
                Some(Thing::Console { keyboard: true }) if a[2] > 0 => {
                    Reply::Later(State::Reading { at: a[1], length: a[2].min(MAX_TEXT) as usize })
                }
                Some(Thing::Console { keyboard: true }) => Err(Error::BadRequest).into(),
                _ => Err(Error::NotAllowed).into(),
            },
            // Nothing to wait for, but it is someone else's turn.
            call::SLEEP if a[0] == 0 => Ok(0).into(),
            call::SLEEP => {
                let ticks = a[0].saturating_mul(TICKS_PER_SECOND).div_ceil(1000);
                Reply::Later(State::Sleeping { since: hal::ticks(), ticks })
            }
            call::DEVICE => match (thing(self), &mut self.containers[i].body) {
                (Some(Thing::Disk(d)), Some(body)) => body.device(d, a[1], a[2]),
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::GROW => self.containers[i].body.as_mut().map_or(Err(Error::BadRequest), |b| b.grow(a[0])).into(),
            call::TIME => match thing(self) {
                Some(Thing::Clock) => {
                    let t = hal::clock();
                    let [low, high] = t.year.to_le_bytes();
                    self.write_bytes(i, a[1], 7, &[low, high, t.month, t.day, t.hour, t.minute, t.second])
                }
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::LAUNCH => match thing(self) {
                Some(Thing::Launcher) => self.launch_request(i, a),
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::WAIT => match thing(self) {
                Some(Thing::Container(id)) => match self.containers.iter().find(|c| c.id == id).map(|c| &c.state) {
                    Some(State::Ended(ending)) => {
                        let code = ending.encode();
                        self.containers[i].slots[a[0] as usize] = None;
                        return Reply::Collect(id, code);
                    }
                    Some(_) => return Reply::Later(State::Waiting { slot: a[0] as usize, id }),
                    None => Err(Error::NotFound),
                },
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::STOP => match thing(self) {
                Some(Thing::Container(id)) => {
                    self.end(id, Ending::Stopped);
                    Ok(0)
                }
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::DESCRIBE => thing(self).map(|t| t.kind() as u64).ok_or(Error::NotFound).into(),
            call::CONTAINER => match thing(self) {
                Some(Thing::Monitor) => self.describe_container(a[1]).and_then(|line| self.write_bytes(i, a[2], a[3], line.as_bytes())),
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::APP => match thing(self) {
                Some(Thing::Launcher) => match usize::try_from(a[1]).ok().and_then(|n| APPS.get(n)) {
                    Some(app) => {
                        let wants: u64 = app.wants.iter().map(|w| *w as u64).sum();
                        self.write_bytes(i, a[2], a[3], format!("{}\n{wants}\n{}\n{}\n{}", app.name, app.about, app.offers, app.uses.join(",")).as_bytes())
                    }
                    None => Err(Error::NotFound),
                },
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::ARGUMENT => {
                let argument = self.containers[i].argument.clone();
                self.write_bytes(i, a[0], a[1], argument.as_bytes()).into()
            }
            call::POWER => match (thing(self), a[1]) {
                (Some(Thing::Power), 0) => Power::Off.go(),
                (Some(Thing::Power), 1) => Power::Restart.go(),
                (Some(Thing::Power), _) => Err(Error::BadRequest).into(),
                _ => Err(Error::NotAllowed).into(),
            },
            call::MEMORY => match (thing(self), a[1]) {
                (Some(Thing::Monitor), 0) => Ok(hal::free_frames() as u64 * 4),
                (Some(Thing::Monitor), 1) => Ok(hal::total_frames() as u64 * 4),
                (Some(Thing::Monitor), 2) => Ok(hal::heap_free() as u64),
                (Some(Thing::Monitor), _) => Err(Error::BadRequest),
                _ => Err(Error::NotAllowed),
            }
            .into(),
            call::CHANNEL => {
                let channel = self.next_channel;
                let c = &mut self.containers[i];
                let ends = [false, true].map(|second| {
                    let slot = c.free_slot()?;
                    c.slots[slot] = Some(Thing::Channel(End { channel, second }));
                    Some(slot)
                });
                match ends {
                    [Some(first), Some(second)] => {
                        self.next_channel += 1;
                        Ok((first | second << 8) as u64)
                    }
                    [first, _] => {
                        if let Some(slot) = first {
                            c.slots[slot] = None;
                        }
                        Err(Error::LimitReached)
                    }
                }
                .into()
            }
            call::SEND => {
                let lend = (a[3] & 0xFF).checked_sub(1);
                self.send(i, a, lend, a[3] & NOW != 0, None)
            }
            call::CALL => self.send(i, a, None, false, Some(a[3])),
            call::RECEIVE => {
                let all_channels = (0..64).filter(|s| a[0] >> s & 1 == 1)
                    .all(|s| matches!(self.containers[i].thing(s), Some(Thing::Channel(_))));
                if a[0] == 0 || !all_channels {
                    Err(Error::NotAllowed).into()
                } else {
                    Reply::Later(State::Receiving { slots: a[0], at: a[1], room: a[2].min(MAX_MESSAGE as u64) as usize })
                }
            }
            call::CLOSE => match thing(self) {
                // A running child has to be stopped and waited for instead.
                Some(Thing::Container(_)) | None => Err(Error::NotAllowed),
                Some(_) => {
                    self.containers[i].slots[a[0] as usize] = None;
                    Ok(0)
                }
            }
            .into(),
            _ => Err(Error::BadRequest).into(),
        }
    }

    fn read_bytes(&self, i: usize, at: u64, length: u64) -> Result<Vec<u8>, Error> {
        if length > MAX_TEXT.max(MAX_MESSAGE as u64) {
            return Err(Error::BadRequest);
        }
        let mut bytes = vec![0; length as usize];
        let body = self.containers[i].body.as_ref().ok_or(Error::BadRequest)?;
        body.space.read(at, &mut bytes).map_err(|_| Error::BadAddress)?;
        Ok(bytes)
    }
    /// Copy as much of `data` as fits, and return its whole length.
    fn write_bytes(&mut self, i: usize, at: u64, room: u64, data: &[u8]) -> Answer {
        let n = data.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        let body = self.containers[i].body.as_mut().ok_or(Error::BadRequest)?;
        body.space.write(at, &data[..n]).map_err(|_| Error::BadAddress)?;
        Ok(data.len() as u64)
    }

    fn launch_request(&mut self, i: usize, a: [u64; 4]) -> Answer {
        let line = String::from_utf8(self.read_bytes(i, a[1], a[2])?).map_err(|_| Error::BadRequest)?;
        let (name, argument) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let app = APPS.iter().find(|app| app.name == name).ok_or(Error::NotFound)?;
        // A container can only pass on what it holds itself, and the new one gets
        // no more than its app says it wants.
        let mut things = Vec::new();
        let mut channels = app.uses.len() + !app.offers.is_empty() as usize;
        for slot in (0..64).filter(|s| a[3] >> s & 1 == 1) {
            match self.containers[i].thing(slot).ok_or(Error::NotAllowed)? {
                Thing::Container(_) => return Err(Error::NotAllowed),
                Thing::Console { keyboard } if app.wants.contains(&Kind::Screen) => {
                    things.push(Thing::Console { keyboard: keyboard && app.wants.contains(&Kind::Keyboard) });
                }
                thing @ Thing::Channel(_) if channels > 0 => {
                    channels -= 1;
                    things.push(thing);
                }
                thing if app.wants.contains(&thing.kind()) => things.push(thing),
                _ => {}
            }
        }
        let slot = self.containers[i].free_slot().ok_or(Error::LimitReached)?;
        let id = self.launch(self.containers[i].id, app, String::from(argument.trim()), things)?;
        self.containers[i].slots[slot] = Some(Thing::Container(id));
        Ok(slot as u64)
    }

    fn describe_container(&self, n: u64) -> Result<String, Error> {
        let c = usize::try_from(n).ok().and_then(|n| self.containers.get(n)).ok_or(Error::NotFound)?;
        let doing = match c.state {
            State::Ready => "running",
            State::Reading { .. } => "waiting for you",
            State::Sleeping { .. } => "sleeping",
            State::Waiting { .. } => "waiting for an app",
            State::Sending(_) => "sending a message",
            State::Receiving { .. } => "waiting for work",
            State::Ended(_) => "ended",
        };
        Ok(format!("{}\n{}\n{doing}\n{}\n{}", c.id, c.name, c.pages() * 4, c.turns * 1000 / TICKS_PER_SECOND))
    }
}
