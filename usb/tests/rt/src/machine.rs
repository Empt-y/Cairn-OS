//! The controller, and the devices on it.
use std::{cell::RefCell, collections::{BTreeMap, VecDeque}};

pub const LENGTH: usize = 0x2000;
const MAIN: usize = 0x20;
const PORTS: usize = MAIN + 0x400;
const MORE: usize = 0x500;
const BELLS: usize = 0x800;
const ANSWERS: usize = 0x1020;
/// Ports 1 to 4 are for speeds that keyboards have, and the others for newer ones.
const SOCKETS: usize = 8;
/// How many devices it knows at once.
const SLOTS: u8 = 20;

thread_local! { static MACHINE: RefCell<Machine> = RefCell::new(Machine::new(Options::default())); }
pub fn with<R>(f: impl FnOnce(&mut Machine) -> R) -> R {
    MACHINE.with(|m| f(&mut m.borrow_mut()))
}

#[derive(Clone, Copy, Default)]
pub struct Options {
    /// 64 bytes for each part of a context, and not 32.
    pub large: bool,
    /// How many pages it wants for itself.
    pub own: u32,
    /// The firmware uses it, and lets go when it is asked, or (true) doesn't.
    pub firmware: Option<bool>,
    pub unprotected: bool,
    pub off: bool,
}

