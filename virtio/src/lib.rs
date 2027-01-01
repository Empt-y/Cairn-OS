//! Reads and writes virtio disks, the kind that emulators offer. From the virtio 1.2
//! specification: 2.7 (queues), 4.1 (PCI) and 5.2 (disks).
//!
//! What was written is safe from a power cut only after the next `flush`.
#![no_std]

use rt::{alloc::string::String, sleep, Disk, Error, Registers, Shared};

pub const SECTOR: usize = 512;
/// Data goes and comes in pieces of this size.
pub const BLOCK: usize = 4096;
/// How many can be read or written at once.
pub const MOST: usize = 14;

const SILENT: &str = "the drive didn't answer";
const QUEUE: u16 = 8;
// Where things are in the first shared page. The data has the others.
const DESCRIPTORS: usize = 0;
const AVAILABLE: usize = 256;
const USED: usize = 512;
const HEADER: usize = 1024;
const STATUS: usize = 1040;
// What a request asks for, and what the drive says it can do.
const READ: u32 = 0;
const WRITE: u32 = 1;
const FLUSH: u32 = 4;
const READ_ONLY: u32 = 1 << 5;
const HAS_FLUSH: u32 = 1 << 9;

/// `memory` is gone once the drive didn't answer: then the drive may still be using it.
pub struct Drive { queue: Notify, memory: Option<Shared>, sectors: u64, features: u32, sent: u16 }
struct Notify { registers: Registers, offset: usize }

/// One of the places that the device's description points to.
#[derive(Clone, Copy)]
struct Place { group: u8, offset: usize, extra: u32 }

fn find(disk: &Disk) -> Result<[Option<Place>; 5], Error> {
    let mut places = [None; 5];
    let mut at = disk.config(0x34)? as u8 & !3;
    // The list is linked, and can't be trusted to end.
    for _ in 0..48 {
        if at == 0 {
            break;
        }
        let first = disk.config(at)?;
        if first as u8 == 9 && at <= 0xEC {
            let kind = (first >> 24) as usize;
            if kind < 5 && places[kind].is_none() {
                let extra = if kind == 2 { disk.config(at + 16)? } else { 0 };
                places[kind] = Some(Place { group: disk.config(at + 4)? as u8, offset: disk.config(at + 8)? as usize, extra });
            }
        }
        at = (first >> 8) as u8 & !3;
    }
    Ok(places)
}

impl Drive {
    pub fn open(disk: Disk) -> Result<Drive, String> {
        disk.open().map_err(|e| match e {
            Error::Busy => "another app is controlling the drive",
            Error::Unprotected => "this computer can't stop a drive from reaching all of its memory, so I won't use it",
            _ => "the drive couldn't be opened",
        })?;
        Self::start(disk).map_err(|_| "the drive didn't start properly".into())
    }

    fn start(disk: Disk) -> Result<Drive, Error> {
        let [_, Some(common), Some(notify), _, Some(about)] = find(&disk)? else { return Err(Error::NotFound) };
        // All of them are usually in one group, which can only be mapped once.
        if common.group != notify.group || common.group != about.group {
            return Err(Error::NotFound);
        }
        let r = disk.registers(common.group)?;
        let c = common.offset;
        let status = c + 20;
        r.write8(status, 0);
        for _ in 0..100 {
            if r.read8(status) == 0 { break }
            sleep(10);
        }
        // Until then it may still be busy with what an earlier driver asked for, and could
        // write that over something newer.
        if r.read8(status) != 0 {
            return Err(Error::Busy);
        }
        r.write8(status, 1);
        r.write8(status, 1 | 2);
        // The modern interface, and going through the IOMMU. Insist on both.
        r.write32(c, 1);
        if r.read32(c + 4) & 3 != 3 {
            return Err(Error::Unprotected);
        }
        r.write32(c, 0);
        let features = r.read32(c + 4) & (READ_ONLY | HAS_FLUSH);
        r.write32(c + 8, 0);
        r.write32(c + 12, features);
        r.write32(c + 8, 1);
        r.write32(c + 12, 3);
        r.write8(status, 1 | 2 | 8);
        if r.read8(status) & 8 == 0 {
            return Err(Error::BadRequest);
        }

        let mut memory = disk.share(1 + MOST)?;
        r.write16(c + 22, 0);
        if r.read16(c + 24) < QUEUE {
            return Err(Error::BadRequest);
        }
        r.write16(c + 24, QUEUE);
        for (register, place) in [(32, DESCRIPTORS), (40, AVAILABLE), (48, USED)] {
            let at = memory.address(place);
            r.write32(c + register, at as u32);
            r.write32(c + register + 4, (at >> 32) as u32);
        }
        let offset = notify.offset + r.read16(c + 30) as usize * notify.extra as usize;
        memory.write(AVAILABLE, &1u16.to_le_bytes()); // no interrupts, please
        r.write16(c + 28, 1);
        r.write8(status, 1 | 2 | 8 | 4);
        let sectors = r.read32(about.offset) as u64 | (r.read32(about.offset + 4) as u64) << 32;
        Ok(Drive { queue: Notify { registers: r, offset }, memory: Some(memory), sectors, features, sent: 0 })
    }

