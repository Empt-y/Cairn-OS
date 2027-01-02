//! The IOMMU: page tables for devices.
//!
//! A device can read and write memory by itself, so without this, whoever
//! controls a device controls everything. We switch it on with nothing allowed, but
//! for the memory that the firmware says some of its own devices still need.
//! Then a driver's device gets the pages that the driver shares with it.
//! Register and table layouts are from Intel's VT-d specification, chapters 8 to 11.
extern crate alloc;
use crate::{memory::{Frame, PAGE}, pci::{self, Device, Resting}, space::{KernelAccess, KernelMap}, Global};
use alloc::vec::Vec;
use core::arch::asm;
use core::ffi::c_void;
use core::sync::atomic::{fence, Ordering::SeqCst};

/// One IOMMU. A PC can have several, each for devices of its own.
struct Unit {
    base: u64, levels: u32, root: Frame, buses: Vec<(u8, Frame)>, _interrupts: Frame,
    /// The devices in use, each with the number of its domain. The unit remembers what a device
    /// may reach under this number, so no two may share one, wherever they are.
    busy: Vec<(Device, u64)>,
    /// Devices that were reset after their last driver, and not used since.
    resting: Vec<Resting>,
    /// How many numbers the unit can tell apart.
    domains: u64,
    /// Devices that the firmware still needs, with the memory that it says they need. No driver
    /// gets one of these.
    kept: Vec<(Device, Tables)>,
}
/// Every unit's place, and the unit if it could be switched on.
static UNITS: Global<Vec<(Place, Option<Unit>)>> = Global::new(Vec::new());
static HELD: Global<Held> = Global::new(Held::None);

#[derive(Debug, PartialEq, Eq)]
pub enum AttachError { NoMemory, InUse, NoProtection }

/// How many of the PC's devices can reach no memory but what they were given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held { None, Some, All }
pub fn devices_held() -> Held {
    HELD.with(|h| *h)
}

/// Where a unit is and which devices it is in charge of: those on its list, or all that no
/// other unit lists.
struct Place { base: u64, all: bool, listed: Vec<(u16, u16)> }
/// Memory that devices still need, by what the firmware says.
struct Kept { start: u64, end: u64, devices: Vec<Device> }
pub(crate) struct Found {
    places: Vec<Place>,
    kept: Vec<Kept>,
    /// Whether every device has a unit in charge of it.
    whole: bool,
}
impl Found {
    /// The first page of each unit's registers.
    pub fn registers(&self) -> impl Iterator<Item = u64> + '_ {
        self.places.iter().map(|p| p.base)
    }
}
/// Which unit is in charge of a device.
fn in_charge<'a>(places: impl Iterator<Item = &'a Place> + Clone, device: Device) -> Option<usize> {
    places.clone().position(|p| p.listed.iter().any(|r| (r.0..=r.1).contains(&device.0))).or_else(|| places.clone().position(|p| p.all))
}
fn with_unit<R>(device: Device, f: impl FnOnce(&mut Unit) -> R) -> Option<R> {
    UNITS.with(|u| {
        let i = in_charge(u.iter().map(|u| &u.0), device)?;
        u[i].1.as_mut().map(f)
    })
}

/// The firmware's table about IOMMUs, checked to hold together. It can only be read while the
/// firmware's tables are mapped.
#[derive(Clone, Copy)]
pub(crate) struct Description { at: u64, end: u64 }
/// A part of it: a unit, or memory that devices still need. Of its devices, each has a place
/// in `scopes..end`.
#[derive(Clone, Copy)]
struct Part { kind: u32, at: u64, scopes: u64, end: u64 }

