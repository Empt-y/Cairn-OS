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
    pub(crate) fn is_usb(self) -> bool {
        self.config(8) >> 8 == 0x0C_03_30
    }
    /// A chip that can show the picture.
    fn is_graphics(self) -> bool {
        self.config(8) >> 24 == 3
    }
    /// Have its registers answer, and change nothing else.
    pub(crate) fn listen(self) {
        self.set_config(4, self.config(4) & 0xFFFF | 1 << 1);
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

/// How a device was set up before it was reset, which makes it forget that, and since when it rests.
pub(crate) struct Resting { pub device: Device, settings: [(u8, u32); 10], since: u64 }
impl Device {
    /// Where its description as a PCI Express device is.
    fn express(self) -> Option<u8> {
        if self.config(4) >> 20 & 1 == 0 {
            return None;
        }
        let mut at = self.config(0x34) as u8 & !3;
        // The list is linked, and can't be trusted to end.
        for _ in 0..48 {
            if !(0x40..=0xD0).contains(&at) {
                return None;
            }
            let first = self.config(at);
            if first as u8 == 0x10 {
                return Some(at);
            }
            at = (first >> 8) as u8 & !3;
        }
        None
    }
    /// Make it forget all that it was asked to do. Not every device can: then this is None and
    /// changes nothing. It mustn't be active. From the PCI Express specification, "function level reset".
    pub(crate) fn reset(self) -> Option<Resting> {
        let at = self.express()?;
        if self.config(at + 4) >> 28 & 1 == 0 {
            return None;
        }
        let places = [0x0C, 0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 0x3C, at + 8, at + 0x28];
        // The upper halves of the last two hold events, which writing zeros leaves alone.
        let settings = places.map(|p| (p, self.config(p) & if p >= 0x40 { 0xFFFF } else { u32::MAX }));
        self.set_config(at + 8, self.config(at + 8) & 0xFFFF | 1 << 15);
        Some(Resting { device: self, settings, since: crate::cycles() })
    }
}
impl Resting {
    /// Set it up as before. It may take 100 ms until it listens, and mostly they have long passed.
    pub(crate) fn wake(self) {
        while crate::cycles().saturating_sub(self.since) < 100 * crate::cycles_per_ms() {
            core::hint::spin_loop();
        }
        self.settings.into_iter().for_each(|(at, value)| self.device.set_config(at, value));
    }
}

/// The drives that Cairn may use, by maker and model. A driver gets hold of no other, and can't even
/// read from it.
///
/// Both are drives that QEMU emulates. The driver for NVMe would work with most, but whoever
/// controls a drive can also write to it. So the drives inside a real PC stay out of reach until
/// Cairn is ready for them, and the owner decides when that is. `tests/run.py stick` checks it.
const OURS: [u32; 2] = [
    0x1042_1AF4, // virtio
    0x0010_1B36, // QEMU's own NVMe drive
];
pub fn find_disks() -> Vec<Device> {
    devices().filter(|d| OURS.contains(&d.config(0))).collect()
}
/// Controllers for USB, of the kind called xHCI, which every PC of the last ten years has. They are known by what
/// they do, and not by their maker. None if they are to stay with the firmware.
pub fn find_usb() -> Vec<Device> {
    if crate::choices().usb {
        return Vec::new();
    }
    devices().filter(|d| d.is_usb()).collect()
}
pub(crate) fn graphics() -> Vec<Device> {
    devices().filter(|d| d.is_graphics()).collect()
}
/// All devices that there are.
pub(crate) fn devices() -> impl Iterator<Item = Device> {
    (0..1u32 << 13).map(|slot| Device((slot << 3) as u16)).filter(|first| first.config(0) & 0xFFFF != 0xFFFF).flat_map(|first| {
        let functions = if first.config(12) >> 23 & 1 == 1 { 8 } else { 1 };
        (0..functions).map(move |f| Device(first.0 | f)).filter(|d| d.config(0) & 0xFFFF != 0xFFFF)
    })
}
