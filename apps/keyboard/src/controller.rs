//! The controller itself: taking it over from the firmware, telling it things, and its answers.
//! Registers are from the xHCI specification 1.2, chapters 5 and 7.
use rt::{alloc::{vec, vec::Vec}, sleep, Error, Registers, Shared, Usb, Waiting};
use usb::xhci::{self, Answer, Answers, Entry, Outcome, Ring, ENTRY, TURN};

pub enum Trouble {
    /// A device didn't do as it was asked. Others are fine.
    Device,
    /// The controller doesn't work as it should.
    Controller,
}

const PAGE: usize = 4096;
/// How many keyboards and hubs there can be, with one more that is being looked at.
pub const MOST: usize = 16;
/// How many reports of a device have room, so that none is lost while we are elsewhere, and how many bytes each has.
pub const REPORTS: usize = 4;
pub const ROOM: usize = 64;

// Memory that we write and the controller reads. What it notes there for itself is no concern of ours.
/// A list of where it keeps what it notes about each device. Behind it: where its answers go.
const NOTES: usize = 0;
const ANSWERS_AT: usize = 2048;
const CONTEXT: usize = PAGE;
const ORDERS: usize = 2 * PAGE;
/// A page for each device: 2 KB for the controller's notes, a ring of requests, and a ring for reports.
const DEVICES: usize = 3 * PAGE;
const RING: usize = 1024;
/// A list of pages that the controller wants for itself, and then those.
const OWN: usize = DEVICES + MOST * PAGE;
const OWN_PAGES: usize = OWN + 2 * PAGE;

// Memory that the controller writes. We only ever get copies.
const DATA: usize = PAGE;
/// The most that a device can say at once when it is asked. All reports come behind it.
pub const DATA_ROOM: usize = 1024;
const ANSWERS_SIZE: usize = DATA + DATA_ROOM + MOST * REPORTS * ROOM;

// The controller's registers, behind the first few.
const COMMAND: usize = 0x00;
const STATE: usize = 0x04;
const PAGE_SIZES: usize = 0x08;
const ORDERS_AT: usize = 0x18;
const NOTES_AT: usize = 0x30;
const SLOTS: usize = 0x38;
const PORTS: usize = 0x400;
// Bits of STATE.
const STANDS_STILL: u32 = 1;
const BROKEN: u32 = 1 << 2 | 1 << 12;
const NOT_READY: u32 = 1 << 11;
// Bits of a port.
const CONNECTED: u32 = 1;
const ENABLED: u32 = 1 << 1;
const RESET: u32 = 1 << 4;
const POWER: u32 = 1 << 9;
const CONNECTION_CHANGED: u32 = 1 << 17;
const RESET_DONE: u32 = 1 << 21;
const CHANGES: u32 = 0x7F << 17;
/// What stays as it is when it is written back. Others mean "do this", or switch the port off.
const KEPT: u32 = POWER | 3 << 14 | 7 << 25;

/// What a port says, with what has changed since the last time.
pub struct Port { pub connected: bool, pub changed: bool }

/// A port of the controller where keyboards can be. Those for the newest speeds have a number of their own.
#[derive(Clone, Copy)]
pub struct Socket { pub number: u8, pub kind: u32 }

pub struct Controller {
    pub usb: Usb,
    r: Registers,
    /// Where groups of registers start.
    main: usize,
    answers_at: usize,
    bells: usize,
    /// How many bytes it has for each part of what we say about a device.
    pub size: usize,
    memory: Shared,
    orders: Ring,
    /// None only for a moment.
    answers: Option<Waiting>,
    /// The same memory's address, for the controller.
    answers_address: u64,
    next: Answers,
    pub sockets: Vec<Socket>,
}

/// An answer, with all that devices have sent.
pub struct Heard { pub answer: Answer, data: Vec<u8> }
impl Heard {
    /// What a device said when it was asked.
    pub fn data(&self) -> &[u8] {
        &self.data[..DATA_ROOM]
    }
    /// What it reported by itself.
    pub fn report(&self, device: usize, report: usize) -> &[u8] {
        &self.data[DATA_ROOM + (device * REPORTS + report) * ROOM..][..ROOM]
    }
}

