//! What is plugged in: finding keyboards, also behind hubs, listening to them, and noticing what comes and goes.
use crate::controller::{is_fine, Controller, Heard, Trouble, MOST, REPORTS, ROOM};
use rt::{alloc::vec::Vec, sleep};
use usb::describe::{self, find, Port, Request, Speed, Way, What};
use usb::keys::Keyboard;
use usb::xhci::{self, place_of, Answer, Context, Hub, Outcome, Place, Ring};

/// The place of every device's requests.
const REQUESTS: u8 = 1;
/// How often in a row a device's reports may fail before it is left alone.
const PATIENCE: u32 = 20;
/// How often to try to set up a device, each time after a reset.
const TRIES: usize = 3;

struct Device {
    slot: u8,
    place: Place,
    /// The hub that it is at, by its slot, and the port there.
    at: Option<(u8, u8)>,
    requests: Ring,
    reports: Ring,
    way: Option<Way>,
    /// For each place for a report, the order that waits for one there.
    waiting: [u64; REPORTS],
    /// How often in a row its reports failed, and whether that has to be seen to.
    failures: u32,
    halted: bool,
    kind: Kind,
}
enum Kind {
    New,
    Keyboard(Keyboard),
    /// `known`: a bit for each port with something that we have looked at.
    Hub { ports: u8, known: u16, changed: bool },
}

pub struct Devices {
    c: Controller,
    all: [Option<Device>; MOST],
    /// For each of the controller's ports, whether we have looked at what is there.
    known: Vec<bool>,
    /// Something was plugged in or out.
    changed: bool,
}

impl Devices {
    pub fn new(c: Controller) -> Devices {
        Devices { known: c.sockets.iter().map(|_| false).collect(), c, all: [const { None }; MOST], changed: true }
    }
    pub fn keyboards(&self) -> usize {
        self.all.iter().flatten().filter(|d| matches!(d.kind, Kind::Keyboard(_))).count()
    }

    /// Deal with all that is new, and then rest for 10 ms.
    pub fn round(&mut self) -> Result<(), Trouble> {
        while let Some(heard) = self.c.hear() {
            self.take(heard);
        }
        if self.c.is_broken() {
            return Err(Trouble::Controller);
        }
        for i in 0..MOST {
            if self.all[i].as_ref().is_some_and(|d| d.halted) {
                self.go_on(i)?;
            }
        }
        if core::mem::take(&mut self.changed) {
            self.look_around()?;
        }
        self.rest();
        Ok(())
    }
    /// 10 ms pass, for the keys that are held too.
    fn rest(&mut self) {
        sleep(10);
        for d in self.all.iter_mut().flatten() {
            if let Kind::Keyboard(keyboard) = &mut d.kind {
                if let Some(key) = keyboard.pass(10) {
                    let _ = self.c.usb.press(&[key]);
                }
            }
        }
    }
    /// Time that a device needs. Others can go on meanwhile.
    fn pause(&mut self, milliseconds: u32) {
        for _ in 0..milliseconds.div_ceil(10) {
            self.rest();
            while let Some(heard) = self.c.hear() {
                self.take(heard);
            }
        }
    }

    // ---- Answers -----------------------------------------------------------

