//! The IOMMU: page tables for devices.
//!
//! A device can read and write memory by itself, so without this, whoever
//! controls a device controls everything. We switch it on with nothing allowed, but
//! for the memory that the firmware says some of its own devices still need.
//! Then a driver's device gets the pages that the driver shares with it.
//!
//! Intel and AMD each have a kind of their own. What they have in common is here, and the rest in `intel`
//! and `amd`: how the firmware describes them, their registers, and what their tables look like.
extern crate alloc;
mod amd;
mod intel;
use crate::{memory::{Frame, PAGE}, pci::{Device, Resting}, Global};
use alloc::vec::Vec;
use core::arch::asm;
use core::ffi::c_void;
use core::ops::Range;
use core::sync::atomic::{fence, Ordering::SeqCst};

/// One IOMMU. A PC can have several, each for devices of its own.
struct Unit {
    hardware: Hardware,
    /// The devices that have a driver, each with the number of its domain. The unit remembers what a
    /// device may reach under this number, so no two may share one, wherever they are.
    busy: Vec<(Device, u64)>,
    /// Devices that were reset after their last driver, and not used since.
    resting: Vec<Resting>,
    /// The numbers that are left for devices with a driver.
    domains: Range<u64>,
    /// Devices that the firmware still needs, as first and last. No driver gets one of these.
    kept: Vec<(u16, u16)>,
}
enum Hardware { Intel(intel::Unit), Amd(amd::Unit) }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Maker { Intel, Amd }
/// Where a unit is and which devices it is in charge of: those on its list, as first and last, or
/// all that no other unit lists. `flags` are the firmware's wishes, for AMD's.
struct Place { base: u64, all: bool, listed: Vec<(u16, u16)>, flags: u8 }
/// Memory that devices still need, by what the firmware says.
struct Kept { start: u64, end: u64, rights: u64, devices: Vec<(u16, u16)> }
// What a device may do with a page.
const READ: u64 = 1;
const WRITE: u64 = 2;