/// What a device does wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Broken {
    /// It refuses the request with this number.
    Refuses(u8),
    /// It answers nothing at all.
    Silent,
    /// The same, but only when it is asked for this.
    Ignores(u8),
    /// All that it says is random, from this seed.
    Mad(u64),
}
pub enum Kind { Keyboard, Hub(Vec<Socket>), Other }
/// A port of a hub.
#[derive(Default)]
pub struct Socket { gadget: Option<Gadget>, powered: bool, enabled: bool, changes: u16 }
pub struct Gadget {
    /// 1 is full speed, 2 is low, 3 is high.
    speed: u32,
    about: Vec<u8>,
    whole: Vec<u8>,
    kind: Kind,
    pub broken: Option<Broken>,
    /// Where it stands: it has to be reset, then it gets an address, and then it is set up.
    reset: bool,
    addressed: bool,
    configured: bool,
    simple: bool,
    reports: VecDeque<Vec<u8>>,
    /// How many of the next reports go wrong on the way.
    pub faults: u32,
}
impl Gadget {
    fn new(speed: u32, packet: u8, class: u8, whole: Vec<u8>, kind: Kind) -> Gadget {
        Gadget { speed, about: vec![18, 1, 0, 2, class, 0, 0, packet, 1, 2, 3, 4, 5, 6, 0, 0, 0, 1], whole, kind, broken: None,
                 reset: false, addressed: false, configured: false, simple: false, reports: VecDeque::new(), faults: 0 }
    }
    /// A mouse, a keyboard and something more in one device, as many keyboards are. The keyboard has endpoint 2.
    pub fn keyboard(speed: u32, packet: u8) -> Gadget {
        let mut whole = vec![9, 2, 0, 0, 2, 3, 0, 0xA0, 50, 9, 4, 0, 0, 1, 3, 1, 2, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 50, 0, 7, 5, 0x81, 3, 4, 0, 10];
        whole.extend([9, 4, 1, 0, 2, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x01, 3, 8, 0, 10, 7, 5, 0x82, 3, 8, 0, 10]);
        whole[2] = whole.len() as u8;
        Gadget::new(speed, packet, 0, whole, Kind::Keyboard)
    }
    pub fn hub(speed: u32, ports: usize) -> Gadget {
        let whole = vec![9, 2, 25, 0, 1, 1, 0, 0xE0, 50, 9, 4, 0, 0, 1, 9, 0, 0, 0, 7, 5, 0x81, 3, 1, 0, 12];
        Gadget::new(speed, 64, 9, whole, Kind::Hub((0..ports).map(|_| Socket::default()).collect()))
    }
    pub fn other(speed: u32) -> Gadget {
        Gadget::new(speed, 64, 0, vec![9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 8, 6, 80, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0], Kind::Other)
    }
    pub fn broken(self, broken: Broken) -> Gadget {
        Gadget { broken: Some(broken), ..self }
    }
    pub fn report(&mut self, report: &[u8]) {
        self.reports.push_back(report.into());
    }
    fn restart(&mut self) {
        (self.reset, self.addressed, self.configured, self.simple) = (true, false, false, false);
        if let Kind::Hub(ports) = &mut self.kind {
            ports.iter_mut().for_each(|p| (p.powered, p.enabled) = (false, false));
        }
    }
    /// The answer to a request, or the code for what went wrong.
    fn ask(&mut self, r: [u8; 8]) -> Result<Vec<u8>, u32> {
        let (value, index, length) = (u16::from_le_bytes([r[2], r[3]]), u16::from_le_bytes([r[4], r[5]]), u16::from_le_bytes([r[6], r[7]]) as usize);
        match &mut self.broken {
            Some(Broken::Refuses(n)) if *n == r[1] => return Err(6),
            Some(Broken::Silent) => return Err(0),
            Some(Broken::Ignores(n)) if *n == r[1] => return Err(0),
            Some(Broken::Mad(seed)) => {
                let mut next = || { *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (*seed >> 40) as u8 };
                return match next() % 16 {
                    0 => Err(6),
                    1 => Err(4),
                    n => {
                        // Half of it is right, so that it gets further.
                        let right = match (r[0], r[1], r[3]) { (0x80, 6, 1) => &self.about[..], (0x80, 6, 2) => &self.whole[..], _ => &[] };
                        let size = if n < 4 { next() as usize * 4 } else { length };
                        Ok((0..size.min(length)).map(|i| match right.get(i) { Some(b) if next() % 24 != 0 => *b, _ => next() }).collect())
                    }
                };
            }
            _ => {}
        }
        let cut = |bytes: &[u8]| Ok(bytes[..bytes.len().min(length)].to_vec());
        match (r[0], r[1]) {
            (0x80, 6) => match value >> 8 { 1 => cut(&self.about), 2 => cut(&self.whole), _ => Err(6) },
            (0, 9) => { assert_eq!(value as u8, self.whole[5]); self.configured = true; Ok(vec![]) }
            (2, 1) => { assert!(self.configured && value == 0); Ok(vec![]) }
            (0x21, 0x0B) => { assert!(self.configured && matches!(self.kind, Kind::Keyboard) && (value, index) == (0, 1)); self.simple = true; Ok(vec![]) }
            (0x21, 0x0A) => Ok(vec![]),
            (kind, what) => {
                let Kind::Hub(ports) = &mut self.kind else { return Err(6) };
                assert!(self.configured, "a hub is asked before it is set up");
                if kind == 0xA0 {
                    return cut(&[9, 0x29, ports.len() as u8, 1 << 5, 0, 50, 0, 0, 0xFF]);
                }
                let port = &mut ports[index as usize - 1];
                match (kind, what, value) {
                    (0xA3, 0, 0) => {
                        let there = port.gadget.as_ref().filter(|_| port.powered);
                        let speed = there.map_or(0, |g| match g.speed { 2 => 1 << 9, 3 => 1 << 10, _ => 0 });
                        let now = there.is_some() as u16 | (port.enabled as u16) << 1 | (port.powered as u16) << 8 | speed;
                        cut(&[now.to_le_bytes(), port.changes.to_le_bytes()].concat())
                    }
                    (0x23, 3, 8) => { port.powered = true; port.changes |= port.gadget.is_some() as u16; Ok(vec![]) }
                    (0x23, 3, 4) => {
                        assert!(port.powered);
                        if let Some(g) = &mut port.gadget {
                            g.restart();
                            (port.enabled, port.changes) = (true, port.changes | 1 << 4);
                        }
                        Ok(vec![])
                    }
                    (0x23, 1, 16..=20) => { port.changes &= !(1 << (value - 16)); Ok(vec![]) }
                    _ => panic!("a hub doesn't know {r:?}"),
                }
            }
        }
    }
    /// What it has to report by itself, or the code for what went wrong.
    fn next_report(&mut self) -> Option<Result<Vec<u8>, u32>> {
        if !self.configured {
            return None;
        }
        if let Some(Broken::Mad(_)) = self.broken {
            return Some(self.ask([0, 0, 0, 0, 0, 0, 8, 0]));
        }
        if let Kind::Hub(ports) = &self.kind {
            let changed = ports.iter().enumerate().map(|(i, p)| ((p.changes != 0) as u8) << (i + 1)).sum::<u8>();
            return (changed != 0).then(|| Ok(vec![changed]));
        }
        if self.faults > 0 && !self.reports.is_empty() {
            self.faults -= 1;
            return Some(Err(4));
        }
        self.reports.pop_front().map(Ok)
    }
}