    /// Deal with an answer that nobody waits for, such as a report.
    fn take(&mut self, heard: Heard) {
        let (order, slot, place, outcome, missing) = match heard.answer {
            Answer::Transfer { order, slot, place, outcome, missing } => (order, slot, place, outcome, missing),
            // Without these answers, we know nothing for sure. All ports are looked at again.
            Answer::Port | Answer::Lost => return self.changed = true,
            _ => return,
        };
        let Some((i, d)) = self.all.iter_mut().enumerate().find_map(|(i, d)| Some((i, d.as_mut().filter(|d| d.slot == slot)?))) else { return };
        let Some(way) = d.way.filter(|w| place_of(w.endpoint) == place) else { return };
        match outcome {
            Outcome::Fine => d.failures = 0,
            Outcome::Halted => return d.halted = true,
            Outcome::Stopped | Outcome::Failed => return,
        }
        let Some(which) = d.waiting.iter().position(|w| *w == order) else { return };
        let room = ROOM.min(way.packet as usize);
        let report = &heard.report(i, which)[..room.saturating_sub(missing as usize)];
        match &mut d.kind {
            Kind::Keyboard(keyboard) => {
                let mut keys = Vec::new();
                keyboard.report(report, |key| keys.push(key));
                let _ = self.c.usb.press(&keys);
            }
            Kind::Hub { changed, .. } => (*changed, self.changed) = (true, true),
            Kind::New => {}
        }
        Self::listen(&mut self.c, i, d, &way, which);
    }
    /// Have a device report to one of its places.
    fn listen(c: &mut Controller, i: usize, d: &mut Device, way: &Way, which: usize) {
        let receive = xhci::receive(c.report_address(i, which), ROOM.min(way.packet as usize) as u32);
        d.waiting[which] = c.transfer(&mut d.reports, d.slot, place_of(way.endpoint), &[receive]);
    }
    /// Wait for an answer for at most this many milliseconds. Everything else is dealt with meanwhile.
    fn wait_for(&mut self, mut mine: impl FnMut(&Heard) -> bool, milliseconds: u32) -> Option<Heard> {
        // Most come within microseconds, or a few milliseconds.
        for tries in 0..200 + milliseconds / 10 {
            while let Some(heard) = self.c.hear() {
                if mine(&heard) {
                    return Some(heard);
                }
                self.take(heard);
            }
            if tries < 200 { sleep(0) } else { self.rest() }
        }
        None
    }
    /// Give the controller an order, and wait until it is done. Returns the slot that the answer names.
    fn order(&mut self, order: xhci::Entry) -> Result<u8, Trouble> {
        let number = self.c.order(order);
        // Giving a device its address can take long, if that doesn't listen.
        let heard = self.wait_for(|h| matches!(h.answer, Answer::Order { order, .. } if order == number), 10_000);
        match heard.map(|h| h.answer) {
            Some(Answer::Order { slot, outcome, .. }) => is_fine(outcome).map(|_| slot),
            _ => Err(Trouble::Controller),
        }
    }
    /// Ask a device something, and return what it says.
    fn ask(&mut self, i: usize, request: Request) -> Result<Vec<u8>, Trouble> {
        let Some(d) = &mut self.all[i] else { return Err(Trouble::Device) };
        let (slot, length) = (d.slot, u16::from_le_bytes([request[6], request[7]]));
        let (first, data, last) = (xhci::ask(request), xhci::ask_data(self.c.data_address(), length), xhci::ask_end(length > 0));
        let end = match length {
            0 => self.c.transfer(&mut d.requests, slot, REQUESTS, &[first, last]),
            _ => self.c.transfer(&mut d.requests, slot, REQUESTS, &[first, data, last]),
        };
        let mut short = 0;
        let heard = self.wait_for(|h| match h.answer {
            Answer::Transfer { order, slot: s, place: REQUESTS, outcome, missing } if s == slot => {
                // If less comes than there is room for, that gets an answer of its own before the last.
                let is_last = order == end || outcome != Outcome::Fine;
                if !is_last {
                    short = missing;
                }
                is_last
            }
            _ => false,
        }, 3000);
        let outcome = match heard.as_ref().map(|h| h.answer) {
            Some(Answer::Transfer { outcome: Outcome::Fine, .. }) => {
                let data = heard.as_ref().map_or(&[][..], Heard::data);
                return Ok(data[..(length as usize).saturating_sub(short as usize).min(data.len())].into());
            }
            Some(Answer::Transfer { outcome, .. }) => outcome,
            _ => Outcome::Stopped,
        };
        self.clear(i, REQUESTS, outcome == Outcome::Halted)?;
        Err(Trouble::Device)
    }
    /// A device refused something, or doesn't answer. Empty the ring, so that the next thing can be asked.
    fn clear(&mut self, i: usize, place: u8, halted: bool) -> Result<(), Trouble> {
        let Some(slot) = self.all[i].as_ref().map(|d| d.slot) else { return Ok(()) };
        self.order(if halted { xhci::forget_halt(slot, place) } else { xhci::stop(slot, place) }).map(|_| ()).or_else(unless_broken)?;
        let ring = self.c.empty(i, (place != REQUESTS) as usize);
        self.order(xhci::go_on_at(slot, place, ring.address())).map(|_| ()).or_else(unless_broken)?;
        if let Some(d) = &mut self.all[i] {
            *(if place == REQUESTS { &mut d.requests } else { &mut d.reports }) = ring;
        }
        Ok(())
    }
    /// A device's reports have stopped. Mostly it was pulled out, and then we are about to hear of that.
    fn go_on(&mut self, i: usize) -> Result<(), Trouble> {
        let Some((way, failures)) = self.all[i].as_mut().and_then(|d| {
            (d.halted, d.failures) = (false, d.failures + 1);
            Some((d.way?, d.failures))
        }) else { return Ok(()) };
        if failures > PATIENCE {
            return Ok(());
        }
        // The device has to forget it too, or both wait for different packets.
        let _ = self.ask(i, describe::forget_halt(way.endpoint)).map(|_| ()).or_else(unless_broken)?;
        self.clear(i, place_of(way.endpoint), true)?;
        self.listen_all(i, &way);
        Ok(())
    }
    fn listen_all(&mut self, i: usize, way: &Way) {
        if let Some(d) = &mut self.all[i] {
            (0..REPORTS).for_each(|which| Self::listen(&mut self.c, i, d, way, which));
        }
    }