pub(crate) struct Found {
    maker: Maker,
    places: Vec<Place>,
    kept: Vec<Kept>,
    /// Whether every device has a unit in charge of it.
    whole: bool,
}
impl Found {
    fn new(maker: Maker) -> Self {
        Found { maker, places: Vec::new(), kept: Vec::new(), whole: true }
    }
    /// Where each unit's registers start and end. Intel's may have more, which the first tell.
    pub fn registers(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        let size = match self.maker { Maker::Intel => PAGE as u64, Maker::Amd => amd::REGISTERS };
        self.places.iter().map(move |p| (p.base, p.base + size))
    }
}
fn among(list: &[(u16, u16)], device: Device) -> bool {
    list.iter().any(|r| (r.0..=r.1).contains(&device.0))
}
/// Which unit is in charge of a device.
fn in_charge<'a>(places: impl Iterator<Item = &'a Place> + Clone, device: Device) -> Option<usize> {
    places.clone().position(|p| among(&p.listed, device)).or_else(|| places.clone().position(|p| p.all))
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
pub(crate) struct Description { maker: Maker, at: u64, end: u64 }
/// A part of it: a unit, or memory that devices still need, and others that we don't use.
#[derive(Clone, Copy)]
struct Part { at: u64, end: u64 }

fn get8(at: u64) -> u8 {
    // SAFETY: callers stay inside tables whose lengths they state themselves, by `open`'s contract.
    unsafe { (at as *const u8).read() }
}
fn get16(at: u64) -> u16 {
    // SAFETY: as above.
    unsafe { (at as *const u16).read_unaligned() }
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
        let (maker, table) = tables.find_map(|t| match &get32(t).to_le_bytes() {
            b"DMAR" => Some((Maker::Intel, t)),
            b"IVRS" => Some((Maker::Amd, t)),
            _ => None,
        })?;
        // Both makers' tables have 48 bytes before the first part, and a part's length at its third byte.
        if get32(table + 4) < 48 {
            return None;
        }
        if maker == Maker::Intel {
            intel::heed(table);
        }
        let found = Description { maker, at: table + 48, end: table + get32(table + 4) as u64 };
        let mut at = found.at;
        while at + 4 <= found.end {
            let length = get16(at + 2) as u64;
            if length < 4 || at + length > found.end {
                return None;
            }
            let part = Part { at, end: at + length };
            if !match maker { Maker::Intel => intel::holds(part), Maker::Amd => amd::holds(part) } {
                return None;
            }
            at += length;
        }
        Some(found)
    }
    fn parts(self) -> impl Iterator<Item = Part> + Clone {
        let first = Some(self.at).filter(|at| at + 4 <= self.end);
        let starts = core::iter::successors(first, move |at| Some(at + get16(at + 2) as u64).filter(|n| n + 4 <= self.end));
        starts.map(|at| Part { at, end: at + get16(at + 2) as u64 })
    }
    /// The memory that devices still need, in whole pages. Nobody else may have it.
    pub fn kept(self) -> impl Iterator<Item = (u64, u64)> + Clone {
        self.parts().filter_map(move |p| match self.maker { Maker::Intel => intel::memory(p), Maker::Amd => amd::memory(p) })
    }
    /// What it says about units and devices. `apart` tells whether some memory was set
    /// apart for devices. They don't get what wasn't, whatever the firmware says.
    pub fn find(self, apart: impl Fn(u64, u64) -> bool) -> Option<Found> {
        let found = match self.maker { Maker::Intel => intel::find(self.parts(), apart), Maker::Amd => amd::find(self.parts(), apart) }?;
        (!found.places.is_empty()).then_some(found)
    }
}
/// Whole pages around some memory, by its first and last byte.
fn pages(first: u64, last: u64) -> Option<(u64, u64)> {
    (first <= last && last >> 52 == 0).then_some((first & !(PAGE as u64 - 1), (last | (PAGE as u64 - 1)) + 1))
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
/// Push some of our memory out of the processor's cache, since not every unit looks there.
fn push_out(start: u64, bytes: u64) {
    for line in (start & !63..start + bytes).step_by(64) {
        // SAFETY: flushes a line of our own memory.
        unsafe { asm!("clflush [{}]", in(reg) line, options(nostack, preserves_flags)) };
    }
    // All of it has to be out before the unit is told where it is.
    fence(SeqCst);
}
/// Write an entry of a table, and push it out.
fn set(table: &mut Frame, index: usize, value: u64) {
    table.bytes_mut()[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
    push_out(table.address() + index as u64 * 8, 8);
}
fn clean(table: Frame) -> Frame {
    push_out(table.address(), PAGE as u64);
    table
}

/// Block every device from memory, but for what the firmware says it still needs, and from
/// raising interrupts. With `spare`, graphics chips can go on using all memory, for when the firmware
/// forgot to say which the picture needs.
/// # Safety
/// `found.registers()` must be the units' registers, mapped as device memory. Call once.
pub(crate) unsafe fn init(found: Found, spare: bool) -> Held {
    let Found { maker, places, kept, whole } = found;
    let spared = if spare { crate::pci::graphics() } else { Vec::new() };
    // SAFETY: by our contract.
    let units = unsafe { match maker { Maker::Intel => intel::start(&places, &kept, &spared), Maker::Amd => amd::start(&places, &kept, &spared) } };
    let held = match units.iter().flatten().count() {
        0 => Held::None,
        n if whole && spared.is_empty() && n == places.len() => Held::All,
        _ => Held::Some,
    };
    UNITS.with(|u| *u = places.into_iter().zip(units).collect());
    HELD.with(|h| *h = held);
    held
}
impl Unit {
    fn new(hardware: Hardware, domains: Range<u64>, kept: Vec<(u16, u16)>) -> Self {
        Unit { hardware, domains, kept, busy: Vec::new(), resting: Vec::new() }
    }
    fn tables(&self) -> Result<Tables, AttachError> {
        match &self.hardware { Hardware::Intel(u) => Tables::new(Maker::Intel, u.levels), Hardware::Amd(_) => Tables::new(Maker::Amd, amd::LEVELS) }
    }
    /// Keep a device for one driver, under a number that no other has. What it can reach stays the same.
    fn reserve(&mut self, device: Device) -> Result<(), AttachError> {
        let domain = self.domains.clone().find(|n| self.busy.iter().all(|b| b.1 != *n)).ok_or(AttachError::NoProtection)?;
        self.busy.push((device, domain));
        Ok(())
    }
    /// Let a device that was reserved use what its tables say, and nothing that it could use before.
    fn connect(&mut self, device: Device, tables: &Tables) -> Result<(), AttachError> {
        let domain = self.busy.iter().find(|b| b.0 == device).ok_or(AttachError::NoProtection)?.1;
        match &mut self.hardware {
            Hardware::Intel(u) => u.connect(device, domain, tables)?,
            Hardware::Amd(u) => u.connect(device, domain, tables),
        }
        Ok(())
    }
    /// Make the unit look at a device's tables afresh, once transfers under way have finished.
    fn forget(&mut self, device: Device) -> bool {
        let domain = self.busy.iter().find(|b| b.0 == device).map_or(0, |b| b.1);
        match &mut self.hardware { Hardware::Intel(u) => u.forget(), Hardware::Amd(u) => u.forget(device, domain) }
    }
}

/// The next device that was caught reaching for memory that it may not use.
pub fn device_fault() -> Option<Device> {
    UNITS.with(|u| u.iter_mut().filter_map(|u| u.1.as_mut()).find_map(|u| match &mut u.hardware {
        Hardware::Intel(h) => h.fault(),
        Hardware::Amd(h) => h.fault(&u.busy),
    }))
}

/// What one device can reach: page tables, which the unit reads and only we write.
struct Tables { maker: Maker, root: Frame, more: Vec<Frame>, levels: u32 }
impl Tables {
    fn new(maker: Maker, levels: u32) -> Result<Self, AttachError> {
        Ok(Tables { maker, root: clean(Frame::new().ok_or(AttachError::NoMemory)?), more: Vec::new(), levels })
    }
    /// Let the device use a page, under an address of its own.
    fn map(&mut self, at: u64, page: u64, rights: u64) -> Result<(), AttachError> {
        if at >> (12 + 9 * self.levels) != 0 {
            return Err(AttachError::NoMemory);
        }
        let maker = self.maker;
        // 0 is the root; n is more[n - 1].
        let mut here = 0;
        for level in (1..self.levels).rev() {
            let onward = |table: &Frame| match maker { Maker::Intel => intel::onward(table.address()), Maker::Amd => amd::onward(table.address(), level) };
            let index = (at >> (12 + 9 * level)) as usize & 511;
            let table = if here == 0 { &self.root } else { &self.more[here - 1] };
            let entry = u64::from_le_bytes(table.bytes()[index * 8..index * 8 + 8].try_into().unwrap_or([0; 8]));
            // Mostly it is the newest.
            let next = self.more.iter().rposition(|t| onward(t) == entry);
            here = match next {
                Some(n) => n + 1,
                None => {
                    let new = clean(Frame::new().ok_or(AttachError::NoMemory)?);
                    let table = if here == 0 { &mut self.root } else { &mut self.more[here - 1] };
                    set(table, index, onward(&new));
                    self.more.push(new);
                    self.more.len()
                }
            };
        }
        let table = if here == 0 { &mut self.root } else { &mut self.more[here - 1] };
        set(table, (at >> 12) as usize & 511, match maker { Maker::Intel => intel::leaf(page, rights), Maker::Amd => amd::leaf(page, rights) });
        Ok(())
    }
    /// Tables for memory that devices still need, which they know by its real addresses.
    fn for_kept<'a>(maker: Maker, levels: u32, memory: impl Iterator<Item = &'a Kept>) -> Option<Self> {
        let mut tables = Tables::new(maker, levels).ok()?;
        for k in memory {
            for page in (k.start..k.end).step_by(PAGE) {
                tables.map(page, page, k.rights).ok()?;
            }
        }
        Some(tables)
    }
}

/// A device in a driver's hands. Dropping it cuts the device off, and only then
/// frees the tables. Until it has `started`, the device is as the firmware left it.
pub(crate) struct Attached { pub device: Device, tables: Tables, pages: u64, pub started: bool }

/// Devices see their pages from here on, one after another. It is below the
/// addresses that mean interrupts.
const FIRST: u64 = 16 << 20;
const MOST_PAGES: u64 = 4096;

impl Attached {
    pub fn new(device: Device) -> Result<Self, AttachError> {
        // Only USB has a way to ask the firmware to let go, which its driver uses before it starts the device.
        let by_request = device.is_usb();
        let mut attached = with_unit(device, |u| {
            // The firmware may still use it, and a driver would get in its way.
            if among(&u.kept, device) && !by_request {
                return Err(AttachError::NoProtection);
            }
            if u.busy.iter().any(|b| b.0 == device) {
                return Err(AttachError::InUse);
            }
            let tables = u.tables()?;
            u.reserve(device)?;
            if let Some(i) = u.resting.iter().position(|r| r.device == device) {
                u.resting.swap_remove(i).wake();
            }
            Ok(Attached { device, tables, pages: 0, started: false })
        }).unwrap_or(Err(AttachError::NoProtection))?;
        if by_request { device.listen() } else { attached.start()? }
        Ok(attached)
    }
    /// From here on, the device can use what is shared with it, and nothing that the firmware had.
    pub fn start(&mut self) -> Result<(), AttachError> {
        if self.started {
            return Ok(());
        }
        with_unit(self.device, |u| {
            // It rests while what it can reach changes.
            self.device.set_active(false);
            u.connect(self.device, &self.tables)?;
            u.forget(self.device);
            self.device.set_active(true);
            self.started = true;
            Ok(())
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
        self.tables.map(at, page, READ | WRITE)?;
        self.pages += 1;
        with_unit(self.device, |u| u.forget(self.device));
        Ok(at)
    }
}
impl Drop for Attached {
    fn drop(&mut self) {
        if !self.started {
            // The device knows nothing of this driver's memory, and the firmware may still need it.
            with_unit(self.device, |u| u.busy.retain(|b| b.0 != self.device));
            return;
        }
        self.device.set_active(false);
        with_unit(self.device, |u| {
            match &mut u.hardware { Hardware::Intel(h) => h.disconnect(self.device), Hardware::Amd(h) => h.disconnect(self.device) }
            // If the unit no longer answers, the device might still hold on to
            // pages that are about to be freed. Then nothing is safe any more.
            assert!(u.forget(self.device), "the IOMMU stopped answering");
            // The unit now stops all that the device still sends. QEMU's doesn't stop what a drive
            // was asked for earlier and is slow to answer: that would land in memory that is
            // somebody else's by then. So the device has to forget it too, if it can.
            u.resting.extend(self.device.reset());
            u.busy.retain(|b| b.0 != self.device);
            if let Hardware::Amd(h) = &mut u.hardware {
                h.settle(&u.busy);
            }
        });
    }
}