/// A ring that the driver writes: where we are, and whose turn it is.
#[derive(Clone, Copy, Debug)]
struct Ring { at: u64, turn: u32 }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State { Running, Halted, Stopped }
struct Endpoint { ring: Ring, state: State, packet: u32 }
struct Slot { port: usize, route: u32, speed: u32, between: (u32, u32), hub: Option<u32>, endpoints: BTreeMap<u32, Endpoint> }

pub struct Machine {
    pub options: Options,
    pub memory: Vec<(u64, Vec<u8>)>,
    pub typed: Vec<u8>,
    /// Milliseconds since the start.
    pub now: u64,
    started: bool,
    registers: Vec<u32>,
    orders: Ring,
    answers: Ring,
    answers_next: u64,
    sockets: Vec<Option<Gadget>>,
    slots: BTreeMap<u8, Slot>,
}
fn number(low: u32, high: u32) -> u64 {
    low as u64 | (high as u64) << 32
}

impl Machine {
    pub fn new(options: Options) -> Machine {
        let mut registers = vec![0; LENGTH / 4];
        let mut set = |at: usize, n: u32| registers[at / 4] = n;
        set(0, 0x0110_0000 | MAIN as u32);
        set(4, (SOCKETS as u32) << 24 | 1 << 8 | SLOTS as u32);
        set(8, (options.own & 31) << 27 | (options.own >> 5) << 21);
        set(0x10, ((MORE / 4) as u32) << 16 | (options.large as u32) << 2 | 1);
        set(0x14, BELLS as u32);
        set(0x18, ANSWERS as u32 - 0x20);
        set(MORE, 4 << 8 | 1 | (options.firmware.is_some() as u32) << 16);
        set(MORE + 4, if options.firmware.is_some() { 0xE000 | 1 } else { 0 });
        // What the ports are: the newer ones, then those for keyboards.
        set(MORE + 0x10, 3 << 24 | 4 << 8 | 2);
        set(MORE + 0x18, 4 << 8 | 5);
        set(MORE + 0x20, 2 << 24 | 2);
        set(MORE + 0x28, 4 << 8 | 1);
        set(MAIN + 4, 0);
        set(MAIN, 1); // the firmware left it on
        set(MAIN + 8, 1);
        if options.off {
            registers.fill(u32::MAX);
        }
        Machine { options, memory: vec![], typed: vec![], now: 0, started: false, registers, orders: Ring { at: 0, turn: 1 }, answers: Ring { at: 0, turn: 1 }, answers_next: 0,
                  sockets: (0..SOCKETS).map(|_| None).collect(), slots: BTreeMap::new() }
    }
    pub fn install(self) {
        MACHINE.with(|m| *m.borrow_mut() = self);
    }
    /// How many devices it has in mind.
    pub fn slots(&self) -> usize {
        self.slots.len()
    }
    /// Whether nobody has changed anything about the controller.
    pub fn is_untouched(&self) -> bool {
        self.registers[MAIN / 4] & 1 == 1 && self.registers[MORE / 4] >> 24 == 0 && !self.started
    }

    // ---- Memory ------------------------------------------------------------

