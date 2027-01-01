//! NVMe drives, which most PCs of today have. From the NVM Express base specification 2.0 (the
//! registers, the queues and setting up) and its NVM command set (reading, writing, and how a drive
//! is divided). Only QEMU's is given to a driver so far: see `OURS` in `hal/src/pci.rs`.
//!
//! It uses one queue for setting up and one for the work, and has one request under way at a time.
use crate::{exchange, Ask, Device, Failed, Started, Ticket, BLOCK, FAILED, MOST, READ_ONLY};
use rt::{alloc::{boxed::Box, vec, vec::Vec}, sleep, Disk, Error, Registers, Shared};

// Registers. Those of 8 bytes are used in halves, which is allowed.
const CAN: usize = 0x00;
const CONTROL: usize = 0x14;
const STATUS: usize = 0x1C;
const SIZES: usize = 0x24;
const REQUESTS_AT: usize = 0x28;
const ANSWERS_AT: usize = 0x30;
const BELLS: usize = 0x1000;
// What STATUS says.
const READY: u32 = 1;
const BROKEN: u32 = 2;

/// The two queues. Each has a page for requests and then one for answers, and the data is
/// behind them all.
const SETUP: usize = 0;
const WORK: usize = 1;
const DATA: usize = 4 * BLOCK;
/// In the page of a queue's requests, behind those: where the data's pages are.
const LIST: usize = 2048;
/// How many places a queue has, if the drive allows as many.
const PLACES: u16 = 8;

/// One request: 16 numbers of 4 bytes.
type Request = [u32; 16];
fn request(kind: u32, part: u32, address: u64, rest: [u32; 3]) -> Request {
    let mut r = [0; 16];
    (r[0], r[1]) = (kind, part);
    (r[6], r[7]) = (address as u32, (address >> 32) as u32);
    r[10..13].copy_from_slice(&rest);
    r
}

struct Nvme {
    registers: Registers,
    /// How far apart the bells are.
    stride: usize,
    places: u16,
    /// The next place in each queue. Since each request waits for its answer, it is the same
    /// for both.
    next: [u16; 2],
    /// The number of the last request.
    sent: u16,
    /// The part of the drive that we use. A drive can be divided into several.
    part: u32,
    /// How many of the drive's own pieces a block has.
    pieces: u64,
}

impl Nvme {
    /// Put a request in a queue.
    fn queue(&mut self, memory: &mut Shared, queue: usize, mut request: Request) -> Ticket {
        // All bits set means "none" in some places.
        self.sent = (self.sent + 1) % u16::MAX;
        request[0] |= (self.sent as u32) << 16;
        let place = self.next[queue] as usize;
        let mut bytes = [0; 64];
        bytes.chunks_mut(4).zip(request).for_each(|(to, n)| to.copy_from_slice(&n.to_le_bytes()));
        memory.write(queue * 2 * BLOCK + place * 64, &bytes);
        // The answer has the request's number in it. Whatever is there now must differ from that,
        // in both bytes. The number arrives together with the outcome, and after the data.
        let answer = (queue * 2 + 1) * BLOCK + place * 16;
        memory.write(answer + 12, &(!self.sent).to_le_bytes());
        self.next[queue] = (self.next[queue] + 1) % self.places;
        Ticket { done: answer + 12, mark: self.sent.to_le_bytes(), outcome: answer + 14 }
    }
    /// Tell the drive how far the requests go, or how far we have read its answers.
    fn bell(&self, queue: usize, answers: bool) {
        self.registers.write32(BELLS + (queue * 2 + answers as usize) * self.stride, self.next[queue] as u32);
    }
    /// Ask for something while setting up. `out` gets what the drive has put where the data goes.
    fn set_up(&mut self, mut memory: Shared, request: Request, out: &mut [u8]) -> Result<Shared, Failed> {
        let ticket = self.queue(&mut memory, SETUP, request);
        let (memory, outcome) = exchange(memory, || self.bell(SETUP, false), ticket, DATA, out).ok_or(Error::TimedOut)?;
        self.bell(SETUP, true);
        meaning(outcome).map_err(|_| Error::BadRequest)?;
        Ok(memory)
    }
    /// A page about the drive. `what` is 0 for a part of it, 1 for all of it, and 2 for a list of its parts.
    fn describe(&mut self, memory: Shared, what: u32, part: u32) -> Result<(Shared, Vec<u8>), Failed> {
        let mut page = vec![0; BLOCK];
        let to = memory.address(DATA);
        let memory = self.set_up(memory, request(0x06, part, to, [what, 0, 0]), &mut page)?;
        Ok((memory, page))
    }
}

/// The lowest bit isn't part of the outcome. Then come a code of 8 bits and its kind.
fn meaning(outcome: [u8; 2]) -> Result<(), &'static str> {
    match u16::from_le_bytes(outcome) >> 1 & 0x7FF {
        0 => Ok(()),
        0x020 | 0x182 => Err(READ_ONLY),
        _ => Err(FAILED),
    }
}

/// Wait until the drive says that it is on, or off. `most` is in steps of 10 ms.
fn wait(r: &Registers, on: bool, most: u32) -> Result<(), Error> {
    for _ in 0..most {
        let status = r.read32(STATUS);
        if (status & READY != 0) == on {
            return Ok(());
        }
        if on && status & BROKEN != 0 {
            return Err(Error::Closed);
        }
        sleep(10);
    }
    Err(Error::TimedOut)
}

