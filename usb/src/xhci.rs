//! What a controller is told, and what it answers. From Intel's "eXtensible Host Controller Interface for USB" 1.2,
//! chapters 4 and 6.
use crate::describe::{Request, Speed, Way};

/// One entry of a ring: an order, or an answer.
pub type Entry = [u32; 4];
pub const ENTRY: usize = 16;
/// The bit that says whose turn an entry is, which is in the last of its four numbers.
pub const TURN: usize = 12;

const fn entry(kind: u32, address: u64, length: u32, more: u32) -> Entry {
    [address as u32, (address >> 32) as u32, length, kind << 10 | more]
}
const SHORT: u32 = 1 << 2;
const TELL: u32 = 1 << 5;
const INWARD: u32 = 1 << 16;
/// Receive up to `length` bytes at an address, and say so.
pub const fn receive(address: u64, length: u32) -> Entry { entry(1, address, length, SHORT | TELL) }
/// The parts of a request to a device. The answer to the last says how it went.
pub fn ask(request: Request) -> Entry {
    let length = u16::from_le_bytes([request[6], request[7]]);
    let way = if length == 0 { 0 } else { 3 << 16 };
    entry(2, u64::from_le_bytes(request), 8, 1 << 6 | way)
}
pub const fn ask_data(address: u64, length: u16) -> Entry { entry(3, address, length as u32, SHORT | INWARD) }
pub const fn ask_end(had_data: bool) -> Entry { entry(4, 0, 0, TELL | if had_data { 0 } else { INWARD }) }
const fn link(to: u64) -> Entry { entry(6, to, 0, 1 << 1) }
// Orders for the controller itself. `slot` is its number for a device, and `place` that of an endpoint there.
pub const fn new_slot(kind: u32) -> Entry { entry(9, 0, 0, (kind & 31) << 16) }
pub const fn end_slot(slot: u8) -> Entry { entry(10, 0, 0, (slot as u32) << 24) }
pub const fn give_address(slot: u8, context: u64) -> Entry { entry(11, context, 0, (slot as u32) << 24) }
pub const fn add_endpoint(slot: u8, context: u64) -> Entry { entry(12, context, 0, (slot as u32) << 24) }
pub const fn change_packet(slot: u8, context: u64) -> Entry { entry(13, context, 0, (slot as u32) << 24) }
pub const fn forget_halt(slot: u8, place: u8) -> Entry { entry(14, 0, 0, (slot as u32) << 24 | (place as u32) << 16) }
pub const fn stop(slot: u8, place: u8) -> Entry { entry(15, 0, 0, (slot as u32) << 24 | (place as u32) << 16) }
/// Go on at the start of a ring that was emptied.
pub const fn go_on_at(slot: u8, place: u8, ring: u64) -> Entry { entry(16, ring | 1, 0, (slot as u32) << 24 | (place as u32) << 16) }

/// A ring of orders in shared memory. Its last entry leads back to the first.
#[derive(Clone, Copy, Debug)]
pub struct Ring { at: usize, address: u64, entries: usize, next: usize, turn: bool }
impl Ring {
    /// `at` is its place in our memory, which has to be empty, and `address` the same for the device.
    pub fn new(at: usize, address: u64, entries: usize) -> Ring {
        Ring { at, address, entries, next: 0, turn: true }
    }
    pub fn address(&self) -> u64 {
        self.address
    }
    /// Add an order. `write` puts bytes at a place in our memory. Returns the order's address, which comes with its answer.
    pub fn add(&mut self, order: Entry, mut write: impl FnMut(usize, &[u8])) -> u64 {
        let address = self.put(order, &mut write);
        if self.next == self.entries - 1 {
            self.put(link(self.address), &mut write);
            (self.next, self.turn) = (0, !self.turn);
        }
        address
    }
    fn put(&mut self, mut order: Entry, write: &mut impl FnMut(usize, &[u8])) -> u64 {
        let offset = self.next * ENTRY;
        order[3] |= self.turn as u32;
        let mut bytes = [0; ENTRY];
        bytes.chunks_mut(4).zip(order).for_each(|(to, n)| to.copy_from_slice(&n.to_le_bytes()));
        // The device may look at any moment. Until the last byte is there, it isn't its turn.
        let at = self.at + offset;
        write(at, &bytes[..TURN]);
        write(at + TURN + 1, &bytes[TURN + 1..]);
        write(at + TURN, &bytes[TURN..=TURN]);
        self.next += 1;
        self.address + offset as u64
    }
}

/// Where the next answer will be, in a ring of them.
#[derive(Clone, Copy, Debug)]
pub struct Answers { next: usize, entries: usize, pub turn: bool }
impl Answers {
    pub fn new(entries: usize) -> Answers {
        Answers { next: 0, entries, turn: true }
    }
    pub fn place(&self) -> usize {
        self.next * ENTRY
    }
    pub fn step(&mut self) {
        self.next += 1;
        if self.next == self.entries {
            (self.next, self.turn) = (0, !self.turn);
        }
    }
}