    pub fn add_memory(&mut self, size: usize) -> usize {
        let at = self.memory.last().map_or(16 << 20, |m| m.0 + m.1.len() as u64);
        self.memory.push((at, vec![0; size]));
        self.memory.len() - 1
    }
    pub fn address(&self, region: usize, offset: usize) -> u64 {
        assert!(offset < self.memory[region].1.len());
        self.memory[region].0 + offset as u64
    }
    fn bytes(&mut self, at: u64, size: usize) -> &mut [u8] {
        let Some((start, bytes)) = self.memory.iter_mut().find(|(start, bytes)| (*start..*start + bytes.len() as u64).contains(&at)) else { panic!("the controller is led to {at:#x}, where nothing is") };
        &mut bytes[(at - *start) as usize..][..size]
    }
    fn get(&mut self, at: u64) -> u32 {
        u32::from_le_bytes(self.bytes(at, 4).try_into().unwrap())
    }
    /// The next entry of a ring, if it is there.
    fn take(&mut self, ring: &mut Ring) -> Option<(u64, [u32; 4])> {
        loop {
            let (at, entry) = (ring.at, [0, 4, 8, 12].map(|i| self.get(ring.at + i)));
            if entry[3] & 1 != ring.turn {
                return None;
            }
            ring.at += 16;
            if entry[3] >> 10 & 63 != 6 {
                return Some((at, entry));
            }
            ring.at = number(entry[0], entry[1]) & !15;
            ring.turn ^= entry[3] >> 1 & 1;
        }
    }
    fn say(&mut self, kind: u32, about: u64, state: u32, more: u32) {
        let table = number(self.registers[(ANSWERS + 0x10) / 4], self.registers[(ANSWERS + 0x14) / 4]);
        let (start, size) = (number(self.get(table), self.get(table + 4)), self.get(table + 8) as u64);
        assert!((16..=4096).contains(&size));
        let read = number(self.registers[(ANSWERS + 0x18) / 4], self.registers[(ANSWERS + 0x1C) / 4]) & !15;
        let next = (self.answers_next + 1) % size;
        assert_ne!(start + next * 16, read, "nobody reads the answers");
        let entry = [about as u32, (about >> 32) as u32, state, more | kind << 10 | self.answers.turn];
        let bytes: Vec<u8> = entry.iter().flat_map(|n| n.to_le_bytes()).collect();
        let at = start + self.answers_next * 16;
        self.bytes(at, 16).copy_from_slice(&bytes);
        self.answers_next = next;
        if next == 0 {
            self.answers.turn ^= 1;
        }
    }

    // ---- Registers ---------------------------------------------------------