/// Wait for something that takes no more than this many times 10 ms.
fn wait(most: u32, mut done: impl FnMut() -> bool) -> bool {
    (0..most).any(|_| {
        let now = done();
        if !now {
            sleep(10);
        }
        now
    }) || done()
}

impl Controller {
    /// The error is why it can't be used, or nothing if that needs no words: this computer can't keep it away from memory
    /// that isn't ours, or no keyboard can be there.
    pub fn open(usb: Usb) -> Result<Controller, Option<&'static str>> {
        usb.open().map_err(|e| (e != Error::Unprotected).then_some("it couldn't be opened"))?;
        // So far it may still be at work for the firmware. Nothing changes before it is clear that we can use it.
        let r = usb.registers(0).map_err(|_| Some("its registers can't be reached"))?;
        let first = r.read32(0);
        if r.length() < 0x20 || first == u32::MAX {
            return Err(Some("it is switched off"));
        }
        let [can1, can2, _, can3, bells, answers_at] = [0x04, 0x08, 0x0C, 0x10, 0x14, 0x18].map(|at| r.read32(at));
        let main = (first & 0xFF) as usize;
        let (bells, answers_at) = ((bells & !3) as usize, (answers_at & !31) as usize + 0x20);
        let (slots, ports) = (can1 & 0xFF, (can1 >> 24) as usize);
        let fits = |start: usize, size: usize| start % 4 == 0 && start.checked_add(size).is_some_and(|end| end <= r.length());
        if slots == 0 || !fits(main, PORTS + ports * 16) || !fits(bells, (slots as usize + 1) * 4) || !fits(answers_at, 0x20) || r.read32(main + PAGE_SIZES) & 1 == 0 {
            return Err(Some("it is of a kind that I don't know"));
        }
        let more = Self::more(&r, can3);
        let sockets = Self::sockets(&r, &more, ports);
        if sockets.is_empty() {
            // Many PCs have such a one for the fast half of some sockets. Whatever is slow there is at another.
            return Err(None);
        }
        let own = ((can2 >> 21 & 31) << 5 | can2 >> 27) as usize;
        let none = |_| Some("there isn't enough memory for it");
        let mut memory = usb.share((OWN_PAGES / PAGE) + own).map_err(none)?;
        let answers = usb.share(ANSWERS_SIZE.div_ceil(PAGE)).map_err(none)?;

        // Now it is ours.
        Self::take_over(&r, &more);
        r.write32(main + COMMAND, r.read32(main + COMMAND) & !(1 | 1 << 2 | 1 << 3));
        if !wait(20, || r.read32(main + STATE) & STANDS_STILL != 0) {
            return Err(Some("it doesn't stop"));
        }
        r.write32(main + COMMAND, 1 << 1);
        // Some mustn't be looked at for a millisecond after this.
        sleep(10);
        if !wait(100, || r.read32(main + COMMAND) & 1 << 1 == 0 && r.read32(main + STATE) & NOT_READY == 0) {
            return Err(Some("it doesn't get ready"));
        }
        usb.start().map_err(|_| Some("it couldn't be started"))?;