/// How something went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fine,
    /// The endpoint has stopped and has to be told to forget that: the device refused, or didn't answer properly.
    Halted,
    /// It was stopped on purpose.
    Stopped,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `missing`: how many bytes fewer came than there was room for.
    Transfer { order: u64, slot: u8, place: u8, outcome: Outcome, missing: u32 },
    Order { order: u64, slot: u8, outcome: Outcome },
    /// Something has changed at one of the controller's own ports.
    Port,
    /// The controller lost answers, since there were too many.
    Lost,
    Other,
}
impl Answer {
    pub fn new(bytes: [u8; ENTRY]) -> Answer {
        let number = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        let (order, state, last) = (number(0) as u64 | (number(4) as u64) << 32, number(8), number(12));
        let outcome = match state >> 24 {
            1 | 13 => Outcome::Fine,
            // Babble, a broken transfer, a refusal, and trouble in a hub between two speeds.
            3 | 4 | 6 | 36 => Outcome::Halted,
            26..=28 => Outcome::Stopped,
            _ => Outcome::Failed,
        };
        let slot = (last >> 24) as u8;
        match last >> 10 & 63 {
            32 => Answer::Transfer { order, slot, place: (last >> 16 & 31) as u8, outcome, missing: state & 0xFF_FFFF },
            33 => Answer::Order { order, slot, outcome },
            34 => Answer::Port,
            37 if state >> 24 == 21 => Answer::Lost,
            _ => Answer::Other,
        }
    }
}

/// Where a device is, as the controller wants to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The controller's own port, from 1 on, and then four bits for the port at each hub on the way.
    pub port: u8,
    pub route: u32,
    pub speed: Speed,
    /// For a slow device behind a fast hub: that hub's slot, and the port there.
    pub between: Option<(u8, u8)>,
}
impl Place {
    /// At a port of a hub that is here, in `slot`. None if there are more hubs in a row than USB allows.
    pub fn behind(&self, slot: u8, port: u8, speed: Speed) -> Option<Place> {
        let depth = (0..5).find(|d| self.route >> (4 * d) & 15 == 0)?;
        let between = match (self.speed, speed) {
            (_, Speed::High) => None,
            (Speed::High, _) => Some((slot, port)),
            _ => self.between,
        };
        Some(Place { port: self.port, route: self.route | (port.min(15) as u32) << (4 * depth), speed, between })
    }
}
/// For a hub: how many ports it has, and how long it needs between two slow transfers, as it says itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hub { pub ports: u8, pub pause: u8 }

/// How often an endpoint is asked, as the power of two of 1/8 ms.
fn interval(speed: Speed, interval: u8) -> u32 {
    match speed {
        Speed::High => interval.clamp(1, 16) as u32 - 1,
        _ => ((interval.max(1) as u32) * 8).ilog2().clamp(3, 10),
    }
}
/// The controller's number for an endpoint that sends.
pub fn place_of(endpoint: u8) -> u8 {
    (endpoint & 15) * 2 + 1
}
/// Where everything about one device goes in the memory that an order points to. `size` is how many bytes the controller
/// has for each part, 32 or 64. There are at most 33 of them.
pub struct Context { bytes: [u8; 33 * 64], size: usize }
impl Context {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..33 * self.size]
    }
    fn set(&mut self, part: usize, numbers: &[u32]) {
        for (i, n) in numbers.iter().enumerate() {
            let at = part * self.size + i * 4;
            self.bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
    }
    /// `parts`: a bit for each part that is meant, of which 0 is the device as a whole.
    fn new(size: usize, parts: u32, place: Place, last: u8, hub: Option<Hub>) -> Context {
        let mut c = Context { bytes: [0; 33 * 64], size: if size == 64 { 64 } else { 32 } };
        c.set(0, &[0, parts]);
        let (slot, port) = place.between.unwrap_or((0, 0));
        c.set(1, &[
            place.route | (place.speed as u32) << 20 | (hub.is_some() as u32) << 26 | (last as u32) << 27,
            (place.port as u32) << 16 | hub.map_or(0, |h| h.ports as u32) << 24,
            slot as u32 | (port as u32) << 8 | hub.map_or(0, |h| (h.pause & 3) as u32) << 16,
        ]);
        c
    }
    fn endpoint(&mut self, place: u8, kind: u32, packet: u16, interval: u32, ring: u64) {
        let report = if kind == CONTROL { 8 } else { packet as u32 | (packet as u32) << 16 };
        self.set(place as usize + 1, &[interval << 16, 3 << 1 | kind << 3 | (packet as u32) << 16, ring as u32 | 1, (ring >> 32) as u32, report]);
    }
    /// A new device, with a ring for requests.
    pub fn address(size: usize, place: Place, packet: u16, ring: u64) -> Context {
        let mut c = Context::new(size, 0b11, place, 1, None);
        c.endpoint(1, CONTROL, packet, 0, ring);
        c
    }
    /// The size of its packets for requests is another than we thought.
    pub fn packet(size: usize, place: Place, packet: u16, ring: u64) -> Context {
        let mut c = Context::address(size, place, packet, ring);
        c.set(0, &[0, 0b10]);
        c
    }
    /// Add the endpoint where it reports.
    pub fn reports(size: usize, place: Place, way: &Way, ring: u64) -> Context {
        let last = place_of(way.endpoint);
        let mut c = Context::new(size, 1 | 1 << last, place, last, None);
        c.endpoint(last, 7, way.packet, interval(place.speed, way.interval), ring);
        c
    }
    /// It is a hub.
    pub fn hub(size: usize, place: Place, way: &Way, hub: Hub) -> Context {
        Context::new(size, 1, place, place_of(way.endpoint), Some(hub))
    }
}
const CONTROL: u32 = 4;