    fn is_on(&self) -> bool {
        self.registers[MAIN / 4] & 1 == 1
    }
    fn port(at: usize) -> Option<usize> {
        (PORTS..PORTS + SOCKETS * 16).contains(&at).then(|| (at - PORTS) / 16).filter(|_| at % 16 == 0)
    }
    pub fn read(&mut self, at: usize) -> u32 {
        let now = self.registers[at / 4];
        if self.options.off {
            return now;
        }
        match at - at.min(MAIN) {
            4 if at == MAIN + 4 => now & !1 | !self.is_on() as u32,
            _ => match Self::port(at) {
                Some(port) => now & !(1 | 15 << 10) | self.sockets[port].as_ref().map_or(0, |g| 1 | g.speed << 10),
                None => now,
            },
        }
    }
    pub fn write(&mut self, at: usize, value: u32) {
        assert!(!self.options.off);
        let now = self.registers[at / 4];
        if let Some(port) = Self::port(at) {
            assert!(self.started, "a port is used before the controller starts");
            assert!(port < 4, "a port for newer devices is used");
            let mut new = now & !(value & 0x7F << 17) & !(value & 2) & !(3 << 14 | 7 << 25) | value & (3 << 14 | 7 << 25);
            assert!(value & 1 << 9 != 0, "a port is switched off");
            if value & 1 << 4 != 0 {
                new = new & !2 | 1 << 21;
                if let Some(g) = &mut self.sockets[port] {
                    g.restart();
                    new |= 2;
                }
            }
            self.registers[at / 4] = new;
            if new & 1 << 21 != 0 && now & 1 << 21 == 0 {
                self.say(34, ((port + 1) as u64) << 24, 1 << 24, 0);
            }
            return;
        }
        match at {
            _ if at == MAIN => {
                if value & 2 != 0 {
                    assert!(!self.is_on(), "a reset while it runs");
                    assert!(self.registers[MORE / 4] & 1 << 16 == 0, "the firmware still has it");
                    assert!(self.registers[MORE / 4 + 1] & 0xE001 == 0, "the firmware can still be called");
                    self.registers[MAIN / 4 + 1] = 0;
                    self.registers[PORTS / 4..(PORTS + SOCKETS * 16) / 4].fill(0);
                    for p in 0..SOCKETS {
                        self.registers[(PORTS + p * 16) / 4] = 1 << 9 | (self.sockets[p].is_some() as u32) << 17;
                    }
                    return self.registers[MAIN / 4] = 0;
                }
                assert!(value & 1 == 0 || self.started && self.registers[(ANSWERS + 8) / 4] == 1);
                assert!(value & !1 == 0, "it is to do more than run");
                let begins = value & 1 == 1 && !self.is_on();
                self.registers[MAIN / 4] = value;
                if begins {
                    self.begin();
                }
            }
            MORE => {
                // The firmware lets go at once, or never.
                let frees = self.options.firmware == Some(true) && value >> 24 & 1 == 1;
                self.registers[at / 4] = if frees { value & !(1 << 16) } else { value };
            }
            _ if at == MORE + 4 => self.registers[at / 4] = value & 0x1FFFFFFF,
            BELLS => {
                assert!(value == 0 && self.is_on());
                self.do_orders();
            }
            BELLS.. if at < BELLS + 4 * (SLOTS as usize + 1) => self.transfer(((at - BELLS) / 4) as u8, value),
            _ => self.registers[at / 4] = value,
        }
    }
    pub fn start(&mut self) {
        assert!(!self.is_on(), "the firmware's work has to be over first");
        self.started = true;
    }
    fn begin(&mut self) {
        let r = |at: usize| self.registers[at / 4];
        assert_eq!(r(MAIN + 0x38), SLOTS as u32);
        let orders = number(r(MAIN + 0x18), r(MAIN + 0x1C));
        self.orders = Ring { at: orders & !63, turn: orders as u32 & 1 };
        let notes = number(r(MAIN + 0x30), r(MAIN + 0x34));
        assert!(notes % 64 == 0);
        if self.options.own > 0 {
            let list = number(self.get(notes), self.get(notes + 4));
            let mut seen = vec![];
            for i in 0..self.options.own as u64 {
                let page = number(self.get(list + i * 8), self.get(list + i * 8 + 4));
                assert!(page % 4096 == 0 && !seen.contains(&page));
                // It uses these as it likes, so nothing else may lie there.
                self.bytes(page, 4096).fill(0xEE);
                seen.push(page);
            }
        }
    }

    // ---- Orders ------------------------------------------------------------

