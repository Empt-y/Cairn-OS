//! Stands in for `rt`, with a USB controller that exists only here, and whatever a test plugs into it.
//!
//! QEMU's controller is a simple one. This one can be as those in real PCs are: with larger tables, with memory of its own, and with
//! firmware that has to be asked to let go. It is strict: where the specification (xHCI 1.2) says that
//! software shall do or not do something, it panics if the driver gets that wrong.
pub extern crate alloc;
mod machine;
pub use machine::{with, Broken, Gadget, Kind, Machine, Options};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Busy, Unprotected, NotAllowed, LimitReached }

pub fn sleep(milliseconds: u64) {
    with(|m| m.pass(milliseconds));
}
#[derive(Clone, Copy)]
pub struct Usb;
impl Usb {
    pub fn open(&self) -> Result<(), Error> {
        with(|m| if m.options.unprotected { Err(Error::Unprotected) } else { Ok(()) })
    }
    pub fn start(&self) -> Result<(), Error> {
        with(Machine::start);
        Ok(())
    }
    pub fn registers(&self, group: u8) -> Result<Registers, Error> {
        if group == 0 { Ok(Registers) } else { Err(Error::NotAllowed) }
    }
    pub fn share(&self, pages: usize) -> Result<Shared, Error> {
        Ok(Shared { region: with(|m| m.add_memory(pages * 4096)) })
    }
    pub fn press(&self, keys: &[u8]) -> Result<(), Error> {
        with(|m| m.typed.extend(keys));
        Ok(())
    }
}
pub struct Registers;
impl Registers {
    pub fn length(&self) -> usize {
        machine::LENGTH
    }
    pub fn read32(&self, at: usize) -> u32 {
        assert!(at % 4 == 0 && at + 4 <= machine::LENGTH);
        with(|m| m.read(at))
    }
    pub fn write32(&self, at: usize, value: u32) {
        assert!(at % 4 == 0 && at + 4 <= machine::LENGTH);
        with(|m| m.write(at, value));
    }
}
pub struct Shared { region: usize }
pub struct Waiting(Shared);
pub struct Answered(Shared);
impl Shared {
    pub fn address(&self, offset: usize) -> u64 {
        with(|m| m.address(self.region, offset))
    }
    pub fn write(&mut self, offset: usize, data: &[u8]) {
        with(|m| m.memory[self.region].1[offset..offset + data.len()].copy_from_slice(data));
    }
    pub fn hand_over(self) -> Waiting {
        Waiting(self)
    }
}
impl Waiting {
    pub fn check_bit(self, offset: usize, bit: u32, on: bool) -> Result<Answered, Waiting> {
        let now = with(|m| m.memory[self.0.region].1[offset]);
        if (now >> bit & 1 == 1) == on { Ok(Answered(self.0)) } else { Err(self) }
    }
}
impl Answered {
    pub fn take<const N: usize>(self, places: [(usize, &mut [u8]); N]) -> Shared {
        let mut free = 0;
        for (offset, out) in places {
            assert!(offset >= free);
            with(|m| out.copy_from_slice(&m.memory[self.0.region].1[offset..offset + out.len()]));
            free = offset + out.len();
        }
        self.0
    }
}
