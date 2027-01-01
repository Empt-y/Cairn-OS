//! Virtio disks, the kind that emulators offer. From the virtio 1.2 specification: 2.7 (queues),
//! 4.1 (PCI) and 5.2 (disks).
use crate::{Ask, Device, Failed, Started, Ticket, BLOCK, FAILED, MOST};
use rt::{alloc::boxed::Box, sleep, Disk, Error, Registers, Shared};

/// A block has this many of the drive's own pieces.
const SECTORS: u64 = BLOCK as u64 / 512;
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
const CAN_ONLY_READ: u32 = 1 << 5;
const HAS_FLUSH: u32 = 1 << 9;

struct Virtio { registers: Registers, bell: usize, sent: u16 }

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

pub(crate) fn start(disk: Disk) -> Result<Started, Failed> {
    let [_, Some(common), Some(notify), _, Some(about)] = find(&disk)? else { return Err(Error::NotFound.into()) };
    // All of them are usually in one group, which can only be mapped once.
    if common.group != notify.group || common.group != about.group {
        return Err(Error::NotFound.into());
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
        return Err(Error::Busy.into());
    }
    r.write8(status, 1);
    r.write8(status, 1 | 2);
    // The modern interface, and going through the IOMMU. Insist on both.
    r.write32(c, 1);
    if r.read32(c + 4) & 3 != 3 {
        return Err(Error::Unprotected.into());
    }
    r.write32(c, 0);
    let features = r.read32(c + 4) & (CAN_ONLY_READ | HAS_FLUSH);
    r.write32(c + 8, 0);
    r.write32(c + 12, features);
    r.write32(c + 8, 1);
    r.write32(c + 12, 3);
    r.write8(status, 1 | 2 | 8);
    if r.read8(status) & 8 == 0 {
        return Err(Error::BadRequest.into());
    }

    let mut memory = disk.share(1 + MOST)?;
    r.write16(c + 22, 0);
    if r.read16(c + 24) < QUEUE {
        return Err(Error::BadRequest.into());
    }
    r.write16(c + 24, QUEUE);
    for (register, place) in [(32, DESCRIPTORS), (40, AVAILABLE), (48, USED)] {
        let at = memory.address(place);
        r.write32(c + register, at as u32);
        r.write32(c + register + 4, (at >> 32) as u32);
    }
    let bell = notify.offset + r.read16(c + 30) as usize * notify.extra as usize;
    memory.write(AVAILABLE, &1u16.to_le_bytes()); // no interrupts, please
    r.write16(c + 28, 1);
    r.write8(status, 1 | 2 | 8 | 4);
    let sectors = r.read32(about.offset) as u64 | (r.read32(about.offset + 4) as u64) << 32;
    Ok(Started {
        device: Box::new(Virtio { registers: r, bell, sent: 0 }),
        memory, data: BLOCK, blocks: sectors / SECTORS, most: MOST, read_only: features & CAN_ONLY_READ != 0,
        // Without this, the drive promises that whatever it answered is safe already.
        needs_flush: features & HAS_FLUSH != 0,
    })
}

impl Device for Virtio {
    fn prepare(&mut self, memory: &mut Shared, ask: Ask, block: u64, address: u64, count: usize) -> Ticket {
        let kind = match ask { Ask::Read => READ, Ask::Write => WRITE, Ask::Flush => FLUSH };
        let mut header = [0; 16];
        header[..4].copy_from_slice(&kind.to_le_bytes());
        header[8..].copy_from_slice(&(block * SECTORS).to_le_bytes());
        memory.write(HEADER, &header);
        memory.write(STATUS, &[0xFF, 0]);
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
        Ticket { done: USED + 2, mark: self.sent.to_le_bytes(), outcome: STATUS }
    }
    fn ring(&self) {
        self.registers.write16(self.bell, 0);
    }
    /// The second byte isn't the drive's.
    fn finish(&self, outcome: [u8; 2]) -> Result<(), &'static str> {
        if outcome[0] == 0 { Ok(()) } else { Err(FAILED) }
    }
}