    /// How many blocks it holds.
    pub fn blocks(&self) -> u64 {
        self.sectors / (BLOCK / SECTOR) as u64
    }
    /// It didn't answer once, so nothing is asked any more: its answer could still come, in
    /// the middle of a later one.
    pub fn is_silent(&self) -> bool {
        self.memory.is_none()
    }
    /// How many blocks these bytes are, if the drive has them all from `block` on.
    fn count(&self, block: u64, length: usize) -> Result<usize, &'static str> {
        let count = length / BLOCK;
        if length % BLOCK != 0 || !(1..=MOST).contains(&count) {
            return Err("so many blocks can't be read or written at once");
        }
        if block.checked_add(count as u64).is_none_or(|end| end > self.blocks()) {
            return Err("the drive has no such block");
        }
        Ok(count)
    }
    /// Read from this block on until `out` is full. It has to be 1 to `MOST` blocks long.
    pub fn read(&mut self, block: u64, out: &mut [u8]) -> Result<(), &'static str> {
        let count = self.count(block, out.len())?;
        let address = self.memory.as_ref().ok_or(SILENT)?.address(BLOCK);
        self.request(READ, block, address, count, out)
    }
    /// Write 1 to `MOST` blocks from this one on. If that fails, each of them may hold the old
    /// bytes, the new ones, or some of both.
    pub fn write(&mut self, block: u64, data: &[u8]) -> Result<(), &'static str> {
        let count = self.count(block, data.len())?;
        if self.features & READ_ONLY != 0 {
            return Err("the drive can't be written");
        }
        let memory = self.memory.as_mut().ok_or(SILENT)?;
        memory.write(BLOCK, data);
        let address = memory.address(BLOCK);
        self.request(WRITE, block, address, count, &mut [])
    }
    /// All that was written before is safe when this returns without an error.
    pub fn flush(&mut self) -> Result<(), &'static str> {
        // Without this, the drive promises that whatever it answered is safe already.
        if self.features & HAS_FLUSH == 0 {
            return if self.is_silent() { Err(SILENT) } else { Ok(()) };
        }
        self.request(FLUSH, 0, 0, 0, &mut [])
    }
    /// Have the drive put blocks at an address, as the drive knows it.
    pub fn read_to(&mut self, block: u64, address: u64, count: usize) -> Result<(), &'static str> {
        self.request(READ, block, address, count, &mut [])
    }
    /// `out` is for what the drive has put where our data goes. It means something only if this
    /// returns without an error.
    fn request(&mut self, kind: u32, block: u64, address: u64, count: usize, out: &mut [u8]) -> Result<(), &'static str> {
        // It only comes back with an answer.
        let mut memory = self.memory.take().ok_or(SILENT)?;
        let mut header = [0; 16];
        header[..4].copy_from_slice(&kind.to_le_bytes());
        header[8..].copy_from_slice(&(block * (BLOCK / SECTOR) as u64).to_le_bytes());
        memory.write(HEADER, &header);
        memory.write(STATUS, &[0xFF]);
        // Three parts: our request, the data or room for it, and room for the outcome. A flush
        // has no data. Flags: 1 = there is a next one, 2 = the device writes it.
        for (i, (at, length, flags, next)) in [
            (memory.address(HEADER), 16, 1, if count == 0 { 2 } else { 1 }),
            (address, (count * BLOCK) as u32, if kind == READ { 1 | 2 } else { 1 }, 2),
            (memory.address(STATUS), 1, 2, 0u16),
        ].into_iter().enumerate() {
            let mut d = [0; 16];
            d[..8].copy_from_slice(&at.to_le_bytes());
            d[8..12].copy_from_slice(&u32::to_le_bytes(length));
            d[12..14].copy_from_slice(&u16::to_le_bytes(flags));
            d[14..].copy_from_slice(&next.to_le_bytes());
            memory.write(DESCRIPTORS + i * 16, &d);
        }
        memory.write(AVAILABLE + 4 + (self.sent % QUEUE) as usize * 2, &[0, 0]);
        self.sent = self.sent.wrapping_add(1);
        memory.write(AVAILABLE + 2, &self.sent.to_le_bytes());
        let mut waiting = memory.hand_over();
        self.queue.registers.write16(self.queue.offset, 0);

        // Give others a turn while it works, and give up after some seconds.
        for tries in 0..22_500 {
            waiting = match waiting.check(USED + 2, self.sent.to_le_bytes()) {
                Ok(answered) => {
                    let mut status = [0];
                    self.memory = Some(answered.take([(STATUS, &mut status), (BLOCK, out)]));
                    return if status[0] == 0 { Ok(()) } else { Err("the drive reported an error") };
                }
                Err(waiting) => waiting,
            };
            // Most answers come soon, and after a pause it may be long until our next turn.
            match tries {
                0..20_000 => core::hint::spin_loop(),
                20_000..22_000 => sleep(0),
                _ => sleep(10),
            }
        }
        Err(SILENT)
    }
}