    fn do_orders(&mut self) {
        let mut ring = self.orders;
        while let Some((at, entry)) = self.take(&mut ring) {
            let (slot, code) = self.order(entry);
            self.say(33, at, code << 24, (slot as u32) << 24);
        }
        self.orders = ring;
    }
    fn order(&mut self, e: [u32; 4]) -> (u8, u32) {
        let (slot, place, context) = ((e[3] >> 24) as u8, e[3] >> 16 & 31, number(e[0], e[1]));
        let size = if self.options.large { 64 } else { 32 };
        let kind = e[3] >> 10 & 63;
        if kind == 9 {
            let Some(free) = (1..=SLOTS).find(|s| !self.slots.contains_key(s)) else { return (0, 9) };
            self.slots.insert(free, Slot { port: 0, route: 0, speed: 0, between: (0, 0), hub: None, endpoints: BTreeMap::new() });
            return (free, 1);
        }
        assert!(self.slots.contains_key(&slot), "slot {slot} isn't in use");
        let mut part = |m: &mut Machine, n: u64| [0, 4, 8, 12, 16].map(|i| m.get(context + n * size + i));
        match kind {
            10 => { self.slots.remove(&slot); }
            11 => {
                let (what, device, endpoint) = (part(self, 0), part(self, 1), part(self, 2));
                assert_eq!((what[0], what[1], device[0] >> 27), (0, 3, 1));
                let notes = number(self.registers[(MAIN + 0x30) / 4], self.registers[(MAIN + 0x34) / 4]) + slot as u64 * 8;
                let notes = number(self.get(notes), self.get(notes + 4));
                assert!(notes != 0 && notes % 64 == 0);
                self.bytes(notes, 32 * size as usize).fill(0xDD);
                let new = Slot { port: (device[1] >> 16 & 0xFF) as usize, route: device[0] & 0xF_FFFF, speed: device[0] >> 20 & 15, between: (device[2] & 0xFF, device[2] >> 8 & 0xFF), hub: None, endpoints: BTreeMap::new() };
                self.check_way(&new);
                assert!(!self.slots.values().any(|s| s.port == new.port && s.route == new.route), "two slots for one device");
                let (port, route, speed) = (new.port, new.route, new.speed);
                self.slots.insert(slot, new);
                self.add_endpoint(slot, 1, endpoint);
                let Some(g) = self.gadget(port, route) else { return (slot, 4) };
                assert_eq!(g.speed, speed, "its speed is another");
                assert!(g.reset && !g.addressed, "it has to be reset before it gets an address");
                if g.broken == Some(Broken::Silent) {
                    return (slot, 4);
                }
                g.addressed = true;
            }
            12 => {
                let (what, device) = (part(self, 0), part(self, 1));
                assert!(what[0] == 0 && what[1] & 1 == 1 && device[1] >> 16 & 0xFF != 0);
                let last = device[0] >> 27;
                if device[0] >> 26 & 1 == 1 {
                    assert!(self.is_mad(slot) || device[2] >> 16 & 3 == 1, "how long the hub needs");
                    self.slots.get_mut(&slot).unwrap().hub = Some(device[1] >> 24);
                }
                for place in (2..32).filter(|p| what[1] >> p & 1 == 1) {
                    assert!(place <= last);
                    let endpoint = part(self, place as u64 + 1);
                    self.add_endpoint(slot, place, endpoint);
                }
            }
            13 => {
                let what = part(self, 0);
                assert_eq!((what[0], what[1]), (0, 2));
                let packet = part(self, 2)[1] >> 16;
                self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&1).unwrap().packet = packet;
            }
            14..=16 => {
                let Some(e) = self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&place) else { return (slot, 12) };
                match (kind, e.state) {
                    (14, State::Halted) | (15, State::Running) => e.state = State::Stopped,
                    (16, State::Stopped) => e.ring = Ring { at: context & !15, turn: context as u32 & 1 },
                    _ => return (slot, 19),
                }
            }
            _ => panic!("no such order: {e:x?}"),
        }
        (slot, 1)
    }
    /// Then it may have said anything, and the driver has to believe it.
    fn is_mad(&mut self, slot: u8) -> bool {
        let (port, route) = (self.slots[&slot].port, self.slots[&slot].route);
        self.gadget(port, route).is_none_or(|g| matches!(g.broken, Some(Broken::Mad(_))))
    }
    fn add_endpoint(&mut self, slot: u8, place: u32, e: [u32; 5]) {
        let mad = self.is_mad(slot);
        let slot = self.slots.get_mut(&slot).unwrap();
        let (kind, packet, wait) = (e[1] >> 3 & 7, e[1] >> 16, e[0] >> 16 & 0xFF);
        assert_eq!(e[1] >> 1 & 3, 3, "how often it is tried");
        if place == 1 {
            assert!(kind == 4 && wait == 0 && matches!(packet, 8 | 64));
        } else {
            // Every 10 or 12 ms, as the devices here want it: 8 ms, or 2^11 times 1/8 ms at high speed.
            assert!(kind == 7 && place % 2 == 1 && wait == if slot.speed == 3 { if slot.hub.is_some() || packet == 1 { 11 } else { 9 } } else { 6 } || mad && place != 1, "{kind} {place} {wait}");
            assert_eq!(e[4], packet | packet << 16);
        }
        let ring = number(e[2], e[3]);
        slot.endpoints.insert(place, Endpoint { ring: Ring { at: ring & !15, turn: ring as u32 & 1 }, state: State::Running, packet });
    }
    /// For a slow device behind a fast hub, the controller has to know which one, and that it is a hub.
    fn check_way(&mut self, new: &Slot) {
        let (mut route, mut right, mut above) = (new.route, (0, 0), 0);
        while route != 0 {
            let port = route & 15;
            let Some((number, hub)) = self.slots.iter().find(|(_, s)| s.port == new.port && s.route == above && s.hub.is_some()) else { panic!("there is no hub on the way") };
            if hub.speed == 3 && new.speed != 3 {
                right = (*number as u32, port);
            }
            above |= port << (4 * (new.route.ilog2() / 4 - route.ilog2() / 4));
            route >>= 4;
        }
        assert_eq!(new.between, right, "the hub between two speeds");
    }

    // ---- Devices -----------------------------------------------------------

    fn socket(&mut self, path: &[usize]) -> Option<&mut Socket> {
        let (last, way) = path.split_last()?;
        let (first, rest) = way.split_first()?;
        let mut g = self.sockets[*first - 1].as_mut()?;
        for port in rest {
            let Kind::Hub(ports) = &mut g.kind else { return None };
            g = ports[*port - 1].gadget.as_mut()?;
        }
        let Kind::Hub(ports) = &mut g.kind else { return None };
        ports.get_mut(*last - 1)
    }
    /// Plug something in, or (None) pull it out. `path` is the controller's port, from 1 on, and then the port of each hub.
    pub fn plug(&mut self, path: &[usize], gadget: Option<Gadget>) {
        if let &[port] = path {
            self.sockets[port - 1] = gadget;
            let at = (PORTS + (port - 1) * 16) / 4;
            self.registers[at] = self.registers[at] & !2 | 1 << 17;
            if self.started && self.is_on() {
                self.say(34, (port as u64) << 24, 1 << 24, 0);
            }
        } else if let Some(s) = self.socket(path) {
            (s.gadget, s.enabled) = (gadget, false);
            s.changes |= s.powered as u16;
        }
    }
    pub fn at(&mut self, path: &[usize]) -> Option<&mut Gadget> {
        match path { &[port] => self.sockets[port - 1].as_mut(), _ => self.socket(path)?.gadget.as_mut() }
    }
    fn gadget(&mut self, port: usize, route: u32) -> Option<&mut Gadget> {
        let path: Vec<usize> = core::iter::once(port).chain((0..5).map(|d| (route >> (4 * d) & 15) as usize).take_while(|p| *p != 0)).collect();
        self.at(&path)
    }
    /// Somebody presses keys there, as a text, and lets go of them.
    pub fn type_at(&mut self, path: &[usize], text: &str) {
        let Some(g) = self.at(path) else { return };
        for c in text.bytes() {
            let usage = match c { b'a'..=b'z' => c - b'a' + 4, b'A'..=b'Z' => c - b'A' + 4, b' ' => 0x2C, _ => 0x28 };
            g.report(&[if c.is_ascii_uppercase() { 2 } else { 0 }, 0, usage, 0, 0, 0, 0, 0]);
            g.report(&[0; 8]);
        }
    }

    // ---- Transfers ---------------------------------------------------------

    fn transfer(&mut self, slot: u8, place: u32) {
        assert!(self.is_on());
        let s = self.slots.get_mut(&slot).expect("a bell for nobody");
        let (port, route) = (s.port, s.route);
        let e = s.endpoints.get_mut(&place).expect("a bell for no endpoint");
        // While it is stopped after a fault, nothing moves. After a stop on purpose, the bell starts it.
        if e.state == State::Halted {
            return;
        }
        e.state = State::Running;
        if place != 1 {
            return;
        }
        let (mut ring, packet) = (e.ring, e.packet);
        while let Some((first, e)) = self.take(&mut ring) {
            assert!(e[3] >> 10 & 63 == 2 && e[3] >> 6 & 1 == 1 && e[2] == 8);
            let request: [u8; 8] = [e[0].to_le_bytes(), e[1].to_le_bytes()].concat().try_into().unwrap();
            let length = u16::from_le_bytes([request[6], request[7]]) as u32;
            assert_eq!(e[3] >> 16 & 3, if length == 0 { 0 } else { 3 });
            let data = (length > 0).then(|| self.take(&mut ring).expect("no place for the data"));
            let (last, end) = self.take(&mut ring).expect("no end to the request");
            assert!(end[3] >> 10 & 63 == 4 && end[3] >> 5 & 1 == 1 && (end[3] >> 16 & 1 == 1) == data.is_none());
            let said = self.gadget(port, route).map_or(Err(4), |g| {
                assert!(g.addressed || g.reset || g.broken.is_some(), "{request:?}");
                assert!(length == 8 && request[1] == 6 || packet == g.about[7] as u32 || g.broken.is_some(), "its packets have another size");
                if g.addressed { g.ask(request) } else { Err(4) }
            });
            let more = (slot as u32) << 24 | 1 << 16;
            match said {
                Ok(said) => {
                    if let Some((at, d)) = data {
                        assert!(d[3] >> 10 & 63 == 3 && d[3] >> 16 & 1 == 1 && d[2] & 0x1FFFF == length);
                        self.bytes(number(d[0], d[1]), said.len()).copy_from_slice(&said);
                        if said.len() < length as usize && d[3] >> 2 & 1 == 1 {
                            self.say(32, at, 13 << 24 | length - said.len() as u32, more);
                        }
                    }
                    self.say(32, last, 1 << 24, more);
                }
                // It never answers, and the controller goes on asking.
                Err(0) => break,
                Err(code) => {
                    self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&1).unwrap().state = State::Halted;
                    self.say(32, data.map_or(first, |d| d.0), code << 24, more);
                    break;
                }
            }
        }
        self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&1).unwrap().ring = ring;
    }
    /// Some time passes, in which devices report.
    pub fn pass(&mut self, milliseconds: u64) {
        self.now += milliseconds;
        if milliseconds == 0 || !self.is_on() || !self.started {
            return;
        }
        for slot in self.slots.keys().copied().collect::<Vec<_>>() {
            let s = &self.slots[&slot];
            let (port, route) = (s.port, s.route);
            let Some((place, e)) = s.endpoints.iter().find(|(p, e)| **p != 1 && e.state == State::Running) else { continue };
            let (place, mut ring) = (*place, e.ring);
            let Some((at, entry)) = self.take(&mut ring) else { continue };
            let said = match self.gadget(port, route) { Some(g) => g.next_report(), None => Some(Err(4)) };
            let more = (slot as u32) << 24 | place << 16;
            let room = entry[2] & 0x1FFFF;
            let code = match said {
                None => continue,
                Some(Ok(said)) if said.len() > room as usize => 3,
                Some(Ok(said)) => {
                    self.bytes(number(entry[0], entry[1]), said.len()).copy_from_slice(&said);
                    let missing = room - said.len() as u32;
                    self.say(32, at, if missing > 0 { 13 } else { 1 } << 24 | missing, more);
                    self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&place).unwrap().ring = ring;
                    continue;
                }
                Some(Err(0)) => continue,
                Some(Err(code)) => code,
            };
            self.slots.get_mut(&slot).unwrap().endpoints.get_mut(&place).unwrap().state = State::Halted;
            self.say(32, at, code << 24 | room, more);
        }
    }
}