pub(crate) fn start(disk: Disk) -> Result<Started, Failed> {
    let r = disk.registers(0)?;
    if r.length() < BELLS {
        return Err(Error::NotFound.into());
    }
    let (can, more) = (r.read32(CAN), r.read32(CAN + 4));
    let stride = 4 << (more & 15);
    // It has to take pages of 4 KB, know the usual requests, and have its bells where we can reach them.
    if more >> 16 & 15 != 0 || more >> 5 & 1 == 0 || r.length() < BELLS + 4 * stride {
        return Err(Error::NotFound.into());
    }
    // It says itself how long it may take, in steps of half a second.
    let patience = (can >> 24).max(2) * 50;

    // Whoever used it before may have left it on, or even starting. Until it is off, it may
    // still be busy with what it was asked for, and could write that over something newer.
    let control = r.read32(CONTROL);
    if control & 1 != 0 && r.read32(STATUS) & (READY | BROKEN) == 0 {
        wait(&r, true, patience)?;
    }
    r.write32(CONTROL, control & !1);
    wait(&r, false, patience)?;

    let places = PLACES.min((can as u16).saturating_add(1)).max(2);
    let mut memory = disk.share(DATA / BLOCK + MOST)?;
    r.write32(SIZES, (places as u32 - 1) << 16 | (places as u32 - 1));
    for (register, page) in [(REQUESTS_AT, 0), (ANSWERS_AT, 1)] {
        let at = memory.address(page * BLOCK);
        r.write32(register, at as u32);
        r.write32(register + 4, (at >> 32) as u32);
    }
    // Requests have 2^6 bytes and answers 2^4, and the lowest bit switches it on.
    r.write32(CONTROL, 4 << 20 | 6 << 16 | 1);
    wait(&r, true, patience)?;

    let mut nvme = Nvme { registers: r, stride, places, next: [0; 2], sent: 0, part: 0, pieces: 1 };
    let (m, about) = nvme.describe(memory, 1, 0)?;
    // The most that it takes at once, as a power of two in pages. 0 means no limit.
    let most = match about[77] {
        n @ 1..=3 => 1 << n,
        _ => MOST,
    };
    // Most drives have one part. Of several, this uses the first.
    let (m, parts) = nvme.describe(m, 2, 0)?;
    nvme.part = number(&parts, 0) as u32;
    if nvme.part == 0 {
        return Err(Failed("the drive has no space set up on it"));
    }
    let (m, about) = nvme.describe(m, 0, nvme.part)?;
    // Which of up to 64 forms it has: the size of its pieces, and how many bytes go with each
    // for checking, which we don't use.
    let form = (about[26] & 15 | about[26] >> 1 & 0x30) as usize;
    let form = number(&about, 128 + form * 4) as u32;
    let size = form >> 16 & 0xFF;
    if form & 0xFFFF != 0 || !(9..=12).contains(&size) {
        return Err(Failed("the drive is formatted in a way that I can't use"));
    }
    nvme.pieces = 1 << (12 - size);
    let blocks = number(&about, 0) / nvme.pieces;
    let read_only = about[99] & 1 != 0;

    // One queue for the work. Its page for answers comes first, because the requests name it.
    memory = nvme.set_up(m, request(0x09, 0, 0, [0x07, 0, 0]), &mut [])?;
    let size = (places as u32 - 1) << 16 | WORK as u32;
    for (kind, page, rest) in [(0x05, 3, 1), (0x01, 2, (WORK as u32) << 16 | 1)] {
        let at = memory.address(page * BLOCK);
        memory = nvme.set_up(memory, request(kind, 0, at, [size, rest, 0]), &mut [])?;
    }
    Ok(Started { device: Box::new(nvme), memory, data: DATA, blocks, most, read_only, needs_flush: true })
}
/// A number of 8 bytes.
fn number(page: &[u8], at: usize) -> u64 {
    page[at..at + 8].iter().rev().fold(0, |n, b| n << 8 | *b as u64)
}

impl Device for Nvme {
    fn prepare(&mut self, memory: &mut Shared, ask: Ask, block: u64, address: u64, count: usize) -> Ticket {
        let kind = match ask { Ask::Flush => 0x00, Ask::Write => 0x01, Ask::Read => 0x02 };
        let first = block * self.pieces;
        // The last number is how many pieces, less one.
        let rest = if ask == Ask::Flush { [0; 3] } else { [first as u32, (first >> 32) as u32, (count as u64 * self.pieces - 1) as u32] };
        let mut r = request(kind, self.part, address, rest);
        // The request names the first page. Then there is room for one more, or for the place
        // of a list of all others.
        let mut others = [0; MOST * 8];
        let pages = (1..count).map(|i| address + (i * BLOCK) as u64);
        others.chunks_mut(8).zip(pages).for_each(|(to, page)| to.copy_from_slice(&page.to_le_bytes()));
        let list = WORK * 2 * BLOCK + LIST;
        memory.write(list, &others);
        let second = match count {
            0 | 1 => 0,
            2 => address + BLOCK as u64,
            _ => memory.address(list),
        };
        (r[8], r[9]) = (second as u32, (second >> 32) as u32);
        self.queue(memory, WORK, r)
    }
    fn ring(&self) {
        self.bell(WORK, false);
    }
    fn finish(&self, outcome: [u8; 2]) -> Result<(), &'static str> {
        self.bell(WORK, true);
        meaning(outcome)
    }
}