    // ---- Coming and going --------------------------------------------------

    /// See what has changed at all ports, the controller's own first.
    fn look_around(&mut self) -> Result<(), Trouble> {
        for n in 0..self.known.len() {
            let socket = self.c.sockets[n];
            let port = self.c.look(socket);
            if self.known[n] && (port.changed || !port.connected) {
                self.known[n] = false;
                self.end_where(|d| d.at.is_none() && d.place.port == socket.number)?;
            }
            if !port.connected || self.known[n] {
                continue;
            }
            self.known[n] = true;
            for _ in 0..TRIES {
                // It may not sit firmly yet.
                self.pause(100);
                if !self.c.look(socket).connected {
                    break;
                }
                let Some(speed) = self.c.reset(socket) else { continue };
                // Newer devices are at other ports.
                let Some(speed) = Speed::from_number(speed) else { break };
                let place = Place { port: socket.number, route: 0, speed, between: None };
                if self.begin(place, None, socket.kind)? {
                    break;
                }
            }
        }
        for i in 0..MOST {
            let Some(Device { slot, kind: Kind::Hub { ports, changed: changed @ true, .. }, .. }) = &mut self.all[i] else { continue };
            (*changed, self.changed) = (false, true); // there may be a hub at this hub
            let (slot, ports) = (*slot, *ports);
            for port in 1..=ports {
                // If the hub itself is gone, so are its ports.
                self.look_at(i, slot, port).or_else(unless_broken)?;
            }
        }
        Ok(())
    }
    /// How a hub's port is now. Its changes are noted only once.
    fn port(&mut self, hub: usize, port: u8) -> Result<Port, Trouble> {
        let state = self.ask(hub, describe::port_state(port))?;
        let state = Port::new(state.try_into().map_err(|_| Trouble::Device)?);
        for bit in (0..5).filter(|bit| state.changes >> bit & 1 == 1) {
            self.ask(hub, describe::clear_port(port, describe::CHANGES + bit))?;
        }
        Ok(state)
    }
    /// The same for a hub's port.
    fn look_at(&mut self, hub: usize, slot: u8, port: u8) -> Result<(), Trouble> {
        let now = self.port(hub, port)?;
        let bit = 1 << port;
        let Some(Device { kind: Kind::Hub { known, .. }, place, .. }) = &mut self.all[hub] else { return Ok(()) };
        let (place, was_known) = (*place, *known & bit != 0);
        let gone = was_known && (now.changes & 1 == 1 || !now.connected);
        *known = if now.connected { *known | bit } else { *known & !bit };
        if gone {
            self.end_where(|d| d.at == Some((slot, port)))?;
        }
        if !now.connected || was_known && !gone {
            return Ok(());
        }
        for _ in 0..TRIES {
            self.pause(100);
            if !self.port(hub, port)?.connected {
                break;
            }
            self.ask(hub, describe::set_port(port, describe::RESET))?;
            let mut state = None;
            for _ in 0..50 {
                self.pause(10);
                state = Some(self.port(hub, port)?).filter(|s| !s.resetting);
                if state.is_some_and(|s| s.enabled || !s.connected) {
                    break;
                }
            }
            self.pause(20);
            let Some(state) = state.filter(|s| s.enabled) else { continue };
            let Some(place) = place.behind(slot, port, state.speed) else { break };
            if self.begin(place, Some((slot, port)), 0)? {
                break;
            }
        }
        Ok(())
    }

