//! The IOMMU: page tables for devices.
//!
//! A device can read and write memory by itself, so without this, whoever
//! controls a device controls everything. We switch it on with nothing allowed.
//! Then a driver's device gets the pages that the driver shares with it.
//! Register and table layouts are from Intel's VT-d specification, chapters 9 to 11.
extern crate alloc;
use crate::{memory::{Frame, PAGE}, pci::{Device, Resting}, Global};
use alloc::vec::Vec;
use core::arch::asm;
use core::ffi::c_void;
use core::sync::atomic::{fence, Ordering::SeqCst};

struct Unit {
    base: u64, found: Found, levels: u32, root: Frame, buses: Vec<(u8, Frame)>, _interrupts: Frame,
    /// The devices in use, each with the number of its domain. The unit remembers what a device
    /// may reach under this number, so no two may share one, wherever they are.
    busy: Vec<(Device, u64)>,
    /// Devices that were reset after their last driver, and not used since.
    resting: Vec<Resting>,
    /// How many numbers the unit can tell apart.
    domains: u64,
}
static UNIT: Global<Option<Unit>> = Global::new(None);

#[derive(Debug, PartialEq, Eq)]
pub enum AttachError { NoMemory, InUse, NoProtection }

/// Which devices a unit is in charge of. Some units cover those on a list, and one
/// may cover all that no other lists.
pub(crate) struct Found { pub base: u64, all: bool, listed: Vec<(u16, u16)> }
impl Found {
    fn covers(&self, device: Device) -> bool {
        self.all != self.listed.iter().any(|r| (r.0..=r.1).contains(&device.0))
    }
}

/// Finds the unit that covers the most, in the firmware's tables.
/// # Safety
/// `rsdp` must be null or the firmware's ACPI root pointer, with all of its tables mapped.
pub(crate) unsafe fn find(rsdp: *const c_void) -> Option<Found> {
    if rsdp.is_null() {
        return None;
    }
    // SAFETY: we stay inside tables whose lengths they state themselves.
    unsafe {
        let get8 = |at: u64| (at as *const u8).read();
        let get32 = |at: u64| (at as *const u32).read_unaligned();
        let get64 = |at: u64| (at as *const u64).read_unaligned();
        if get8(rsdp as u64 + 15) < 2 {
            return None;
        }
        let list = get64(rsdp as u64 + 24);
        if list == 0 {
            return None;
        }
        let mut tables = (36..(get32(list + 4) as u64).saturating_sub(7)).step_by(8).map(|at| get64(list + at)).filter(|t| *t != 0);
        let dmar = tables.find(|t| get32(*t) == u32::from_le_bytes(*b"DMAR"))?;
        if get32(dmar + 4) < 48 {
            return None;
        }
        // Bits 0 and 1 together: the firmware asks for the older interrupt mode to stay.
        if get8(dmar + 37) & 3 == 3 {
            crate::cpu::keep_apic_mode();
        }
        let (mut at, end) = (dmar + 48, dmar + get32(dmar + 4) as u64);
        let mut units: Vec<Found> = Vec::new();
        while at + 4 <= end {
            let (kind, length) = (get32(at) & 0xFFFF, (get32(at) >> 16) as u64);
            if length < 4 || at + length > end {
                return None;
            }
            // Kind 0 is a unit. The upper half of the next number is its PCI segment.
            if kind == 0 && length >= 16 && get32(at + 4) >> 16 == 0 {
                let mut listed = Vec::new();
                let mut scope = at + 16;
                while scope + 6 <= at + length {
                    let (what, size) = (get8(scope), get8(scope + 1) as u64);
                    if size < 6 || scope + size > at + length {
                        return None;
                    }
                    // 1 is a device and 2 a bridge with all that lies behind it.
                    if matches!(what, 1 | 2) && size >= 8 {
                        // The path leads through bridges, a device and function at a time.
                        let mut bus = get8(scope + 5) as u16;
                        let mut device = Device(0);
                        for step in (6..size - 1).step_by(2) {
                            if step > 6 {
                                bus = (device.config(0x18) >> 8 & 0xFF) as u16;
                            }
                            let (d, f) = (get8(scope + step) as u16, get8(scope + step + 1) as u16);
                            device = Device(bus << 8 | (d & 31) << 3 | f & 7);
                        }
                        listed.push((device.0, device.0));
                        if what == 2 {
                            let behind = device.config(0x18);
                            listed.push(((behind >> 8 & 0xFF) as u16 * 256, (behind >> 16 & 0xFF) as u16 * 256 + 255));
                        }
                    }
                    scope += size;
                }
                let base = get64(at + 8);
                if base == 0 || base % PAGE as u64 != 0 {
                    return None;
                }
                units.push(Found { base, all: get32(at + 4) & 1 == 1, listed });
            }
            at += length;
        }
        if let Some(i) = units.iter().position(|u| u.all) {
            let base = units[i].base;
            let listed = units.into_iter().filter(|u| !u.all).flat_map(|u| u.listed).collect();
            return Some(Found { base, all: true, listed });
        }
        units.into_iter().max_by_key(|u| u.listed.len())
    }
}

