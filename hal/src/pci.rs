//! Finding devices, and the few settings of theirs that the kernel changes.
extern crate alloc;
use crate::devices::{inl, outl};
use alloc::vec::Vec;

/// A device's place: bus << 8 | device << 3 | function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Device(pub(crate) u16);

impl Device {
    /// One of the 64 numbers that describe a device. Reading them changes nothing.
    pub fn config(self, offset: u8) -> u32 {
        outl(0xCF8, 1 << 31 | (self.0 as u32) << 8 | offset as u32 & 0xFC);
        inl(0xCFC)
    }
    pub(crate) fn set_config(self, offset: u8, value: u32) {
        outl(0xCF8, 1 << 31 | (self.0 as u32) << 8 | offset as u32 & 0xFC);
        outl(0xCFC, value);
    }
    /// Let it use memory by itself, or not. Its registers answer either way.
    pub(crate) fn set_active(self, active: bool) {
        // Interrupts by wire stay off.
        self.set_config(4, self.config(4) & 0xFFFF & !(1 << 2) | 1 << 10 | 1 << 1 | (active as u32) << 2);
    }
    /// Where a group of registers is, and how many bytes long.
    pub(crate) fn registers(self, number: u8) -> Option<(u64, u64)> {
        if number > 5 {
            return None;
        }
        let at = 0x10 + number * 4;
        let low = self.config(at);
        if low & 1 == 1 {
            return None; // I/O ports, which we don't use
        }
        let wide = low >> 1 & 3 == 2;
        if wide && number == 5 {
            return None;
        }
        let high = if wide { self.config(at + 4) } else { 0 };
        // Ask for the size by writing ones, with the device deaf meanwhile.
        let command = self.config(4) & 0xFFFF;
        self.set_config(4, command & !7);
        self.set_config(at, u32::MAX);
        let mut size = 0xFFFF_FFFF_0000_0000 | (self.config(at) & !15) as u64;
        self.set_config(at, low);
        if wide {
            self.set_config(at + 4, u32::MAX);
            size = size & 0xFFFF_FFFF | (self.config(at + 4) as u64) << 32;
            self.set_config(at + 4, high);
        }
        self.set_config(4, command);
        let start = (high as u64) << 32 | (low & !15) as u64;
        let length = (!size).wrapping_add(1);
        (start != 0 && length != 0 && length.is_power_of_two() && start % length == 0).then_some((start, length))
    }
}

/// The disk drives that we have a driver for: virtio, as emulators offer.
pub fn find_disks() -> Vec<Device> {
    let mut found = Vec::new();
    for slot in 0..1u32 << 13 {
        let first = Device((slot << 3) as u16);
        if first.config(0) & 0xFFFF == 0xFFFF {
            continue;
        }
        let functions = if first.config(12) >> 23 & 1 == 1 { 8 } else { 1 };
        found.extend((0..functions).map(|f| Device(first.0 | f)).filter(|d| d.config(0) == 0x1042_1AF4));
    }
    found
}