        let (list, answers_address) = (if own > 0 { memory.address(OWN) } else { 0 }, answers.address(0));
        for (at, n) in [(NOTES, list), (ANSWERS_AT, answers_address), (ANSWERS_AT + 8, (PAGE / ENTRY) as u64)] {
            memory.write(at, &n.to_le_bytes());
        }
        for i in 0..own {
            let page = memory.address(OWN_PAGES + i * PAGE);
            memory.write(OWN + i * 8, &page.to_le_bytes());
        }
        let orders = Ring::new(ORDERS, memory.address(ORDERS), PAGE / ENTRY);
        let c = Controller {
            usb, r, main, answers_at, bells, size: if can3 >> 2 & 1 == 1 { 64 } else { 32 }, memory, orders,
            answers: Some(answers.hand_over()), answers_address, next: Answers::new(PAGE / ENTRY), sockets,
        };
        c.r.write32(main + SLOTS, slots);
        c.write64(main + NOTES_AT, c.memory.address(NOTES));
        c.write64(main + ORDERS_AT, c.orders.address() | 1);
        c.r.write32(answers_at + 0x08, 1);
        c.write64(answers_at + 0x18, answers_address);
        c.write64(answers_at + 0x10, c.memory.address(ANSWERS_AT));
        // No interrupts: we look by ourselves.
        c.r.write32(answers_at, 0);
        c.r.write32(main + COMMAND, 1);
        if !wait(20, || c.r.read32(main + STATE) & STANDS_STILL == 0) || c.is_broken() {
            return Err(Some("it doesn't start"));
        }
        for i in 0..c.sockets.len() {
            let at = c.port(c.sockets[i]);
            let now = c.r.read32(at);
            if now & POWER == 0 {
                c.r.write32(at, now & KEPT | POWER);
            }
        }
        sleep(150);
        Ok(c)
    }

    /// Where descriptions of what else it can do are, each with its first number.
    fn more(r: &Registers, can: u32) -> Vec<(usize, u32)> {
        let mut found = Vec::new();
        let mut at = (can >> 16) as usize * 4;
        // The list can't be trusted to end.
        while at != 0 && at + 16 <= r.length() && found.len() < 64 {
            let first = r.read32(at);
            found.push((at, first));
            at = match (first >> 8 & 0xFF) as usize { 0 => 0, next => at + next * 4 };
        }
        found
    }
    /// The ports for speeds that keyboards have.
    fn sockets(r: &Registers, more: &[(usize, u32)], ports: usize) -> Vec<Socket> {
        let mut found: Vec<Socket> = Vec::new();
        for (at, _) in more.iter().filter(|(_, first)| first & 0xFF == 2 && first >> 24 == 2) {
            let (which, kind) = (r.read32(at + 8), r.read32(at + 12) & 31);
            let (start, count) = ((which & 0xFF) as usize, (which >> 8 & 0xFF) as usize);
            for number in (start..start + count).filter(|n| (1..=ports).contains(n)) {
                if !found.iter().any(|s| s.number as usize == number) {
                    found.push(Socket { number: number as u8, kind });
                }
            }
        }
        found
    }
    /// The firmware may still play an older kind of keyboard for us. Ask it to stop, and see that it won't be called again.
    fn take_over(r: &Registers, more: &[(usize, u32)]) {
        let Some((at, _)) = more.iter().find(|(_, first)| first & 0xFF == 1) else { return };
        const FIRMWARES: u32 = 1 << 16;
        const OURS: u32 = 1 << 24;
        r.write32(*at, r.read32(*at) | OURS);
        if !wait(100, || r.read32(*at) & FIRMWARES == 0) {
            // It doesn't answer. Others take it in this case too.
            r.write32(*at, r.read32(*at) & !FIRMWARES | OURS);
        }
        // Everything that would call it is off, and what has called it already is done with.
        let calls = r.read32(at + 4);
        r.write32(at + 4, calls & (7 << 1 | 0xFF << 5 | 7 << 17) | 7 << 29);
    }

    /// A register of 8 bytes, in halves, which is allowed.
    fn write64(&self, at: usize, value: u64) {
        self.r.write32(at, value as u32);
        self.r.write32(at + 4, (value >> 32) as u32);
    }
    pub fn is_broken(&self) -> bool {
        // All ones if it is gone.
        self.r.read32(self.main + STATE) & (BROKEN | STANDS_STILL) != 0
    }

    // ---- Ports -------------------------------------------------------------

    fn port(&self, socket: Socket) -> usize {
        self.main + PORTS + (socket.number as usize - 1) * 16
    }
    /// How a port is now. Its changes are noted only once.
    pub fn look(&self, socket: Socket) -> Port {
        let at = self.port(socket);
        let now = self.r.read32(at);
        if now & CHANGES != 0 {
            self.r.write32(at, now & (KEPT | CHANGES));
        }
        Port { connected: now & CONNECTED != 0, changed: now & CONNECTION_CHANGED != 0 }
    }
    /// Reset what is at a port, after which it listens. Returns the number of its speed.
    pub fn reset(&self, socket: Socket) -> Option<u32> {
        let at = self.port(socket);
        self.r.write32(at, self.r.read32(at) & KEPT | RESET);
        let done = wait(50, || self.r.read32(at) & (RESET_DONE | RESET) == RESET_DONE);
        // That it was reset is no news. That it was unplugged meanwhile is.
        self.r.write32(at, self.r.read32(at) & (KEPT | CHANGES & !CONNECTION_CHANGED));
        sleep(20);
        let now = self.r.read32(at);
        (done && now & (CONNECTED | ENABLED) == CONNECTED | ENABLED).then_some(now >> 10 & 15)
    }

    // ---- Orders and answers ------------------------------------------------

    /// The next answer, if there is one.
    pub fn hear(&mut self) -> Option<Heard> {
        let place = self.next.place();
        let answered = match self.answers.take()?.check_bit(place + TURN, 0, self.next.turn) {
            Ok(answered) => answered,
            Err(waiting) => {
                self.answers = Some(waiting);
                return None;
            }
        };
        // The answer says which of the data is new, and the rest may be changing right now. So all of it is copied
        // together with the answer, and only what the answer is about is used.
        let (mut answer, mut data) = ([0; ENTRY], vec![0; ANSWERS_SIZE - DATA]);
        self.answers = Some(answered.take([(place, &mut answer), (DATA, &mut data)]).hand_over());
        self.next.step();
        // How far we have read. The bit says that we have looked.
        self.write64(self.answers_at + 0x18, self.answers_address + self.next.place() as u64 | 1 << 3);
        Some(Heard { answer: Answer::new(answer), data })
    }
    /// There is something new for a device, or (0, 0) for the controller itself.
    fn ring_bell(&self, slot: u8, place: u8) {
        self.r.write32(self.bells + slot as usize * 4, place as u32);
    }
    /// Give the controller an order. Returns its address, which comes with the answer.
    pub fn order(&mut self, order: Entry) -> u64 {
        let memory = &mut self.memory;
        let address = self.orders.add(order, |at, bytes| memory.write(at, bytes));
        self.ring_bell(0, 0);
        address
    }
    /// What an order about a device points to.
    pub fn describe(&mut self, context: &xhci::Context) -> u64 {
        self.memory.write(CONTEXT, context.bytes());
        self.memory.address(CONTEXT)
    }
    /// Empty a device's page, and have the controller note there what it wants. Returns its rings for requests and reports.
    pub fn prepare(&mut self, device: usize, slot: u8) -> [Ring; 2] {
        let page = DEVICES + device * PAGE;
        self.memory.write(page, &[0; PAGE]);
        let notes = self.memory.address(page);
        self.memory.write(NOTES + slot as usize * 8, &notes.to_le_bytes());
        [0, 1].map(|which| self.ring(device, which))
    }
    fn ring(&self, device: usize, which: usize) -> Ring {
        let at = DEVICES + device * PAGE + 2048 + which * RING;
        Ring::new(at, self.memory.address(at), RING / ENTRY)
    }
    /// Empty one of a device's two rings. The controller mustn't be at work on it.
    pub fn empty(&mut self, device: usize, which: usize) -> Ring {
        let ring = self.ring(device, which);
        self.memory.write(DEVICES + device * PAGE + 2048 + which * RING, &[0; RING]);
        ring
    }
    /// The controller has nothing more to note about this slot.
    pub fn release(&mut self, slot: u8) {
        self.memory.write(NOTES + slot as usize * 8, &[0; 8]);
    }
    /// Put transfers in a device's ring. Returns the address of the last.
    pub fn transfer(&mut self, ring: &mut Ring, slot: u8, place: u8, entries: &[Entry]) -> u64 {
        let memory = &mut self.memory;
        let last = entries.iter().fold(0, |_, e| ring.add(*e, |at, bytes| memory.write(at, bytes)));
        self.ring_bell(slot, place);
        last
    }
    /// Where a device's answer goes when it is asked, as the controller knows it.
    pub fn data_address(&self) -> u64 {
        self.answers_address + DATA as u64
    }
    pub fn report_address(&self, device: usize, report: usize) -> u64 {
        self.data_address() + (DATA_ROOM + (device * REPORTS + report) * ROOM) as u64
    }
}
/// Whether an order did what it should.
pub fn is_fine(outcome: Outcome) -> Result<(), Trouble> {
    if outcome == Outcome::Fine { Ok(()) } else { Err(Trouble::Device) }
}
