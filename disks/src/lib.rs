//! Reads and writes disk drives: virtio, the kind that emulators offer, and NVMe.
//!
//! What is the same for both is here. Each kind only says how to ask its drive for something.
//! What was written is safe from a power cut only after the next `flush`.
#![no_std]

mod nvme;
mod virtio;

use rt::{alloc::{boxed::Box, string::String}, sleep, Disk, Error, Shared};

/// Data goes and comes in pieces of this size.
pub const BLOCK: usize = 4096;
/// How many can be read or written at once.
pub const MOST: usize = 14;

const SILENT: &str = "the drive didn't answer";
const READ_ONLY: &str = "the drive can't be written";
const FAILED: &str = "the drive reported an error";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask { Read, Write, Flush }

/// Where the answer to a request will be: it is there once `mark` is at `done`, and then the two
/// bytes at `outcome` say how it went.
struct Ticket { done: usize, mark: [u8; 2], outcome: usize }

/// How one kind of drive is asked. The drive does one thing at a time.
trait Device {
    /// Write a request into the shared memory. `address` is where the data is, as the drive
    /// knows it.
    fn prepare(&mut self, memory: &mut Shared, ask: Ask, block: u64, address: u64, count: usize) -> Ticket;
    /// Tell the drive that there is a request.
    fn ring(&self);
    /// The drive has answered. What does the outcome mean?
    fn finish(&self, outcome: [u8; 2]) -> Result<(), &'static str>;
}

/// A drive that has started, as its kind found it.
struct Started {
    device: Box<dyn Device>,
    memory: Shared,
    /// Where in `memory` the data goes. There is room for `MOST` blocks, and it is the last thing there.
    data: usize,
    blocks: u64,
    /// How many blocks the drive takes at once.
    most: usize,
    read_only: bool,
    needs_flush: bool,
}
/// Why a drive didn't start.
struct Failed(&'static str);
impl From<Error> for Failed {
    fn from(_: Error) -> Self {
        Failed("the drive didn't start properly")
    }
}

/// `memory` is gone once the drive didn't answer: then the drive may still be using it.
pub struct Drive {
    device: Box<dyn Device>, memory: Option<Shared>, data: usize, blocks: u64, most: usize,
    read_only: bool, needs_flush: bool,
}

impl Drive {
    pub fn open(disk: Disk) -> Result<Drive, String> {
        disk.open().map_err(|e| match e {
            Error::Busy => "another app is controlling the drive",
            Error::Unprotected => "this computer can't stop a drive from reaching all of its memory, so I won't use it",
            _ => "the drive couldn't be opened",
        })?;
        let Started { device, memory, data, blocks, most, read_only, needs_flush } = Self::start(disk).map_err(|why| why.0)?;
        Ok(Drive { device, memory: Some(memory), data, blocks, most, read_only, needs_flush })
    }
    fn start(disk: Disk) -> Result<Started, Failed> {
        // What sort of device it is: storage, of the NVMe kind, spoken to in the usual way.
        if disk.config(8)? >> 8 == 0x01_08_02 { nvme::start(disk) } else { virtio::start(disk) }
    }

    /// How many blocks it holds.
    pub fn blocks(&self) -> u64 {
        self.blocks
    }
    /// It didn't answer once, so nothing is asked any more: its answer could still come, in
    /// the middle of a later one.
    pub fn is_silent(&self) -> bool {
        self.memory.is_none()
    }
    /// Are these bytes whole blocks, and does the drive have them all from `block` on?
    fn check(&self, block: u64, length: usize) -> Result<(), &'static str> {
        let count = length / BLOCK;
        if length % BLOCK != 0 || !(1..=MOST).contains(&count) {
            return Err("so many blocks can't be read or written at once");
        }
        if block.checked_add(count as u64).is_none_or(|end| end > self.blocks) {
            return Err("the drive has no such block");
        }
        Ok(())
    }
    /// Read from this block on until `out` is full. It has to be 1 to `MOST` blocks long.
    pub fn read(&mut self, block: u64, out: &mut [u8]) -> Result<(), &'static str> {
        self.check(block, out.len())?;
        for (i, part) in out.chunks_mut(self.most * BLOCK).enumerate() {
            let address = self.memory.as_ref().ok_or(SILENT)?.address(self.data);
            self.request(Ask::Read, block + (i * self.most) as u64, address, part.len() / BLOCK, part)?;
        }
        Ok(())
    }
    /// Write 1 to `MOST` blocks from this one on. If that fails, each of them may hold the old
    /// bytes, the new ones, or some of both.
    pub fn write(&mut self, block: u64, data: &[u8]) -> Result<(), &'static str> {
        self.check(block, data.len())?;
        if self.read_only {
            return Err(READ_ONLY);
        }
        for (i, part) in data.chunks(self.most * BLOCK).enumerate() {
            let memory = self.memory.as_mut().ok_or(SILENT)?;
            memory.write(self.data, part);
            let address = memory.address(self.data);
            self.request(Ask::Write, block + (i * self.most) as u64, address, part.len() / BLOCK, &mut [])?;
        }
        Ok(())
    }
    /// All that was written before is safe when this returns without an error.
    pub fn flush(&mut self) -> Result<(), &'static str> {
        if !self.needs_flush {
            return if self.is_silent() { Err(SILENT) } else { Ok(()) };
        }
        self.request(Ask::Flush, 0, 0, 0, &mut [])
    }
    /// The first address, as the drive knows it, behind the memory that it may use.
    pub fn beyond(&self) -> Option<u64> {
        self.memory.as_ref().map(|m| m.address(self.data) + (MOST * BLOCK) as u64)
    }
    /// Have the drive put a block at an address, as the drive knows it.
    pub fn read_to(&mut self, block: u64, address: u64) -> Result<(), &'static str> {
        self.request(Ask::Read, block, address, 1, &mut [])
    }
    /// `out` is for what the drive has put where our data goes. It means something only if this
    /// returns without an error.
    fn request(&mut self, ask: Ask, block: u64, address: u64, count: usize, out: &mut [u8]) -> Result<(), &'static str> {
        // It only comes back with an answer.
        let mut memory = self.memory.take().ok_or(SILENT)?;
        let ticket = self.device.prepare(&mut memory, ask, block, address, count);
        let (memory, outcome) = exchange(memory, || self.device.ring(), ticket, self.data, out).ok_or(SILENT)?;
        self.memory = Some(memory);
        self.device.finish(outcome)
    }
}

/// Hand the memory over, tell the drive, and wait. None if no answer comes: then the memory stays
/// with the drive. `out` gets a copy of what is at `data`.
fn exchange(memory: Shared, ring: impl FnOnce(), ticket: Ticket, data: usize, out: &mut [u8]) -> Option<(Shared, [u8; 2])> {
    let mut waiting = memory.hand_over();
    ring();
    // Give others a turn while it works, and give up after some seconds.
    for tries in 0..22_500 {
        waiting = match waiting.check(ticket.done, ticket.mark) {
            Ok(answered) => {
                let mut outcome = [0; 2];
                let memory = answered.take([(ticket.outcome, &mut outcome), (data, out)]);
                return Some((memory, outcome));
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
    None
}