fn get8(at: u64) -> u8 {
    // SAFETY: callers stay inside tables whose lengths they state themselves, by `open`'s contract.
    unsafe { (at as *const u8).read() }
}
fn get32(at: u64) -> u32 {
    // SAFETY: as above.
    unsafe { (at as *const u32).read_unaligned() }
}
fn get64(at: u64) -> u64 {
    // SAFETY: as above.
    unsafe { (at as *const u64).read_unaligned() }
}
impl Description {
    /// None if there is none, or if it is broken.
    /// # Safety
    /// `rsdp` must be null or the firmware's ACPI root pointer, with all of its tables mapped for
    /// as long as the result is used.
    pub unsafe fn open(rsdp: *const c_void) -> Option<Self> {
        if rsdp.is_null() || get8(rsdp as u64 + 15) < 2 {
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
        while at + 4 <= end {
            let (kind, length) = (get32(at) & 0xFFFF, (get32(at) >> 16) as u64);
            if length < 4 || at + length > end {
                return None;
            }
            if let Some(head) = head(kind) {
                let mut scope = at + head;
                while scope + 6 <= at + length {
                    let size = get8(scope + 1) as u64;
                    if size < 6 || scope + size > at + length {
                        return None;
                    }
                    scope += size;
                }
                if length < head {
                    return None;
                }
            }
            at += length;
        }
        Some(Description { at: dmar + 48, end })
    }
    fn parts(self) -> impl Iterator<Item = Part> + Clone {
        let length = |at: u64| (get32(at) >> 16) as u64;
        let starts = core::iter::successors(Some(self.at), move |at| Some(at + length(*at)).filter(|n| n + 4 <= self.end)).take_while(move |at| at + 4 <= self.end);
        starts.filter_map(move |at| {
            let kind = get32(at) & 0xFFFF;
            Some(Part { kind, at, scopes: at + head(kind)?, end: at + length(at) })
        })
    }
    /// The memory that devices still need, in whole pages. Nobody else may have it.
    pub fn kept(self) -> impl Iterator<Item = (u64, u64)> + Clone {
        self.parts().filter(|p| p.kind == MEMORY).filter_map(|p| p.memory())
    }
    /// What it says about units and devices. `apart` tells whether some memory was set
    /// apart for devices. They don't get what wasn't, whatever the firmware says.
    pub fn find(self, apart: impl Fn(u64, u64) -> bool) -> Option<Found> {
        let mut found = Found { places: Vec::new(), kept: Vec::new(), whole: true };
        // The upper half of the second number is a PCI segment. We know of devices in the first only.
        for p in self.parts().filter(|p| p.kind == UNIT) {
            let base = get64(p.at + 8);
            if base == 0 || base % PAGE as u64 != 0 {
                return None;
            }
            if get32(p.at + 4) >> 16 != 0 || found.registers().any(|b| b == base) {
                found.whole = false;
                continue;
            }
            let mut listed = Vec::new();
            for (what, device) in p.devices() {
                listed.push((device.0, device.0));
                if what == BRIDGE {
                    let behind = device.config(0x18);
                    listed.push(((behind >> 8 & 0xFF) as u16 * 256, (behind >> 16 & 0xFF) as u16 * 256 + 255));
                }
            }
            found.places.push(Place { base, all: get32(p.at + 4) & 1 == 1, listed });
        }
        // One for all others also has those that are plugged in later.
        found.whole &= found.places.iter().any(|p| p.all) || pci::devices().all(|d| in_charge(found.places.iter(), d).is_some());
        for p in self.parts().filter(|p| p.kind == MEMORY && get32(p.at + 4) >> 16 == 0) {
            if let Some((start, end)) = p.memory().filter(|m| apart(m.0, m.1)) {
                found.kept.push(Kept { start, end, devices: p.devices().map(|d| d.1).collect() });
            }
        }
        (!found.places.is_empty()).then_some(found)
    }
}
// Kinds of parts, and of places in them.
const UNIT: u32 = 0;
const MEMORY: u32 = 1;
const BRIDGE: u8 = 2;
/// How long a part is before its places start, if it is of a kind that we use.
fn head(kind: u32) -> Option<u64> {
    match kind {
        UNIT => Some(16),
        MEMORY => Some(24),
        _ => None,
    }
}
impl Part {
    /// The devices that it names. Of a bridge, all that lies behind it is meant as well.
    fn devices(self) -> impl Iterator<Item = (u8, Device)> {
        let first = Some(self.scopes).filter(|s| s + 6 <= self.end);
        let scopes = core::iter::successors(first, move |s| Some(s + get8(s + 1) as u64).filter(|n| n + 6 <= self.end));
        // 1 is a device. Others, such as interrupt controllers, touch no memory for anybody.
        scopes.filter(|s| matches!(get8(*s), 1 | BRIDGE) && get8(s + 1) >= 8).map(|scope| {
            // The path leads through bridges, a device and function at a time.
            let mut bus = get8(scope + 5) as u16;
            let mut device = Device(0);
            for step in (6..get8(scope + 1) as u64 - 1).step_by(2) {
                if step > 6 {
                    bus = (device.config(0x18) >> 8 & 0xFF) as u16;
                }
                let (d, f) = (get8(scope + step) as u16, get8(scope + step + 1) as u16);
                device = Device(bus << 8 | (d & 31) << 3 | f & 7);
            }
            (get8(scope), device)
        })
    }
    /// The firmware gives the first byte and the last.
    fn memory(self) -> Option<(u64, u64)> {
        let (first, last) = (get64(self.at + 8), get64(self.at + 16));
        (first <= last && last >> 52 == 0).then_some((first & !(PAGE as u64 - 1), (last | (PAGE as u64 - 1)) + 1))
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
    // Old units need to be told to let out what the processor wrote to the tables.
    if read64(base, 8) >> 4 & 1 == 1 {
        let now = read32(base, 0x1C) & 0x96FF_FFFF;
        // SAFETY: the command register.
        unsafe { ((base + 0x18) as *mut u32).write_volatile(now | 1 << 27) };
        if !wait(|| read32(base, 0x1C) >> 27 & 1 == 0) {
            return false;
        }
    }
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

/// Block every device from memory, but for what the firmware says it still needs, and from
/// raising interrupts.
/// # Safety
/// `found.registers()` must be the units' registers, mapped as device memory. Call once.
pub(crate) unsafe fn init(found: Found) -> Held {
    let Found { places, kept, whole } = found;
    let mut units: Vec<Option<Unit>> = Vec::new();
    for (i, place) in places.iter().enumerate() {
        let mut needs: Vec<(Device, Vec<(u64, u64)>)> = Vec::new();
        for (device, memory) in kept.iter().flat_map(|k| k.devices.iter().map(move |d| (*d, (k.start, k.end)))) {
            if in_charge(places.iter(), device) == Some(i) {
                match needs.iter_mut().find(|n| n.0 == device) {
                    Some(n) => n.1.push(memory),
                    None => needs.push((device, [memory].into())),
                }
            }
        }
        // SAFETY: by our contract.
        units.push(unsafe { Unit::start(place.base, needs) });
    }
    let held = match units.iter().flatten().count() {
        0 => Held::None,
        n if whole && n == units.len() => Held::All,
        _ => Held::Some,
    };
    UNITS.with(|u| *u = places.into_iter().zip(units).collect());
    HELD.with(|h| *h = held);
    held
}
impl Unit {
    /// None if it can't block devices.
    /// # Safety
    /// As for `init`, for one unit.
    unsafe fn start(base: u64, needs: Vec<(Device, Vec<(u64, u64)>)>) -> Option<Unit> {
        let (can, extra) = (read64(base, 8), read64(base, 0x10));
        // All ones, or all zeros: nothing is there.
        if can == u64::MAX || can == 0 {
            return None;
        }
        let levels = match can >> 8 & 0x1F {
            l if l & 1 << 2 != 0 => 4,
            l if l & 1 << 1 != 0 => 3,
            _ => return None,
        };
        // It has to handle interrupts: a device sends those by writing to memory.
        if extra >> 3 & 1 == 0 {
            return None;
        }
        // Some of its registers may lie beyond the page that we mapped.
        let end = ((extra >> 8 & 0x3FF) * 16 + 16).max(fault_records(base).end);
        if end > PAGE as u64 {
            KernelMap::change(|tables| tables.protect(base + PAGE as u64, base + end, KernelAccess::Device));
        }
        let (root, interrupts) = (clean(Frame::new()?), clean(Frame::new()?));
        let mut unit = Unit { base, levels, root, buses: Vec::new(), _interrupts: interrupts, busy: Vec::new(), resting: Vec::new(), domains: 1 << (4 + 2 * (can & 7)), kept: Vec::new() };
        // All of this is in the tables before the unit looks at them, so that no device is
        // without its memory for a moment longer than it takes to switch over.
        for (device, memory) in needs {
            let mut tables = Tables::new(levels).ok()?;
            for (start, end) in memory {
                for page in (start..end).step_by(PAGE) {
                    tables.map(page, page).ok()?;
                }
            }
            unit.connect(device, &tables).ok()?;
            unit.kept.push((device, tables));
        }
        let started = command(base, 31, false) && command(base, 25, false) && stop_queue(base) && {
            write64(base, 0x20, unit.root.address());
            command(base, 30, true) && forget(base)
        } && command(base, 31, true) && {
            write64(base, 0xB8, unit._interrupts.address() | 7); // 256 entries, none valid
            command(base, 24, true)
        } && command(base, 25, true)
            // Without this, a device could still raise interrupts in the old format,
            // which skips the table. QEMU 8.2 lets them through in any case.
            && command(base, 23, false);
        if !started {
            // The unit may still use these pages, so never give them out again.
            core::mem::forget(unit);
            return None;
        }
        // Firmware may also have closed parts of memory to all devices, for the time before
        // this. That would get in a driver's way.
        if can >> 5 & 3 != 0 {
            // SAFETY: the register for protected memory, which such a unit has.
            unsafe { ((base + 0x64) as *mut u32).write_volatile(0) };
            wait(|| read32(base, 0x64) & 1 == 0);
        }
        Some(unit)
    }
    /// Let a device use what its tables say, under a number that no other has.
    fn connect(&mut self, device: Device, tables: &Tables) -> Result<(), AttachError> {
        // 0 means "none" to some units.
        let domain = (1..self.domains).find(|n| self.busy.iter().all(|b| b.1 != *n)).ok_or(AttachError::NoProtection)?;
        let bus = (device.0 >> 8) as u8;
        if !self.buses.iter().any(|b| b.0 == bus) {
            let table = clean(Frame::new().ok_or(AttachError::NoMemory)?);
            set(&mut self.root, bus as usize * 2, table.address() | 1);
            self.buses.push((bus, table));
        }
        let (_, table) = self.buses.iter_mut().find(|b| b.0 == bus).ok_or(AttachError::NoMemory)?;
        let entry = (device.0 & 0xFF) as usize * 2;
        set(table, entry + 1, domain << 8 | (self.levels - 2) as u64);
        set(table, entry, tables.root.address() | 1);
        self.busy.push((device, domain));
        Ok(())
    }
}

/// Offsets of the fault records.
fn fault_records(base: u64) -> core::ops::Range<u64> {
    let can = read64(base, 8);
    let start = (can >> 24 & 0x3FF) * 16;
    start..start + ((can >> 40 & 0xFF) + 1) * 16
}
/// The next device that was caught reaching for memory that it may not use.
pub fn device_fault() -> Option<Device> {
    UNITS.with(|u| u.iter().filter_map(|u| u.1.as_ref()).find_map(|u| {
        let base = u.base;
        let at = fault_records(base).step_by(16).find(|at| read64(base, at + 8) >> 63 == 1)?;
        let source = read64(base, at + 8) as u16;
        // Writing the bits back clears them.
        write64(base, at + 8, 1 << 63);
        // SAFETY: the fault status register, likewise.
        unsafe { ((base + 0x34) as *mut u32).write_volatile(1) };
        Some(Device(source))
    }))
}

/// What one device can reach: page tables, which the unit reads and only we write.
struct Tables { root: Frame, more: Vec<Frame>, levels: u32 }
impl Tables {
    fn new(levels: u32) -> Result<Self, AttachError> {
        Ok(Tables { root: clean(Frame::new().ok_or(AttachError::NoMemory)?), more: Vec::new(), levels })
    }
    /// Let the device read and write a page, under an address of its own.
    fn map(&mut self, at: u64, page: u64) -> Result<(), AttachError> {
        if at >> (12 + 9 * self.levels) != 0 {
            return Err(AttachError::NoMemory);
        }
        // 0 is the root; n is more[n - 1].
        let mut here = 0;
        for level in (1..self.levels).rev() {
            let index = (at >> (12 + 9 * level)) as usize & 511;
            let table = if here == 0 { &self.root } else { &self.more[here - 1] };
            let entry = u64::from_le_bytes(table.bytes()[index * 8..index * 8 + 8].try_into().unwrap_or([0; 8]));
            // Mostly it is the newest.
            let next = self.more.iter().rposition(|t| t.address() | 3 == entry);
            here = match next {
                Some(n) => n + 1,
                None => {
                    let new = clean(Frame::new().ok_or(AttachError::NoMemory)?);
                    let table = if here == 0 { &mut self.root } else { &mut self.more[here - 1] };
                    set(table, index, new.address() | 3);
                    self.more.push(new);
                    self.more.len()
                }
            };
        }
        let table = if here == 0 { &mut self.root } else { &mut self.more[here - 1] };
        set(table, (at >> 12) as usize & 511, page | 3);
        Ok(())
    }
}

/// A device in a driver's hands. Dropping it cuts the device off, and only then
/// frees the tables.
pub(crate) struct Attached { pub device: Device, tables: Tables, pages: u64 }

/// Devices see their pages from here on, one after another. It is below the
/// addresses that mean interrupts.
const FIRST: u64 = 16 << 20;
const MOST_PAGES: u64 = 4096;

impl Attached {
    pub fn new(device: Device) -> Result<Self, AttachError> {
        with_unit(device, |u| {
            // The firmware may still use it, and a driver would get in its way.
            if u.kept.iter().any(|k| k.0 == device) {
                return Err(AttachError::NoProtection);
            }
            if u.busy.iter().any(|b| b.0 == device) {
                return Err(AttachError::InUse);
            }
            let tables = Tables::new(u.levels)?;
            u.connect(device, &tables)?;
            forget(u.base);
            if let Some(i) = u.resting.iter().position(|r| r.device == device) {
                u.resting.swap_remove(i).wake();
            }
            device.set_active(true);
            Ok(Attached { device, tables, pages: 0 })
        }).unwrap_or(Err(AttachError::NoProtection))
    }
    /// Pages that its tables take.
    pub fn size(&self) -> usize {
        1 + self.tables.more.len()
    }
    /// Let the device use one more page of its driver's. Returns the address that it has for it.
    pub fn share(&mut self, page: u64) -> Result<u64, AttachError> {
        if self.pages == MOST_PAGES {
            return Err(AttachError::NoMemory);
        }
        let at = FIRST + self.pages * PAGE as u64;
        self.tables.map(at, page)?;
        self.pages += 1;
        with_unit(self.device, |u| forget(u.base));
        Ok(at)
    }
}
impl Drop for Attached {
    fn drop(&mut self) {
        self.device.set_active(false);
        with_unit(self.device, |u| {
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
