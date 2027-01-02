//! Intel's IOMMU. Register and table layouts are from Intel's VT-d specification, chapters 8 to 11.
use super::*;
use crate::{pci, space::{KernelAccess, KernelMap}};

pub(super) struct Unit { base: u64, pub levels: u32, root: Frame, buses: Vec<(u8, Frame)>, _interrupts: Frame, _kept: Vec<Tables> }

// Kinds of parts of the firmware's table, called DMAR, and of places in them.
const UNIT: u16 = 0;
const MEMORY: u16 = 1;
const BRIDGE: u8 = 2;
/// How long a part is before its places start, if it is of a kind that we use. Of its devices,
/// each has a place after that.
fn head(part: Part) -> Option<u64> {
    match get16(part.at) {
        UNIT => Some(16),
        MEMORY => Some(24),
        _ => None,
    }
}
/// What the table asks for as a whole.
pub(super) fn heed(table: u64) {
    // Bits 0 and 1 together: the firmware asks for the older interrupt mode to stay.
    if get8(table + 37) & 3 == 3 {
        crate::cpu::keep_apic_mode();
    }
}
/// Whether all in this part lies inside it.
pub(super) fn holds(part: Part) -> bool {
    let Some(head) = head(part) else { return true };
    let mut scope = part.at + head;
    while scope + 6 <= part.end {
        let size = get8(scope + 1) as u64;
        if size < 6 || scope + size > part.end {
            return false;
        }
        scope += size;
    }
    part.at + head <= part.end
}
/// The devices that a part names. Of a bridge, all that lies behind it is meant as well.
fn devices(part: Part) -> impl Iterator<Item = (u8, Device)> {
    let first = head(part).map(|h| part.at + h).filter(|s| s + 6 <= part.end);
    let scopes = core::iter::successors(first, move |s| Some(s + get8(s + 1) as u64).filter(|n| n + 6 <= part.end));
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
pub(super) fn memory(part: Part) -> Option<(u64, u64)> {
    (get16(part.at) == MEMORY).then(|| pages(get64(part.at + 8), get64(part.at + 16))).flatten()
}
pub(super) fn find(parts: impl Iterator<Item = Part> + Clone, apart: impl Fn(u64, u64) -> bool) -> Option<Found> {
    let mut found = Found::new(Maker::Intel);
    // The upper half of the second number is a PCI segment. We know of devices in the first only.
    for p in parts.clone().filter(|p| get16(p.at) == UNIT) {
        let base = get64(p.at + 8);
        if base == 0 || base % PAGE as u64 != 0 {
            return None;
        }
        if get16(p.at + 6) != 0 || found.places.iter().any(|p| p.base == base) {
            found.whole = false;
            continue;
        }
        let mut listed = Vec::new();
        for (what, device) in devices(p) {
            listed.push((device.0, device.0));
            if what == BRIDGE {
                let behind = device.config(0x18);
                listed.push(((behind >> 8 & 0xFF) as u16 * 256, (behind >> 16 & 0xFF) as u16 * 256 + 255));
            }
        }
        found.places.push(Place { base, all: get8(p.at + 4) & 1 == 1, listed, flags: 0 });
    }
    // One for all others also has those that are plugged in later.
    found.whole &= found.places.iter().any(|p| p.all) || pci::devices().all(|d| in_charge(found.places.iter(), d).is_some());
    for p in parts.filter(|p| get16(p.at) == MEMORY && get16(p.at + 6) == 0) {
        if let Some((start, end)) = memory(p).filter(|m| apart(m.0, m.1)) {
            found.kept.push(Kept { start, end, rights: READ | WRITE, devices: devices(p).map(|d| (d.1.0, d.1.0)).collect() });
        }
    }
    Some(found)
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
/// Firmware that uses the unit itself may have left its queue of commands on. While it is, the
/// unit doesn't take commands in the way that we give them.
fn stop_queue(base: u64) -> bool {
    let on = read32(base, 0x1C) >> 26 & 1 == 1;
    !on || wait(|| read64(base, 0x80) & 0x7_FFF0 == read64(base, 0x88) & 0x7_FFF0) && command(base, 26, false)
}

// Entries of page tables.
pub(super) fn onward(table: u64) -> u64 {
    table | 3
}
pub(super) fn leaf(page: u64, rights: u64) -> u64 {
    page | rights
}

/// Switch on each unit that can block devices, but not for the `spared` ones. Most chips with graphics have a unit for
/// those alone. That stays as the firmware left it, since the picture was there with that.
/// # Safety
/// As for `init`.
pub(super) unsafe fn start(places: &[Place], kept: &[Kept], spared: &[Device]) -> Vec<Option<super::Unit>> {
    places.iter().enumerate().map(|(i, place)| {
        if !place.all && !place.listed.is_empty() && place.listed.iter().all(|r| r.0 == r.1 && spared.contains(&Device(r.0))) {
            return None;
        }
        let spared: Vec<Device> = spared.iter().copied().filter(|d| in_charge(places.iter(), *d) == Some(i)).collect();
        let mut needs: Vec<(Device, Vec<&Kept>)> = Vec::new();
        for (device, memory) in kept.iter().flat_map(|k| k.devices.iter().map(move |d| (Device(d.0), k))) {
            if in_charge(places.iter(), device) == Some(i) && !spared.contains(&device) {
                match needs.iter_mut().find(|n| n.0 == device) {
                    Some(n) => n.1.push(memory),
                    None => needs.push((device, [memory].into())),
                }
            }
        }
        // SAFETY: by our contract.
        unsafe { Unit::start(place.base, needs, &spared) }
    }).collect()
}
impl Unit {
    /// None if it can't block devices.
    /// # Safety
    /// As for `init`, for one unit.
    unsafe fn start(base: u64, needs: Vec<(Device, Vec<&Kept>)>, spared: &[Device]) -> Option<super::Unit> {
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
        let mut unit = Unit { base, levels, root, buses: Vec::new(), _interrupts: interrupts, _kept: Vec::new() };
        // All of this is in the tables before the unit looks at them, so that no device is
        // without its memory for a moment longer than it takes to switch over.
        // 0 means "none" to some units, so the numbers start with 1.
        // Old units can't let a device through to all memory. There the spared ones are held back after all.
        let spared = if extra >> 6 & 1 == 1 { spared } else { &[] };
        let domains = (needs.len() + spared.len()) as u64 + 1..1 << (4 + 2 * (can & 7));
        if domains.start > domains.end {
            return None;
        }
        for ((device, memory), domain) in needs.iter().zip(1..) {
            let tables = Tables::for_kept(Maker::Intel, levels, memory.iter().copied())?;
            unit.connect(*device, domain, &tables).ok()?;
            unit._kept.push(tables);
        }
        for (device, domain) in spared.iter().zip(needs.len() as u64 + 1..) {
            unit.enter(*device, domain, 2 << 2 | 1).ok()?;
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
        Some(super::Unit::new(Hardware::Intel(unit), domains, needs.iter().map(|n| n.0).chain(spared.iter().copied()).map(|d| (d.0, d.0)).collect()))
    }
    pub fn connect(&mut self, device: Device, domain: u64, tables: &Tables) -> Result<(), AttachError> {
        self.enter(device, domain, tables.root.address() | 1)
    }
    /// Write a device's entry. `what` is where its tables are, or 2 in bits 2 and 3 for all memory. Bit 0 makes it count.
    fn enter(&mut self, device: Device, domain: u64, what: u64) -> Result<(), AttachError> {
        let bus = (device.0 >> 8) as u8;
        if !self.buses.iter().any(|b| b.0 == bus) {
            let table = clean(Frame::new().ok_or(AttachError::NoMemory)?);
            set(&mut self.root, bus as usize * 2, table.address() | 1);
            self.buses.push((bus, table));
        }
        let (_, table) = self.buses.iter_mut().find(|b| b.0 == bus).ok_or(AttachError::NoMemory)?;
        let entry = (device.0 & 0xFF) as usize * 2;
        set(table, entry + 1, domain << 8 | (self.levels - 2) as u64);
        set(table, entry, what);
        Ok(())
    }
    pub fn disconnect(&mut self, device: Device) {
        if let Some((_, table)) = self.buses.iter_mut().find(|b| b.0 == (device.0 >> 8) as u8) {
            set(table, (device.0 & 0xFF) as usize * 2, 0);
        }
    }
    pub fn forget(&self) -> bool {
        forget(self.base)
    }
    /// The next device that was caught.
    pub fn fault(&self) -> Option<Device> {
        let base = self.base;
        let at = fault_records(base).step_by(16).find(|at| read64(base, at + 8) >> 63 == 1)?;
        let source = read64(base, at + 8) as u16;
        // Writing the bits back clears them.
        write64(base, at + 8, 1 << 63);
        // SAFETY: the fault status register, likewise.
        unsafe { ((base + 0x34) as *mut u32).write_volatile(1) };
        Some(Device(source))
    }
}

/// Offsets of the fault records.
fn fault_records(base: u64) -> Range<u64> {
    let can = read64(base, 8);
    let start = (can >> 24 & 0x3FF) * 16;
    start..start + ((can >> 40 & 0xFF) + 1) * 16
}