    /// Get to know a device that was reset just now. If it is nothing for us, it is left alone. False if that didn't work and may
    /// work after another reset.
    fn begin(&mut self, place: Place, at: Option<(u8, u8)>, kind: u32) -> Result<bool, Trouble> {
        let Some(i) = self.all.iter().position(Option::is_none) else { return Ok(true) };
        let slot = match self.order(xhci::new_slot(kind)) {
            Ok(slot) => slot,
            // It has no more of them.
            Err(Trouble::Device) => return Ok(true),
            Err(why) => return Err(why),
        };
        let [requests, reports] = self.c.prepare(i, slot);
        self.all[i] = Some(Device { slot, place, at, requests, reports, way: None, waiting: [0; REPORTS], failures: 0, halted: false, kind: Kind::New });
        match self.introduce(i, slot, place, requests.address(), reports.address()) {
            Ok(Some(kind)) => {
                if let Some(d) = &mut self.all[i] {
                    self.changed |= matches!(kind, Kind::Hub { .. });
                    d.kind = kind;
                }
                Ok(true)
            }
            Ok(None) => self.end(i).map(|_| true),
            Err(Trouble::Device) => self.end(i).map(|_| false),
            Err(why) => Err(why),
        }
    }
    /// Ask a new device what it is, and set it up if it is for us.
    fn introduce(&mut self, i: usize, slot: u8, place: Place, requests: u64, reports: u64) -> Result<Option<Kind>, Trouble> {
        let size = self.c.size;
        // Slow devices take 8 bytes at once, or say that they take more.
        let guess = if place.speed == Speed::High { 64 } else { 8 };
        let context = self.c.describe(&Context::address(size, place, guess, requests));
        self.order(xhci::give_address(slot, context))?;
        self.pause(10);
        let first = self.ask(i, describe::about_device(8))?;
        let packet = match first[..] {
            [_, 1, _, _, _, _, _, packet @ (8 | 16 | 32 | 64)] => packet as u16,
            _ => return Err(Trouble::Device),
        };
        if packet != guess {
            let context = self.c.describe(&Context::packet(size, place, packet, requests));
            self.order(xhci::change_packet(slot, context))?;
        }
        let what = if first[4] == describe::HUB { What::Hub } else { What::Keyboard };
        let start = self.ask(i, describe::about_configuration(9))?;
        let &[_, 2, low, high, ..] = &start[..] else { return Err(Trouble::Device) };
        let whole = self.ask(i, describe::about_configuration(u16::from_le_bytes([low, high]).clamp(9, crate::controller::DATA_ROOM as u16)))?;
        let Some(way) = find(&whole, what) else { return Ok(None) };
        let context = self.c.describe(&Context::reports(size, place, &way, reports));
        self.order(xhci::add_endpoint(slot, context))?;
        self.ask(i, describe::configure(way.configuration))?;
        let kind = match what {
            What::Keyboard => {
                // Some refuse one of these, and work all the same.
                for request in [describe::simple_reports(way.interface), describe::only_changes(way.interface)] {
                    self.ask(i, request).map(|_| ()).or_else(unless_broken)?;
                }
                Kind::Keyboard(Keyboard::default())
            }
            What::Hub => {
                let about = self.ask(i, describe::about_hub(9))?;
                let &[_, _, ports, low, _, wait, ..] = &about[..] else { return Err(Trouble::Device) };
                // The route to a device has room for 15.
                let ports = ports.min(15);
                let context = self.c.describe(&Context::hub(size, place, &way, Hub { ports, pause: low >> 5 & 3 }));
                self.order(xhci::add_endpoint(slot, context))?;
                for port in 1..=ports {
                    self.ask(i, describe::set_port(port, describe::POWER))?;
                }
                self.pause(wait as u32 * 2 + 100);
                Kind::Hub { ports, known: 0, changed: true }
            }
        };
        if let Some(d) = &mut self.all[i] {
            d.way = Some(way);
        }
        self.listen_all(i, &way);
        Ok(Some(kind))
    }

    /// Forget the devices that this picks, with all that is behind them.
    fn end_where(&mut self, which: impl Fn(&Device) -> bool) -> Result<(), Trouble> {
        while let Some(i) = self.all.iter().position(|d| d.as_ref().is_some_and(&which)) {
            self.end(i)?;
        }
        Ok(())
    }
    fn end(&mut self, i: usize) -> Result<(), Trouble> {
        let Some(slot) = self.all[i].as_ref().map(|d| d.slot) else { return Ok(()) };
        // Those at a hub go first. There are at most five hubs in a row, and no circles.
        while let Some(behind) = self.all.iter().position(|d| d.as_ref().is_some_and(|d| d.at.is_some_and(|at| at.0 == slot))) {
            self.end(behind)?;
        }
        // From here on, nothing more is said about it, and its keys are no longer held.
        self.all[i] = None;
        // After this, the controller uses none of its memory. If it refuses, that can't be trusted.
        self.order(xhci::end_slot(slot)).map_err(|_| Trouble::Controller)?;
        self.c.release(slot);
        Ok(())
    }
}
/// What a device does wrong is its own loss. What the controller does isn't.
fn unless_broken(why: Trouble) -> Result<(), Trouble> {
    match why {
        Trouble::Device => Ok(()),
        Trouble::Controller => Err(why),
    }
}