fn read32(base: u64, at: u64) -> u32 {
    // SAFETY: callers pass the unit's own registers, mapped as device memory.
    unsafe { ((base + at) as *const u32).read_volatile() }
}
fn read64(base: u64, at: u64) -> u64 {
    // SAFETY: as above.
    unsafe { ((base + at) as *const u64).read_volatile() }
}
fn write64(base: u64, at: u64, value: u64) {
    // SAFETY: as above.
    unsafe { ((base + at) as *mut u64).write_volatile(value) }
}
fn wait(mut done: impl FnMut() -> bool) -> bool {
    // Three seconds are plenty, even for a virtual machine that has to wait for its turn.
    let start = crate::cycles();
    while crate::cycles().saturating_sub(start) < 3000 * crate::cycles_per_ms() {
        if done() {
            return true;
        }
        core::hint::spin_loop();
    }
    done()
}
/// Give the unit a command, and wait until it says that it has done it.
fn command(base: u64, bit: u32, on: bool) -> bool {
    let now = read32(base, 0x1C) & 0x96FF_FFFF;
    let value = if on { now | 1 << bit } else { now & !(1 << bit) };
    // SAFETY: the command register.
    unsafe { ((base + 0x18) as *mut u32).write_volatile(value) };
    wait(|| (read32(base, 0x1C) >> bit & 1 == 1) == on)
}
/// Forget everything cached, once transfers under way have finished.
fn forget(base: u64) -> bool {
    write64(base, 0x28, 1 << 63 | 1 << 61);
    let contexts = wait(|| read64(base, 0x28) >> 63 == 0);
    let at = (read64(base, 0x10) >> 8 & 0x3FF) * 16 + 8;
    write64(base, at, 1 << 63 | 1 << 60 | 1 << 49 | 1 << 48);
    contexts && wait(|| read64(base, at) >> 63 == 0)
}
/// Write an entry of a table, and push it out of the processor's cache, since
/// not every unit looks there.
fn set(table: &mut Frame, index: usize, value: u64) {
    table.bytes_mut()[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
    // SAFETY: flushes a line of our own memory.
    unsafe { asm!("clflush [{}]", "mfence", in(reg) table.address() + index as u64 * 8, options(nostack, preserves_flags)) };
}
fn clean(table: Frame) -> Frame {
    for line in (0..PAGE as u64).step_by(64) {
        // SAFETY: as above.
        unsafe { asm!("clflush [{}]", in(reg) table.address() + line, options(nostack, preserves_flags)) };
    }
    // All of it has to be out before the unit is told where the table is.
    fence(SeqCst);
    table
}

/// Firmware that uses the unit itself may have left its queue of commands on. While it is, the
/// unit doesn't take commands in the way that we give them.
fn stop_queue(base: u64) -> bool {
    let on = read32(base, 0x1C) >> 26 & 1 == 1;
    !on || wait(|| read64(base, 0x80) & 0x7_FFF0 == read64(base, 0x88) & 0x7_FFF0) && command(base, 26, false)
}

/// Block every device that the unit covers from memory, and from raising interrupts. False if
/// it can't.
/// # Safety
/// `found.base` must be the unit's registers, mapped as device memory. Call once.
pub(crate) unsafe fn init(found: Found) -> bool {
    let base = found.base;
    let (can, extra) = (read64(base, 8), read64(base, 0x10));
    let levels = match can >> 8 & 0x1F {
        l if l & 1 << 2 != 0 => 4,
        l if l & 1 << 1 != 0 => 3,
        _ => return false,
    };
    // Both its caches' registers must lie in the page that we mapped, and it has
    // to handle interrupts: a device sends those by writing to memory.
    let in_page = (extra >> 8 & 0x3FF) * 16 + 16 <= PAGE as u64 && fault_records(base).end <= PAGE as u64;
    if extra >> 3 & 1 == 0 || !in_page {
        return false;
    }
    let (Some(root), Some(interrupts)) = (Frame::new().map(clean), Frame::new().map(clean)) else { return false };
    let started = command(base, 31, false) && command(base, 25, false) && stop_queue(base) && {
        write64(base, 0x20, root.address());
        command(base, 30, true) && forget(base)
    } && command(base, 31, true) && {
        write64(base, 0xB8, interrupts.address() | 7); // 256 entries, none valid
        command(base, 24, true)
    } && command(base, 25, true)
        // Without this, a device could still raise interrupts in the old format,
        // which skips the table. QEMU 8.2 lets them through in any case.
        && command(base, 23, false);
    if started {
        UNIT.with(|u| *u = Some(Unit { base, found, levels, root, buses: Vec::new(), _interrupts: interrupts, busy: Vec::new(), resting: Vec::new(), domains: 1 << (4 + 2 * (can & 7)) }));
    } else {
        // The unit may still use these pages, so never give them out again.
        core::mem::forget((root, interrupts));
    }
    started
}

/// Offsets of the fault records.
fn fault_records(base: u64) -> core::ops::Range<u64> {
    let can = read64(base, 8);
    let start = (can >> 24 & 0x3FF) * 16;
    start..start + ((can >> 40 & 0xFF) + 1) * 16
}
/// The next device that was caught reaching for memory that it may not use.
pub fn device_fault() -> Option<Device> {
    UNIT.with(|u| {
        let base = u.as_ref()?.base;
        let at = fault_records(base).step_by(16).find(|at| read64(base, at + 8) >> 63 == 1)?;
        let source = read64(base, at + 8) as u16;
        // Writing the bits back clears them.
        write64(base, at + 8, 1 << 63);
        // SAFETY: the fault status register, likewise.
        unsafe { ((base + 0x34) as *mut u32).write_volatile(1) };
        Some(Device(source))
    })
}

/// A device in a driver's hands. Dropping it cuts the device off, and only then
/// frees the tables.
pub(crate) struct Attached { pub device: Device, root: Frame, tables: Vec<Frame>, levels: u32, pages: u64 }

/// Devices see their pages from here on, one after another. It is below the
/// addresses that mean interrupts.
const FIRST: u64 = 16 << 20;
const MOST_PAGES: u64 = 4096;

impl Attached {
    pub fn new(device: Device) -> Result<Self, AttachError> {
        UNIT.with(|u| {
            let u = u.as_mut().ok_or(AttachError::NoProtection)?;
            if !u.found.covers(device) {
                return Err(AttachError::NoProtection);
            }
            if u.busy.iter().any(|b| b.0 == device) {
                return Err(AttachError::InUse);
            }
            // 0 means "none" to some units.
            let domain = (1..u.domains).find(|n| u.busy.iter().all(|b| b.1 != *n)).ok_or(AttachError::NoProtection)?;
            let root = clean(Frame::new().ok_or(AttachError::NoMemory)?);
            let bus = (device.0 >> 8) as u8;
            if !u.buses.iter().any(|b| b.0 == bus) {
                let table = clean(Frame::new().ok_or(AttachError::NoMemory)?);
                set(&mut u.root, bus as usize * 2, table.address() | 1);
                u.buses.push((bus, table));
            }
            let (_, table) = u.buses.iter_mut().find(|b| b.0 == bus).ok_or(AttachError::NoMemory)?;
            let entry = (device.0 & 0xFF) as usize * 2;
            set(table, entry + 1, domain << 8 | (u.levels - 2) as u64);
            set(table, entry, root.address() | 1);
            u.busy.push((device, domain));
            forget(u.base);
            if let Some(i) = u.resting.iter().position(|r| r.device == device) {
                u.resting.swap_remove(i).wake();
            }
            device.set_active(true);
            Ok(Attached { device, root, tables: Vec::new(), levels: u.levels, pages: 0 })
        })
    }
    /// Pages that its tables take.
    pub fn size(&self) -> usize {
        1 + self.tables.len()
    }
    /// Let the device use one more page of its driver's. Returns the address that it has for it.
    pub fn share(&mut self, page: u64) -> Result<u64, AttachError> {
        if self.pages == MOST_PAGES {
            return Err(AttachError::NoMemory);
        }
        let at = FIRST + self.pages * PAGE as u64;
        // 0 is the root; n is tables[n - 1].
        let mut here = 0;
        for level in (1..self.levels).rev() {
            let index = (at >> (12 + 9 * level)) as usize & 511;
            let table = if here == 0 { &self.root } else { &self.tables[here - 1] };
            let entry = u64::from_le_bytes(table.bytes()[index * 8..index * 8 + 8].try_into().unwrap_or([0; 8]));
            let next = self.tables.iter().position(|t| t.address() | 3 == entry);
            here = match next {
                Some(n) => n + 1,
                None => {
                    let new = clean(Frame::new().ok_or(AttachError::NoMemory)?);
                    let table = if here == 0 { &mut self.root } else { &mut self.tables[here - 1] };
                    set(table, index, new.address() | 3);
                    self.tables.push(new);
                    self.tables.len()
                }
            };
        }
        let table = if here == 0 { &mut self.root } else { &mut self.tables[here - 1] };
        set(table, (at >> 12) as usize & 511, page | 3);
        self.pages += 1;
        UNIT.with(|u| u.as_ref().map(|u| forget(u.base)));
        Ok(at)
    }
}
impl Drop for Attached {
    fn drop(&mut self) {
        self.device.set_active(false);
        UNIT.with(|u| {
            let Some(u) = u else { return };
            if let Some((_, table)) = u.buses.iter_mut().find(|b| b.0 == (self.device.0 >> 8) as u8) {
                set(table, (self.device.0 & 0xFF) as usize * 2, 0);
            }
            // If the unit no longer answers, the device might still hold on to
            // pages that are about to be freed. Then nothing is safe any more.
            assert!(forget(u.base), "the IOMMU stopped answering");
            // The unit now stops all that the device still sends. QEMU's doesn't stop what a drive
            // was asked for earlier and is slow to answer: that would land in memory that is
            // somebody else's by then. So the device has to forget it too, if it can.
            u.resting.extend(self.device.reset());
            u.busy.retain(|b| b.0 != self.device);
        });
    }
}
